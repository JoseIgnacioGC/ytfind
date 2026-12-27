from __future__ import annotations

import argparse
from collections.abc import Callable, Mapping
from concurrent.futures import ThreadPoolExecutor, as_completed
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.metadata
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import threading
import time
from typing import Generic, Protocol, TypedDict, TypeGuard, TypeVar, cast
import urllib.parse
import urllib.request

if sys.platform == "win32":
    _CREATE_NO_WINDOW: int = int(getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000))
    _ORIG_POPEN_INIT: Callable[..., None] = subprocess.Popen.__init__

    def _silent_popen_init(
        self: subprocess.Popen[bytes] | subprocess.Popen[str],
        *args: object,
        **kwargs: object,
    ) -> None:
        raw_flags = kwargs.get("creationflags", 0)
        flags = raw_flags if isinstance(raw_flags, int) else 0
        kwargs["creationflags"] = flags | _CREATE_NO_WINDOW
        _ORIG_POPEN_INIT(self, *args, **kwargs)

    subprocess.Popen.__init__ = _silent_popen_init

import yt_dlp
from youtube_transcript_api import YouTubeTranscriptApi


CACHE_TTL_SECONDS: float = 600.0
DISK_CACHE_PATH: Path = Path(__file__).resolve().parent / "cache.json"
_YT_SEM: threading.Semaphore = threading.Semaphore(2)
_PACE_LOCK: threading.Lock = threading.Lock()
_LAST_YT_TS: list[float] = [0.0]
_YTDLP_COOLDOWN_UNTIL: list[float] = [0.0]
_YTA_COOLDOWN_UNTIL: list[float] = [0.0]
_CACHE_SAVE_LOCK: threading.Lock = threading.Lock()


def _pace_youtube_request() -> None:
    with _PACE_LOCK:
        now = time.monotonic()
        wait_s = (_LAST_YT_TS[0] + random.uniform(0.28, 0.52)) - now
        if wait_s > 0:
            time.sleep(wait_s)
        _LAST_YT_TS[0] = time.monotonic()


def _is_ytdlp_in_cooldown() -> bool:
    with _PACE_LOCK:
        return time.monotonic() < _YTDLP_COOLDOWN_UNTIL[0]


def _trip_ytdlp_cooldown(seconds: float = 90.0) -> None:
    with _PACE_LOCK:
        _YTDLP_COOLDOWN_UNTIL[0] = max(
            _YTDLP_COOLDOWN_UNTIL[0], time.monotonic() + seconds
        )


def _is_yta_in_cooldown() -> bool:
    with _PACE_LOCK:
        return time.monotonic() < _YTA_COOLDOWN_UNTIL[0]


def _trip_yta_cooldown(seconds: float = 120.0) -> None:
    with _PACE_LOCK:
        _YTA_COOLDOWN_UNTIL[0] = max(_YTA_COOLDOWN_UNTIL[0], time.monotonic() + seconds)


def _fetch_oembed_fallback(video_id: str) -> tuple[str, str] | None:
    url = (
        f"https://www.youtube.com/oembed?"
        f"url=https://www.youtube.com/watch?v={video_id}&format=json"
    )
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    try:
        with urllib.request.urlopen(req, timeout=6) as resp:
            data: object = json.loads(resp.read().decode("utf-8"))
        if _is_str_object_dict(data):
            title = str(data.get("title") or "").strip()
            author = str(data.get("author_name") or "").strip()
            if title and author:
                return title, author
    except Exception:
        return None
    return None


class ChapterEntry(TypedDict):
    title: str
    start_time: float
    end_time: float


class CommentEntry(TypedDict):
    author: str
    text: str
    like_count: int
    is_pinned: bool


class VideoEntry(TypedDict):
    id: str
    url: str
    title: str
    channel: str
    channel_id: str
    channel_follower_count: int | None
    upload_date: str | None
    duration_s: int | None
    view_count: int | None
    like_count: int | None
    comment_count: int | None
    language: str | None
    live_status: str | None
    description_snippet: str
    chapters: list[ChapterEntry]
    top_comments: list[CommentEntry]
    has_manual_subs: bool
    has_auto_subs: bool
    enriched: bool


class ItemError(TypedDict):
    id: str
    kind: str
    message: str


class TranscriptSegment(TypedDict):
    start: float
    duration: float
    text: str


class TranscriptItem(TypedDict):
    id: str
    ok: bool
    source: str
    language: str | None
    is_generated: bool | None
    segments: list[TranscriptSegment]
    error_kind: str | None
    error_message: str | None


class VersionsInfo(TypedDict):
    yt_dlp: str
    youtube_transcript_api: str
    python: str


class SearchResult(TypedDict):
    ok: bool
    error_kind: str | None
    error_message: str | None
    videos: list[VideoEntry]
    item_errors: list[ItemError]


class InspectResult(TypedDict):
    ok: bool
    videos: list[VideoEntry]
    item_errors: list[ItemError]


class TranscriptResult(TypedDict):
    items: list[TranscriptItem]


class _FetchedTranscript(Protocol):
    language_code: str
    is_generated: bool

    def fetch(self) -> list[object]: ...


def _is_str_object_dict(val: object) -> TypeGuard[dict[str, object]]:
    if not isinstance(val, dict):
        return False
    return all(isinstance(k, str) for k in val)


def _to_int(val: object, default: int = 0) -> int:
    if isinstance(val, bool):
        return int(val)
    if isinstance(val, int):
        return val
    if isinstance(val, float):
        return int(val)
    if isinstance(val, str):
        try:
            return int(val.strip())
        except ValueError:
            return default
    return default


def _to_optional_int(val: object) -> int | None:
    if val is None or isinstance(val, bool):
        return None
    if isinstance(val, int):
        return val
    if isinstance(val, float):
        return int(val)
    if isinstance(val, str):
        try:
            return int(val.strip())
        except ValueError:
            return None
    return None


def _to_float(val: object, default: float = 0.0) -> float:
    if isinstance(val, bool):
        return default
    if isinstance(val, (int, float)):
        return float(val)
    if isinstance(val, str):
        try:
            return float(val.strip())
        except ValueError:
            return default
    return default


def _to_optional_str(val: object) -> str | None:
    return val if isinstance(val, str) else None


def _to_str_list(val: object, fallback: list[str] | None = None) -> list[str]:
    if not isinstance(val, list):
        return list(fallback) if fallback is not None else []
    return [str(x).strip() for x in val if str(x).strip()]


_T = TypeVar("_T")


class TtlCache(Generic[_T]):
    def __init__(self, ttl_seconds: float = CACHE_TTL_SECONDS) -> None:
        self._ttl: float = ttl_seconds
        self._lock: threading.Lock = threading.Lock()
        self._store: dict[str, tuple[float, _T]] = {}

    def get(self, key: str) -> _T | None:
        now = time.monotonic()
        with self._lock:
            entry = self._store.get(key)
            if entry is None:
                return None
            expires_at, value = entry
            if now >= expires_at:
                self._store.pop(key, None)
                return None
            return value

    def set(self, key: str, value: _T) -> None:
        expires_at = time.monotonic() + self._ttl
        with self._lock:
            if len(self._store) > 256:
                now = time.monotonic()
                stale = [k for k, (exp, _) in self._store.items() if now >= exp]
                for k in stale:
                    self._store.pop(k, None)
            self._store[key] = (expires_at, value)

    def size(self) -> int:
        with self._lock:
            return len(self._store)


VIDEO_CACHE: TtlCache[VideoEntry] = TtlCache(ttl_seconds=86400.0)
SEARCH_CACHE: TtlCache[SearchResult] = TtlCache(ttl_seconds=3600.0)
TRANSCRIPT_CACHE: TtlCache[TranscriptItem] = TtlCache(ttl_seconds=604800.0)


def _load_disk_cache() -> None:
    try:
        if not DISK_CACHE_PATH.exists():
            return
        raw: object = json.loads(DISK_CACHE_PATH.read_text(encoding="utf-8"))
        if not _is_str_object_dict(raw):
            return
        now_unix = time.time()
        videos_raw = raw.get("videos")
        if _is_str_object_dict(videos_raw):
            for key, entry in videos_raw.items():
                if (
                    _is_str_object_dict(entry)
                    and now_unix - _to_float(entry.get("ts")) < 86400.0
                ):
                    val = entry.get("val")
                    if _is_str_object_dict(val) and isinstance(val.get("id"), str):
                        VIDEO_CACHE.set(key, cast(VideoEntry, val))
        searches_raw = raw.get("searches")
        if _is_str_object_dict(searches_raw):
            for key, entry in searches_raw.items():
                if (
                    _is_str_object_dict(entry)
                    and now_unix - _to_float(entry.get("ts")) < 3600.0
                ):
                    val = entry.get("val")
                    if _is_str_object_dict(val) and isinstance(val.get("videos"), list):
                        SEARCH_CACHE.set(key, cast(SearchResult, val))
        tx_raw = raw.get("transcripts")
        if _is_str_object_dict(tx_raw):
            for key, entry in tx_raw.items():
                if (
                    _is_str_object_dict(entry)
                    and now_unix - _to_float(entry.get("ts")) < 604800.0
                ):
                    val = entry.get("val")
                    if _is_str_object_dict(val) and isinstance(
                        val.get("segments"), list
                    ):
                        TRANSCRIPT_CACHE.set(key, cast(TranscriptItem, val))
    except Exception:
        return


def _save_disk_cache() -> None:
    with _CACHE_SAVE_LOCK:
        try:
            now_unix = time.time()
            payload: dict[str, dict[str, dict[str, object]]] = {
                "videos": {},
                "searches": {},
                "transcripts": {},
            }
            for bucket_name, cache_obj in (
                ("videos", VIDEO_CACHE),
                ("searches", SEARCH_CACHE),
                ("transcripts", TRANSCRIPT_CACHE),
            ):
                with cache_obj._lock:
                    items = list(cache_obj._store.items())[-120:]
                for key, (_exp, val) in items:
                    payload[bucket_name][key] = {"ts": now_unix, "val": val}
            DISK_CACHE_PATH.parent.mkdir(parents=True, exist_ok=True)
            tmp = DISK_CACHE_PATH.with_suffix(".tmp")
            tmp.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
            os.replace(tmp, DISK_CACHE_PATH)
        except Exception:
            return


_load_disk_cache()


def get_versions() -> VersionsInfo:
    yt_dlp_ver = getattr(getattr(yt_dlp, "version", None), "__version__", "unknown")
    try:
        yta_ver = importlib.metadata.version("youtube-transcript-api")
    except Exception:
        yta_ver = "unknown"
    py_ver = (
        f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}"
    )
    return {
        "yt_dlp": str(yt_dlp_ver),
        "youtube_transcript_api": str(yta_ver),
        "python": py_ver,
    }


def classify_error(exc: Exception) -> str:
    name = type(exc).__name__.lower()
    msg = str(exc).lower()
    if (
        "ipblocked" in name
        or "requestblocked" in name
        or "toomanyrequests" in name
        or "429" in msg
        or "too many requests" in msg
        or "sign in to confirm" in msg
        or ("bot" in msg and "confirm" in msg)
    ):
        return "rate_limited"
    if (
        "transcriptsdisabled" in name
        or "notranscriptfound" in name
        or "no transcripts were found" in msg
        or "subtitles are disabled" in msg
    ):
        return "not_available"
    if (
        "videounavailable" in name
        or "video unavailable" in msg
        or "private video" in msg
        or "this video is not available" in msg
    ):
        return "video_unavailable"
    return "backend_failed"


def _normalize_video_entry(info: Mapping[str, object], enriched: bool) -> VideoEntry:
    vid = str(info.get("id") or "")
    chapters_raw = info.get("chapters")
    chapters: list[ChapterEntry] = []
    if isinstance(chapters_raw, list):
        for ch in chapters_raw:
            if _is_str_object_dict(ch):
                chapters.append(
                    {
                        "title": str(ch.get("title") or ""),
                        "start_time": _to_float(ch.get("start_time")),
                        "end_time": _to_float(ch.get("end_time")),
                    }
                )
    comments_raw = info.get("comments")
    comments: list[CommentEntry] = []
    if isinstance(comments_raw, list):
        for cm in comments_raw:
            if _is_str_object_dict(cm):
                comments.append(
                    {
                        "author": str(cm.get("author") or ""),
                        "text": str(cm.get("text") or "")[:600],
                        "like_count": _to_int(cm.get("like_count")),
                        "is_pinned": bool(cm.get("is_pinned") or False),
                    }
                )
    subs = info.get("subtitles")
    auto_subs = info.get("automatic_captions")
    desc = str(info.get("description") or "")
    return {
        "id": vid,
        "url": f"https://www.youtube.com/watch?v={vid}"
        if vid
        else str(info.get("url") or ""),
        "title": str(info.get("title") or ""),
        "channel": str(info.get("channel") or info.get("uploader") or ""),
        "channel_id": str(info.get("channel_id") or ""),
        "channel_follower_count": _to_optional_int(info.get("channel_follower_count")),
        "upload_date": _to_optional_str(info.get("upload_date")),
        "duration_s": _to_optional_int(info.get("duration")),
        "view_count": _to_optional_int(info.get("view_count")),
        "like_count": _to_optional_int(info.get("like_count")),
        "comment_count": _to_optional_int(info.get("comment_count")),
        "language": _to_optional_str(info.get("language")),
        "live_status": _to_optional_str(info.get("live_status")),
        "description_snippet": desc[:700],
        "chapters": chapters,
        "top_comments": comments,
        "has_manual_subs": bool(subs),
        "has_auto_subs": bool(auto_subs),
        "enriched": enriched,
    }


def _extract_single_video(
    video_id: str, comments: int = 0
) -> tuple[VideoEntry | None, ItemError | None]:
    cache_key = f"inspect:{video_id}:{comments}"
    cached = VIDEO_CACHE.get(cache_key)
    if cached is not None:
        return cached, None
    if _is_ytdlp_in_cooldown():
        oe = _fetch_oembed_fallback(video_id)
        entry: VideoEntry | None = None
        if oe is not None:
            entry = _normalize_video_entry(
                {"id": video_id, "title": oe[0], "channel": oe[1]},
                enriched=False,
            )
        return entry, {
            "id": video_id,
            "kind": "rate_limited",
            "message": "Skipped due to active YouTube rate-limit cooldown",
        }
    opts: dict[str, object] = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "ignoreerrors": False,
        "socket_timeout": 15,
    }
    if comments > 0:
        opts["getcomments"] = True
        opts["extractor_args"] = {
            "youtube": {
                "max_comments": [str(comments), "all", "0", "0"],
                "comment_sort": ["top"],
            }
        }
    url = (
        f"https://www.youtube.com/watch?v={video_id}"
        if not video_id.startswith("http")
        else video_id
    )
    try:
        with _YT_SEM:
            _pace_youtube_request()
            with yt_dlp.YoutubeDL(opts) as ydl:
                info = ydl.extract_info(url, download=False)
        if not _is_str_object_dict(info):
            return None, {
                "id": video_id,
                "kind": "backend_failed",
                "message": "Empty metadata response",
            }
        normalized = _normalize_video_entry(info, enriched=True)
        VIDEO_CACHE.set(cache_key, normalized)
        return normalized, None
    except Exception as exc:
        kind = classify_error(exc)
        if kind == "rate_limited":
            _trip_ytdlp_cooldown()
        oe = _fetch_oembed_fallback(video_id)
        entry = None
        if oe is not None:
            entry = _normalize_video_entry(
                {"id": video_id, "title": oe[0], "channel": oe[1]},
                enriched=False,
            )
        return entry, {
            "id": video_id,
            "kind": kind,
            "message": str(exc)[:300],
        }


def handle_search(payload: Mapping[str, object]) -> SearchResult:
    raw_queries = payload.get("queries")
    queries = _to_str_list(raw_queries)
    if not queries:
        single = str(payload.get("query") or "").strip()
        if single:
            queries = [single]
    limit = max(1, min(_to_int(payload.get("limit"), 12), 30))
    enrich = max(0, min(_to_int(payload.get("enrich"), 4), 20))
    concurrency = max(1, min(_to_int(payload.get("concurrency"), 2), 2))
    cache_key = f"search:{'|'.join(q.lower() for q in queries)}:{limit}:{enrich}"
    cached = SEARCH_CACHE.get(cache_key)
    if cached is not None:
        return cached

    flat_opts: dict[str, object] = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "extract_flat": "in_playlist",
        "socket_timeout": 15,
    }
    seen_ids: set[str] = set()
    entries: list[dict[str, object]] = []
    first_err_kind: str | None = None
    first_err_msg: str | None = None

    for query in queries:
        try:
            with _YT_SEM:
                _pace_youtube_request()
                with yt_dlp.YoutubeDL(flat_opts) as ydl:
                    raw = ydl.extract_info(f"ytsearch{limit}:{query}", download=False)
        except Exception as exc:
            if first_err_kind is None:
                first_err_kind = classify_error(exc)
                first_err_msg = str(exc)[:400]
            continue

        entries_raw = raw.get("entries") if _is_str_object_dict(raw) else None
        if isinstance(entries_raw, list):
            for e in entries_raw:
                if _is_str_object_dict(e):
                    vid = str(e.get("id") or "")
                    if vid and vid not in seen_ids:
                        seen_ids.add(vid)
                        entries.append(e)

    if not entries and first_err_kind is not None:
        return {
            "ok": False,
            "error_kind": first_err_kind,
            "error_message": first_err_msg,
            "videos": [],
            "item_errors": [],
        }

    base_videos: list[VideoEntry] = []
    for e in entries:
        v = _normalize_video_entry(e, enriched=False)
        v["description_snippet"] = v["description_snippet"][:180]
        base_videos.append(v)

    item_errors: list[ItemError] = []

    if enrich > 0 and base_videos:
        scored_indices = sorted(
            range(len(base_videos)),
            key=lambda i: (
                0 if (base_videos[i]["duration_s"] or 0) < 75 else 1,
                1 if (base_videos[i]["view_count"] or 0) >= 1000 else 0,
                -i,
            ),
            reverse=True,
        )
        to_enrich_ids = [base_videos[i]["id"] for i in scored_indices[:enrich]]
        enriched_map: dict[str, VideoEntry] = {}
        with ThreadPoolExecutor(max_workers=concurrency) as pool:
            futs = {
                pool.submit(_extract_single_video, vid, 0): vid for vid in to_enrich_ids
            }
            for fut in as_completed(futs):
                vid = futs[fut]
                item, err = fut.result()
                if item is not None:
                    item["description_snippet"] = item["description_snippet"][:220]
                    enriched_map[vid] = item
                elif err is not None:
                    item_errors.append(err)
        for idx, v in enumerate(base_videos):
            if v["id"] in enriched_map:
                base_videos[idx] = enriched_map[v["id"]]

    result: SearchResult = {
        "ok": True,
        "error_kind": None,
        "error_message": None,
        "videos": base_videos,
        "item_errors": item_errors,
    }
    if not item_errors:
        SEARCH_CACHE.set(cache_key, result)
    _save_disk_cache()
    return result


def handle_inspect(payload: Mapping[str, object]) -> InspectResult:
    ids = _to_str_list(payload.get("ids"))
    comments = max(0, min(_to_int(payload.get("comments"), 0), 20))
    concurrency = max(1, min(_to_int(payload.get("concurrency"), 5), 5))
    results_map: dict[str, VideoEntry] = {}
    item_errors: list[ItemError] = []
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        futs = {pool.submit(_extract_single_video, vid, comments): vid for vid in ids}
        for fut in as_completed(futs):
            vid = futs[fut]
            item, err = fut.result()
            if item is not None:
                results_map[vid] = item
            elif err is not None:
                item_errors.append(err)
    ordered = [results_map[vid] for vid in ids if vid in results_map]
    if ordered:
        _save_disk_cache()
    return {
        "ok": len(ordered) > 0 or len(ids) == 0,
        "videos": ordered,
        "item_errors": item_errors,
    }


def _fetch_transcript_via_yta(video_id: str, langs: list[str]) -> TranscriptItem:
    api = YouTubeTranscriptApi()
    if hasattr(api, "list"):
        transcript_list = api.list(video_id)
    else:
        transcript_list = YouTubeTranscriptApi.list_transcripts(video_id)

    chosen: _FetchedTranscript | None = None
    try:
        chosen = transcript_list.find_manually_created_transcript(langs)
    except Exception:
        pass
    if chosen is None:
        try:
            chosen = transcript_list.find_generated_transcript(langs)
        except Exception:
            pass
    if chosen is None:
        available = list(transcript_list)
        if not available:
            raise RuntimeError("No transcripts were found for this video")
        manual = [t for t in available if not getattr(t, "is_generated", True)]
        chosen = manual[0] if manual else available[0]

    fetched = chosen.fetch()
    segments: list[TranscriptSegment] = []
    for seg in fetched:
        if _is_str_object_dict(seg):
            text = str(seg.get("text") or "")
            start = _to_float(seg.get("start"))
            duration = _to_float(seg.get("duration"))
        else:
            text = str(getattr(seg, "text", ""))
            start = _to_float(getattr(seg, "start", 0.0))
            duration = _to_float(getattr(seg, "duration", 0.0))
        if text.strip():
            segments.append({"start": start, "duration": duration, "text": text})
    return {
        "id": video_id,
        "ok": True,
        "source": "youtube_transcript_api",
        "language": str(getattr(chosen, "language_code", "unknown")),
        "is_generated": bool(getattr(chosen, "is_generated", True)),
        "segments": segments,
        "error_kind": None,
        "error_message": None,
    }


def _pick_track(
    pool: Mapping[str, object],
    preferred: list[str],
) -> tuple[str, list[dict[str, object]]] | None:
    def as_track_list(raw: object) -> list[dict[str, object]] | None:
        if not isinstance(raw, list) or not raw:
            return None
        parsed = [t for t in raw if _is_str_object_dict(t)]
        return parsed if parsed else None

    for lang in preferred:
        for k, tracks in pool.items():
            if k == lang or k.startswith(f"{lang}-"):
                parsed = as_track_list(tracks)
                if parsed is not None:
                    return k, parsed
    for k, tracks in pool.items():
        parsed = as_track_list(tracks)
        if parsed is not None:
            return k, parsed
    return None


def _fetch_transcript_via_ytdlp(video_id: str, langs: list[str]) -> TranscriptItem:
    opts: dict[str, object] = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "writesubtitles": True,
        "writeautomaticsub": True,
        "socket_timeout": 15,
    }
    with yt_dlp.YoutubeDL(opts) as ydl:
        info = ydl.extract_info(
            f"https://www.youtube.com/watch?v={video_id}", download=False
        )
    if not _is_str_object_dict(info):
        raise RuntimeError("Empty video info from yt-dlp")

    manual_raw = info.get("subtitles")
    auto_raw = info.get("automatic_captions")
    manual_subs: dict[str, object] = (
        manual_raw if _is_str_object_dict(manual_raw) else {}
    )
    auto_subs: dict[str, object] = auto_raw if _is_str_object_dict(auto_raw) else {}

    is_generated = False
    picked = _pick_track(manual_subs, langs)
    if picked is None:
        is_generated = True
        picked = _pick_track(auto_subs, langs)
    if picked is None:
        raise RuntimeError("No transcripts were found for this video")

    lang_code, tracks = picked
    json3_url: str | None = None
    for tr in tracks:
        url_val = tr.get("url")
        if tr.get("ext") == "json3" and isinstance(url_val, str) and url_val:
            json3_url = url_val
            break
    if json3_url is None:
        raise RuntimeError("No json3 subtitle track available")

    parsed_url = urllib.parse.urlparse(json3_url)
    host = (parsed_url.hostname or "").lower()
    allowed_suffixes = ("youtube.com", "googlevideo.com", "ytimg.com")
    if parsed_url.scheme != "https" or not any(
        host == s or host.endswith(f".{s}") for s in allowed_suffixes
    ):
        raise RuntimeError(f"Refusing untrusted subtitle host: {host or 'unknown'}")

    req = urllib.request.Request(json3_url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(req, timeout=15) as resp:
        data_raw: object = json.loads(resp.read().decode("utf-8"))

    events = data_raw.get("events") if _is_str_object_dict(data_raw) else None
    segments: list[TranscriptSegment] = []
    if isinstance(events, list):
        for ev in events:
            if not _is_str_object_dict(ev):
                continue
            segs = ev.get("segs")
            if not isinstance(segs, list):
                continue
            text = (
                "".join(
                    str(s.get("utf8") or "") for s in segs if _is_str_object_dict(s)
                )
                .replace("\n", " ")
                .strip()
            )
            if not text:
                continue
            start = _to_float(ev.get("tStartMs")) / 1000.0
            duration = _to_float(ev.get("dDurationMs")) / 1000.0
            segments.append({"start": start, "duration": duration, "text": text})

    return {
        "id": video_id,
        "ok": True,
        "source": "yt_dlp_json3",
        "language": lang_code,
        "is_generated": is_generated,
        "segments": segments,
        "error_kind": None,
        "error_message": None,
    }


def _fetch_single_transcript(video_id: str, langs: list[str]) -> TranscriptItem:
    cache_key = f"transcript:{video_id}:{','.join(langs)}"
    cached = TRANSCRIPT_CACHE.get(cache_key)
    if cached is not None:
        return cached
    exc1_msg = "yta skipped due to active cooldown"
    kind1 = "rate_limited"
    if not _is_yta_in_cooldown():
        try:
            with _YT_SEM:
                _pace_youtube_request()
                res = _fetch_transcript_via_yta(video_id, langs)
            TRANSCRIPT_CACHE.set(cache_key, res)
            _save_disk_cache()
            return res
        except Exception as exc1:
            kind1 = classify_error(exc1)
            exc1_msg = str(exc1)[:140]
            if kind1 == "rate_limited":
                _trip_yta_cooldown()
            if kind1 in ("not_available", "video_unavailable"):
                return {
                    "id": video_id,
                    "ok": False,
                    "source": "youtube_transcript_api",
                    "language": None,
                    "is_generated": None,
                    "segments": [],
                    "error_kind": kind1,
                    "error_message": str(exc1)[:300],
                }
    if _is_ytdlp_in_cooldown():
        return {
            "id": video_id,
            "ok": False,
            "source": "yt_dlp_json3",
            "language": None,
            "is_generated": None,
            "segments": [],
            "error_kind": "rate_limited",
            "error_message": f"yta: {exc1_msg} | yt-dlp: cooldown active",
        }
    try:
        with _YT_SEM:
            _pace_youtube_request()
            res = _fetch_transcript_via_ytdlp(video_id, langs)
        TRANSCRIPT_CACHE.set(cache_key, res)
        _save_disk_cache()
        return res
    except Exception as exc2:
        kind2 = classify_error(exc2)
        if kind2 == "rate_limited":
            _trip_ytdlp_cooldown()
        final_kind = "rate_limited" if ("rate_limited" in (kind1, kind2)) else kind2
        return {
            "id": video_id,
            "ok": False,
            "source": "yt_dlp_json3",
            "language": None,
            "is_generated": None,
            "segments": [],
            "error_kind": final_kind,
            "error_message": f"yta: {exc1_msg} | yt-dlp: {str(exc2)[:140]}",
        }


def handle_transcript(payload: Mapping[str, object]) -> TranscriptResult:
    ids = _to_str_list(payload.get("ids"))
    langs = _to_str_list(payload.get("langs"), fallback=["es", "en"])
    concurrency = max(1, min(_to_int(payload.get("concurrency"), 4), 5))
    out_map: dict[str, TranscriptItem] = {}
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        futs = {pool.submit(_fetch_single_transcript, vid, langs): vid for vid in ids}
        for fut in as_completed(futs):
            vid = futs[fut]
            out_map[vid] = fut.result()
    return {"items": [out_map[vid] for vid in ids if vid in out_map]}


def dispatch(action: str, payload: Mapping[str, object]) -> Mapping[str, object]:
    if action == "search":
        return handle_search(payload)
    if action == "inspect":
        return handle_inspect(payload)
    if action == "transcript":
        return handle_transcript(payload)
    if action == "versions":
        return get_versions()
    raise ValueError(f"Unknown action: {action}")


def _total_cache_entries() -> int:
    return VIDEO_CACHE.size() + SEARCH_CACHE.size() + TRANSCRIPT_CACHE.size()


def run_daemon(state_path: Path, token: str, ttl_s: float) -> None:
    started_at = time.monotonic()
    last_activity: list[float] = [started_at]
    activity_lock = threading.Lock()
    shutdown_event = threading.Event()
    versions = get_versions()

    def touch() -> None:
        with activity_lock:
            last_activity[0] = time.monotonic()

    class WorkerHandler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, format: str, *args: object) -> None:
            return

        def _send_json(self, code: int, obj: Mapping[str, object]) -> None:
            body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)

        def _check_auth(self) -> bool:
            auth = self.headers.get("Authorization", "")
            if auth != f"Bearer {token}":
                self._send_json(401, {"ok": False, "error": "unauthorized"})
                return False
            return True

        def do_GET(self) -> None:
            if not self._check_auth():
                return
            if self.path == "/health":
                touch()
                now = time.monotonic()
                with activity_lock:
                    idle = now - last_activity[0]
                self._send_json(
                    200,
                    {
                        "ok": True,
                        "pid": os.getpid(),
                        "uptime_s": round(now - started_at, 2),
                        "idle_s": round(idle, 2),
                        "ttl_s": ttl_s,
                        "cache_entries": _total_cache_entries(),
                        "versions": versions,
                    },
                )
                return
            self._send_json(404, {"ok": False, "error": "not_found"})

        def do_POST(self) -> None:
            if not self._check_auth():
                return
            touch()
            length = _to_int(self.headers.get("Content-Length"))
            raw_body = self.rfile.read(length) if length > 0 else b"{}"
            try:
                decoded: object = (
                    json.loads(raw_body.decode("utf-8")) if raw_body else {}
                )
            except Exception as exc:
                self._send_json(400, {"ok": False, "error": str(exc)})
                return
            if not _is_str_object_dict(decoded):
                self._send_json(
                    400, {"ok": False, "error": "JSON payload must be an object"}
                )
                return

            if self.path == "/shutdown":
                self._send_json(200, {"ok": True})
                shutdown_event.set()
                threading.Thread(target=self.server.shutdown, daemon=True).start()
                return

            action = self.path.lstrip("/")
            try:
                res = dispatch(action, decoded)
                touch()
                self._send_json(200, res)
            except Exception as exc:
                self._send_json(
                    500,
                    {
                        "ok": False,
                        "error_kind": classify_error(exc),
                        "error_message": str(exc)[:400],
                    },
                )

    server = ThreadingHTTPServer(("127.0.0.1", 0), WorkerHandler)
    server.daemon_threads = True
    port = int(server.server_address[1])

    state_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = state_path.with_suffix(".tmp")
    state_obj: dict[str, object] = {
        "pid": os.getpid(),
        "port": port,
        "token": token,
        "ttl_s": ttl_s,
        "started_unix": int(time.time()),
        "versions": versions,
    }
    tmp_path.write_text(json.dumps(state_obj), encoding="utf-8")
    os.replace(tmp_path, state_path)

    def watchdog() -> None:
        while not shutdown_event.wait(1.0):
            with activity_lock:
                idle = time.monotonic() - last_activity[0]
            if idle >= ttl_s:
                shutdown_event.set()
                server.shutdown()
                return

    threading.Thread(target=watchdog, daemon=True).start()
    try:
        server.serve_forever(poll_interval=0.5)
    finally:
        server.server_close()
        try:
            if state_path.exists():
                cur: object = json.loads(state_path.read_text(encoding="utf-8"))
                if _is_str_object_dict(cur) and cur.get("pid") == os.getpid():
                    state_path.unlink(missing_ok=True)
        except Exception:
            pass


def run_oneshot() -> None:
    req: object = json.loads(sys.stdin.read())
    if not _is_str_object_dict(req):
        raise ValueError("Request must be a JSON object")
    action = str(req.get("action") or "")
    payload_raw = req.get("payload")
    payload: dict[str, object] = payload_raw if _is_str_object_dict(payload_raw) else {}
    res = dispatch(action, payload)
    sys.stdout.write(json.dumps(res, ensure_ascii=False))
    sys.stdout.flush()


def main() -> None:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)
    serve_p = sub.add_parser("serve")
    serve_p.add_argument("--state", required=True)
    serve_p.add_argument("--token", required=True)
    serve_p.add_argument("--ttl", type=float, default=300.0)
    sub.add_parser("oneshot")
    sub.add_parser("versions")

    args = parser.parse_args()
    if args.cmd == "serve":
        run_daemon(Path(args.state), str(args.token), float(args.ttl))
    elif args.cmd == "oneshot":
        run_oneshot()
    elif args.cmd == "versions":
        sys.stdout.write(json.dumps(get_versions(), ensure_ascii=False))
        sys.stdout.flush()


if __name__ == "__main__":
    main()
