mod charts;
mod evaluate;
mod models;
mod validate;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "ytbench",
    version,
    about = "Strict validator, evaluator, history tracker, and SVG chart generator for YouTube agent benchmarks"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Validate(ValidateArgs),
    PrepareBlind(PrepareBlindArgs),
    Evaluate(EvaluateArgs),
    Chart(ChartArgs),
    History(HistoryArgs),
}

#[derive(Args, Debug)]
struct ValidateArgs {
    file: PathBuf,
    #[arg(long)]
    expected_query: Option<String>,
    #[arg(long)]
    expected_arm: Option<String>,
}

#[derive(Args, Debug)]
struct PrepareBlindArgs {
    cycle_dir: PathBuf,
    #[arg(long)]
    queries: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct EvaluateArgs {
    cycle_dir: PathBuf,
    #[arg(long)]
    cycle: String,
    #[arg(long)]
    queries: PathBuf,
    #[arg(long, default_value = "Gemini Helium (High)")]
    model: String,
    #[arg(long, default_value = "unknown")]
    ytfind_commit: String,
    #[arg(long, default_value = "")]
    note: String,
    #[arg(long, default_value_t = false)]
    record_history: bool,
}

#[derive(Args, Debug)]
struct ChartArgs {
    summary_json: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    tokens: Option<PathBuf>,
    #[arg(long, default_value_t = false)]
    include_history: bool,
}

#[derive(Args, Debug)]
struct HistoryArgs {
    #[arg(long, default_value_t = 20)]
    limit: usize,
    #[arg(long, default_value_t = false)]
    json: bool,
}

#[tokio::main]
async fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Validate(args) => {
            let (res, _) = validate::validate_file(
                &args.file,
                args.expected_query.as_deref(),
                args.expected_arm.as_deref(),
            );
            println!("{}", serde_json::to_string_pretty(&res)?);
            Ok(if res.valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            })
        }
        Commands::PrepareBlind(args) => {
            let out = args.out.unwrap_or_else(|| args.cycle_dir.join("blind"));
            let count = evaluate::prepare_blind_packets(&args.cycle_dir, &args.queries, &out)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "packets_written": count,
                    "out_dir": out.to_string_lossy()
                }))?
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Evaluate(args) => {
            let summary = evaluate::evaluate_cycle(
                &args.cycle_dir,
                &args.cycle,
                &args.queries,
                &args.model,
                &args.ytfind_commit,
                &args.note,
                args.record_history,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
            Ok(ExitCode::SUCCESS)
        }
        Commands::Chart(args) => {
            fs::create_dir_all(&args.out)?;
            let raw = fs::read_to_string(&args.summary_json)?;
            let summary: models::CycleSummary = serde_json::from_str(&raw)?;
            charts::generate_factual_chart(&summary, &args.out.join("factual_metrics.svg"))?;
            charts::generate_judge_chart(&summary, &args.out.join("judge_scores.svg"))?;
            charts::generate_category_heatmap(&summary, &args.out.join("category_heatmap.svg"))?;
            let token_path = args.tokens.or_else(|| {
                args.summary_json
                    .parent()
                    .map(|p| p.join("token_metrics.json"))
                    .filter(|p| p.exists())
            });
            if let Some(tp) = token_path {
                let traw = fs::read_to_string(&tp)?;
                let tokens: Vec<models::ArmTokenMetrics> = serde_json::from_str(&traw)?;
                charts::generate_token_chart(&tokens, &args.out.join("token_usage.svg"))?;
            }
            if args.include_history {
                let hist = evaluate::load_history(None)?;
                if !hist.is_empty() {
                    charts::generate_history_chart(&hist, &args.out.join("history_trend.svg"))?;
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "out_dir": args.out.to_string_lossy()
                }))?
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::History(args) => {
            let hist = evaluate::load_history(Some(args.limit))?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&hist)?);
            } else if hist.is_empty() {
                println!("No benchmark cycles recorded yet.");
            } else {
                for c in &hist {
                    println!(
                        "{} | {} | commit={} | {} queries | judges={:?}",
                        c.cycle_id,
                        &c.timestamp_utc[..19],
                        c.ytfind_commit,
                        c.query_ids.len(),
                        c.judge_stats.judges
                    );
                    for a in &c.arms {
                        println!(
                            "  - {:<10} factual={:>5.1} exists={:>5.1}% meta={:>5.1}% tx={:>5.1}% ok={:>5.1}% judge={}",
                            a.arm,
                            a.factual_composite,
                            a.video_exists_rate * 100.0,
                            a.metadata_accuracy_rate * 100.0,
                            a.transcript_verified_rate * 100.0,
                            a.avg_approval_ratio.unwrap_or(0.0) * 100.0,
                            a.avg_judge_score
                                .map(|s| format!("{s:.2}/10"))
                                .unwrap_or_else(|| "-".to_string())
                        );
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
