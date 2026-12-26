from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.metadata
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time
from typing import Any
import urllib.request

if sys.platform == "win32":
    _CREATE_NO_WINDOW: int = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)
    _ORIG_POPEN_INIT = subprocess.Popen.__init__

    def _silent_popen_init(self: subprocess.Popen[Any], *args: Any, **kwargs: Any) -> None:
        flags = int(kwargs.get("creationflags", 0))
        kwargs["creationflags"] = flags | _CREATE_NO_WINDOW
        _ORIG_POPEN_INIT(self, *args, **kwargs)

    setattr(subprocess.Popen, "__init__", _silent_popen_init)

import yt_dlp
from youtube_transcript_api import YouTubeTranscriptApi


CACHE_TTL_SECONDS: float = 600.0


class TtlCache:
    def __init__(self, ttl_seconds: float = CACHE_TTL_SECONDS) -> None:
        self._ttl: float = ttl_seconds
        self._lock: threading.Lock = threading.Lock()
        self._store: dict[str, tuple[float, Any]] = {}

    def get(self, key: str) -> Any | None:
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

    def set(self, key: str, value: Any) -> None:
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


CACHE: TtlCache = TtlCache()


def get_versions() -> dict[str, str]:
    yt_dlp_ver = getattr(getattr(yt_dlp, "version", None), "__version__", "unknown")
    try:
        yta_ver = importlib.metadata.version("youtube-transcript-api")
    except Exception:
        yta_ver = "unknown"
    py_ver = f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}"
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
        or "bot" in msg
        and "confirm" in msg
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


def _normalize_video_entry(info: dict[str, Any], enriched: bool) -> dict[str, Any]:
    vid = str(info.get("id") or "")
    chapters_raw = info.get("chapters") or []
    chapters: list[dict[str, Any]] = []
    for ch in chapters_raw:
        if isinstance(ch, dict):
            chapters.append(
                {
                    "title": str(ch.get("title") or ""),
                    "start_time": float(ch.get("start_time") or 0.0),
                    "end_time": float(ch.get("end_time") or 0.0),
                }
            )
    comments_raw = info.get("comments") or []
    comments: list[dict[str, Any]] = []
    for cm in comments_raw:
        if isinstance(cm, dict):
            comments.append(
                {
                    "author": str(cm.get("author") or ""),
                    "text": str(cm.get("text") or "")[:600],
                    "like_count": int(cm.get("like_count") or 0),
                    "is_pinned": bool(cm.get("is_pinned") or False),
                }
            )
    subs = info.get("subtitles") or {}
    auto_subs = info.get("automatic_captions") or {}
    desc = str(info.get("description") or "")
    return {
        "id": vid,
        "url": f"https://www.youtube.com/watch?v={vid}" if vid else str(info.get("url") or ""),
        "title": str(info.get("title") or ""),
        "channel": str(info.get("channel") or info.get("uploader") or ""),
        "channel_id": str(info.get("channel_id") or ""),
        "channel_follower_count": info.get("channel_follower_count"),
        "upload_date": info.get("upload_date"),
        "duration_s": int(info["duration"]) if info.get("duration") is not None else None,
        "view_count": int(info["view_count"]) if info.get("view_count") is not None else None,
        "like_count": int(info["like_count"]) if info.get("like_count") is not None else None,
        "comment_count": int(info["comment_count"]) if info.get("comment_count") is not None else None,
        "language": info.get("language"),
        "live_status": info.get("live_status"),
        "description_snippet": desc[:700],
        "chapters": chapters,
        "top_comments": comments,
        "has_manual_subs": bool(subs),
        "has_auto_subs": bool(auto_subs),
        "enriched": enriched,
    }


def _extract_single_video(video_id: str, comments: int = 0) -> tuple[dict[str, Any] | None, dict[str, str] | None]:
    cache_key = f"inspect:{video_id}:{comments}"
    cached = CACHE.get(cache_key)
    if cached is not None:
        return cached, None
    opts: dict[str, Any] = {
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
    url = f"https://www.youtube.com/watch?v={video_id}" if not video_id.startswith("http") else video_id
    try:
        with yt_dlp.YoutubeDL(opts) as ydl:
            info = ydl.extract_info(url, download=False)
        if not isinstance(info, dict):
            return None, {"id": video_id, "kind": "backend_failed", "message": "Empty metadata response"}
        normalized = _normalize_video_entry(info, enriched=True)
        CACHE.set(cache_key, normalized)
        return normalized, None
    except Exception as exc:
        return None, {"id": video_id, "kind": classify_error(exc), "message": str(exc)[:300]}


def handle_search(payload: dict[str, Any]) -> dict[str, Any]:
    query = str(payload.get("query") or "").strip()
    limit = max(1, min(int(payload.get("limit") or 15), 30))
    enrich = max(0, min(int(payload.get("enrich") or 8), limit))
    concurrency = max(1, min(int(payload.get("concurrency") or 5), 5))
    cache_key = f"search:{query.lower()}:{limit}:{enrich}"
    cached = CACHE.get(cache_key)
    if cached is not None:
        return cached

    flat_opts: dict[str, Any] = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "extract_flat": "in_playlist",
        "socket_timeout": 15,
    }
    try:
        with yt_dlp.YoutubeDL(flat_opts) as ydl:
            raw = ydl.extract_info(f"ytsearch{limit}:{query}", download=False)
    except Exception as exc:
        return {
            "ok": False,
            "error_kind": classify_error(exc),
            "error_message": str(exc)[:400],
            "videos": [],
            "item_errors": [],
        }

    entries = [e for e in (raw.get("entries") or []) if isinstance(e, dict) and e.get("id")]
    base_videos: list[dict[str, Any]] = [_normalize_video_entry(e, enriched=False) for e in entries]
    item_errors: list[dict[str, str]] = []

    if enrich > 0 and base_videos:
        to_enrich_ids = [v["id"] for v in base_videos[:enrich]]
        enriched_map: dict[str, dict[str, Any]] = {}
        with ThreadPoolExecutor(max_workers=concurrency) as pool:
            futs = {pool.submit(_extract_single_video, vid, 0): vid for vid in to_enrich_ids}
            for fut in as_completed(futs):
                vid = futs[fut]
                item, err = fut.result()
                if item is not None:
                    enriched_map[vid] = item
                elif err is not None:
                    item_errors.append(err)
        for idx, v in enumerate(base_videos):
            if v["id"] in enriched_map:
                base_videos[idx] = enriched_map[v["id"]]

    result = {
        "ok": True,
        "error_kind": None,
        "error_message": None,
        "videos": base_videos,
        "item_errors": item_errors,
    }
    CACHE.set(cache_key, result)
    return result


def handle_inspect(payload: dict[str, Any]) -> dict[str, Any]:
    ids = [str(x).strip() for x in (payload.get("ids") or []) if str(x).strip()]
    comments = max(0, min(int(payload.get("comments") or 0), 20))
    concurrency = max(1, min(int(payload.get("concurrency") or 5), 5))
    results_map: dict[str, dict[str, Any]] = {}
    item_errors: list[dict[str, str]] = []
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
    return {
        "ok": len(ordered) > 0 or len(ids) == 0,
        "videos": ordered,
        "item_errors": item_errors,
    }


def _fetch_transcript_via_yta(video_id: str, langs: list[str]) -> dict[str, Any]:
    api = YouTubeTranscriptApi()
    if hasattr(api, "list"):
        transcript_list = api.list(video_id)
    else:
        transcript_list = YouTubeTranscriptApi.list_transcripts(video_id)

    chosen = None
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
    segments: list[dict[str, Any]] = []
    for seg in fetched:
        if isinstance(seg, dict):
            text = str(seg.get("text") or "")
            start = float(seg.get("start") or 0.0)
            duration = float(seg.get("duration") or 0.0)
        else:
            text = str(getattr(seg, "text", ""))
            start = float(getattr(seg, "start", 0.0))
            duration = float(getattr(seg, "duration", 0.0))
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


def _fetch_transcript_via_ytdlp(video_id: str, langs: list[str]) -> dict[str, Any]:
    opts: dict[str, Any] = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "writesubtitles": True,
        "writeautomaticsub": True,
        "socket_timeout": 15,
    }
    with yt_dlp.YoutubeDL(opts) as ydl:
        info = ydl.extract_info(f"https://www.youtube.com/watch?v={video_id}", download=False)
    if not isinstance(info, dict):
        raise RuntimeError("Empty video info from yt-dlp")

    manual_subs: dict[str, Any] = info.get("subtitles") or {}
    auto_subs: dict[str, Any] = info.get("automatic_captions") or {}

    def pick_track(pool: dict[str, Any], preferred: list[str]) -> tuple[str, list[dict[str, Any]]] | None:
        for lang in preferred:
            for k, tracks in pool.items():
                if k == lang or k.startswith(f"{lang}-"):
                    if isinstance(tracks, list) and tracks:
                        return k, tracks
        for k, tracks in pool.items():
            if isinstance(tracks, list) and tracks:
                return k, tracks
        return None

    is_generated = False
    picked = pick_track(manual_subs, langs)
    if picked is None:
        is_generated = True
        picked = pick_track(auto_subs, langs)
    if picked is None:
        raise RuntimeError("No transcripts were found for this video")

    lang_code, tracks = picked
    json3_url = None
    for tr in tracks:
        if isinstance(tr, dict) and tr.get("ext") == "json3" and tr.get("url"):
            json3_url = str(tr["url"])
            break
    if json3_url is None:
        raise RuntimeError("No json3 subtitle track available")

    req = urllib.request.Request(json3_url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(req, timeout=15) as resp:
        data = json.loads(resp.read().decode("utf-8"))

    segments: list[dict[str, Any]] = []
    for ev in data.get("events") or []:
        if not isinstance(ev, dict):
            continue
        segs = ev.get("segs")
        if not isinstance(segs, list):
            continue
        text = "".join(str(s.get("utf8") or "") for s in segs if isinstance(s, dict)).replace("\n", " ").strip()
        if not text:
            continue
        start = float(ev.get("tStartMs") or 0) / 1000.0
        duration = float(ev.get("dDurationMs") or 0) / 1000.0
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


def _fetch_single_transcript(video_id: str, langs: list[str]) -> dict[str, Any]:
    cache_key = f"transcript:{video_id}:{','.join(langs)}"
    cached = CACHE.get(cache_key)
    if cached is not None:
        return cached
    try:
        res = _fetch_transcript_via_yta(video_id, langs)
        CACHE.set(cache_key, res)
        return res
    except Exception as exc1:
        kind1 = classify_error(exc1)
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
        try:
            res = _fetch_transcript_via_ytdlp(video_id, langs)
            CACHE.set(cache_key, res)
            return res
        except Exception as exc2:
            kind2 = classify_error(exc2)
            final_kind = "rate_limited" if ("rate_limited" in (kind1, kind2)) else kind2
            return {
                "id": video_id,
                "ok": False,
                "source": "yt_dlp_json3",
                "language": None,
                "is_generated": None,
                "segments": [],
                "error_kind": final_kind,
                "error_message": f"yta: {str(exc1)[:140]} | yt-dlp: {str(exc2)[:140]}",
            }


def handle_transcript(payload: dict[str, Any]) -> dict[str, Any]:
    ids = [str(x).strip() for x in (payload.get("ids") or []) if str(x).strip()]
    langs = [str(x).strip() for x in (payload.get("langs") or ["es", "en"]) if str(x).strip()]
    concurrency = max(1, min(int(payload.get("concurrency") or 4), 5))
    out_map: dict[str, dict[str, Any]] = {}
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        futs = {pool.submit(_fetch_single_transcript, vid, langs): vid for vid in ids}
        for fut in as_completed(futs):
            vid = futs[fut]
            out_map[vid] = fut.result()
    return {"items": [out_map[vid] for vid in ids if vid in out_map]}


def dispatch(action: str, payload: dict[str, Any]) -> dict[str, Any]:
    if action == "search":
        return handle_search(payload)
    if action == "inspect":
        return handle_inspect(payload)
    if action == "transcript":
        return handle_transcript(payload)
    if action == "versions":
        return get_versions()
    raise ValueError(f"Unknown action: {action}")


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

        def log_message(self, format: str, *args: Any) -> None:
            return

        def _send_json(self, code: int, obj: dict[str, Any]) -> None:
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
                        "cache_entries": CACHE.size(),
                        "versions": versions,
                    },
                )
                return
            self._send_json(404, {"ok": False, "error": "not_found"})

        def do_POST(self) -> None:
            if not self._check_auth():
                return
            touch()
            length = int(self.headers.get("Content-Length") or 0)
            raw_body = self.rfile.read(length) if length > 0 else b"{}"
            try:
                payload = json.loads(raw_body.decode("utf-8")) if raw_body else {}
            except Exception as exc:
                self._send_json(400, {"ok": False, "error": str(exc)})
                return

            if self.path == "/shutdown":
                self._send_json(200, {"ok": True})
                shutdown_event.set()
                threading.Thread(target=self.server.shutdown, daemon=True).start()
                return

            action = self.path.lstrip("/")
            try:
                res = dispatch(action, payload)
                touch()
                self._send_json(200, res)
            except Exception as exc:
                self._send_json(500, {"ok": False, "error_kind": classify_error(exc), "error_message": str(exc)[:400]})

    server = ThreadingHTTPServer(("127.0.0.1", 0), WorkerHandler)
    server.daemon_threads = True
    port = int(server.server_address[1])

    state_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = state_path.with_suffix(".tmp")
    state_obj = {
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
                cur = json.loads(state_path.read_text(encoding="utf-8"))
                if cur.get("pid") == os.getpid():
                    state_path.unlink(missing_ok=True)
        except Exception:
            pass


def run_oneshot() -> None:
    req = json.loads(sys.stdin.read())
    action = str(req.get("action") or "")
    payload = req.get("payload") or {}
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
