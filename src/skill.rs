use crate::models::{Cli, SkillInstallOutput, SkillTarget};
use anyhow::{anyhow, Result};
use clap::CommandFactory;
use directories::UserDirs;
use std::fs;
use std::path::{Path, PathBuf};

pub const SKILL_VERSION_PREFIX: &str = "<!-- ytfind-skill-version: ";

const ALL_TARGETS: [SkillTarget; 5] = [
    SkillTarget::Agents,
    SkillTarget::Antigravity,
    SkillTarget::Claude,
    SkillTarget::Codex,
    SkillTarget::Opencode,
];

pub fn target_name(target: SkillTarget) -> &'static str {
    match target {
        SkillTarget::Agents => "agents",
        SkillTarget::Antigravity => "antigravity",
        SkillTarget::Claude => "claude",
        SkillTarget::Codex => "codex",
        SkillTarget::Opencode => "opencode",
    }
}

pub fn target_skill_dir(target: SkillTarget) -> Result<PathBuf> {
    let user = UserDirs::new().ok_or_else(|| anyhow!("Cannot resolve user home directory"))?;
    let home = user.home_dir();
    let dir = match target {
        SkillTarget::Agents => home.join(".agents").join("skills").join("ytfind"),
        SkillTarget::Antigravity => home
            .join(".gemini")
            .join("config")
            .join("skills")
            .join("ytfind"),
        SkillTarget::Claude => home.join(".claude").join("skills").join("ytfind"),
        SkillTarget::Codex => home.join(".codex").join("skills").join("ytfind"),
        SkillTarget::Opencode => home
            .join(".config")
            .join("opencode")
            .join("skills")
            .join("ytfind"),
    };
    Ok(dir)
}

pub fn resolve_skill_file(target: Option<SkillTarget>, custom_dir: Option<&str>) -> Result<PathBuf> {
    let dir = match (target, custom_dir) {
        (Some(_), Some(_)) => {
            return Err(anyhow!("Pass either a target preset or --path, not both"));
        }
        (Some(t), None) => target_skill_dir(t)?,
        (None, Some(p)) => PathBuf::from(p),
        (None, None) => {
            return Err(anyhow!("{}", format_install_help()));
        }
    };
    if dir.extension().and_then(|e| e.to_str()) == Some("md") {
        Ok(dir)
    } else {
        Ok(dir.join("SKILL.md"))
    }
}

pub fn find_all_existing_skill_files() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for t in ALL_TARGETS {
        if let Ok(dir) = target_skill_dir(t) {
            let file = dir.join("SKILL.md");
            if file.exists() {
                found.push(file);
            }
        }
    }
    found
}

pub fn find_existing_skill_file() -> Option<PathBuf> {
    find_all_existing_skill_files().into_iter().next()
}

pub fn format_install_help() -> String {
    let mut out = String::from(
        "Usage: ytfind install-skill <target>\n       ytfind install-skill --path <dir>\n\nTargets:\n",
    );
    for t in ALL_TARGETS {
        let name = target_name(t);
        let path = target_skill_dir(t)
            .map(|p| p.join("SKILL.md").to_string_lossy().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string());
        out.push_str(&format!("  {name:<12} {path}\n"));
    }
    out.push_str("  --path <dir> Custom directory or SKILL.md path");
    out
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
        if matches!(
            name,
            "help" | "install-skill" | "skill" | "update" | "daemon" | "doctor"
        ) {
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
        out.push_str(&format!("| `ytfind {name}` | {args_cell} | {safe_about} |\n"));
    }

    out
}

pub fn render_skill_markdown() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let reference = render_cli_reference();

    format!(
        r#"---
name: ytfind
description: >-
  Search, filter, and verify YouTube videos using `ytfind` with real metrics,
  Return YouTube Dislike, SponsorBlock, and smart-sampled transcripts. Activate
  whenever the user asks to find, compare, recommend, or analyze YouTube videos.
---
{SKILL_VERSION_PREFIX}{version} -->

# `ytfind` v{version}

Always pass `--json` (compact single-line by default; add `--pretty` only for humans).

## Fast Workflow (1–2 calls total)

1. **Default one-shot:**
   ```sh
   ytfind research "query 1" "query 2" --mode <balanced|recent|evergreen|longform> --top 3 --sample-chars 3200 --json
   ```
   Use `--mode recent` for current topics, `evergreen` for fundamentals/classics, `longform` for podcasts/interviews, or `balanced` otherwise. Pass optional `--keywords "k1,k2"` to pull matching mid-video windows.
2. **Only if needed:**
   - Extra candidates / deduped search: `ytfind search "q1" "q2" --compact --json`
   - Specific IDs / comments: `ytfind inspect <id1> <id2> --comments 5 --json`
   - Extra transcript sampling: `ytfind transcript <id1> <id2> --lang es,en --sample-chars 3600 --json`
3. **Answer format:** Pick 1 primary video + 2 concise alternatives with exact title, channel, duration, date, `https://www.youtube.com/watch?v=<id>`, and 2–3 concrete timestamped points from verified transcripts. Never invent timestamps if `transcript_ok: false`.

## JSON Shape

- `research`: `status, data.finalists[].{{id,title,channel,upload_date,duration_s,approval_ratio,sponsor_ratio,quality_score,chapters,transcript_ok,language,transcript_text}}, data.alternates[]`
- `search`: `status, data.videos[].{{id,title,channel,upload_date,duration_s,view_count,approval_ratio,sponsor_ratio,quality_score,enriched}}`
- `transcript`: `status, data.transcripts[].{{id,ok,language,sponsors_stripped_seconds,returned_chars,total_chars,text}}`
- `diagnostics[]`: `{{code,summary,agent_guidance,user_notice}}`

## Errors

- `status: "partial"`: proceed using returned data; ignore missing subtitles or unavailable RYD/SponsorBlock.
- `YOUTUBE_EXTRACTION_FAILED`: run `ytfind update` once, then fall back to web search and tell the user `ytfind` failed.
- `YOUTUBE_RATE_LIMITED`: do not retry in a loop; report the rate limit and use returned partial metadata/web search.

## Reference

{reference}"#
    )
}

pub fn install_skill(
    target: Option<SkillTarget>,
    custom_dir: Option<&str>,
) -> Result<SkillInstallOutput> {
    let target_file = resolve_skill_file(target, custom_dir)?;
    if let Some(parent) = target_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let content = render_skill_markdown();
    fs::write(&target_file, &content)?;
    Ok(SkillInstallOutput {
        path: target_file.to_string_lossy().to_string(),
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
