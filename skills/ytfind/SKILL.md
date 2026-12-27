---
name: ytfind
description: >-
  Search, filter, and verify YouTube videos using `ytfind` with real metrics,
  Return YouTube Dislike, SponsorBlock, and smart-sampled transcripts. Activate
  whenever the user asks to find, compare, recommend, or analyze YouTube videos.
---
<!-- ytfind-skill-version: 0.1.0 -->

# `ytfind` v0.1.0

Always pass `--json` (compact single-line by default; add `--pretty` only for humans).

## Fast Workflow (1–2 calls total)

1. **Default one-shot:**
   ```sh
   ytfind research "query 1" "query 2" --mode <balanced|recent|evergreen|longform> --top 3 --sample-chars 3200 --json
   ```
   Use `--mode recent` for current topics, `evergreen` for fundamentals/classics, `longform` for podcasts/interviews, or `balanced` otherwise. Pass optional `--keywords "k1,k2"` to pull matching mid-video windows.
2. **Only if needed:**
   - Extra candidates / deduped search: `ytfind search "q1" "q2" --compact --json`
   - Specific IDs / comments: `ytfind inspect <id1> <id2> --comments 5 --json`
   - Extra transcript sampling: `ytfind transcript <id1> <id2> --lang es,en --sample-chars 3600 --json`
3. **Answer format:** Pick 1 primary video + 2 concise alternatives with exact title, channel, duration, date, `https://www.youtube.com/watch?v=<id>`, and 2–3 concrete timestamped points from verified transcripts. Never invent timestamps if `transcript_ok: false`.

## JSON Shape

- `research`: `status, data.finalists[].{id,title,channel,upload_date,duration_s,approval_ratio,sponsor_ratio,quality_score,chapters,transcript_ok,language,transcript_text}, data.alternates[]`
- `search`: `status, data.videos[].{id,title,channel,upload_date,duration_s,view_count,approval_ratio,sponsor_ratio,quality_score,enriched}`
- `transcript`: `status, data.transcripts[].{id,ok,language,sponsors_stripped_seconds,returned_chars,total_chars,text}`
- `diagnostics[]`: `{code,summary,agent_guidance,user_notice}`

## Errors

- `status: "partial"`: proceed using returned data; ignore missing subtitles or unavailable RYD/SponsorBlock.
- `YOUTUBE_EXTRACTION_FAILED`: run `ytfind update-deps` once, then fall back to web search and tell the user `ytfind` failed.
- `YOUTUBE_RATE_LIMITED`: do not retry in a loop; report the rate limit and use returned partial metadata/web search.

## Reference

### Global Flags

| Flag | Default | Purpose |
| :--- | :--- | :--- |
| `--json` | `false` | Structured JSON envelope output (always pass for agent calls) |
| `--pretty` | `false` | - |
| `--compact` | `false` | - |
| `--no-daemon` | `false` | Bypass warm background worker and execute one-shot |
| `--ttl` | `300` | Background worker idle shutdown TTL in seconds |

### Subcommands

| Subcommand | Arguments & Flags | Description |
| :--- | :--- | :--- |
| `ytfind search` | `<queries>` `--limit 12` `--enrich 4` `--mode balanced` | Search YouTube with one or more queries, dedupe, and enrich top candidates |
| `ytfind research` | `<queries>` `--limit 10` `--enrich 4` `--top 3` `--mode balanced` `--lang es,en` `--sample-chars 3600` `--keywords` | One-shot search, dedupe, enrich, and smart-sampled transcript verification |
| `ytfind inspect` | `<ids>` `--comments 0` | Inspect full metadata, chapters, dislikes, and optional top comments |
| `ytfind transcript` | `<ids>` `--lang es,en` `--keep-sponsors` `--offset 0` `--max-chars 12000` `--sample-chars` `--keywords` | Fetch, sponsor-strip, deduplicate, and sample or paginate transcripts |
