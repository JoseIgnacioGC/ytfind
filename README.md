# ytfind-cli

Fast, cross-platform Rust CLI harness for YouTube discovery, metadata enrichment, and SponsorBlock-stripped transcript extraction—built for AI agents and terminal workflows.

## Benchmark

Three approaches evaluated on the same model (`Gemini Helium (High)`) across 6 stratified evergreen queries (one per category: recent topics, hands-on tutorials, long-form interviews, timeless science/humanities, multilingual discovery, and sponsor-heavy consumer reviews), validated with `ytbench validate`, re-verified post-hoc against YouTube oEmbed / Return YouTube Dislike / SponsorBlock, and scored blindly by two independent judges (`Gemini Neon (High)` and `Gemini Carbon (High)`, `100%` pairwise #1 agreement):

- **`websearch`** — natural model behavior with web search only
- **`yt-dlp + YTA`** — standalone skill invoking `yt-dlp` and `youtube-transcript-api` directly via `uv`
- **`ytfind-cli`** — this CLI (persistent warm daemon, disk TTL cache, Return YouTube Dislike with `archivedLikes` fallback, SponsorBlock scoring, dual-backend transcript fallback, and structured diagnostics)

### Token Usage & Efficiency

![Token Usage & Efficiency](bench/charts/cycle-02/token_usage.svg)

Averages per query (`n=6`, exact API token logs from agent transcripts):

| Arm | Input | Cache Read | Output | Total | Latency | Turns | Validation Attempts |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `websearch` | 67.6k | 694k | 8.9k | 771k | 312 s | 16.8 | 1.00 |
| `yt-dlp + YTA` | 71.5k | 528k | 12.1k | 612k | 165 s | 17.5 | 1.33 |
| **`ytfind-cli`** | **69.9k** | **484k** | **8.5k** | **562k** | **153 s** | **12.3** | **1.00** |

`ytfind-cli` cuts output tokens by **29.6%** and planner turns by **29.7%** compared to `yt-dlp + YTA`, and finishes **2.04x faster** with **27.0% fewer total tokens** than `websearch`.

### Factual Verification

![Factual Verification](bench/charts/cycle-02/factual_metrics.svg)

### Blind Judge Evaluation

![Blind Judge Evaluation](bench/charts/cycle-02/judge_scores.svg)

> Sample note: `cycle-02` is a paired pilot (`n=6`). During that window, YouTube's subtitle endpoint rate-limited both `yt-dlp + YTA` and `ytfind-cli` after the first two queries, capping verified transcripts at `33.3%` in both arms with `0` fabricated timestamps. Per-backend cooldown isolation and `yt_dlp_json3` fallback were added in `a5690a0`. Raw outputs, blind packets, and judge verdicts live in [`bench/cycles/cycle-02/`](bench/cycles/cycle-02/).

## Features

- **Parallel enrichment** with `yt-dlp`, **Return YouTube Dislike** (including `archivedLikes`/`rawLikes` fallback), and **SponsorBlock** sponsor-share penalties
- **Intent-aware ranking modes:** `--mode balanced | recent | evergreen | longform` with dynamic year calculation
- **Transcript pipeline:** `youtube-transcript-api` primary + `yt-dlp json3` fallback, automatic SponsorBlock stripping, deduplication, timestamp anchors, and character pagination
- **Warm background daemon + persistent disk cache:** keeps worker processes hot across calls, paces YouTube requests with a global semaphore (`max 2`) and jitter, and isolates cooldowns per backend
- **Structured `--json` envelope** with `ok | partial | error` status and actionable diagnostics
- **Synchronized Skill generation** (`ytfind-cli install-skill`)

## Requirements

- Rust toolchain (`cargo`) to install from source
- [`uv`](https://docs.astral.sh/uv/) (used to manage the isolated Python venv with `yt-dlp` and `youtube-transcript-api` automatically)

## Install

```sh
cargo install --git https://github.com/JoseIgnacioGC/ytfind-cli --force
ytfind-cli install-skill
ytfind-cli doctor --json
```

Tested on Windows and Linux (WSL2); macOS, Ubuntu, and Windows builds are checked in GitHub Actions CI.

## Usage

```sh
ytfind-cli search "fusion energy engineering bottlenecks" --limit 15 --enrich 4 --mode recent --json
ytfind-cli search "fourier transform intuition" --mode evergreen --json
ytfind-cli search "mathematician podcast automated proof" --mode longform --json
ytfind-cli inspect <id1> <id2> --comments 5 --json
ytfind-cli transcript <id1> <id2> --lang es,en --max-chars 12000 --json
ytfind-cli daemon status --json
ytfind-cli update-deps --json
```

## Reproducing Benchmarks

The benchmark validator, evaluator, history tracker, and SVG generator live in [`bench/`](bench/) as a standalone crate:

```sh
cargo install --path bench --force
ytbench validate <output.json> --expected-query <id> --expected-arm <arm>
ytbench prepare-blind bench/cycles/<cycle> --queries bench/queries.json
ytbench evaluate bench/cycles/<cycle> --cycle <cycle> --queries bench/queries.json --record-history
ytbench chart bench/cycles/<cycle>/summary.json --out bench/charts/<cycle> --include-history
ytbench history
```
