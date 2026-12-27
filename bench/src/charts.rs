use crate::models::{ArmMetrics, ArmTokenMetrics, CycleSummary};
use anyhow::Result;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const BG: &str = "#0a0a0c";
const SURFACE: &str = "#111216";
const BORDER: &str = "#23252e";
const GRID: &str = "#191b22";
const TEXT: &str = "#f4f4f5";
const MUTED: &str = "#8a8d98";

const FONT_SANS: &str = "'Inter','Geist','Segoe UI',system-ui,sans-serif";
const FONT_MONO: &str = "'JetBrains Mono','Geist Mono',ui-monospace,SFMono-Regular,Menlo,monospace";

fn arm_color(arm: &str) -> &'static str {
    match arm {
        "baseline" | "websearch" => "#5b5f6e",
        "skill-duo" | "yt-dlp + YTA" => "#b09663",
        "ytfind-cli" | "ytfind" => "#3dd68c",
        _ => "#6ea8fe",
    }
}

fn arm_label(arm: &str) -> &'static str {
    match arm {
        "baseline" | "websearch" => "websearch",
        "skill-duo" | "yt-dlp + YTA" => "yt-dlp + YTA",
        "ytfind-cli" | "ytfind" => "ytfind",
        _ => "other",
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn open_svg(width: u32, height: u32) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
<style>
  .t {{ font-family: {FONT_SANS}; fill: {TEXT}; font-size: 18px; font-weight: 600; letter-spacing: -0.02em; }}
  .p {{ font-family: {FONT_SANS}; fill: {TEXT}; font-size: 12.5px; font-weight: 600; letter-spacing: -0.01em; }}
  .l {{ font-family: {FONT_SANS}; fill: {MUTED}; font-size: 11.5px; font-weight: 500; }}
  .lbl {{ font-family: {FONT_SANS}; fill: {TEXT}; font-size: 11.5px; font-weight: 500; }}
  .leg {{ font-family: {FONT_SANS}; fill: {TEXT}; font-size: 11.5px; font-weight: 500; }}
  .n {{ font-family: {FONT_MONO}; fill: {TEXT}; font-size: 11px; font-weight: 500; font-variant-numeric: tabular-nums; }}
  .ax {{ font-family: {FONT_MONO}; fill: {MUTED}; font-size: 10px; font-variant-numeric: tabular-nums; }}
</style>
<rect width="{width}" height="{height}" fill="{BG}" stroke="{BORDER}" stroke-width="1"/>
"##
    )
}

fn inline_legend(arms: &[&str], right_x: f64, y: f64) -> String {
    let mut widths: Vec<(&str, f64)> = Vec::new();
    let mut total_w = 0.0_f64;
    for (idx, a) in arms.iter().enumerate() {
        let lbl = arm_label(a);
        let w = 10.0 + 6.0 + (lbl.len() as f64) * 6.8;
        widths.push((a, w));
        total_w += w;
        if idx + 1 < arms.len() {
            total_w += 20.0;
        }
    }
    let mut x = right_x - total_w;
    let mut out = String::new();
    for (a, w) in widths {
        let color = arm_color(a);
        let lbl = arm_label(a);
        out.push_str(&format!(
            r##"<rect x="{x:.1}" y="{:.1}" width="10" height="10" rx="1.5" fill="{color}"/>
<text x="{:.1}" y="{y:.1}" class="leg">{}</text>
"##,
            y - 8.5,
            x + 16.0,
            esc(lbl)
        ));
        x += w + 20.0;
    }
    out
}

pub fn generate_factual_chart(summary: &CycleSummary, out_path: &Path) -> Result<()> {
    let width = 920_u32;
    let height = 378_u32;
    let mut svg = open_svg(width, height);
    let arm_ids: Vec<&str> = summary.arms.iter().map(|a| a.arm.as_str()).collect();

    svg.push_str(&format!(
        r##"{}
"##,
        inline_legend(&arm_ids, 888.0, 32.0)
    ));

    let metrics: Vec<(&str, Box<dyn Fn(&ArmMetrics) -> f64>)> = vec![
        ("Valid IDs", Box::new(|a| a.video_exists_rate * 100.0)),
        ("Metadata", Box::new(|a| a.metadata_accuracy_rate * 100.0)),
        ("Transcript", Box::new(|a| a.transcript_verified_rate * 100.0)),
        ("Timestamps", Box::new(|a| a.timestamp_validity_rate * 100.0)),
        ("Approval", Box::new(|a| a.avg_approval_ratio.unwrap_or(0.0) * 100.0)),
        ("Composite", Box::new(|a| a.factual_composite)),
    ];

    let chart_x = 64.0_f64;
    let chart_y = 74.0_f64;
    let chart_w = 824.0_f64;
    let chart_h = 248.0_f64;

    for step in [0, 25, 50, 75, 100] {
        let yy = chart_y + chart_h - (step as f64 / 100.0) * chart_h;
        let stroke = if step == 0 { BORDER } else { GRID };
        svg.push_str(&format!(
            r##"<line x1="{chart_x:.1}" y1="{yy:.1}" x2="{:.1}" y2="{yy:.1}" stroke="{stroke}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" class="ax" text-anchor="end">{step}</text>
"##,
            chart_x + chart_w,
            chart_x - 10.0,
            yy + 3.5
        ));
    }

    let arms: Vec<&ArmMetrics> = summary.arms.iter().collect();
    let group_w = chart_w / metrics.len() as f64;
    let n_arms = arms.len().max(1) as f64;
    let bar_gap = 6.0_f64;
    let usable = group_w - 34.0;
    let bar_w = ((usable - bar_gap * (n_arms - 1.0)) / n_arms).max(16.0);

    for (gi, (label, getter)) in metrics.iter().enumerate() {
        let gx = chart_x + gi as f64 * group_w + 17.0;
        for (ai, arm) in arms.iter().enumerate() {
            let val = getter(arm).clamp(0.0, 100.0);
            let bh = (val / 100.0) * chart_h;
            let bx = gx + ai as f64 * (bar_w + bar_gap);
            let by = chart_y + chart_h - bh;
            let color = arm_color(&arm.arm);
            let val_s = if val <= 0.01 {
                "0".to_string()
            } else if val >= 99.95 {
                "100".to_string()
            } else {
                format!("{val:.1}")
            };
            svg.push_str(&format!(
                r##"<rect x="{bx:.1}" y="{by:.1}" width="{bar_w:.1}" height="{bh:.1}" rx="1.5" fill="{color}"/>
<text x="{:.1}" y="{:.1}" class="n" font-size="9.5" text-anchor="middle">{val_s}</text>
"##,
                bx + bar_w / 2.0,
                by - 8.0
            ));
        }
        svg.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" class="lbl" text-anchor="middle">{}</text>
"##,
            gx + usable / 2.0,
            chart_y + chart_h + 26.0,
            esc(label)
        ));
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_judge_chart(summary: &CycleSummary, out_path: &Path) -> Result<()> {
    let n_arms = summary.arms.len().max(1);
    let width = 920_u32;
    let height = 54 + (n_arms as u32) * 72;
    let mut svg = open_svg(width, height);

    svg.push_str(&format!(
        r##"<text x="172" y="34" class="l">Score (0–10)</text>
<text x="642" y="34" class="l">#1 Win Rate (%)</text>
"##
    ));

    let mut y = 52.0_f64;
    let score_w = 420.0_f64;
    let win_w = 186.0_f64;

    for (idx, arm) in summary.arms.iter().enumerate() {
        let color = arm_color(&arm.arm);
        let score = arm.avg_judge_score.unwrap_or(0.0).clamp(0.0, 10.0);
        let win = (arm.judge_rank1_win_rate.unwrap_or(0.0) * 100.0).clamp(0.0, 100.0);
        let sw = (score / 10.0) * score_w;
        let ww = (win / 100.0) * win_w;

        if idx > 0 {
            svg.push_str(&format!(
                r##"<line x1="32" y1="{:.1}" x2="888" y2="{:.1}" stroke="{GRID}" stroke-width="1"/>
"##,
                y - 10.0,
                y - 10.0
            ));
        }

        svg.push_str(&format!(
            r##"<rect x="32" y="{:.1}" width="10" height="10" rx="1.5" fill="{color}"/>
<text x="50" y="{:.1}" class="p">{}</text>
<rect x="172" y="{:.1}" width="{score_w:.1}" height="20" rx="1.5" fill="{SURFACE}" stroke="{GRID}" stroke-width="1"/>
<rect x="172" y="{:.1}" width="{sw:.1}" height="20" rx="1.5" fill="{color}"/>
<text x="604" y="{:.1}" class="n">{score:.2}</text>
<rect x="642" y="{:.1}" width="{win_w:.1}" height="20" rx="1.5" fill="{SURFACE}" stroke="{GRID}" stroke-width="1"/>
<rect x="642" y="{:.1}" width="{ww:.1}" height="20" rx="1.5" fill="{color}"/>
<text x="842" y="{:.1}" class="n">{win:.1}%</text>
"##,
            y + 15.0,
            y + 24.0,
            esc(arm_label(&arm.arm)),
            y + 10.0,
            y + 10.0,
            y + 24.0,
            y + 10.0,
            y + 10.0,
            y + 24.0
        ));
        y += 72.0;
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
    let width = 920_u32;
    let height = 68 + (cat_list.len() as u32) * 44;
    let mut svg = open_svg(width, height);

    let start_x = 186.0_f64;
    let col_w = (888.0 - start_x) / summary.arms.len().max(1) as f64;

    for (i, a) in summary.arms.iter().enumerate() {
        let cx = start_x + i as f64 * col_w + col_w / 2.0;
        svg.push_str(&format!(
            r##"<text x="{cx:.1}" y="34" class="p" text-anchor="middle">{}</text>
"##,
            esc(arm_label(&a.arm))
        ));
    }

    let mut hy = 48.0_f64;
    for cat in &cat_list {
        let nice_cat = match cat.as_str() {
            "hands_on" => "Hands-on",
            "consumer" => "Consumer",
            "interviews" => "Interviews",
            "multilingual" => "Multilingual",
            "recent" => "Recent",
            "timeless" => "Timeless",
            other => other,
        };
        svg.push_str(&format!(
            r##"<text x="32" y="{:.1}" class="lbl">{}</text>
"##,
            hy + 22.0,
            esc(nice_cat)
        ));
        let row_max = summary
            .arms
            .iter()
            .filter_map(|a| a.category_scores.get(cat).copied())
            .fold(f64::NEG_INFINITY, f64::max);

        for (i, a) in summary.arms.iter().enumerate() {
            let val = a.category_scores.get(cat).copied().unwrap_or(0.0);
            let is_best = (val - row_max).abs() < 0.01 && row_max > 0.0;
            let (fill, stroke, txt_fill) = if val >= 90.0 {
                ("#133827", if is_best { "#3dd68c" } else { "#1f593f" }, TEXT)
            } else if val >= 83.0 {
                ("#162820", if is_best { "#3dd68c" } else { "#244234" }, TEXT)
            } else if val >= 78.0 {
                ("#262218", if is_best { "#b09663" } else { "#3b3424" }, TEXT)
            } else {
                ("#2a191b", BORDER, "#e4b4b8")
            };
            let cx = start_x + i as f64 * col_w + 5.0;
            let weight = if is_best { "600" } else { "500" };
            svg.push_str(&format!(
                r##"<rect x="{cx:.1}" y="{hy:.1}" width="{:.1}" height="34" rx="2" fill="{fill}" stroke="{stroke}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" class="n" font-weight="{weight}" fill="{txt_fill}" text-anchor="middle">{val:.1}</text>
"##,
                col_w - 10.0,
                cx + (col_w - 10.0) / 2.0,
                hy + 21.0
            ));
        }
        hy += 44.0;
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_history_chart(history: &[CycleSummary], out_path: &Path) -> Result<()> {
    let width = 920_u32;
    let height = 326_u32;
    let mut svg = open_svg(width, height);
    let arm_order = ["baseline", "skill-duo", "ytfind-cli"];

    svg.push_str(&format!(
        r##"{}
"##,
        inline_legend(&arm_order, 888.0, 32.0)
    ));

    let chart_x = 64.0_f64;
    let chart_y = 62.0_f64;
    let chart_w = 812.0_f64;
    let chart_h = 216.0_f64;

    for step in [0, 25, 50, 75, 100] {
        let yy = chart_y + chart_h - (step as f64 / 100.0) * chart_h;
        let stroke = if step == 0 { BORDER } else { GRID };
        svg.push_str(&format!(
            r##"<line x1="{chart_x:.1}" y1="{yy:.1}" x2="{:.1}" y2="{yy:.1}" stroke="{stroke}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" class="ax" text-anchor="end">{step}</text>
"##,
            chart_x + chart_w,
            chart_x - 10.0,
            yy + 3.5
        ));
    }

    let count = history.len();
    let x_at = |idx: usize| -> f64 {
        if count <= 1 {
            chart_x + chart_w / 2.0
        } else {
            chart_x + 90.0 + (idx as f64 / (count - 1) as f64) * (chart_w - 180.0)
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
                r##"<polyline fill="none" stroke="{color}" stroke-width="2" points="{poly}"/>
"##
            ));
        }
        for (x, y, v) in pts {
            let dy = if arm == "skill-duo" { 19.0 } else { -11.0 };
            svg.push_str(&format!(
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="4.5" fill="{color}" stroke="{BG}" stroke-width="1.5"/>
<text x="{x:.1}" y="{:.1}" class="n" font-size="10" text-anchor="middle">{v:.1}</text>
"##,
                y + dy
            ));
        }
    }

    for (idx, cycle) in history.iter().enumerate() {
        svg.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" class="ax" font-size="11" text-anchor="middle">{}</text>
"##,
            x_at(idx),
            chart_y + chart_h + 26.0,
            esc(&cycle.cycle_id)
        ));
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}

pub fn generate_token_chart(tokens: &[ArmTokenMetrics], out_path: &Path) -> Result<()> {
    let has_multi = tokens.iter().any(|t| t.multi_total_tokens.is_some());
    let width = 920_u32;
    let panel_h = if has_multi { 188.0_f64 } else { 152.0_f64 };
    let height = if has_multi { 462_u32 } else { 390_u32 };
    let mut svg = open_svg(width, height);

    let panels: Vec<(
        &str,
        Box<dyn Fn(&ArmTokenMetrics) -> f64>,
        Box<dyn Fn(&ArmTokenMetrics) -> Option<f64>>,
        &str,
    )> = vec![
        (
            "Total Tokens",
            Box::new(|t| t.total_tokens / 1000.0),
            Box::new(|t| t.multi_total_tokens.map(|v| v / 1000.0)),
            "k",
        ),
        (
            "Output Tokens",
            Box::new(|t| t.output_tokens / 1000.0),
            Box::new(|t| t.multi_output_tokens.map(|v| v / 1000.0)),
            "k",
        ),
        (
            "Input (Uncached)",
            Box::new(|t| t.input_tokens / 1000.0),
            Box::new(|t| t.multi_input_tokens.map(|v| v / 1000.0)),
            "k",
        ),
        (
            "Cache Read",
            Box::new(|t| t.cache_read_tokens / 1000.0),
            Box::new(|t| t.multi_cache_read_tokens.map(|v| v / 1000.0)),
            "k",
        ),
        (
            "Latency",
            Box::new(|t| t.latency_s),
            Box::new(|t| t.multi_latency_s),
            "s",
        ),
        (
            "Planner Turns",
            Box::new(|t| t.planner_turns),
            Box::new(|t| t.multi_planner_turns),
            "",
        ),
    ];

    let fmt_val = |v: f64, unit: &str| -> String {
        if unit == "k" {
            if v >= 100.0 {
                format!("{v:.0}k")
            } else {
                format!("{v:.1}k")
            }
        } else if unit == "s" {
            format!("{v:.0}s")
        } else {
            format!("{v:.1}")
        }
    };

    let cols = 3_usize;
    let panel_w = 272.0_f64;
    let gap_x = 20.0_f64;
    let gap_y = 22.0_f64;
    let origin_x = 32.0_f64;
    let origin_y = 32.0_f64;

    if has_multi {
        svg.push_str(&format!(
            r##"<rect x="32" y="12" width="12" height="6" rx="1" fill="#8a8d98"/>
<text x="49" y="18.5" class="ax">1× search</text>
<rect x="122" y="12" width="12" height="6" rx="1" fill="#8a8d98" fill-opacity="0.45"/>
<text x="139" y="18.5" class="ax">3× same chat</text>
"##
        ));
    }

    for (pi, (title, get_single, get_multi, unit)) in panels.iter().enumerate() {
        let col = pi % cols;
        let row = pi / cols;
        let px = origin_x + col as f64 * (panel_w + gap_x);
        let py = origin_y + row as f64 * (panel_h + gap_y);

        svg.push_str(&format!(
            r##"<rect x="{px:.1}" y="{py:.1}" width="{panel_w:.1}" height="{panel_h:.1}" rx="2" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>
<text x="{:.1}" y="{:.1}" class="p">{}</text>
<text x="{:.1}" y="{:.1}" class="ax" text-anchor="end">↓</text>
"##,
            px + 14.0,
            py + 24.0,
            esc(title),
            px + panel_w - 14.0,
            py + 23.0
        ));

        let max_v = tokens
            .iter()
            .flat_map(|t| [Some(get_single(t)), get_multi(t)])
            .flatten()
            .fold(0.0_f64, f64::max)
            .max(1e-6);

        let bar_x = px + 102.0;
        let bar_max_w = 104.0_f64;
        let mut ry = py + 46.0;

        for t in tokens {
            let v1 = get_single(t);
            let bw1 = (v1 / max_v) * bar_max_w;
            let color = arm_color(&t.arm);
            let s1 = fmt_val(v1, unit);

            if let Some(v3) = get_multi(t) {
                let bw3 = (v3 / max_v) * bar_max_w;
                let s3 = fmt_val(v3, unit);
                svg.push_str(&format!(
                    r##"<text x="{:.1}" y="{:.1}" class="l">{}</text>
<rect x="{bar_x:.1}" y="{:.1}" width="{bar_max_w:.1}" height="9" rx="1" fill="{GRID}"/>
<rect x="{bar_x:.1}" y="{:.1}" width="{bw1:.1}" height="9" rx="1" fill="{color}"/>
<text x="{:.1}" y="{:.1}" class="n" font-size="9.5" text-anchor="end">{s1}</text>
<rect x="{bar_x:.1}" y="{:.1}" width="{bar_max_w:.1}" height="9" rx="1" fill="{GRID}"/>
<rect x="{bar_x:.1}" y="{:.1}" width="{bw3:.1}" height="9" rx="1" fill="{color}" fill-opacity="0.48"/>
<text x="{:.1}" y="{:.1}" class="ax" font-size="9.5" text-anchor="end">{s3}</text>
"##,
                    px + 14.0,
                    ry + 13.0,
                    esc(arm_label(&t.arm)),
                    ry,
                    ry,
                    px + panel_w - 14.0,
                    ry + 8.0,
                    ry + 13.0,
                    ry + 13.0,
                    px + panel_w - 14.0,
                    ry + 21.0
                ));
                ry += 44.0;
            } else {
                svg.push_str(&format!(
                    r##"<text x="{:.1}" y="{:.1}" class="l">{}</text>
<rect x="{bar_x:.1}" y="{:.1}" width="{bar_max_w:.1}" height="14" rx="1" fill="{GRID}"/>
<rect x="{bar_x:.1}" y="{:.1}" width="{bw1:.1}" height="14" rx="1" fill="{color}"/>
<text x="{:.1}" y="{:.1}" class="n" font-size="10.5" text-anchor="end">{s1}</text>
"##,
                    px + 14.0,
                    ry + 11.0,
                    esc(arm_label(&t.arm)),
                    ry,
                    ry,
                    px + panel_w - 14.0,
                    ry + 11.0
                ));
                ry += 32.0;
            }
        }
    }

    svg.push_str("</svg>\n");
    fs::write(out_path, svg)?;
    Ok(())
}
