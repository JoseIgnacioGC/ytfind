use crate::models::{
    ARMS, ArmMetrics, BenchmarkResponse, BlindEntry, BlindMapping, BlindPacket, CycleSummary,
    GroundTruthVideo, JudgeStats, JudgeVerdict, QueryEntry, RecFactualCheck,
};
use crate::validate::{parse_timestamp_seconds, validate_file};
use anyhow::{Context, Result};
use chrono::{NaiveDate, Utc};
use directories::BaseDirs;
use reqwest::Client;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Deserialize)]
struct SbSegment {
    segment: [f64; 2],
}

#[derive(Deserialize)]
struct OEmbedResp {
    title: String,
    author_name: String,
}

#[derive(Deserialize)]
struct RydResp {
    likes: Option<u64>,
    #[serde(rename = "archivedLikes")]
    archived_likes: Option<u64>,
    #[serde(rename = "rawLikes")]
    raw_likes: Option<u64>,
    dislikes: Option<u64>,
    #[serde(rename = "archivedDislikes")]
    archived_dislikes: Option<u64>,
    deleted: Option<bool>,
}

enum OEmbedOutcome {
    Ok(OEmbedResp),
    ExistsRestricted,
    NotFound,
}

pub fn history_file_path() -> Result<PathBuf> {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return Ok(PathBuf::from(local).join("ytbench").join("history.jsonl"));
        }
    }
    let base = BaseDirs::new().context("Cannot resolve local data directory")?;
    Ok(base.data_local_dir().join("ytbench").join("history.jsonl"))
}

pub fn append_history(summary: &CycleSummary) -> Result<PathBuf> {
    let path = history_file_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(summary)?;
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(file, "{line}")?;
    Ok(path)
}

pub fn load_history(limit: Option<usize>) -> Result<Vec<CycleSummary>> {
    let path = history_file_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)?;
    let mut items: Vec<CycleSummary> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<CycleSummary>(l).ok())
        .collect();
    if let Some(n) = limit {
        if items.len() > n {
            items = items.split_off(items.len() - n);
        }
    }
    Ok(items)
}

fn normalize_tokens(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(|t| t.to_string())
        .collect()
}

fn token_jaccard(a: &str, b: &str) -> f64 {
    let ta = normalize_tokens(a);
    let tb = normalize_tokens(b);
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    if union == 0.0 { 0.0 } else { inter / union }
}

fn parse_yyyymmdd(s: &str) -> Option<NaiveDate> {
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
        NaiveDate::parse_from_str(s, "%Y%m%d").ok()
    } else {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
    }
}

async fn fetch_sponsor_seconds(client: &Client, video_id: &str) -> f64 {
    let url = format!(
        "https://sponsor.ajay.app/api/skipSegments?videoID={video_id}&categories=[\"sponsor\",\"selfpromo\"]"
    );
    let Ok(resp) = client.get(&url).send().await else {
        return 0.0;
    };
    if !resp.status().is_success() {
        return 0.0;
    }
    let Ok(segs) = resp.json::<Vec<SbSegment>>().await else {
        return 0.0;
    };
    segs.iter()
        .map(|s| (s.segment[1] - s.segment[0]).max(0.0))
        .sum()
}

async fn fetch_oembed(client: &Client, video_id: &str) -> OEmbedOutcome {
    let url = format!(
        "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={video_id}&format=json"
    );
    let Ok(resp) = client.get(&url).send().await else {
        return OEmbedOutcome::NotFound;
    };
    let code = resp.status().as_u16();
    if resp.status().is_success() {
        match resp.json::<OEmbedResp>().await {
            Ok(o) => OEmbedOutcome::Ok(o),
            Err(_) => OEmbedOutcome::ExistsRestricted,
        }
    } else if code == 401 || code == 403 {
        OEmbedOutcome::ExistsRestricted
    } else {
        OEmbedOutcome::NotFound
    }
}

async fn fetch_ryd(client: &Client, video_id: &str) -> Option<RydResp> {
    let url = format!("https://returnyoutubedislikeapi.com/votes?videoId={video_id}");
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<RydResp>().await.ok()
}

async fn fetch_ground_truth_batch(ids: &[String]) -> Result<HashMap<String, GroundTruthVideo>> {
    let mut map: HashMap<String, GroundTruthVideo> = HashMap::new();
    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap_or_else(|_| Client::new());

    let mut handles = Vec::new();
    for id in ids {
        let id_c = id.clone();
        let c = client.clone();
        handles.push(tokio::spawn(async move {
            let oe = fetch_oembed(&c, &id_c).await;
            let ryd = fetch_ryd(&c, &id_c).await;
            let sb = fetch_sponsor_seconds(&c, &id_c).await;
            (id_c, oe, ryd, sb)
        }));
    }

    for h in handles {
        if let Ok((id, oe, ryd, sb)) = h.await {
            if ryd.as_ref().and_then(|r| r.deleted) == Some(true) {
                continue;
            }
            let (title, channel, exists) = match oe {
                OEmbedOutcome::Ok(o) => (o.title, o.author_name, true),
                OEmbedOutcome::ExistsRestricted => (String::new(), String::new(), true),
                OEmbedOutcome::NotFound => (String::new(), String::new(), false),
            };
            if !exists {
                continue;
            }
            let likes = ryd.as_ref().and_then(|r| match r.likes {
                Some(l) if l > 0 => Some(l),
                _ => r
                    .archived_likes
                    .filter(|&v| v > 0)
                    .or_else(|| r.raw_likes.filter(|&v| v > 0))
                    .or(r.likes),
            });
            let dislikes = ryd.as_ref().and_then(|r| match r.dislikes {
                Some(d) if d > 0 => Some(d),
                _ => r.archived_dislikes.filter(|&v| v > 0).or(r.dislikes),
            });
            let approval_ratio = match (likes, dislikes) {
                (Some(l), Some(d)) if l + d >= 10 => Some(round3(l as f64 / (l + d) as f64)),
                _ => None,
            };
            map.insert(
                id.clone(),
                GroundTruthVideo {
                    id,
                    exists: true,
                    title,
                    channel,
                    upload_date: None,
                    duration_s: None,
                    view_count: None,
                    like_count: likes,
                    dislike_count: dislikes,
                    approval_ratio,
                    quality_score: None,
                    has_manual_subs: false,
                    has_auto_subs: false,
                    sponsor_seconds: sb,
                },
            );
        }
    }

    Ok(map)
}

fn mean(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        None
    } else {
        Some((vals.iter().sum::<f64>() / vals.len() as f64 * 1000.0).round() / 1000.0)
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn prepare_blind_packets(
    cycle_dir: &Path,
    queries_path: &Path,
    out_dir: &Path,
) -> Result<usize> {
    let queries_raw = fs::read_to_string(queries_path)?;
    let queries: Vec<QueryEntry> = serde_json::from_str(&queries_raw)?;
    let packets_dir = out_dir.join("packets");
    fs::create_dir_all(&packets_dir)?;

    let labels = ["Candidate_A", "Candidate_B", "Candidate_C"];
    let mut mappings: Vec<BlindMapping> = Vec::new();

    for (q_idx, q) in queries.iter().enumerate() {
        let mut arm_responses: Vec<(String, BenchmarkResponse)> = Vec::new();
        for arm in ARMS {
            let path = cycle_dir.join(arm).join(format!("{}.json", q.id));
            if path.exists() {
                let (res, parsed) = validate_file(&path, Some(&q.id), Some(arm));
                if res.valid {
                    if let Some(p) = parsed {
                        arm_responses.push((arm.to_string(), p));
                    }
                }
            }
        }
        if arm_responses.len() < 2 {
            continue;
        }
        let n = arm_responses.len();
        let rot = (q_idx * 7 + q.id.bytes().map(|b| b as usize).sum::<usize>()) % n;
        let mut candidates = Vec::new();
        let mut label_to_arm = BTreeMap::new();
        for slot in 0..n {
            let orig_idx = (slot + rot) % n;
            let label = labels[slot].to_string();
            let (orig_arm, mut resp) = arm_responses[orig_idx].clone();
            resp.arm = label.clone();
            label_to_arm.insert(label.clone(), orig_arm);
            candidates.push(BlindEntry {
                label,
                response: resp,
            });
        }
        let packet = BlindPacket {
            query_id: q.id.clone(),
            category: q.category.clone(),
            prompt: q.prompt.clone(),
            candidates,
        };
        let packet_path = packets_dir.join(format!("{}.json", q.id));
        fs::write(&packet_path, serde_json::to_string_pretty(&packet)?)?;
        mappings.push(BlindMapping {
            query_id: q.id.clone(),
            label_to_arm,
        });
    }

    fs::write(
        out_dir.join("mapping.json"),
        serde_json::to_string_pretty(&mappings)?,
    )?;
    Ok(mappings.len())
}

fn load_judges(
    cycle_dir: &Path,
) -> (
    HashMap<String, Vec<f64>>,
    HashMap<String, usize>,
    HashMap<String, usize>,
    JudgeStats,
    HashMap<(String, String), Vec<f64>>,
) {
    let mut arm_scores: HashMap<String, Vec<f64>> = HashMap::new();
    let mut arm_wins: HashMap<String, usize> = HashMap::new();
    let mut arm_judged_q: HashMap<String, usize> = HashMap::new();
    let mut arm_q_scores: HashMap<(String, String), Vec<f64>> = HashMap::new();

    let blind_dir = cycle_dir.join("blind");
    let map_path = blind_dir.join("mapping.json");
    let judges_dir = cycle_dir.join("judges");

    let empty_stats = JudgeStats {
        judges: Vec::new(),
        queries_judged: 0,
        pairwise_winner_agreement: None,
    };
    if !map_path.exists() || !judges_dir.exists() {
        return (arm_scores, arm_wins, arm_judged_q, empty_stats, arm_q_scores);
    }

    let Ok(map_raw) = fs::read_to_string(&map_path) else {
        return (arm_scores, arm_wins, arm_judged_q, empty_stats, arm_q_scores);
    };
    let Ok(mappings) = serde_json::from_str::<Vec<BlindMapping>>(&map_raw) else {
        return (arm_scores, arm_wins, arm_judged_q, empty_stats, arm_q_scores);
    };
    let mapping_by_q: HashMap<String, BTreeMap<String, String>> = mappings
        .into_iter()
        .map(|m| (m.query_id, m.label_to_arm))
        .collect();

    let mut judge_names = Vec::new();
    let mut winners_by_judge_q: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut judged_queries = HashSet::new();

    if let Ok(entries) = fs::read_dir(&judges_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            judge_names.push(name.to_string());
            let mut j_winners = HashMap::new();
            if let Ok(files) = fs::read_dir(&path) {
                for f in files.flatten() {
                    let fpath = f.path();
                    if fpath.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(&fpath) else {
                        continue;
                    };
                    let Ok(verdict) = serde_json::from_str::<JudgeVerdict>(&raw) else {
                        continue;
                    };
                    let Some(lmap) = mapping_by_q.get(&verdict.query_id) else {
                        continue;
                    };
                    judged_queries.insert(verdict.query_id.clone());
                    if let Some(winner_arm) = lmap.get(&verdict.winner_label) {
                        *arm_wins.entry(winner_arm.clone()).or_insert(0) += 1;
                        j_winners.insert(verdict.query_id.clone(), winner_arm.clone());
                    }
                    for cs in &verdict.scores {
                        if let Some(arm) = lmap.get(&cs.label) {
                            arm_scores.entry(arm.clone()).or_default().push(cs.overall);
                            *arm_judged_q.entry(arm.clone()).or_insert(0) += 1;
                            arm_q_scores
                                .entry((arm.clone(), verdict.query_id.clone()))
                                .or_default()
                                .push(cs.overall);
                        }
                    }
                }
            }
            winners_by_judge_q.insert(name.to_string(), j_winners);
        }
    }
    judge_names.sort();

    let agreement = if judge_names.len() >= 2 {
        let j0 = &winners_by_judge_q[&judge_names[0]];
        let j1 = &winners_by_judge_q[&judge_names[1]];
        let mut both = 0usize;
        let mut same = 0usize;
        for (qid, w0) in j0 {
            if let Some(w1) = j1.get(qid) {
                both += 1;
                if w0 == w1 {
                    same += 1;
                }
            }
        }
        if both > 0 {
            Some(round3(same as f64 / both as f64))
        } else {
            None
        }
    } else {
        None
    };

    (
        arm_scores,
        arm_wins,
        arm_judged_q,
        JudgeStats {
            judges: judge_names,
            queries_judged: judged_queries.len(),
            pairwise_winner_agreement: agreement,
        },
        arm_q_scores,
    )
}

pub async fn evaluate_cycle(
    cycle_dir: &Path,
    cycle_id: &str,
    queries_path: &Path,
    model: &str,
    ytfind_commit: &str,
    note: &str,
    record_history: bool,
) -> Result<CycleSummary> {
    let queries_raw = fs::read_to_string(queries_path)?;
    let queries: Vec<QueryEntry> = serde_json::from_str(&queries_raw)?;
    let q_by_id: HashMap<String, QueryEntry> =
        queries.iter().cloned().map(|q| (q.id.clone(), q)).collect();

    let mut responses: HashMap<(String, String), BenchmarkResponse> = HashMap::new();
    let mut valid_counts: HashMap<String, usize> = HashMap::new();
    let mut attempt_counts: HashMap<String, usize> = HashMap::new();
    let mut all_ids = HashSet::new();
    let mut active_qids = HashSet::new();

    for arm in ARMS {
        let arm_dir = cycle_dir.join(arm);
        if !arm_dir.exists() {
            continue;
        }
        for q in &queries {
            let path = arm_dir.join(format!("{}.json", q.id));
            if !path.exists() {
                continue;
            }
            active_qids.insert(q.id.clone());
            *attempt_counts.entry(arm.to_string()).or_insert(0) += 1;
            let (vres, parsed) = validate_file(&path, Some(&q.id), Some(arm));
            if vres.valid {
                *valid_counts.entry(arm.to_string()).or_insert(0) += 1;
                if let Some(p) = parsed {
                    for rec in &p.recommendations {
                        all_ids.insert(rec.video_id.clone());
                    }
                    responses.insert((arm.to_string(), q.id.clone()), p);
                }
            }
        }
    }

    let sorted_ids: Vec<String> = {
        let mut v: Vec<String> = all_ids.into_iter().collect();
        v.sort();
        v
    };
    let gt_map = fetch_ground_truth_batch(&sorted_ids).await?;
    let today = Utc::now().date_naive();

    let mut checks: Vec<RecFactualCheck> = Vec::new();
    for ((arm, qid), resp) in &responses {
        let cat = q_by_id
            .get(qid)
            .map(|q| q.category.clone())
            .unwrap_or_default();
        for rec in &resp.recommendations {
            if let Some(gt) = gt_map.get(&rec.video_id) {
                let title_match = if gt.title.is_empty() {
                    1.0
                } else {
                    token_jaccard(&rec.title, &gt.title)
                };
                let ch_match = if gt.channel.is_empty() {
                    true
                } else {
                    token_jaccard(&rec.channel, &gt.channel) >= 0.5
                        || rec.channel.trim().eq_ignore_ascii_case(gt.channel.trim())
                        || gt.channel.to_lowercase().contains(&rec.channel.trim().to_lowercase())
                        || rec.channel.to_lowercase().contains(&gt.channel.trim().to_lowercase())
                };
                let duration_ok = match (rec.duration_s, gt.duration_s) {
                    (Some(r), Some(g)) if g > 0 => {
                        let diff = r.abs_diff(g) as f64;
                        Some(diff <= 15.0 || diff / g as f64 <= 0.05)
                    }
                    (Some(_), None) => None,
                    (None, _) => None,
                    _ => None,
                };
                let date_ok = match (rec.upload_date.as_deref(), gt.upload_date.as_deref()) {
                    (Some(r), Some(g)) => match (parse_yyyymmdd(r), parse_yyyymmdd(g)) {
                        (Some(dr), Some(dg)) => Some((dr - dg).num_days().abs() <= 2),
                        _ => None,
                    },
                    _ => None,
                };
                let ts_total: Vec<u64> = rec
                    .evidence
                    .iter()
                    .filter_map(|e| e.timestamp.as_deref().and_then(parse_timestamp_seconds))
                    .collect();
                let timestamp_valid_ratio = if ts_total.is_empty() {
                    None
                } else if let Some(dur) = gt.duration_s {
                    let ok = ts_total.iter().filter(|&&t| t <= dur + 5).count();
                    Some(ok as f64 / ts_total.len() as f64)
                } else {
                    Some(1.0)
                };
                let age_days = gt
                    .upload_date
                    .as_deref()
                    .and_then(parse_yyyymmdd)
                    .map(|d| (today - d).num_days().max(0));
                let sponsor_ratio = gt.duration_s.and_then(|d| {
                    if d > 0 {
                        Some(round3((gt.sponsor_seconds / d as f64).min(1.0)))
                    } else {
                        None
                    }
                });
                let is_short = gt.duration_s.map(|d| d < 75).unwrap_or(false);

                checks.push(RecFactualCheck {
                    query_id: qid.clone(),
                    category: cat.clone(),
                    arm: arm.clone(),
                    rank: rec.rank,
                    video_id: rec.video_id.clone(),
                    exists: true,
                    title_match: round3(title_match),
                    channel_match: ch_match,
                    duration_ok,
                    date_ok,
                    verified_via_transcript: rec.verified_via_transcript,
                    has_captions: gt.has_manual_subs || gt.has_auto_subs,
                    timestamp_valid_ratio,
                    approval_ratio: gt.approval_ratio,
                    quality_score: gt.quality_score,
                    age_days,
                    view_count: gt.view_count,
                    sponsor_ratio,
                    is_short,
                });
            } else {
                checks.push(RecFactualCheck {
                    query_id: qid.clone(),
                    category: cat.clone(),
                    arm: arm.clone(),
                    rank: rec.rank,
                    video_id: rec.video_id.clone(),
                    exists: false,
                    title_match: 0.0,
                    channel_match: false,
                    duration_ok: None,
                    date_ok: None,
                    verified_via_transcript: rec.verified_via_transcript,
                    has_captions: false,
                    timestamp_valid_ratio: Some(0.0),
                    approval_ratio: None,
                    quality_score: None,
                    age_days: None,
                    view_count: None,
                    sponsor_ratio: None,
                    is_short: false,
                });
            }
        }
    }

    let (judge_scores_map, judge_wins_map, judge_q_map, judge_stats, arm_q_scores) =
        load_judges(cycle_dir);

    let mut arm_metrics = Vec::new();
    for arm in ARMS {
        let arm_checks: Vec<&RecFactualCheck> = checks.iter().filter(|c| c.arm == arm).collect();
        let attempts = *attempt_counts.get(arm).unwrap_or(&0);
        if attempts == 0 {
            continue;
        }
        let valid_q = *valid_counts.get(arm).unwrap_or(&0);
        let rec_count = arm_checks.len();
        let exists_count = arm_checks.iter().filter(|c| c.exists).count();
        let video_exists_rate = if rec_count > 0 {
            round3(exists_count as f64 / rec_count as f64)
        } else {
            0.0
        };
        let title_matches: Vec<f64> = arm_checks.iter().map(|c| c.title_match).collect();
        let ch_hits = arm_checks.iter().filter(|c| c.channel_match).count();
        let dur_checks: Vec<bool> = arm_checks.iter().filter_map(|c| c.duration_ok).collect();
        let date_checks: Vec<bool> = arm_checks.iter().filter_map(|c| c.date_ok).collect();
        let ts_vals: Vec<f64> = arm_checks
            .iter()
            .filter_map(|c| c.timestamp_valid_ratio)
            .collect();
        let dur_acc = if dur_checks.is_empty() {
            0.0
        } else {
            dur_checks.iter().filter(|&&b| b).count() as f64 / dur_checks.len() as f64
        };
        let date_acc = if date_checks.is_empty() {
            0.0
        } else {
            date_checks.iter().filter(|&&b| b).count() as f64 / date_checks.len() as f64
        };
        let ch_rate = if rec_count > 0 {
            ch_hits as f64 / rec_count as f64
        } else {
            0.0
        };
        let title_avg = mean(&title_matches).unwrap_or(0.0);
        let mut meta_parts = vec![title_avg, ch_rate];
        if !dur_checks.is_empty() {
            meta_parts.push(dur_acc);
        }
        if !date_checks.is_empty() {
            meta_parts.push(date_acc);
        }
        let meta_acc = round3(meta_parts.iter().sum::<f64>() / meta_parts.len() as f64);
        let tv_rate = if rec_count > 0 {
            round3(
                arm_checks
                    .iter()
                    .filter(|c| c.verified_via_transcript)
                    .count() as f64
                    / rec_count as f64,
            )
        } else {
            0.0
        };
        let captions_rate = if rec_count > 0 {
            round3(
                arm_checks.iter().filter(|c| c.has_captions).count() as f64 / rec_count as f64,
            )
        } else {
            0.0
        };
        let short_rate = if rec_count > 0 {
            round3(arm_checks.iter().filter(|c| c.is_short).count() as f64 / rec_count as f64)
        } else {
            0.0
        };
        let approvals: Vec<f64> = arm_checks.iter().filter_map(|c| c.approval_ratio).collect();
        let qscores: Vec<f64> = arm_checks.iter().filter_map(|c| c.quality_score).collect();
        let ages: Vec<f64> = arm_checks
            .iter()
            .filter_map(|c| c.age_days.map(|d| d as f64))
            .collect();
        let sponsors: Vec<f64> = arm_checks.iter().filter_map(|c| c.sponsor_ratio).collect();
        let avg_approval = mean(&approvals);
        let avg_qscore = mean(&qscores);
        let avg_age = mean(&ages);
        let avg_sponsor = mean(&sponsors);

        let j_scores = judge_scores_map
            .get(arm)
            .map(|v| mean(v))
            .unwrap_or(None);
        let j_win_rate = if judge_stats.queries_judged > 0 && !judge_stats.judges.is_empty() {
            let total_votes = judge_stats.queries_judged * judge_stats.judges.len();
            let wins = *judge_wins_map.get(arm).unwrap_or(&0);
            Some(round3(wins as f64 / total_votes as f64))
        } else {
            None
        };
        let _ = judge_q_map;

        let factual_composite = round3(
            (0.28 * video_exists_rate
                + 0.22 * meta_acc
                + 0.15 * tv_rate
                + 0.15 * mean(&ts_vals).unwrap_or(0.0)
                + 0.10 * avg_approval.unwrap_or(0.5)
                + 0.10 * (avg_qscore.unwrap_or(50.0) / 100.0))
                * 100.0,
        );

        let mut cat_buckets: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for qid in &active_qids {
            let Some(q) = q_by_id.get(qid) else {
                continue;
            };
            let qc: Vec<&RecFactualCheck> = arm_checks
                .iter()
                .copied()
                .filter(|c| &c.query_id == qid)
                .collect();
            if qc.is_empty() {
                continue;
            }
            let ex = qc.iter().filter(|c| c.exists).count() as f64 / qc.len() as f64;
            let tm = qc.iter().map(|c| c.title_match).sum::<f64>() / qc.len() as f64;
            let tv = qc.iter().filter(|c| c.verified_via_transcript).count() as f64
                / qc.len() as f64;
            let ap = {
                let v: Vec<f64> = qc.iter().filter_map(|c| c.approval_ratio).collect();
                mean(&v).unwrap_or(0.5)
            };
            let f_score = (0.35 * ex + 0.25 * tm + 0.20 * tv + 0.20 * ap) * 100.0;
            let combined = if let Some(jv) = arm_q_scores.get(&(arm.to_string(), qid.clone())) {
                let j_pct = mean(jv).unwrap_or(0.0) * 10.0;
                0.5 * f_score + 0.5 * j_pct
            } else {
                f_score
            };
            cat_buckets
                .entry(q.category.clone())
                .or_default()
                .push(combined);
        }
        let mut category_scores = BTreeMap::new();
        for (cat, vals) in cat_buckets {
            category_scores.insert(cat, round3(mean(&vals).unwrap_or(0.0)));
        }

        arm_metrics.push(ArmMetrics {
            arm: arm.to_string(),
            query_count: valid_q,
            rec_count,
            valid_json_rate: round3(valid_q as f64 / attempts as f64),
            video_exists_rate,
            hallucination_rate: round3(1.0 - video_exists_rate),
            title_match_avg: title_avg,
            channel_match_rate: round3(ch_rate),
            duration_accuracy_rate: round3(dur_acc),
            date_accuracy_rate: round3(date_acc),
            metadata_accuracy_rate: meta_acc,
            transcript_verified_rate: tv_rate,
            timestamp_validity_rate: round3(mean(&ts_vals).unwrap_or(0.0)),
            captions_rate,
            short_rate,
            avg_approval_ratio: avg_approval,
            avg_quality_score: avg_qscore,
            avg_age_days: avg_age,
            avg_sponsor_ratio: avg_sponsor,
            avg_judge_score: j_scores,
            judge_rank1_win_rate: j_win_rate,
            factual_composite,
            category_scores,
        });
    }

    let mut query_ids: Vec<String> = active_qids.into_iter().collect();
    query_ids.sort();

    let summary = CycleSummary {
        cycle_id: cycle_id.to_string(),
        timestamp_utc: Utc::now().to_rfc3339(),
        ytfind_commit: ytfind_commit.to_string(),
        model: model.to_string(),
        note: note.to_string(),
        query_ids,
        arms: arm_metrics,
        judge_stats,
    };

    fs::write(
        cycle_dir.join("factual_checks.json"),
        serde_json::to_string_pretty(&checks)?,
    )?;
    fs::write(
        cycle_dir.join("ground_truth.json"),
        serde_json::to_string_pretty(&gt_map)?,
    )?;
    fs::write(
        cycle_dir.join("summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )?;

    if record_history {
        let hpath = append_history(&summary)?;
        eprintln!("Recorded cycle '{cycle_id}' to global history: {}", hpath.display());
    }

    Ok(summary)
}
