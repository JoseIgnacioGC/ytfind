use crate::models::{ArmMetrics, CycleSummary};
use anyhow::Result;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const BG: &str = "#0d1117";
const CARD: &str = "#161b22";
const BORDER: &str = "#30363d";
const TEXT: &str = "#e6edf3";
const MUTED: &str = "#8b949e";
const GRID: &str = "#21262d";

fn arm_color(arm: &str) -> &'static str {
    match arm {
        "baseline" => "#8b949e",
        "skill-duo" => "#d29922",
        "ytfind-cli" => "#3fb950",
        _ => "#58a6ff",
    }
}

fn arm_label(arm: &str) -> &'static str {
    match arm {
        "baseline" => "Baseline (Web Only)",
        "skill-duo" => "Skill Duo (yt-dlp + yta)",
        "ytfind-cli" => "ytfind-cli + Skill",
        _ => "Unknown",
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn header_svg(width: u32, height: u32, title: &str, subtitle: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif">
<rect width="{width}" height="{height}" rx="12" fill="{BG}" stroke="{BORDER}" stroke-width="1"/>
<text x="32" y="42" fill="{TEXT}" font-size="20" font-weight="600">{}</text>
<text x="32" y="64" fill="{MUTED}" font-size="13">{}</text>
"##,
        esc(title),
        esc(subtitle)
    )
}

fn legend_svg(arms: &[&ArmMetrics], start_x: u32, y: u32) -> String {
    let mut out = String::new();
    let mut x = start_x;
    for a in arms {
        let color = arm_color(&a.arm);
        let label = arm_label(&a.arm);
        out.push_str(&format!(
            r##"<rect x="{x}" y="{}" width="12" height="12" rx="3" fill="{color}"/>
<text x="{}" y="{y}" fill="{TEXT}" font-size="12">{}</text>
"##,
            y - 10,
            x + 18,
            esc(label)
        ));
        x += (label.len() as u32) * 7 + 44;
    }
    out
}

pub fn generate_factual_chart(summary: &CycleSummary, out_path: &Path) -> Result<()> {
    let width = 920_u32;
    let height = 470_u32;
    let subtitle = format!(
        "Cycle: {} | {} queries | Model: {} | Commit: {}",
        summary.cycle_id,
        summary.query_ids.len(),
        summary.model,
        summary.ytfind_commit
    );
    let mut svg = header_svg(width, height, "Factual Verification Metrics (%)", &subtitle);
    let arms: Vec<&ArmMetrics> = summary.arms.iter().collect();
    svg.push_str(&legend_svg(&arms, 32, 96));

    let metrics: Vec<(&str, Box<dyn Fn(&ArmMetrics) -> f64>)> = vec![
        ("Valid Video ID", Box::new(|a| a.video_exists_rate * 100.0)),
        ("Metadata Accuracy", Box::new(|a| a.metadata_accuracy_rate * 100.0)),
        ("Transcript Verified", Box::new(|a| a.transcript_verified_rate * 100.0)),
        ("Timestamps In-Bounds", Box::new(|a| a.timestamp_validity_rate * 100.0)),
        ("Avg Approval Ratio", Box::new(|a| a.avg_approval_ratio.unwrap_or(0.0) * 100.0)),
        ("Composite Factual", Box::new(|a| a.factual_composite)),
    ];

    let chart_x = 64.0_f64;
    let chart_y = 128.0_f64;
    let chart_w = 824.0_f64;
    let chart_h = 266.0_f64;

    for step in [0, 25, 50, 75, 100] {
        let yy = chart_y + chart_h - (step as f64 / 100.0) * chart_h;
        svg.push_str(&format!(
            r##"<line x1="{chart_x}" y1="{yy:.1}" x2="{:.1}" y2="{yy:.1}" stroke="{GRID}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" fill="{MUTED}" font-size="11" text-anchor="end">{step}%</text>
"##,
            chart_x + chart_w,
            chart_x - 10.0,
            yy + 4.0
        ));
    }

    let group_w = chart_w / metrics.len() as f64;
    let n_arms = arms.len().max(1) as f64;
    let bar_gap = 6.0_f64;
    let usable = group_w - 28.0;
    let bar_w = ((usable - bar_gap * (n_arms - 1.0)) / n_arms).max(14.0);

    for (gi, (label, getter)) in metrics.iter().enumerate() {
        let gx = chart_x + gi as f64 * group_w + 14.0;
        for (ai, arm) in arms.iter().enumerate() {
            let val = getter(arm).clamp(0.0, 100.0);
            let bh = (val / 100.0) * chart_h;
            let bx = gx + ai as f64 * (bar_w + bar_gap);
            let by = chart_y + chart_h - bh;
            let color = arm_color(&arm.arm);
            svg.push_str(&format!(
                r##"<rect x="{bx:.1}" y="{by:.1}" width="{bar_w:.1}" height="{bh:.1}" rx="4" fill="{color}"/>
<text x="{:.1}" y="{:.1}" fill="{TEXT}" font-size="10.5" font-weight="600" text-anchor="middle">{val:.1}</text>
"##,
                bx + bar_w / 2.0,
                (by - 5.0).max(chart_y + 10.0)
            ));
        }
        svg.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="{TEXT}" font-size="11.5" text-anchor="middle">{}</text>
"##,
            gx + usable / 2.0,
            chart_y + chart_h + 24.0,
            esc(label)
        ));
    }

    svg.push_str(&format!(
        r##"<text x="32" y="{}" fill="{MUTED}" font-size="11">All metrics re-verified post-hoc via YouTube metadata, Return YouTube Dislike, and SponsorBlock. Higher is better.</text>
</svg>
"##,
        height - 20
    ));
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_judge_chart(summary: &CycleSummary, out_path: &Path) -> Result<()> {
    let width = 820_u32;
    let height = 340_u32;
    let agreement = summary
        .judge_stats
        .pairwise_winner_agreement
        .map(|a| format!("{:.1}%", a * 100.0))
        .unwrap_or_else(|| "n/a".to_string());
    let subtitle = format!(
        "Judges: {} | {} queries judged | Pairwise #1 agreement: {}",
        summary.judge_stats.judges.join(", "),
        summary.judge_stats.queries_judged,
        agreement
    );
    let mut svg = header_svg(width, height, "Blind Independent Judge Results", &subtitle);

    let left_x = 190.0_f64;
    let bar_max_w = 510.0_f64;
    let mut y = 112.0_f64;

    svg.push_str(&format!(
        r##"<text x="{left_x}" y="96" fill="{MUTED}" font-size="12">Mean Overall Score (0–10)  &amp;  #1 Win Rate</text>
"##
    ));

    for arm in &summary.arms {
        let color = arm_color(&arm.arm);
        let score = arm.avg_judge_score.unwrap_or(0.0).clamp(0.0, 10.0);
        let win = arm.judge_rank1_win_rate.unwrap_or(0.0) * 100.0;
        let sw = (score / 10.0) * bar_max_w;
        svg.push_str(&format!(
            r##"<rect x="32" y="{:.1}" width="756" height="58" rx="8" fill="{CARD}" stroke="{BORDER}" stroke-width="1"/>
<text x="48" y="{:.1}" fill="{TEXT}" font-size="13" font-weight="600">{}</text>
<rect x="{left_x}" y="{:.1}" width="{bar_max_w}" height="16" rx="4" fill="{GRID}"/>
<rect x="{left_x}" y="{:.1}" width="{sw:.1}" height="16" rx="4" fill="{color}"/>
<text x="{:.1}" y="{:.1}" fill="{TEXT}" font-size="12.5" font-weight="600">{score:.2} / 10</text>
<text x="{left_x}" y="{:.1}" fill="{MUTED}" font-size="11.5">Win rate (#1 pick): {win:.1}%  |  Sponsor share: {:.1}%  |  Avg approval: {:.1}%</text>
"##,
            y,
            y + 34.0,
            esc(arm_label(&arm.arm)),
            y + 14.0,
            y + 14.0,
            left_x + bar_max_w + 14.0,
            y + 27.0,
            y + 46.0,
            arm.avg_sponsor_ratio.unwrap_or(0.0) * 100.0,
            arm.avg_approval_ratio.unwrap_or(0.0) * 100.0
        ));
        y += 70.0;
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_category_heatmap(summary: &CycleSummary, out_path: &Path) -> Result<()> {
    let mut cats = BTreeSet::new();
    for a in &summary.arms {
        for k in a.category_scores.keys() {
            cats.insert(k.clone());
        }
    }
    let cat_list: Vec<String> = cats.into_iter().collect();
    let width = 820_u32;
    let height = 140 + (cat_list.len() as u32) * 46;
    let subtitle = format!(
        "Cycle: {} | Combined score (50% factual + 50% blind judge, 0–100)",
        summary.cycle_id
    );
    let mut svg = header_svg(width, height, "Performance by Topic Category", &subtitle);

    let col_w = 185.0_f64;
    let start_x = 220.0_f64;
    let mut hy = 98.0_f64;
    for (i, a) in summary.arms.iter().enumerate() {
        svg.push_str(&format!(
            r##"<text x="{:.1}" y="{hy}" fill="{TEXT}" font-size="12" font-weight="600" text-anchor="middle">{}</text>
"##,
            start_x + i as f64 * col_w + col_w / 2.0,
            esc(arm_label(&a.arm))
        ));
    }

    hy += 14.0;
    for cat in &cat_list {
        svg.push_str(&format!(
            r##"<text x="36" y="{:.1}" fill="{TEXT}" font-size="13">{}</text>
"##,
            hy + 25.0,
            esc(&cat.replace('_', " "))
        ));
        for (i, a) in summary.arms.iter().enumerate() {
            let val = a.category_scores.get(cat).copied().unwrap_or(0.0);
            let fill = if val >= 85.0 {
                "#1f6f3d"
            } else if val >= 70.0 {
                "#2d4f38"
            } else if val >= 55.0 {
                "#5c4716"
            } else {
                "#5d2424"
            };
            let cx = start_x + i as f64 * col_w + 6.0;
            svg.push_str(&format!(
                r##"<rect x="{cx:.1}" y="{hy:.1}" width="{:.1}" height="36" rx="6" fill="{fill}" stroke="{BORDER}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" fill="{TEXT}" font-size="13" font-weight="600" text-anchor="middle">{val:.1}</text>
"##,
                col_w - 12.0,
                cx + (col_w - 12.0) / 2.0,
                hy + 23.0
            ));
        }
        hy += 46.0;
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_history_chart(history: &[CycleSummary], out_path: &Path) -> Result<()> {
    let width = 920_u32;
    let height = 390_u32;
    let subtitle = format!("Global benchmark history ({} recorded cycles)", history.len());
    let mut svg = header_svg(width, height, "Factual Composite Score Across Cycles", &subtitle);

    let chart_x = 68.0_f64;
    let chart_y = 104.0_f64;
    let chart_w = 812.0_f64;
    let chart_h = 226.0_f64;

    for step in [0, 25, 50, 75, 100] {
        let yy = chart_y + chart_h - (step as f64 / 100.0) * chart_h;
        svg.push_str(&format!(
            r##"<line x1="{chart_x}" y1="{yy:.1}" x2="{:.1}" y2="{yy:.1}" stroke="{GRID}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" fill="{MUTED}" font-size="11" text-anchor="end">{step}</text>
"##,
            chart_x + chart_w,
            chart_x - 10.0,
            yy + 4.0
        ));
    }

    let arm_order = ["baseline", "skill-duo", "ytfind-cli"];
    let mut lx = 32_u32;
    for arm in arm_order {
        let color = arm_color(arm);
        let label = arm_label(arm);
        svg.push_str(&format!(
            r##"<rect x="{lx}" y="76" width="12" height="12" rx="3" fill="{color}"/>
<text x="{}" y="86" fill="{TEXT}" font-size="12">{}</text>
"##,
            lx + 18,
            esc(label)
        ));
        lx += (label.len() as u32) * 7 + 44;
    }

    let count = history.len();
    let x_at = |idx: usize| -> f64 {
        if count <= 1 {
            chart_x + chart_w / 2.0
        } else {
            chart_x + (idx as f64 / (count - 1) as f64) * chart_w
        }
    };

    for arm in arm_order {
        let color = arm_color(arm);
        let mut pts = Vec::new();
        for (idx, cycle) in history.iter().enumerate() {
            if let Some(m) = cycle.arms.iter().find(|a| a.arm == arm) {
                let x = x_at(idx);
                let y = chart_y + chart_h - (m.factual_composite.clamp(0.0, 100.0) / 100.0) * chart_h;
                pts.push((x, y, m.factual_composite));
            }
        }
        if pts.len() >= 2 {
            let poly = pts
                .iter()
                .map(|(x, y, _)| format!("{x:.1},{y:.1}"))
                .collect::<Vec<_>>()
                .join(" ");
            svg.push_str(&format!(
                r##"<polyline fill="none" stroke="{color}" stroke-width="2.5" points="{poly}"/>
"##
            ));
        }
        for (x, y, v) in pts {
            svg.push_str(&format!(
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="5" fill="{color}" stroke="{BG}" stroke-width="1.5"/>
<text x="{x:.1}" y="{:.1}" fill="{TEXT}" font-size="10.5" text-anchor="middle">{v:.1}</text>
"##,
                y - 10.0
            ));
        }
    }

    for (idx, cycle) in history.iter().enumerate() {
        svg.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="{TEXT}" font-size="11.5" text-anchor="middle">{}</text>
"##,
            x_at(idx),
            chart_y + chart_h + 24.0,
            esc(&cycle.cycle_id)
        ));
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}
