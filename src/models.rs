use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};

#[derive(Parser, Debug)]
#[command(
    name = "ytfind",
    version,
    about = "Fast YouTube research and transcript CLI harness for AI agents and humans"
)]
pub struct Cli {
    #[arg(long, global = true, default_value_t = false)]
    pub json: bool,

    #[arg(long, global = true, default_value_t = false)]
    pub pretty: bool,

    #[arg(long, global = true, default_value_t = false)]
    pub compact: bool,

    #[arg(long, global = true, default_value_t = false)]
    pub no_daemon: bool,

    #[arg(long, global = true, default_value_t = 300)]
    pub ttl: u64,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(about = "Search YouTube with one or more queries, dedupe, and enrich top candidates")]
    Search(SearchArgs),

    #[command(about = "One-shot search, dedupe, enrich, and smart-sampled transcript verification")]
    Research(ResearchArgs),

    #[command(about = "Inspect full metadata, chapters, dislikes, and optional top comments")]
    Inspect(InspectArgs),

    #[command(about = "Fetch, sponsor-strip, deduplicate, and sample or paginate transcripts")]
    Transcript(TranscriptArgs),

    #[command(about = "Manage the warm background Python worker daemon")]
    Daemon(DaemonArgs),

    #[command(about = "Install SKILL.md for a specific agent harness or custom --path")]
    InstallSkill(InstallSkillArgs),

    #[command(about = "Print the deterministic SKILL.md to stdout without writing to disk")]
    Skill,

    #[command(about = "Update ytfind binary, yt-dlp, youtube-transcript-api, and installed skills")]
    Update(UpdateArgs),

    #[command(about = "Verify binary, uv worker venv, dependency versions, and Skill sync")]
    Doctor(DoctorArgs),
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RankingMode {
    #[default]
    Balanced,
    Recent,
    Evergreen,
    Longform,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    #[arg(required = true, help = "One or more YouTube search queries")]
    pub queries: Vec<String>,

    #[arg(long, default_value_t = 12, help = "Candidates to retrieve per query (1-30)")]
    pub limit: usize,

    #[arg(long, default_value_t = 4, help = "Top deduplicated candidates to enrich")]
    pub enrich: usize,

    #[arg(long, value_enum, default_value_t = RankingMode::Balanced, help = "Scoring profile: balanced, recent, evergreen, or longform")]
    pub mode: RankingMode,
}

#[derive(Args, Debug)]
pub struct ResearchArgs {
    #[arg(required = true, help = "One or more YouTube search queries")]
    pub queries: Vec<String>,

    #[arg(long, default_value_t = 10, help = "Candidates to retrieve per query (1-25)")]
    pub limit: usize,

    #[arg(long, default_value_t = 4, help = "Top deduplicated candidates to enrich")]
    pub enrich: usize,

    #[arg(long, default_value_t = 3, help = "Finalists to verify with transcripts")]
    pub top: usize,

    #[arg(long, value_enum, default_value_t = RankingMode::Balanced, help = "Scoring profile: balanced, recent, evergreen, or longform")]
    pub mode: RankingMode,

    #[arg(long, default_value = "es,en", help = "Comma-separated preferred language codes")]
    pub lang: String,

    #[arg(long, default_value_t = 3600, help = "Smart-sampled transcript chars per finalist")]
    pub sample_chars: usize,

    #[arg(long, help = "Optional comma-separated keywords to prioritize mid-video excerpts")]
    pub keywords: Option<String>,
}

#[derive(Args, Debug)]
pub struct InspectArgs {
    #[arg(required = true, help = "One or more YouTube video IDs or URLs")]
    pub ids: Vec<String>,

    #[arg(long, default_value_t = 0, help = "Optional number of top comments to fetch per video (0-20)")]
    pub comments: usize,
}

#[derive(Args, Debug)]
pub struct TranscriptArgs {
    #[arg(required = true, help = "One or more YouTube video IDs or URLs")]
    pub ids: Vec<String>,

    #[arg(long, default_value = "es,en", help = "Comma-separated preferred language codes")]
    pub lang: String,

    #[arg(long, default_value_t = false, help = "Keep SponsorBlock sponsor/selfpromo segments instead of stripping")]
    pub keep_sponsors: bool,

    #[arg(long, default_value_t = 0, help = "Character offset for pagination")]
    pub offset: usize,

    #[arg(long, default_value_t = 12000, help = "Maximum characters to return per video")]
    pub max_chars: usize,

    #[arg(long, help = "Smart head/middle/tail sampling budget (overrides offset/max-chars)")]
    pub sample_chars: Option<usize>,

    #[arg(long, help = "Optional comma-separated keywords to prioritize mid-video excerpts")]
    pub keywords: Option<String>,
}

#[derive(Args, Debug)]
pub struct DaemonArgs {
    #[command(subcommand)]
    pub action: DaemonAction,
}

#[derive(Subcommand, Debug)]
pub enum DaemonAction {
    #[command(about = "Show current warm worker daemon status")]
    Status,

    #[command(about = "Stop the running warm worker daemon cleanly")]
    Stop,

    #[command(about = "Start or ping the warm worker daemon")]
    Warm,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillTarget {
    Agents,
    Antigravity,
    Claude,
    Codex,
    Opencode,
}

#[derive(Args, Debug)]
pub struct InstallSkillArgs {
    #[arg(value_enum, help = "Target harness: agents, antigravity, claude, codex, or opencode")]
    pub target: Option<SkillTarget>,

    #[arg(long, help = "Custom destination directory or file path for SKILL.md")]
    pub path: Option<String>,
}

#[derive(Args, Debug)]
pub struct UpdateArgs {
    #[arg(long, default_value_t = false, help = "Only upgrade yt-dlp and youtube-transcript-api without updating the binary")]
    pub deps_only: bool,
}

#[derive(Args, Debug)]
pub struct DoctorArgs {
    #[arg(long, value_enum, help = "Check SKILL.md sync for a specific harness")]
    pub target: Option<SkillTarget>,

    #[arg(long, help = "Check SKILL.md sync at a custom directory or file path")]
    pub path: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Partial,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Diagnostic {
    pub component: String,
    pub code: String,
    pub severity: Severity,
    pub summary: String,
    pub agent_guidance: String,
    pub user_notice: String,
}

impl Diagnostic {
    pub fn youtube_extraction_failed(detail: &str) -> Self {
        Self {
            component: "yt_dlp".to_string(),
            code: "YOUTUBE_EXTRACTION_FAILED".to_string(),
            severity: Severity::Error,
            summary: format!(
                "YouTube extraction failed or returned incomplete data, possibly due to a recent change in YouTube's internal interface ({detail})."
            ),
            agent_guidance: "Run 'ytfind update' and retry once. If the failure persists, fall back to web search or browser tools and explicitly tell the user that the local 'ytfind' CLI failed while querying YouTube.".to_string(),
            user_notice: "The local ytfind tool could not retrieve complete data from YouTube (possible recent YouTube change); consider running 'ytfind update'.".to_string(),
        }
    }

    pub fn youtube_rate_limited(detail: &str) -> Self {
        Self {
            component: "yt_dlp".to_string(),
            code: "YOUTUBE_RATE_LIMITED".to_string(),
            severity: Severity::Error,
            summary: format!(
                "YouTube temporarily rate-limited requests or triggered an anti-bot check from this IP ({detail})."
            ),
            agent_guidance: "Do not retry ytfind in a loop. Use any partial results available or complement with web search, and clearly inform the user that YouTube temporarily rate-limited the local CLI.".to_string(),
            user_notice: "YouTube temporarily rate-limited automated queries from this IP; results may be incomplete.".to_string(),
        }
    }

    pub fn transcript_not_available(video_id: &str) -> Self {
        Self {
            component: "transcript".to_string(),
            code: "TRANSCRIPT_NOT_AVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("Video '{video_id}' exposes neither manual nor auto-generated captions."),
            agent_guidance: "This is normal for some videos and does not indicate a ytfind failure. Evaluate the video using its chapters and description or move to the next candidate.".to_string(),
            user_notice: format!("Video {video_id} has no captions available for transcript verification."),
        }
    }

    pub fn transcript_backend_failed(video_id: &str, detail: &str) -> Self {
        Self {
            component: "transcript".to_string(),
            code: "TRANSCRIPT_BACKEND_FAILED".to_string(),
            severity: Severity::Warning,
            summary: format!(
                "Both youtube-transcript-api and yt-dlp json3 fallback failed to fetch the transcript for '{video_id}' ({detail})."
            ),
            agent_guidance: "Use chapters, description, and 'ytfind inspect --comments 5' to evaluate this video, or check it manually if essential; inform the user that automatic transcript extraction failed for this video.".to_string(),
            user_notice: format!("Could not automatically extract the transcript for {video_id} via ytfind."),
        }
    }

    pub fn video_unavailable(video_id: &str) -> Self {
        Self {
            component: "yt_dlp".to_string(),
            code: "VIDEO_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("Video '{video_id}' is private, deleted, or otherwise unavailable."),
            agent_guidance: "Discard this ID and continue with the remaining valid candidates.".to_string(),
            user_notice: format!("Video {video_id} is unavailable on YouTube."),
        }
    }

    pub fn ryd_unavailable(detail: &str) -> Self {
        Self {
            component: "ryd".to_string(),
            code: "RYD_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("Return YouTube Dislike did not respond in time ({detail})."),
            agent_guidance: "Continue normally without aborting the search; evaluate videos using upload date, chapters, like/view ratio, and transcript.".to_string(),
            user_notice: "Estimated dislike counts could not be fetched (Return YouTube Dislike is temporarily unavailable).".to_string(),
        }
    }

    pub fn sponsorblock_unavailable(detail: &str) -> Self {
        Self {
            component: "sponsorblock".to_string(),
            code: "SPONSORBLOCK_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("SponsorBlock was unavailable to filter sponsored segments ({detail})."),
            agent_guidance: "Use the returned transcripts while manually ignoring obvious sponsor reads; no retry needed.".to_string(),
            user_notice: "Transcripts were returned without automatic SponsorBlock trimming due to temporary service unavailability.".to_string(),
        }
    }

    pub fn daemon_fallback(detail: &str) -> Self {
        Self {
            component: "daemon".to_string(),
            code: "DAEMON_FALLBACK".to_string(),
            severity: Severity::Warning,
            summary: format!("Could not use the persistent worker daemon ({detail}); fell back to one-shot mode."),
            agent_guidance: "No corrective action required; data was retrieved via one-shot execution.".to_string(),
            user_notice: "The warm background worker did not respond, so the query completed in direct mode.".to_string(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Meta {
    pub version: String,
    pub daemon_warm: bool,
    pub elapsed_ms: u128,
    pub cores_available: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Envelope<T> {
    pub status: Status,
    pub data: T,
    pub diagnostics: Vec<Diagnostic>,
    pub meta: Meta,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Chapter {
    pub title: String,
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TopComment {
    pub author: String,
    pub text: String,
    pub like_count: i64,
    pub is_pinned: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawVideoEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub channel_follower_count: Option<u64>,
    pub upload_date: Option<String>,
    pub duration_s: Option<u64>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub comment_count: Option<u64>,
    pub language: Option<String>,
    pub live_status: Option<String>,
    pub description_snippet: String,
    pub chapters: Vec<Chapter>,
    pub top_comments: Vec<TopComment>,
    pub has_manual_subs: bool,
    pub has_auto_subs: bool,
    pub enriched: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct VideoCandidate {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub title: String,
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_follower_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub like_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dislike_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub like_view_ratio: Option<f64>,
    pub sponsor_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sponsor_ratio: Option<f64>,
    pub quality_score: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub has_manual_subs: bool,
    pub has_auto_subs: bool,
    pub chapters_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<Chapter>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top_comments: Vec<TopComment>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description_snippet: String,
    pub enriched: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CompactVideo {
    pub id: String,
    pub title: String,
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sponsor_ratio: Option<f64>,
    pub quality_score: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<String>,
    pub enriched: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ResearchFinalist {
    pub id: String,
    pub title: String,
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sponsor_ratio: Option<f64>,
    pub quality_score: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<String>,
    pub transcript_ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub transcript_text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RydStats {
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
    pub view_count: Option<u64>,
    pub rating: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SponsorSegment {
    pub start: f64,
    pub end: f64,
    pub category: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TranscriptSegment {
    pub start: f64,
    pub duration: f64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RawTranscriptItem {
    pub id: String,
    pub ok: bool,
    pub source: String,
    pub language: Option<String>,
    pub is_generated: Option<bool>,
    pub segments: Vec<TranscriptSegment>,
    pub error_kind: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ProcessedTranscript {
    pub id: String,
    pub url: String,
    pub ok: bool,
    pub source: String,
    pub language: Option<String>,
    pub is_generated: Option<bool>,
    pub sponsors_stripped_count: usize,
    pub sponsors_stripped_seconds: f64,
    pub offset: usize,
    pub returned_chars: usize,
    pub total_chars: usize,
    pub next_offset: Option<usize>,
    pub truncated: bool,
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WorkerItemError {
    pub id: String,
    pub kind: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WorkerSearchResponse {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub error_message: Option<String>,
    pub videos: Vec<RawVideoEntry>,
    pub item_errors: Vec<WorkerItemError>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WorkerInspectResponse {
    pub ok: bool,
    pub videos: Vec<RawVideoEntry>,
    pub item_errors: Vec<WorkerItemError>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WorkerTranscriptResponse {
    pub items: Vec<RawTranscriptItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SearchOutput {
    pub query: String,
    pub total_found: usize,
    pub enriched_count: usize,
    pub videos: Vec<VideoCandidate>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CompactSearchOutput {
    pub query: String,
    pub total_found: usize,
    pub enriched_count: usize,
    pub videos: Vec<CompactVideo>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ResearchOutput {
    pub queries: Vec<String>,
    pub total_unique: usize,
    pub enriched_count: usize,
    pub finalists: Vec<ResearchFinalist>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternates: Vec<CompactVideo>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct InspectOutput {
    pub videos: Vec<VideoCandidate>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TranscriptOutput {
    pub transcripts: Vec<ProcessedTranscript>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DaemonStatusOutput {
    pub running: bool,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub uptime_s: Option<f64>,
    pub idle_s: Option<f64>,
    pub ttl_s: Option<f64>,
    pub cache_entries: Option<usize>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SkillInstallOutput {
    pub path: String,
    pub version: String,
    pub bytes_written: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UpdateOutput {
    pub binary_updated: bool,
    pub previous_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    pub deps_updated: bool,
    pub versions: serde_json::Value,
    pub skills_synced: Vec<String>,
    pub daemon_stopped: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DoctorOutput {
    pub binary_version: String,
    pub worker_venv_ready: bool,
    pub worker_versions: serde_json::Value,
    pub daemon_running: bool,
    pub skill_path: String,
    pub skill_installed: bool,
    pub skill_version: Option<String>,
    pub skill_in_sync: bool,
    pub ryd_reachable: bool,
    pub sponsorblock_reachable: bool,
}
