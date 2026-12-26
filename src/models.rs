use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};

#[derive(Parser, Debug)]
#[command(
    name = "ytfind-cli",
    version,
    about = "Fast YouTube research and transcript CLI harness for AI agents and humans"
)]
pub struct Cli {
    #[arg(long, global = true, default_value_t = false)]
    pub json: bool,

    #[arg(long, global = true, default_value_t = false)]
    pub no_daemon: bool,

    #[arg(long, global = true, default_value_t = 300)]
    pub ttl: u64,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(about = "Search YouTube videos and enrich top candidates with real metrics")]
    Search(SearchArgs),

    #[command(about = "Inspect full metadata, chapters, dislikes, and optional top comments")]
    Inspect(InspectArgs),

    #[command(about = "Fetch, sponsor-strip, deduplicate, and paginate transcripts in parallel")]
    Transcript(TranscriptArgs),

    #[command(about = "Manage the warm background Python worker daemon")]
    Daemon(DaemonArgs),

    #[command(about = "Generate and install the synchronized Antigravity SKILL.md")]
    InstallSkill(InstallSkillArgs),

    #[command(about = "Print the deterministic SKILL.md to stdout without writing to disk")]
    Skill,

    #[command(about = "Upgrade yt-dlp and youtube-transcript-api inside the managed uv venv")]
    UpdateDeps,

    #[command(about = "Verify binary, uv worker venv, dependency versions, and Skill sync")]
    Doctor,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    #[arg(help = "Search query for YouTube")]
    pub query: String,

    #[arg(long, default_value_t = 15, help = "Total search candidates to retrieve (1-30)")]
    pub limit: usize,

    #[arg(long, default_value_t = 8, help = "Top candidates to enrich with full metadata and dislikes")]
    pub enrich: usize,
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

#[derive(Args, Debug)]
pub struct InstallSkillArgs {
    #[arg(long, help = "Custom destination directory for SKILL.md")]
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
                "La extracción desde YouTube falló o llegó incompleta, posiblemente por un cambio reciente en la interfaz interna de YouTube ({detail})."
            ),
            agent_guidance: "Ejecuta 'ytfind update-deps' y reintenta una sola vez. Si el fallo persiste, realiza la búsqueda manualmente usando tus herramientas web o navegador como respaldo y comunica explícitamente al usuario que el CLI local 'ytfind' falló al consultar YouTube.".to_string(),
            user_notice: "La herramienta local ytfind no pudo obtener datos completos desde YouTube (posible cambio reciente en YouTube); se recomienda actualizar dependencias con 'ytfind update-deps'.".to_string(),
        }
    }

    pub fn youtube_rate_limited(detail: &str) -> Self {
        Self {
            component: "yt_dlp".to_string(),
            code: "YOUTUBE_RATE_LIMITED".to_string(),
            severity: Severity::Error,
            summary: format!(
                "YouTube limitó temporalmente las solicitudes o solicitó verificación anti-bot desde esta IP ({detail})."
            ),
            agent_guidance: "No reintentes en bucle contra ytfind. Aprovecha los resultados parciales disponibles o complementa con tu herramienta de búsqueda web, e informa claramente al usuario que YouTube aplicó un límite temporal de peticiones al CLI local.".to_string(),
            user_notice: "YouTube limitó temporalmente las consultas automáticas desde esta IP; los resultados pueden estar incompletos.".to_string(),
        }
    }

    pub fn transcript_not_available(video_id: &str) -> Self {
        Self {
            component: "transcript".to_string(),
            code: "TRANSCRIPT_NOT_AVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("El video '{video_id}' no expone subtítulos manuales ni automáticos."),
            agent_guidance: "Esto es normal en algunos videos y no implica un fallo de ytfind. Evalúa el video por sus capítulos y descripción o pasa al siguiente candidato.".to_string(),
            user_notice: format!("El video {video_id} no cuenta con subtítulos disponibles para verificación textual."),
        }
    }

    pub fn transcript_backend_failed(video_id: &str, detail: &str) -> Self {
        Self {
            component: "transcript".to_string(),
            code: "TRANSCRIPT_BACKEND_FAILED".to_string(),
            severity: Severity::Warning,
            summary: format!(
                "Tanto youtube-transcript-api como el respaldo json3 de yt-dlp fallaron al obtener la transcripción de '{video_id}' ({detail})."
            ),
            agent_guidance: "Usa los capítulos, la descripción y 'ytfind inspect --comments 5' para evaluar este video, o verifica el guion manualmente si es imprescindible; avisa al usuario que la extracción automática de transcripción en ytfind falló para este video.".to_string(),
            user_notice: format!("No se pudo extraer la transcripción automática de {video_id} mediante ytfind."),
        }
    }

    pub fn video_unavailable(video_id: &str) -> Self {
        Self {
            component: "yt_dlp".to_string(),
            code: "VIDEO_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("El video '{video_id}' es privado, fue eliminado o no está disponible."),
            agent_guidance: "Descarta este ID y continúa con el resto de candidatos válidos.".to_string(),
            user_notice: format!("El video {video_id} no está disponible en YouTube."),
        }
    }

    pub fn ryd_unavailable(detail: &str) -> Self {
        Self {
            component: "ryd".to_string(),
            code: "RYD_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("Return YouTube Dislike no respondió a tiempo ({detail})."),
            agent_guidance: "Continúa normalmente sin abortar la búsqueda; pondera los videos usando fecha, capítulos, relación likes/vistas y transcripción.".to_string(),
            user_notice: "No se pudieron consultar los dislikes estimados (Return YouTube Dislike no respondió temporalmente).".to_string(),
        }
    }

    pub fn sponsorblock_unavailable(detail: &str) -> Self {
        Self {
            component: "sponsorblock".to_string(),
            code: "SPONSORBLOCK_UNAVAILABLE".to_string(),
            severity: Severity::Warning,
            summary: format!("SponsorBlock no estuvo disponible para filtrar segmentos patrocinados ({detail})."),
            agent_guidance: "Usa las transcripciones devueltas ignorando manualmente cualquier mención patrocinada evidente; no hace falta reintentar.".to_string(),
            user_notice: "Las transcripciones se entregaron sin recorte automático de SponsorBlock por indisponibilidad temporal del servicio.".to_string(),
        }
    }

    pub fn daemon_fallback(detail: &str) -> Self {
        Self {
            component: "daemon".to_string(),
            code: "DAEMON_FALLBACK".to_string(),
            severity: Severity::Warning,
            summary: format!("No se pudo usar el worker persistente ({detail}); se ejecutó en modo directo."),
            agent_guidance: "No requiere acción correctiva; los datos se obtuvieron por la vía directa.".to_string(),
            user_notice: "El proceso caliente en segundo plano no respondió, pero la consulta se completó en modo directo.".to_string(),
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
    pub url: String,
    pub title: String,
    pub channel: String,
    pub channel_follower_count: Option<u64>,
    pub upload_date: Option<String>,
    pub duration_s: Option<u64>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub dislike_count: Option<u64>,
    pub approval_ratio: Option<f64>,
    pub like_view_ratio: Option<f64>,
    pub quality_score: f64,
    pub language: Option<String>,
    pub has_manual_subs: bool,
    pub has_auto_subs: bool,
    pub chapters_count: usize,
    pub chapters: Vec<Chapter>,
    pub top_comments: Vec<TopComment>,
    pub description_snippet: String,
    pub enriched: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RydStats {
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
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
pub struct UpdateDepsOutput {
    pub updated: bool,
    pub versions: serde_json::Value,
    pub daemon_restarted: bool,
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
