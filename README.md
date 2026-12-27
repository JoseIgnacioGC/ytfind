# ytfind

A Rust CLI + skill that helps find better YouTube videos using fewer tokens.

## About

`ytfind` is a terminal tool and a [skill](skills/ytfind/SKILL.md) built on top of [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) and [`youtube-transcript-api`](https://github.com/jdepoix/youtube-transcript-api). It parses their output into a clean, agent-friendly format so videos can be searched, compared, and verified reliably. Both libraries were chosen because they are very actively maintained.

## Install

Requires [`uv`](https://docs.astral.sh/uv/) (used to manage `yt-dlp` and `youtube-transcript-api` in an isolated folder without touching your system Python).

**macOS (Apple Silicon):**

```sh
curl -fsSL https://github.com/JoseIgnacioGC/ytfind/releases/latest/download/ytfind-macos-arm64.tar.gz | tar -xz -C ~/.local/bin
```

**Linux (x86_64):**

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/JoseIgnacioGC/ytfind/releases/latest/download/ytfind-linux-x86_64.tar.gz | tar -xz -C ~/.local/bin
```

**Windows (PowerShell):**

```powershell
irm https://github.com/JoseIgnacioGC/ytfind/releases/latest/download/ytfind-windows-x86_64.zip -OutFile ytfind.zip
Expand-Archive ytfind.zip -DestinationPath "$env:USERPROFILE\.local\bin" -Force
```

*(Also available: `ytfind-macos-x86_64.tar.gz` and `ytfind-linux-aarch64.tar.gz` on the [Releases](https://github.com/JoseIgnacioGC/ytfind/releases) page, or build from source with `cargo install --git https://github.com/JoseIgnacioGC/ytfind --force`.)*

Install the skill:

```sh
ytfind install-skill <agents|antigravity|claude|codex|opencode>
ytfind doctor --json
```

Quick start:

```sh
ytfind research "fusion energy bottlenecks" --mode recent --json
ytfind search "fourier transform intuition" --mode evergreen --json
ytfind transcript <id1> <id2> --lang es,en --sample-chars 3600 --json
```

## Benchmark

Three approaches tested on the same model across six different searches covering recent topics, tutorials, long interviews, timeless science, non-English videos, and product reviews:

- **`websearch`** — natural model behavior with web search only
- **`yt-dlp + YTA`** — a skill using `yt-dlp` and `youtube-transcript-api` directly
- **`ytfind`** — this CLI + skill, which combines tools like `yt-dlp`, SponsorBlock, `youtube-transcript-api`, and more

### Token Usage & Efficiency

![Token Usage & Efficiency](bench/charts/cycle-03/token_usage.svg)

### Accuracy Checks

![Accuracy Checks](bench/charts/cycle-02/accuracy_checks.svg)

### Blind AI Judge Evaluation

![Blind AI Judge Evaluation](bench/charts/cycle-02/judge_scores.svg)

Two independent AI models scored all three sets of results side by side without knowing which tool produced each one. Each search was graded from 0 to 10 on relevance, evidence, variety, and avoiding clickbait, and the win rate shows how often each approach ranked first.

## Features

- **Parallel enrichment** with `yt-dlp`, **Return YouTube Dislike** (including `archivedLikes`/`rawLikes` fallback), and **SponsorBlock** sponsor-share penalties
- **Intent-aware ranking modes:** `--mode balanced | recent | evergreen | longform` with dynamic year calculation
- **Transcript pipeline:** `youtube-transcript-api` primary + `yt-dlp json3` fallback, automatic SponsorBlock stripping, deduplication, smart sampling, and timestamp anchors
- **Warm background daemon + persistent disk cache:** keeps worker processes hot across calls, paces YouTube requests, and isolates cooldowns per backend
- **Compact single-line `--json`** output (`--compact` / `--pretty`) and structured diagnostics
- **Synchronized Skill generation** (`ytfind install-skill`)

## Usage

```sh
ytfind search "fusion energy engineering bottlenecks" --limit 15 --enrich 4 --mode recent --json
ytfind research "rust cli tutorial" "clap rust" --mode evergreen --top 3 --json
ytfind inspect <id1> <id2> --comments 5 --json
ytfind transcript <id1> <id2> --lang es,en --sample-chars 3600 --json
ytfind daemon status --json
ytfind update-deps --json
```

## License

[MIT](LICENSE)
