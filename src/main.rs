mod daemon;
mod external;
mod models;
mod pipeline;
mod skill;
mod updater;

use crate::models::{
    Cli, Commands, CompactSearchOutput, DaemonAction, Diagnostic, DoctorOutput, Envelope,
    InspectOutput, Meta, ResearchFinalist, ResearchOutput, SearchOutput, SkillInstallOutput,
    Status, TranscriptOutput, UpdateOutput, WorkerInspectResponse, WorkerItemError,
    WorkerSearchResponse, WorkerTranscriptResponse,
};
use clap::Parser;
use serde::Serialize;
use std::process::ExitCode;
use std::time::Instant;

fn cores_available() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

fn youtube_concurrency(cores: usize) -> usize {
    cores.clamp(1, 2)
}

fn external_concurrency(cores: usize) -> usize {
    (cores * 2).clamp(2, 12)
}

fn make_meta(daemon_warm: bool, started: Instant, cores: usize) -> Meta {
    Meta {
        version: env!("CARGO_PKG_VERSION").to_string(),
        daemon_warm,
        elapsed_ms: started.elapsed().as_millis(),
        cores_available: cores,
    }
}

fn emit_json<T: Serialize>(env: &Envelope<T>, pretty: bool) {
    let serialized = if pretty {
        serde_json::to_string_pretty(env)
    } else {
        serde_json::to_string(env)
    };
    if let Ok(s) = serialized {
        println!("{s}");
    }
}

fn parse_csv(opt: Option<&str>) -> Vec<String> {
    opt.map(|raw| {
        raw.split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

fn map_item_error(err: &WorkerItemError) -> Diagnostic {
    match err.kind.as_str() {
        "rate_limited" => Diagnostic::youtube_rate_limited(&err.message),
        "video_unavailable" => Diagnostic::video_unavailable(&err.id),
        _ => Diagnostic::youtube_extraction_failed(&format!("{}: {}", err.id, err.message)),
    }
}

fn format_duration(dur: Option<u64>) -> String {
    let Some(s) = dur else {
        return "-".to_string();
    };
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

fn exit_for_status(status: Status) -> ExitCode {
    match status {
        Status::Ok | Status::Partial => ExitCode::SUCCESS,
        Status::Error => ExitCode::from(2),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    updater::cleanup_stale_old_binary();
    let cli = Cli::parse();
    let started = Instant::now();
    let cores = cores_available();
    let use_daemon = !cli.no_daemon;
    let pretty = cli.pretty;
    let compact = cli.compact;

    match cli.command {
        Commands::Search(args) => {
            let yt_conc = youtube_concurrency(cores);
            let ext_conc = external_concurrency(cores);
            let query_label = args.queries.join(" | ");
            let payload = serde_json::json!({
                "queries": args.queries,
                "limit": args.limit,
                "enrich": args.enrich,
                "concurrency": yt_conc,
            });

            match daemon::call_worker("search", &payload, use_daemon, cli.ttl).await {
                Ok(wres) => {
                    let mut diagnostics = wres.diagnostics;
                    let parsed: Result<WorkerSearchResponse, _> =
                        serde_json::from_value(wres.value);
                    match parsed {
                        Ok(resp) if resp.ok => {
                            for err in &resp.item_errors {
                                diagnostics.push(map_item_error(err));
                            }
                            let enriched_ids: Vec<String> = resp
                                .videos
                                .iter()
                                .filter(|v| v.enriched)
                                .map(|v| v.id.clone())
                                .collect();
                            let http = external::build_http_client();
                            let ((ryd_map, ryd_diag), (sb_map, _sb_diag)) = tokio::join!(
                                external::fetch_ryd_batch(&http, &enriched_ids, ext_conc),
                                external::fetch_sponsorblock_batch(&http, &enriched_ids, ext_conc)
                            );
                            if let Some(d) = ryd_diag {
                                diagnostics.push(d);
                            }

                            let ranked = pipeline::enrich_and_rank_videos(
                                resp.videos,
                                &ryd_map,
                                &sb_map,
                                args.mode,
                                true,
                            );
                            let enriched_count = ranked.iter().filter(|v| v.enriched).count();
                            let total_found = ranked.len();
                            let status = if total_found == 0 {
                                Status::Error
                            } else if diagnostics.is_empty() {
                                Status::Ok
                            } else {
                                Status::Partial
                            };

                            if cli.json {
                                if compact {
                                    let c_out = CompactSearchOutput {
                                        query: query_label,
                                        total_found,
                                        enriched_count,
                                        videos: ranked
                                            .iter()
                                            .map(pipeline::to_compact_video)
                                            .collect(),
                                    };
                                    let c_env = Envelope {
                                        status,
                                        data: c_out,
                                        diagnostics,
                                        meta: make_meta(wres.daemon_warm, started, cores),
                                    };
                                    emit_json(&c_env, pretty);
                                } else {
                                    let out = SearchOutput {
                                        query: query_label,
                                        total_found,
                                        enriched_count,
                                        videos: ranked,
                                    };
                                    let env = Envelope {
                                        status,
                                        data: out,
                                        diagnostics,
                                        meta: make_meta(wres.daemon_warm, started, cores),
                                    };
                                    emit_json(&env, pretty);
                                }
                            } else {
                                let out = SearchOutput {
                                    query: query_label,
                                    total_found,
                                    enriched_count,
                                    videos: ranked,
                                };
                                let env = Envelope {
                                    status,
                                    data: out,
                                    diagnostics,
                                    meta: make_meta(wres.daemon_warm, started, cores),
                                };
                                println!(
                                    "Query: {} ({} found, {} enriched, {}ms, warm={})",
                                    env.data.query,
                                    env.data.total_found,
                                    env.data.enriched_count,
                                    env.meta.elapsed_ms,
                                    env.meta.daemon_warm
                                );
                                for (i, v) in env.data.videos.iter().enumerate() {
                                    let approval = v
                                        .approval_ratio
                                        .map(|a| format!("{:.1}%", a * 100.0))
                                        .unwrap_or_else(|| "-".to_string());
                                    println!(
                                        "{:>2}. [{:>5.1}] {} | {} | {} | {} | views={} | ok={} | {}",
                                        i + 1,
                                        v.quality_score,
                                        v.id,
                                        format_duration(v.duration_s),
                                        v.upload_date.as_deref().unwrap_or("-"),
                                        v.channel,
                                        v.view_count.unwrap_or(0),
                                        approval,
                                        v.title
                                    );
                                }
                                for d in &env.diagnostics {
                                    eprintln!("[{}] {}", d.code, d.summary);
                                }
                            }
                            exit_for_status(status)
                        }
                        Ok(resp) => {
                            let detail = resp
                                .error_message
                                .unwrap_or_else(|| "unknown error".to_string());
                            let diag = match resp.error_kind.as_deref() {
                                Some("rate_limited") => Diagnostic::youtube_rate_limited(&detail),
                                _ => Diagnostic::youtube_extraction_failed(&detail),
                            };
                            diagnostics.push(diag);
                            let env = Envelope {
                                status: Status::Error,
                                data: SearchOutput {
                                    query: query_label,
                                    total_found: 0,
                                    enriched_count: 0,
                                    videos: Vec::new(),
                                },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                for d in &env.diagnostics {
                                    eprintln!("[{}] {}", d.code, d.summary);
                                }
                            }
                            ExitCode::from(2)
                        }
                        Err(e) => {
                            diagnostics.push(Diagnostic::youtube_extraction_failed(&e.to_string()));
                            let env = Envelope {
                                status: Status::Error,
                                data: SearchOutput {
                                    query: query_label,
                                    total_found: 0,
                                    enriched_count: 0,
                                    videos: Vec::new(),
                                },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                eprintln!("Decode error: {e}");
                            }
                            ExitCode::from(2)
                        }
                    }
                }
                Err(e) => {
                    let env = Envelope {
                        status: Status::Error,
                        data: SearchOutput {
                            query: query_label,
                            total_found: 0,
                            enriched_count: 0,
                            videos: Vec::new(),
                        },
                        diagnostics: vec![Diagnostic::youtube_extraction_failed(&e.to_string())],
                        meta: make_meta(false, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        eprintln!("Search failed: {e}");
                    }
                    ExitCode::from(2)
                }
            }
        }

        Commands::Research(args) => {
            let yt_conc = youtube_concurrency(cores);
            let ext_conc = external_concurrency(cores);
            let langs: Vec<String> = args
                .lang
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let kw = parse_csv(args.keywords.as_deref());
            let search_payload = serde_json::json!({
                "queries": args.queries,
                "limit": args.limit,
                "enrich": args.enrich,
                "concurrency": yt_conc,
            });
            match daemon::call_worker("search", &search_payload, use_daemon, cli.ttl).await {
                Ok(wres) => {
                    let mut diagnostics = wres.diagnostics;
                    let Ok(resp) = serde_json::from_value::<WorkerSearchResponse>(wres.value)
                    else {
                        diagnostics.push(Diagnostic::youtube_extraction_failed("Invalid search response"));
                        let env = Envelope {
                            status: Status::Error,
                            data: ResearchOutput {
                                queries: args.queries,
                                total_unique: 0,
                                enriched_count: 0,
                                finalists: Vec::new(),
                                alternates: Vec::new(),
                            },
                            diagnostics,
                            meta: make_meta(wres.daemon_warm, started, cores),
                        };
                        if cli.json {
                            emit_json(&env, pretty);
                        }
                        return ExitCode::from(2);
                    };
                    for err in &resp.item_errors {
                        diagnostics.push(map_item_error(err));
                    }
                    let enriched_ids: Vec<String> = resp
                        .videos
                        .iter()
                        .filter(|v| v.enriched)
                        .map(|v| v.id.clone())
                        .collect();
                    let http = external::build_http_client();
                    let ((ryd_map, ryd_diag), (sb_map, _sb_diag)) = tokio::join!(
                        external::fetch_ryd_batch(&http, &enriched_ids, ext_conc),
                        external::fetch_sponsorblock_batch(&http, &enriched_ids, ext_conc)
                    );
                    if let Some(d) = ryd_diag {
                        diagnostics.push(d);
                    }
                    let ranked = pipeline::enrich_and_rank_videos(
                        resp.videos,
                        &ryd_map,
                        &sb_map,
                        args.mode,
                        true,
                    );
                    let total_unique = ranked.len();
                    let enriched_count = ranked.iter().filter(|v| v.enriched).count();
                    let top_n = args.top.clamp(1, 5).min(ranked.len());
                    let top_ids: Vec<String> =
                        ranked.iter().take(top_n).map(|v| v.id.clone()).collect();
                    let tx_payload = serde_json::json!({
                        "ids": top_ids,
                        "langs": langs,
                        "concurrency": yt_conc,
                    });
                    let mut tx_by_id = std::collections::HashMap::new();
                    if !top_ids.is_empty() {
                        if let Ok(tw) =
                            daemon::call_worker("transcript", &tx_payload, use_daemon, cli.ttl)
                                .await
                        {
                            diagnostics.extend(tw.diagnostics);
                            if let Ok(tresp) =
                                serde_json::from_value::<WorkerTranscriptResponse>(tw.value)
                            {
                                for item in &tresp.items {
                                    if !item.ok {
                                        let msg = item
                                            .error_message
                                            .as_deref()
                                            .unwrap_or("unknown error");
                                        let diag = match item.error_kind.as_deref() {
                                            Some("not_available") => {
                                                Diagnostic::transcript_not_available(&item.id)
                                            }
                                            Some("video_unavailable") => {
                                                Diagnostic::video_unavailable(&item.id)
                                            }
                                            Some("rate_limited") => {
                                                Diagnostic::youtube_rate_limited(msg)
                                            }
                                            _ => Diagnostic::transcript_backend_failed(
                                                &item.id, msg,
                                            ),
                                        };
                                        diagnostics.push(diag);
                                    }
                                }
                                let processed = pipeline::process_transcripts_parallel(
                                    tresp.items,
                                    &sb_map,
                                    true,
                                    0,
                                    args.sample_chars,
                                    Some(args.sample_chars),
                                    &kw,
                                );
                                for pt in processed {
                                    tx_by_id.insert(pt.id.clone(), pt);
                                }
                            }
                        }
                    }
                    let mut finalists = Vec::new();
                    let mut alternates = Vec::new();
                    for (i, v) in ranked.iter().enumerate() {
                        if i < top_n {
                            let tx = tx_by_id.get(&v.id);
                            finalists.push(ResearchFinalist {
                                id: v.id.clone(),
                                title: v.title.clone(),
                                channel: v.channel.clone(),
                                upload_date: v.upload_date.clone(),
                                duration_s: v.duration_s,
                                view_count: v.view_count,
                                approval_ratio: v.approval_ratio,
                                sponsor_ratio: v.sponsor_ratio,
                                quality_score: v.quality_score,
                                chapters: v.chapters.iter().map(|c| c.title.clone()).collect(),
                                transcript_ok: tx.map(|t| t.ok).unwrap_or(false),
                                language: tx.and_then(|t| t.language.clone()),
                                transcript_text: tx
                                    .filter(|t| t.ok)
                                    .map(|t| t.text.clone())
                                    .unwrap_or_default(),
                            });
                        } else if alternates.len() < 4 {
                            alternates.push(pipeline::to_compact_video(v));
                        }
                    }
                    let status = if finalists.is_empty() {
                        Status::Error
                    } else if diagnostics.is_empty() {
                        Status::Ok
                    } else {
                        Status::Partial
                    };
                    let env = Envelope {
                        status,
                        data: ResearchOutput {
                            queries: args.queries,
                            total_unique,
                            enriched_count,
                            finalists,
                            alternates,
                        },
                        diagnostics,
                        meta: make_meta(wres.daemon_warm, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        for (i, f) in env.data.finalists.iter().enumerate() {
                            println!(
                                "{}. [{}] {} | {} | {} | tx={} | {}",
                                i + 1,
                                f.quality_score,
                                f.id,
                                format_duration(f.duration_s),
                                f.upload_date.as_deref().unwrap_or("-"),
                                f.transcript_ok,
                                f.title
                            );
                        }
                    }
                    exit_for_status(status)
                }
                Err(e) => {
                    let env = Envelope {
                        status: Status::Error,
                        data: ResearchOutput {
                            queries: args.queries,
                            total_unique: 0,
                            enriched_count: 0,
                            finalists: Vec::new(),
                            alternates: Vec::new(),
                        },
                        diagnostics: vec![Diagnostic::youtube_extraction_failed(&e.to_string())],
                        meta: make_meta(false, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    }
                    ExitCode::from(2)
                }
            }
        }

        Commands::Inspect(args) => {
            let ids: Vec<String> = args
                .ids
                .iter()
                .map(|s| pipeline::extract_video_id(s))
                .collect();
            let yt_conc = youtube_concurrency(cores);
            let ext_conc = external_concurrency(cores);
            let payload = serde_json::json!({
                "ids": ids,
                "comments": args.comments,
                "concurrency": yt_conc,
            });
            let http = external::build_http_client();
            let (worker_res, ryd_res, sb_res) = tokio::join!(
                daemon::call_worker("inspect", &payload, use_daemon, cli.ttl),
                external::fetch_ryd_batch(&http, &ids, ext_conc),
                external::fetch_sponsorblock_batch(&http, &ids, ext_conc)
            );
            let (ryd_map, ryd_diag) = ryd_res;
            let (sb_map, _sb_diag) = sb_res;

            match worker_res {
                Ok(wres) => {
                    let mut diagnostics = wres.diagnostics;
                    if let Some(d) = ryd_diag {
                        diagnostics.push(d);
                    }
                    match serde_json::from_value::<WorkerInspectResponse>(wres.value) {
                        Ok(resp) => {
                            for err in &resp.item_errors {
                                diagnostics.push(map_item_error(err));
                            }
                            let videos = pipeline::enrich_and_rank_videos(
                                resp.videos,
                                &ryd_map,
                                &sb_map,
                                models::RankingMode::Balanced,
                                false,
                            );
                            let status = if videos.is_empty() && !ids.is_empty() {
                                Status::Error
                            } else if diagnostics.is_empty() {
                                Status::Ok
                            } else {
                                Status::Partial
                            };
                            let env = Envelope {
                                status,
                                data: InspectOutput { videos },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                for v in &env.data.videos {
                                    println!(
                                        "{} | {} | {} | chapters={} | comments={} | {}",
                                        v.id,
                                        format_duration(v.duration_s),
                                        v.channel,
                                        v.chapters_count,
                                        v.top_comments.len(),
                                        v.title
                                    );
                                }
                                for d in &env.diagnostics {
                                    eprintln!("[{}] {}", d.code, d.summary);
                                }
                            }
                            exit_for_status(status)
                        }
                        Err(e) => {
                            diagnostics.push(Diagnostic::youtube_extraction_failed(&e.to_string()));
                            let env = Envelope {
                                status: Status::Error,
                                data: InspectOutput { videos: Vec::new() },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                eprintln!("Decode error: {e}");
                            }
                            ExitCode::from(2)
                        }
                    }
                }
                Err(e) => {
                    let env = Envelope {
                        status: Status::Error,
                        data: InspectOutput { videos: Vec::new() },
                        diagnostics: vec![Diagnostic::youtube_extraction_failed(&e.to_string())],
                        meta: make_meta(false, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        eprintln!("Inspect failed: {e}");
                    }
                    ExitCode::from(2)
                }
            }
        }

        Commands::Transcript(args) => {
            let ids: Vec<String> = args
                .ids
                .iter()
                .map(|s| pipeline::extract_video_id(s))
                .collect();
            let langs: Vec<String> = args
                .lang
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let yt_conc = youtube_concurrency(cores);
            let ext_conc = external_concurrency(cores);
            let strip_sponsors = !args.keep_sponsors;
            let payload = serde_json::json!({
                "ids": ids,
                "langs": langs,
                "concurrency": yt_conc,
            });
            let http = external::build_http_client();
            let (worker_res, sb_res) = tokio::join!(
                daemon::call_worker("transcript", &payload, use_daemon, cli.ttl),
                async {
                    if strip_sponsors {
                        external::fetch_sponsorblock_batch(&http, &ids, ext_conc).await
                    } else {
                        (std::collections::HashMap::new(), None)
                    }
                }
            );
            let (sb_map, sb_diag) = sb_res;

            match worker_res {
                Ok(wres) => {
                    let mut diagnostics = wres.diagnostics;
                    if let Some(d) = sb_diag {
                        diagnostics.push(d);
                    }
                    match serde_json::from_value::<WorkerTranscriptResponse>(wres.value) {
                        Ok(resp) => {
                            for item in &resp.items {
                                if !item.ok {
                                    let msg = item
                                        .error_message
                                        .as_deref()
                                        .unwrap_or("unknown error");
                                    let diag = match item.error_kind.as_deref() {
                                        Some("not_available") => {
                                            Diagnostic::transcript_not_available(&item.id)
                                        }
                                        Some("video_unavailable") => {
                                            Diagnostic::video_unavailable(&item.id)
                                        }
                                        Some("rate_limited") => {
                                            Diagnostic::youtube_rate_limited(msg)
                                        }
                                        _ => Diagnostic::transcript_backend_failed(&item.id, msg),
                                    };
                                    diagnostics.push(diag);
                                }
                            }
                            let kw = parse_csv(args.keywords.as_deref());
                            let processed = pipeline::process_transcripts_parallel(
                                resp.items,
                                &sb_map,
                                strip_sponsors,
                                args.offset,
                                args.max_chars,
                                args.sample_chars,
                                &kw,
                            );
                            let any_ok = processed.iter().any(|t| t.ok);
                            let status = if !any_ok && !ids.is_empty() {
                                Status::Error
                            } else if diagnostics.is_empty() {
                                Status::Ok
                            } else {
                                Status::Partial
                            };
                            let env = Envelope {
                                status,
                                data: TranscriptOutput {
                                    transcripts: processed,
                                },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                for t in &env.data.transcripts {
                                    println!(
                                        "=== {} ({}, {}, sponsors_stripped={} / {:.1}s, {}/{} chars) ===",
                                        t.id,
                                        t.language.as_deref().unwrap_or("-"),
                                        t.source,
                                        t.sponsors_stripped_count,
                                        t.sponsors_stripped_seconds,
                                        t.returned_chars,
                                        t.total_chars
                                    );
                                    println!("{}\n", t.text);
                                }
                                for d in &env.diagnostics {
                                    eprintln!("[{}] {}", d.code, d.summary);
                                }
                            }
                            exit_for_status(status)
                        }
                        Err(e) => {
                            diagnostics
                                .push(Diagnostic::transcript_backend_failed("*", &e.to_string()));
                            let env = Envelope {
                                status: Status::Error,
                                data: TranscriptOutput {
                                    transcripts: Vec::new(),
                                },
                                diagnostics,
                                meta: make_meta(wres.daemon_warm, started, cores),
                            };
                            if cli.json {
                                emit_json(&env, pretty);
                            } else {
                                eprintln!("Decode error: {e}");
                            }
                            ExitCode::from(2)
                        }
                    }
                }
                Err(e) => {
                    let env = Envelope {
                        status: Status::Error,
                        data: TranscriptOutput {
                            transcripts: Vec::new(),
                        },
                        diagnostics: vec![Diagnostic::transcript_backend_failed(
                            "*",
                            &e.to_string(),
                        )],
                        meta: make_meta(false, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        eprintln!("Transcript failed: {e}");
                    }
                    ExitCode::from(2)
                }
            }
        }

        Commands::Daemon(dargs) => match dargs.action {
            DaemonAction::Status => {
                let st = daemon::daemon_status().await;
                let warm = st.running;
                let env = Envelope {
                    status: Status::Ok,
                    data: st,
                    diagnostics: Vec::new(),
                    meta: make_meta(warm, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else if env.data.running {
                    println!(
                        "Daemon running (pid={}, port={}, uptime={}s, idle={}s/{}s, cache={})",
                        env.data.pid.unwrap_or(0),
                        env.data.port.unwrap_or(0),
                        env.data.uptime_s.unwrap_or(0.0),
                        env.data.idle_s.unwrap_or(0.0),
                        env.data.ttl_s.unwrap_or(0.0),
                        env.data.cache_entries.unwrap_or(0)
                    );
                } else {
                    println!("Daemon not running");
                }
                ExitCode::SUCCESS
            }
            DaemonAction::Stop => {
                let stopped = daemon::daemon_stop().await;
                let st = daemon::daemon_status().await;
                let env = Envelope {
                    status: Status::Ok,
                    data: serde_json::json!({ "stopped": stopped, "running": st.running }),
                    diagnostics: Vec::new(),
                    meta: make_meta(false, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else if stopped {
                    println!("Daemon stopped cleanly");
                } else {
                    println!("Daemon was not running");
                }
                ExitCode::SUCCESS
            }
            DaemonAction::Warm => match daemon::ensure_daemon(cli.ttl).await {
                Ok((_, warm)) => {
                    let st = daemon::daemon_status().await;
                    let env = Envelope {
                        status: Status::Ok,
                        data: st,
                        diagnostics: Vec::new(),
                        meta: make_meta(warm, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        println!(
                            "Daemon ready (warm={}, pid={}, port={})",
                            warm,
                            env.data.pid.unwrap_or(0),
                            env.data.port.unwrap_or(0)
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    let env = Envelope {
                        status: Status::Error,
                        data: daemon::daemon_status().await,
                        diagnostics: vec![Diagnostic::daemon_fallback(&e.to_string())],
                        meta: make_meta(false, started, cores),
                    };
                    if cli.json {
                        emit_json(&env, pretty);
                    } else {
                        eprintln!("Failed to warm daemon: {e}");
                    }
                    ExitCode::from(2)
                }
            },
        },

        Commands::InstallSkill(args) => {
            if args.target.is_none() && args.path.is_none() {
                eprintln!("{}", skill::format_install_help());
                return ExitCode::from(2);
            }
            match skill::install_skill(args.target, args.path.as_deref()) {
            Ok(out) => {
                let env = Envelope {
                    status: Status::Ok,
                    data: out,
                    diagnostics: Vec::new(),
                    meta: make_meta(false, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else {
                    println!(
                        "Installed SKILL.md v{} ({} bytes) -> {}",
                        env.data.version, env.data.bytes_written, env.data.path
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                let env = Envelope {
                    status: Status::Error,
                    data: SkillInstallOutput {
                        path: String::new(),
                        version: env!("CARGO_PKG_VERSION").to_string(),
                        bytes_written: 0,
                    },
                    diagnostics: vec![Diagnostic {
                        component: "skill".to_string(),
                        code: "SKILL_INSTALL_FAILED".to_string(),
                        severity: models::Severity::Error,
                        summary: format!("Failed to write SKILL.md: {e}"),
                        agent_guidance: "Check skills directory permissions and retry with --path.".to_string(),
                        user_notice: format!("Failed to install the ytfind Skill: {e}"),
                    }],
                    meta: make_meta(false, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else {
                    eprintln!("Install skill failed: {e}");
                }
                ExitCode::from(2)
            }
        }
        },

        Commands::Skill => {
            println!("{}", skill::render_skill_markdown());
            ExitCode::SUCCESS
        }

        Commands::Update(args) => match updater::run_update(args.deps_only).await {
            Ok(out) => {
                let env = Envelope {
                    status: Status::Ok,
                    data: out,
                    diagnostics: Vec::new(),
                    meta: make_meta(false, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else {
                    println!(
                        "ytfind: {} -> {} (binary_updated={}) | deps: {} | skills_synced: {}",
                        env.data.previous_version,
                        env.data.latest_version.as_deref().unwrap_or("unchanged"),
                        env.data.binary_updated,
                        env.data.versions,
                        env.data.skills_synced.len()
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                let env = Envelope {
                    status: Status::Error,
                    data: UpdateOutput {
                        binary_updated: false,
                        previous_version: env!("CARGO_PKG_VERSION").to_string(),
                        latest_version: None,
                        deps_updated: false,
                        versions: serde_json::Value::Null,
                        skills_synced: Vec::new(),
                        daemon_stopped: false,
                    },
                    diagnostics: vec![Diagnostic::youtube_extraction_failed(&e.to_string())],
                    meta: make_meta(false, started, cores),
                };
                if cli.json {
                    emit_json(&env, pretty);
                } else {
                    eprintln!("Update failed: {e}");
                }
                ExitCode::from(2)
            }
        },

        Commands::Doctor(args) => {
            let py_ready = daemon::worker_python_path()
                .map(|p| p.exists())
                .unwrap_or(false);
            let http = external::build_http_client();
            let (st, versions, (ryd_ok, sb_ok)) = tokio::join!(
                daemon::daemon_status(),
                daemon::probe_versions(),
                external::probe_external_health(&http)
            );
            let skill_path = if args.target.is_some() || args.path.is_some() {
                skill::resolve_skill_file(args.target, args.path.as_deref()).unwrap_or_default()
            } else {
                skill::find_existing_skill_file().unwrap_or_default()
            };
            let skill_installed = !skill_path.as_os_str().is_empty() && skill_path.exists();
            let skill_ver = if skill_installed {
                skill::read_installed_skill_version(&skill_path)
            } else {
                None
            };
            let bin_ver = env!("CARGO_PKG_VERSION").to_string();
            let skill_in_sync = skill_ver.as_deref() == Some(bin_ver.as_str());

            let mut diagnostics = Vec::new();
            if !skill_installed || !skill_in_sync {
                diagnostics.push(Diagnostic {
                    component: "skill".to_string(),
                    code: "SKILL_OUT_OF_SYNC".to_string(),
                    severity: models::Severity::Warning,
                    summary: format!(
                        "Installed SKILL.md ({}) does not match ytfind v{bin_ver}.",
                        skill_ver.as_deref().unwrap_or("missing")
                    ),
                    agent_guidance: "Run 'ytfind install-skill <agents|antigravity|claude|codex|opencode>' or '--path <dir>' to synchronize SKILL.md.".to_string(),
                    user_notice: "The YouTube Skill is missing or out of sync with the installed ytfind version.".to_string(),
                });
            }
            if !ryd_ok {
                diagnostics.push(Diagnostic::ryd_unavailable("health probe failed"));
            }
            if !sb_ok {
                diagnostics.push(Diagnostic::sponsorblock_unavailable("health probe failed"));
            }
            let status = if !py_ready {
                Status::Error
            } else if diagnostics.is_empty() {
                Status::Ok
            } else {
                Status::Partial
            };
            let out = DoctorOutput {
                binary_version: bin_ver,
                worker_venv_ready: py_ready,
                worker_versions: versions,
                daemon_running: st.running,
                skill_path: skill_path.to_string_lossy().to_string(),
                skill_installed,
                skill_version: skill_ver,
                skill_in_sync,
                ryd_reachable: ryd_ok,
                sponsorblock_reachable: sb_ok,
            };
            let env = Envelope {
                status,
                data: out,
                diagnostics,
                meta: make_meta(st.running, started, cores),
            };
            if cli.json {
                emit_json(&env, pretty);
            } else {
                println!("ytfind v{}", env.data.binary_version);
                println!("  worker_venv_ready : {}", env.data.worker_venv_ready);
                println!("  worker_versions   : {}", env.data.worker_versions);
                println!("  daemon_running    : {}", env.data.daemon_running);
                println!(
                    "  skill             : {} (ver={}, in_sync={})",
                    env.data.skill_path,
                    env.data.skill_version.as_deref().unwrap_or("-"),
                    env.data.skill_in_sync
                );
                println!("  ryd_reachable     : {}", env.data.ryd_reachable);
                println!("  sponsorblock      : {}", env.data.sponsorblock_reachable);
            }
            exit_for_status(status)
        }
    }
}
