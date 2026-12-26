# YouTube Curation Workflow (`yt-dlp` + `youtube-transcript-api`)

Use `uv` directly with `yt-dlp` and `youtube-transcript-api`. Do NOT call `ytfind-cli`.

## Protocol

1. **Broad Search:** Search YouTube via `uvx yt-dlp` (or `uv run --with yt-dlp python -c "..."`) using `ytsearch15:<query>` with `extract_flat="in_playlist"` to inspect candidate IDs, titles, channels, durations, and view counts.
2. **Metadata Enrichment:** For promising candidates (6-8 videos), run `yt-dlp --dump-json --skip-download <url>` to check `upload_date`, `duration`, `view_count`, `like_count`, `chapters`, `subtitles`, `automatic_captions`, and `description`.
3. **Pre-selection (Top 3):** Filter out Shorts (unless requested), low like/view ratios, clickbait, and stale videos when the query asks for recent or current content. Ensure diverse channels/perspectives across the 3 picks.
4. **Transcript Verification:** Fetch captions for the 3 finalists using `uv run --with youtube-transcript-api python -c "..."` (`YouTubeTranscriptApi().list(id)` preferring manual captions in requested languages, then auto captions). Skim for actual depth, ignore obvious sponsor reads, and extract concrete claims with exact timestamps (`MM:SS` or `HH:MM:SS`).
5. **Output & Self-Validation:** Write the JSON output conforming to schema `1.0` and run `ytbench validate <output_file> --expected-query <query_id> --expected-arm skill-duo` until it exits `0`.
