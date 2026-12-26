use crate::models::{
    ProcessedTranscript, RankingMode, RawTranscriptItem, RawVideoEntry, RydStats, SponsorSegment,
    VideoCandidate,
};
use rayon::prelude::*;
use std::collections::HashMap;

fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

fn current_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2)) as i32
}

fn compute_quality_score(
    raw: &RawVideoEntry,
    views: Option<u64>,
    dislikes: Option<u64>,
    approval_ratio: Option<f64>,
    like_view_ratio: Option<f64>,
    sponsor_ratio: Option<f64>,
    cur_year: i32,
    mode: RankingMode,
) -> f64 {
    let mut score = 50.0_f64;

    if let Some(ar) = approval_ratio {
        score += (ar - 0.85) * 120.0;
    } else if let Some(lvr) = like_view_ratio {
        let clamped = (lvr * 100.0).min(8.0);
        score += (clamped - 2.0) * 3.0;
    }

    if let Some(d) = dislikes {
        if let Some(l) = raw.like_count {
            if l + d >= 20 && (d as f64) > (l as f64) * 0.35 {
                score -= 20.0;
            }
        }
    }

    if let Some(sr) = sponsor_ratio {
        if sr >= 0.25 {
            score -= 12.0;
        } else if sr >= 0.15 {
            score -= 6.0;
        } else if sr >= 0.08 {
            score -= 2.5;
        }
    }

    if !raw.chapters.is_empty() {
        score += 7.0;
    }
    if raw.has_manual_subs {
        score += 5.0;
    } else if raw.has_auto_subs {
        score += 2.0;
    }

    if let Some(dur) = raw.duration_s {
        if dur < 75 {
            score -= 18.0;
        } else {
            match mode {
                RankingMode::Longform => {
                    if (1800..=10800).contains(&dur) {
                        score += 7.0;
                    } else if (600..1800).contains(&dur) {
                        score += 2.0;
                    }
                }
                RankingMode::Evergreen => {
                    if (240..=7200).contains(&dur) {
                        score += 5.0;
                    }
                }
                RankingMode::Balanced | RankingMode::Recent => {
                    if (240..=5400).contains(&dur) {
                        score += 5.0;
                    }
                }
            }
        }
    }

    if let Some(v) = views {
        if v >= 1_000 {
            score += (v as f64).log10().min(7.0) * 1.5;
        }
    }

    if cur_year >= 2000 && mode != RankingMode::Evergreen {
        if let Some(ref date) = raw.upload_date {
            if date.len() >= 4 {
                if let Ok(year) = date[..4].parse::<i32>() {
                    let age = cur_year - year;
                    match mode {
                        RankingMode::Recent => {
                            if age <= 1 {
                                score += 8.0;
                            } else if age <= 3 {
                                score += 3.0;
                            } else if age >= 5 {
                                score -= 10.0;
                            }
                        }
                        RankingMode::Balanced => {
                            if age <= 1 {
                                score += 3.5;
                            } else if age <= 3 {
                                score += 1.5;
                            } else if age >= 7 {
                                score -= 2.0;
                            }
                        }
                        RankingMode::Longform => {
                            if age <= 1 {
                                score += 2.0;
                            }
                        }
                        RankingMode::Evergreen => {}
                    }
                }
            }
        }
    }

    (score.clamp(0.0, 100.0) * 10.0).round() / 10.0
}

pub fn enrich_and_rank_videos(
    videos: Vec<RawVideoEntry>,
    ryd_map: &HashMap<String, RydStats>,
    sb_map: &HashMap<String, Vec<SponsorSegment>>,
    mode: RankingMode,
    sort_by_score: bool,
) -> Vec<VideoCandidate> {
    let cur_year = current_year();
    let mut indexed: Vec<(usize, VideoCandidate)> = videos
        .into_par_iter()
        .enumerate()
        .map(|(idx, raw)| {
            let ryd = ryd_map.get(&raw.id);
            let likes = raw.like_count.or_else(|| ryd.and_then(|r| r.likes));
            let dislikes = ryd.and_then(|r| r.dislikes);
            let views = raw.view_count.or_else(|| ryd.and_then(|r| r.view_count));

            let approval_ratio = match (likes, dislikes) {
                (Some(l), Some(d)) if l + d >= 10 => {
                    Some(((l as f64 / (l + d) as f64) * 1000.0).round() / 1000.0)
                }
                _ => None,
            };
            let like_view_ratio = match (likes, views) {
                (Some(l), Some(v)) if v > 0 => {
                    Some(((l as f64 / v as f64) * 10000.0).round() / 10000.0)
                }
                _ => None,
            };
            let sponsor_seconds = sb_map
                .get(&raw.id)
                .map(|segs| {
                    (segs
                        .iter()
                        .filter(|s| s.category == "sponsor" || s.category == "selfpromo")
                        .map(|s| (s.end - s.start).max(0.0))
                        .sum::<f64>()
                        * 10.0)
                        .round()
                        / 10.0
                })
                .unwrap_or(0.0);
            let sponsor_ratio = raw.duration_s.and_then(|dur| {
                if dur > 0 {
                    Some(((sponsor_seconds / dur as f64).clamp(0.0, 1.0) * 1000.0).round() / 1000.0)
                } else {
                    None
                }
            });
            let score = if raw.enriched {
                compute_quality_score(
                    &raw,
                    views,
                    dislikes,
                    approval_ratio,
                    like_view_ratio,
                    sponsor_ratio,
                    cur_year,
                    mode,
                )
            } else {
                0.0
            };

            let candidate = VideoCandidate {
                id: raw.id,
                url: raw.url,
                title: raw.title,
                channel: raw.channel,
                channel_follower_count: raw.channel_follower_count,
                upload_date: raw.upload_date,
                duration_s: raw.duration_s,
                view_count: views,
                like_count: likes,
                dislike_count: dislikes,
                approval_ratio,
                like_view_ratio,
                sponsor_seconds,
                sponsor_ratio,
                quality_score: score,
                language: raw.language,
                has_manual_subs: raw.has_manual_subs,
                has_auto_subs: raw.has_auto_subs,
                chapters_count: raw.chapters.len(),
                chapters: raw.chapters,
                top_comments: raw.top_comments,
                description_snippet: raw.description_snippet,
                enriched: raw.enriched,
            };
            (idx, candidate)
        })
        .collect();

    if sort_by_score {
        indexed.sort_by(|(ia, a), (ib, b)| match (a.enriched, b.enriched) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => b
                .quality_score
                .partial_cmp(&a.quality_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| ia.cmp(ib)),
            (false, false) => ia.cmp(ib),
        });
    } else {
        indexed.sort_by_key(|(idx, _)| *idx);
    }

    indexed.into_iter().map(|(_, c)| c).collect()
}

fn clean_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_in_sponsor_segment(start: f64, duration: f64, segments: &[SponsorSegment]) -> bool {
    let mid = start + (duration * 0.5);
    segments.iter().any(|s| mid >= s.start && mid <= s.end)
}

fn deduplicate_append(prev: &str, curr: &str) -> Option<String> {
    if curr.is_empty() || curr.eq_ignore_ascii_case(prev) {
        return None;
    }
    if prev.ends_with(curr) {
        return None;
    }
    let prev_words: Vec<&str> = prev.split_whitespace().collect();
    let curr_words: Vec<&str> = curr.split_whitespace().collect();
    let max_overlap = prev_words.len().min(curr_words.len()).min(8);
    for overlap in (2..=max_overlap).rev() {
        let p_slice = &prev_words[prev_words.len() - overlap..];
        let c_slice = &curr_words[..overlap];
        if p_slice
            .iter()
            .zip(c_slice.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            let rest = curr_words[overlap..].join(" ");
            return if rest.is_empty() { None } else { Some(rest) };
        }
    }
    Some(curr.to_string())
}

pub fn process_transcripts_parallel(
    raw_items: Vec<RawTranscriptItem>,
    sb_map: &HashMap<String, Vec<SponsorSegment>>,
    strip_sponsors: bool,
    offset: usize,
    max_chars: usize,
) -> Vec<ProcessedTranscript> {
    raw_items
        .into_par_iter()
        .map(|item| {
            let url = format!("https://www.youtube.com/watch?v={}", item.id);
            if !item.ok {
                return ProcessedTranscript {
                    id: item.id,
                    url,
                    ok: false,
                    source: item.source,
                    language: item.language,
                    is_generated: item.is_generated,
                    sponsors_stripped_count: 0,
                    sponsors_stripped_seconds: 0.0,
                    offset,
                    returned_chars: 0,
                    total_chars: 0,
                    next_offset: None,
                    truncated: false,
                    text: String::new(),
                };
            }

            let sponsor_segs = if strip_sponsors {
                sb_map.get(&item.id).map(|v| v.as_slice()).unwrap_or(&[])
            } else {
                &[]
            };

            let sponsors_stripped_count = sponsor_segs.len();
            let raw_stripped_s =
                (sponsor_segs.iter().map(|s| (s.end - s.start).max(0.0)).sum::<f64>() * 10.0)
                    .round()
                    / 10.0;
            let sponsors_stripped_seconds = if raw_stripped_s.abs() < 0.05 {
                0.0
            } else {
                raw_stripped_s
            };

            let mut out = String::new();
            let mut last_clean = String::new();
            let mut next_anchor_s = 0.0_f64;

            for seg in &item.segments {
                if !sponsor_segs.is_empty()
                    && is_in_sponsor_segment(seg.start, seg.duration, sponsor_segs)
                {
                    continue;
                }
                let cleaned = clean_whitespace(&seg.text);
                if cleaned.is_empty() {
                    continue;
                }
                if let Some(piece) = deduplicate_append(&last_clean, &cleaned) {
                    if seg.start >= next_anchor_s {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push('[');
                        out.push_str(&format_mm_ss(seg.start));
                        out.push_str("] ");
                        next_anchor_s = seg.start + 60.0;
                    } else if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(&piece);
                    last_clean = cleaned;
                }
            }

            let chars: Vec<char> = out.chars().collect();
            let total_chars = chars.len();
            let start_idx = offset.min(total_chars);
            let end_idx = (start_idx + max_chars).min(total_chars);
            let sliced: String = chars[start_idx..end_idx].iter().collect();
            let returned_chars = end_idx - start_idx;
            let truncated = end_idx < total_chars;
            let next_offset = if truncated { Some(end_idx) } else { None };

            ProcessedTranscript {
                id: item.id,
                url,
                ok: true,
                source: item.source,
                language: item.language,
                is_generated: item.is_generated,
                sponsors_stripped_count,
                sponsors_stripped_seconds,
                offset: start_idx,
                returned_chars,
                total_chars,
                next_offset,
                truncated,
                text: sliced,
            }
        })
        .collect()
}

pub fn extract_video_id(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(pos) = trimmed.find("v=") {
        let rest = &trimmed[pos + 2..];
        let id = rest.split('&').next().unwrap_or(rest);
        if id.len() == 11 {
            return id.to_string();
        }
    }
    if let Some(pos) = trimmed.find("youtu.be/") {
        let rest = &trimmed[pos + 9..];
        let id = rest.split(['?', '&', '/']).next().unwrap_or(rest);
        if id.len() == 11 {
            return id.to_string();
        }
    }
    if let Some(pos) = trimmed.find("/shorts/") {
        let rest = &trimmed[pos + 8..];
        let id = rest.split(['?', '&', '/']).next().unwrap_or(rest);
        if id.len() == 11 {
            return id.to_string();
        }
    }
    trimmed.to_string()
}
