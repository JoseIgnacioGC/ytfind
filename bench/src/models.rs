use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ARMS: [&str; 3] = ["baseline", "skill-duo", "ytfind-cli"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryEntry {
    pub id: String,
    pub category: String,
    pub pilot: bool,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceItem {
    pub claim: String,
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation {
    pub rank: u8,
    pub video_id: String,
    pub url: String,
    pub title: String,
    pub channel: String,
    pub upload_date: Option<String>,
    pub duration_s: Option<u64>,
    pub level: String,
    pub style: String,
    pub verified_via_transcript: bool,
    pub evidence: Vec<EvidenceItem>,
    pub why_pick: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkResponse {
    pub schema_version: String,
    pub query_id: String,
    pub arm: String,
    pub recommendations: Vec<Recommendation>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResult {
    pub valid: bool,
    pub file: String,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundTruthVideo {
    pub id: String,
    pub exists: bool,
    pub title: String,
    pub channel: String,
    pub upload_date: Option<String>,
    pub duration_s: Option<u64>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub dislike_count: Option<u64>,
    pub approval_ratio: Option<f64>,
    pub quality_score: Option<f64>,
    pub has_manual_subs: bool,
    pub has_auto_subs: bool,
    pub sponsor_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecFactualCheck {
    pub query_id: String,
    pub category: String,
    pub arm: String,
    pub rank: u8,
    pub video_id: String,
    pub exists: bool,
    pub title_match: f64,
    pub channel_match: bool,
    pub duration_ok: Option<bool>,
    pub date_ok: Option<bool>,
    pub verified_via_transcript: bool,
    pub has_captions: bool,
    pub timestamp_valid_ratio: Option<f64>,
    pub approval_ratio: Option<f64>,
    pub quality_score: Option<f64>,
    pub age_days: Option<i64>,
    pub view_count: Option<u64>,
    pub sponsor_ratio: Option<f64>,
    pub is_short: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmMetrics {
    pub arm: String,
    pub query_count: usize,
    pub rec_count: usize,
    pub valid_json_rate: f64,
    pub video_exists_rate: f64,
    pub hallucination_rate: f64,
    pub title_match_avg: f64,
    pub channel_match_rate: f64,
    pub duration_accuracy_rate: f64,
    pub date_accuracy_rate: f64,
    pub metadata_accuracy_rate: f64,
    pub transcript_verified_rate: f64,
    pub timestamp_validity_rate: f64,
    pub captions_rate: f64,
    pub short_rate: f64,
    pub avg_approval_ratio: Option<f64>,
    pub avg_quality_score: Option<f64>,
    pub avg_age_days: Option<f64>,
    pub avg_sponsor_ratio: Option<f64>,
    pub avg_judge_score: Option<f64>,
    pub judge_rank1_win_rate: Option<f64>,
    pub factual_composite: f64,
    pub category_scores: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JudgeCandidateScore {
    pub label: String,
    pub relevance: f64,
    pub depth_evidence: f64,
    pub diversity: f64,
    pub anti_clickbait: f64,
    pub overall: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JudgeVerdict {
    pub query_id: String,
    pub winner_label: String,
    pub scores: Vec<JudgeCandidateScore>,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JudgeStats {
    pub judges: Vec<String>,
    pub queries_judged: usize,
    pub pairwise_winner_agreement: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CycleSummary {
    pub cycle_id: String,
    pub timestamp_utc: String,
    pub ytfind_commit: String,
    pub model: String,
    pub note: String,
    pub query_ids: Vec<String>,
    pub arms: Vec<ArmMetrics>,
    pub judge_stats: JudgeStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlindEntry {
    pub label: String,
    pub response: BenchmarkResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlindPacket {
    pub query_id: String,
    pub category: String,
    pub prompt: String,
    pub candidates: Vec<BlindEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlindMapping {
    pub query_id: String,
    pub label_to_arm: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmTokenMetrics {
    pub arm: String,
    pub input_tokens: f64,
    pub cache_read_tokens: f64,
    pub output_tokens: f64,
    pub total_tokens: f64,
    pub latency_s: f64,
    pub planner_turns: f64,
    pub tool_calls: f64,
    #[serde(default)]
    pub multi_input_tokens: Option<f64>,
    #[serde(default)]
    pub multi_cache_read_tokens: Option<f64>,
    #[serde(default)]
    pub multi_output_tokens: Option<f64>,
    #[serde(default)]
    pub multi_total_tokens: Option<f64>,
    #[serde(default)]
    pub multi_latency_s: Option<f64>,
    #[serde(default)]
    pub multi_planner_turns: Option<f64>,
}
