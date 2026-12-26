use crate::models::{ARMS, BenchmarkResponse, ValidationResult};
use chrono::{NaiveDate, Utc};
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const VALID_LEVELS: [&str; 4] = ["beginner", "intermediate", "advanced", "mixed"];
const VALID_STYLES: [&str; 5] = [
    "hands_on",
    "conceptual",
    "talk_podcast",
    "deep_dive",
    "review",
];

pub fn parse_timestamp_seconds(ts: &str) -> Option<u64> {
    let parts: Vec<&str> = ts.split(':').collect();
    match parts.as_slice() {
        [mm, ss] => {
            let m: u64 = mm.parse().ok()?;
            let s: u64 = ss.parse().ok()?;
            if s >= 60 {
                return None;
            }
            Some(m * 60 + s)
        }
        [hh, mm, ss] => {
            let h: u64 = hh.parse().ok()?;
            let m: u64 = mm.parse().ok()?;
            let s: u64 = ss.parse().ok()?;
            if m >= 60 || s >= 60 {
                return None;
            }
            Some(h * 3600 + m * 60 + s)
        }
        _ => None,
    }
}

pub fn validate_response(
    resp: &BenchmarkResponse,
    expected_query: Option<&str>,
    expected_arm: Option<&str>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let id_re = Regex::new(r"^[A-Za-z0-9_-]{11}$").expect("valid id regex");
    let ts_re = Regex::new(r"^(\d{1,2}:)?[0-5]\d:[0-5]\d$").expect("valid timestamp regex");
    let today = Utc::now().date_naive();

    if resp.schema_version != "1.0" {
        errors.push(format!(
            "schema_version must be '1.0', got '{}'",
            resp.schema_version
        ));
    }
    if resp.query_id.trim().is_empty() {
        errors.push("query_id must not be empty".to_string());
    }
    if let Some(exp) = expected_query {
        if resp.query_id != exp {
            errors.push(format!(
                "query_id mismatch: expected '{}', got '{}'",
                exp, resp.query_id
            ));
        }
    }
    if !ARMS.contains(&resp.arm.as_str()) {
        errors.push(format!(
            "arm must be one of {:?}, got '{}'",
            ARMS, resp.arm
        ));
    }
    if let Some(exp) = expected_arm {
        if resp.arm != exp {
            errors.push(format!(
                "arm mismatch: expected '{}', got '{}'",
                exp, resp.arm
            ));
        }
    }
    if resp.notes.chars().count() > 400 {
        errors.push("notes must be <= 400 characters".to_string());
    }
    if resp.recommendations.len() != 3 {
        errors.push(format!(
            "recommendations must contain exactly 3 items, got {}",
            resp.recommendations.len()
        ));
    }

    let mut seen_ids = HashSet::new();
    let mut ranks = Vec::new();

    for (idx, rec) in resp.recommendations.iter().enumerate() {
        let prefix = format!("recommendations[{idx}]");
        ranks.push(rec.rank);

        if !id_re.is_match(&rec.video_id) {
            errors.push(format!(
                "{prefix}.video_id '{}' must match ^[A-Za-z0-9_-]{{11}}$",
                rec.video_id
            ));
        } else if !seen_ids.insert(rec.video_id.clone()) {
            errors.push(format!("{prefix}.video_id '{}' is duplicated", rec.video_id));
        }

        let expected_url = format!("https://www.youtube.com/watch?v={}", rec.video_id);
        if rec.url != expected_url {
            errors.push(format!(
                "{prefix}.url must equal '{expected_url}', got '{}'",
                rec.url
            ));
        }

        let title_len = rec.title.trim().chars().count();
        if title_len == 0 || title_len > 180 {
            errors.push(format!("{prefix}.title length must be 1..=180"));
        }
        let ch_len = rec.channel.trim().chars().count();
        if ch_len == 0 || ch_len > 120 {
            errors.push(format!("{prefix}.channel length must be 1..=120"));
        }
        let why_len = rec.why_pick.trim().chars().count();
        if why_len == 0 || why_len > 400 {
            errors.push(format!("{prefix}.why_pick length must be 1..=400"));
        }

        if let Some(ref d) = rec.upload_date {
            match NaiveDate::parse_from_str(d, "%Y-%m-%d") {
                Ok(parsed) => {
                    if parsed > today {
                        errors.push(format!("{prefix}.upload_date '{d}' is in the future"));
                    }
                    if parsed < NaiveDate::from_ymd_opt(2005, 1, 1).expect("valid date") {
                        errors.push(format!(
                            "{prefix}.upload_date '{d}' predates YouTube (2005)"
                        ));
                    }
                }
                Err(_) => {
                    errors.push(format!(
                        "{prefix}.upload_date '{d}' must be YYYY-MM-DD or null"
                    ));
                }
            }
        }

        if let Some(dur) = rec.duration_s {
            if dur == 0 || dur > 86_400 * 2 {
                errors.push(format!("{prefix}.duration_s '{dur}' out of valid range"));
            }
        }

        if !VALID_LEVELS.contains(&rec.level.as_str()) {
            errors.push(format!(
                "{prefix}.level must be one of {:?}, got '{}'",
                VALID_LEVELS, rec.level
            ));
        }
        if !VALID_STYLES.contains(&rec.style.as_str()) {
            errors.push(format!(
                "{prefix}.style must be one of {:?}, got '{}'",
                VALID_STYLES, rec.style
            ));
        }

        if rec.evidence.is_empty() || rec.evidence.len() > 3 {
            errors.push(format!(
                "{prefix}.evidence must contain 1..=3 items, got {}",
                rec.evidence.len()
            ));
        }
        for (eidx, ev) in rec.evidence.iter().enumerate() {
            let clen = ev.claim.trim().chars().count();
            if clen < 8 || clen > 320 {
                errors.push(format!(
                    "{prefix}.evidence[{eidx}].claim length must be 8..=320"
                ));
            }
            if let Some(ref ts) = ev.timestamp {
                if !rec.verified_via_transcript {
                    errors.push(format!(
                        "{prefix}.evidence[{eidx}].timestamp must be null when verified_via_transcript is false"
                    ));
                } else if !ts_re.is_match(ts) || parse_timestamp_seconds(ts).is_none() {
                    errors.push(format!(
                        "{prefix}.evidence[{eidx}].timestamp '{ts}' must be MM:SS or HH:MM:SS"
                    ));
                }
            }
        }
    }

    if resp.recommendations.len() == 3 && ranks != vec![1, 2, 3] {
        errors.push(format!(
            "recommendations ranks must be ordered [1, 2, 3], got {ranks:?}"
        ));
    }

    errors
}

pub fn validate_file(
    path: &Path,
    expected_query: Option<&str>,
    expected_arm: Option<&str>,
) -> (ValidationResult, Option<BenchmarkResponse>) {
    let file_str = path.to_string_lossy().to_string();
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return (
                ValidationResult {
                    valid: false,
                    file: file_str,
                    errors: vec![format!("Failed to read file: {e}")],
                },
                None,
            );
        }
    };
    let parsed: BenchmarkResponse = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            return (
                ValidationResult {
                    valid: false,
                    file: file_str,
                    errors: vec![format!("JSON schema parse error: {e}")],
                },
                None,
            );
        }
    };
    let errors = validate_response(&parsed, expected_query, expected_arm);
    let valid = errors.is_empty();
    (
        ValidationResult {
            valid,
            file: file_str,
            errors,
        },
        Some(parsed),
    )
}
