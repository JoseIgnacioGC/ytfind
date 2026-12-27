# ytfind-cli

A Rust CLI harness that helps AI agents find better videos on YouTube.

## About

`ytfind-cli` is a terminal tool and a skill built on top of [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) and [`youtube-transcript-api`](https://github.com/jdepoix/youtube-transcript-api). It parses their output into a clean, agent-friendly format so AI agents can search, compare, and verify videos reliably. Both libraries were chosen because they are very actively maintained.

## Benchmark

Three approaches tested on the same model across six different searches covering recent topics, tutorials, long interviews, timeless science, non-English videos, and product reviews:

- **`websearch`** — natural model behavior with web search only
- **`yt-dlp + YTA`** — a skill using `yt-dlp` and `youtube-transcript-api` directly
- **`ytfind-cli`** — this CLI, which combines tools like `yt-dlp`, SponsorBlock, `youtube-transcript-api`, and more

### Token Usage & Efficiency

![Token Usage & Efficiency](bench/charts/cycle-02/token_usage.svg)

### Factual Verification

![Factual Verification](bench/charts/cycle-02/factual_metrics.svg)

### Blind Judge Evaluation

![Blind Judge Evaluation](bench/charts/cycle-02/judge_scores.svg)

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

## License

[MIT](LICENSE)
