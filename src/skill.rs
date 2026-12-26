use crate::models::{Cli, SkillInstallOutput};
use anyhow::{anyhow, Result};
use clap::CommandFactory;
use directories::UserDirs;
use std::fs;
use std::path::{Path, PathBuf};

pub const SKILL_VERSION_PREFIX: &str = "<!-- ytfind-cli-skill-version: ";

pub fn default_skill_dir() -> Result<PathBuf> {
    let user = UserDirs::new().ok_or_else(|| anyhow!("Cannot resolve user home directory"))?;
    Ok(user
        .home_dir()
        .join(".gemini")
        .join("config")
        .join("skills")
        .join("ytfind-cli"))
}

pub fn resolve_skill_file(custom_dir: Option<&str>) -> Result<PathBuf> {
    let dir = match custom_dir {
        Some(p) => PathBuf::from(p),
        None => default_skill_dir()?,
    };
    if dir.extension().and_then(|e| e.to_str()) == Some("md") {
        Ok(dir)
    } else {
        Ok(dir.join("SKILL.md"))
    }
}

fn render_cli_reference() -> String {
    let cmd = Cli::command();
    let mut out = String::new();

    out.push_str("### Global Flags\n\n");
    out.push_str("| Flag | Default | Purpose |\n");
    out.push_str("| :--- | :--- | :--- |\n");
    for arg in cmd.get_arguments() {
        if !arg.is_global_set() {
            continue;
        }
        let Some(long) = arg.get_long() else { continue };
        let defaults: Vec<String> = arg
            .get_default_values()
            .iter()
            .map(|v| v.to_string_lossy().to_string())
            .collect();
        let def_str = if defaults.is_empty() {
            "-".to_string()
        } else {
            format!("`{}`", defaults.join(", "))
        };
        let help = arg
            .get_help()
            .map(|h| h.to_string())
            .unwrap_or_else(|| match long {
                "json" => "Structured JSON envelope output (always pass for agent calls)".to_string(),
                "no-daemon" => "Bypass warm background worker and execute one-shot".to_string(),
                "ttl" => "Background worker idle shutdown TTL in seconds".to_string(),
                _ => "-".to_string(),
            });
        out.push_str(&format!("| `--{long}` | {def_str} | {help} |\n"));
    }

    out.push_str("\n### Subcommands\n\n");
    out.push_str("| Subcommand | Arguments & Flags | Description |\n");
    out.push_str("| :--- | :--- | :--- |\n");

    for sub in cmd.get_subcommands() {
        let name = sub.get_name();
        if name == "help" {
            continue;
        }
        let about = sub
            .get_about()
            .map(|a| a.to_string())
            .unwrap_or_default();

        let mut arg_parts = Vec::new();
        for a in sub.get_arguments() {
            if a.is_global_set() || a.get_id() == "help" || a.get_id() == "version" {
                continue;
            }
            if let Some(long) = a.get_long() {
                let defs: Vec<String> = a
                    .get_default_values()
                    .iter()
                    .map(|v| v.to_string_lossy().to_string())
                    .collect();
                if defs.is_empty() || defs == ["false"] {
                    arg_parts.push(format!("`--{long}`"));
                } else {
                    arg_parts.push(format!("`--{long} {}`", defs.join(",")));
                }
            } else if a.is_positional() {
                arg_parts.push(format!("`<{}>`", a.get_id()));
            }
        }
        if sub.has_subcommands() {
            let sub_names: Vec<&str> = sub
                .get_subcommands()
                .map(|s| s.get_name())
                .filter(|n| *n != "help")
                .collect();
            if !sub_names.is_empty() {
                let formatted = sub_names
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(" / ");
                arg_parts.push(formatted);
            }
        }

        let args_cell = if arg_parts.is_empty() {
            "-".to_string()
        } else {
            arg_parts.join(" ")
        };
        let safe_about = about.replace('|', "\\|");
        out.push_str(&format!("| `ytfind-cli {name}` | {args_cell} | {safe_about} |\n"));
    }

    out
}

pub fn render_skill_markdown() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let reference = render_cli_reference();

    format!(
        r#"---
name: ytfind-cli
description: >-
  Search, filter, and verify YouTube videos using the local Rust CLI `ytfind-cli`
  with real metrics, Return YouTube Dislike, chapters, SponsorBlock-stripped
  transcripts, and structured diagnostics. Activate whenever the user asks to
  find, compare, recommend, or analyze YouTube videos.
---
{SKILL_VERSION_PREFIX}{version} -->

# YouTube Research Workflow (`ytfind-cli` v{version})

Always invoke `ytfind-cli` with `--json` directly on the first turn—do not waste a turn running `--help` unless you need an uncommon flag.

## 3-Step Hybrid Curation Protocol

1. **Hybrid discovery (Web search first + `ytfind search`):**
   - For broad, technical, or multi-perspective requests (e.g. "important figures", "best podcasts", niche experts), run **1–2 quick web searches first** using your web search capability to surface standout niche episodes and key figures that YouTube's popularity-biased search often buries.
   - Follow with `ytfind-cli search` (`--limit 15 --enrich 4 --mode <balanced|recent|evergreen|longform> --json`) to capture real metrics (upload date, duration, views, likes, Return YouTube Dislike ratio, SponsorBlock sponsor share, chapters, and composite `quality_score`). Pick `--mode recent` when recency matters, `--mode evergreen` for timeless fundamentals/classics, `--mode longform` for interviews/podcasts, or `--mode balanced` otherwise. Keep `--enrich` conservative (`4` default) to avoid triggering YouTube rate limits.
   - If web discovery surfaced specific YouTube IDs not already in `ytfind-cli search`, validate them in one batch with `ytfind-cli inspect <id1> <id2> ... --json` so you never rely on unverified titles, dates, or durations.
   - Discard clickbait, outdated videos (when recency matters), Shorts (unless requested), and poor approval ratios. Ensure **diversity of guests/perspectives** (avoid repeating the same main guest unless the user asks for one person). Pick the **Top 3 finalists**.
2. **Real content verification (`ytfind-cli transcript`):**
   - Fetch transcripts for **only the Top 3 finalists** in a single parallel call (SponsorBlock segments are stripped automatically).
   - If a long talk is truncated (`truncated: true`), only fetch `next_offset` if needed to confirm depth; otherwise combine chapters + opening/core sections.
   - Optionally call `ytfind-cli inspect <id> --comments 5 --json` on technical tutorials when you want to confirm whether viewers flagged breaking changes.
3. **Evidence-based comparative response:**
   - **Primary recommendation:** exact title, channel, guests, duration, upload date, direct URL, and key metrics.
   - **Why it is worth watching:** 2–3 concrete points taken directly from the transcript/chapters (with timestamps when helpful).
   - **Depth & style:** e.g., code-along tutorial, architecture deep dive, panel debate, conference talk.
   - **Alternatives (2 & 3):** one concise line each explaining when to prefer them over #1 (e.g., different angle/guest, shorter overview, deeper theory).

## Direct Examples

```powershell
ytfind-cli search "rust embassy stm32 tutorial" --limit 15 --enrich 4 --mode balanced --json
ytfind-cli inspect dQw4w9WgXcQ abc12345678 --json
ytfind-cli transcript dQw4w9WgXcQ abc12345678 xyz98765432 --lang es,en --max-chars 12000 --json
```

## Handling `status: "partial"` and `status: "error"`

Every `--json` response includes `status` (`ok` | `partial` | `error`) and `diagnostics[]` with `agent_guidance` and `user_notice`:

- **`status: "partial"`:** Follow `agent_guidance` and proceed without aborting (for example, if Return YouTube Dislike or SponsorBlock timed out, or if one video has no subtitles). Mention `user_notice` briefly only when relevant.
- **`status: "error"` (e.g. `YOUTUBE_EXTRACTION_FAILED`):** Follow `agent_guidance`—run `ytfind-cli update-deps` once if suggested; if extraction still fails, fall back to your web search or browser tools and **explicitly tell the user that the local `ytfind-cli` CLI failed** using `user_notice`.
- **`YOUTUBE_RATE_LIMITED`:** Do not retry in a loop; use partial data or web search and notify the user.

## Compiled CLI Reference (auto-generated from `ytfind-cli` v{version})

{reference}"#
    )
}

pub fn install_skill(custom_dir: Option<&str>) -> Result<SkillInstallOutput> {
    let target = resolve_skill_file(custom_dir)?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let content = render_skill_markdown();
    fs::write(&target, &content)?;
    Ok(SkillInstallOutput {
        path: target.to_string_lossy().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        bytes_written: content.len(),
    })
}

pub fn read_installed_skill_version(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines().take(20) {
        if let Some(rest) = line.strip_prefix(SKILL_VERSION_PREFIX) {
            if let Some(ver) = rest.strip_suffix(" -->") {
                return Some(ver.trim().to_string());
            }
        }
    }
    None
}
