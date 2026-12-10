#!/usr/bin/env python3
"""Self-contained full-stack E2E smoke test for Open Campus (Rust backend + Expo Web).

Spins up both the Rust XRPC backend and the Expo/Metro Web dev server on
ephemeral free ports with an isolated temporary data directory, verifies:
  1. Backend health + full XRPC smoke suite (scripts/smoke.py)
  2. Optional real dlxy/xym sync, including the event digest for each synced source
  3. Web HTML serving (<title>Open Campus</title>)
  4. Full Metro Web JS bundle compilation (200 OK, no TransformError / worklets ENOENT,
     and injects EXPO_PUBLIC_OPEN_CAMPUS_SERVICE + EXPO_PUBLIC_OPEN_CAMPUS_DID)
  5. Web static font asset serving

Usage:
    python3 scripts/e2e.py [--with-dlxy] [--with-xym] [--clear-metro-cache]
"""
import argparse
import json
import math
import os
import re
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from contextlib import closing
from pathlib import Path

from smoke import isolated_backend_env

ROOT = Path(__file__).resolve().parent.parent
SERVER_DIR = ROOT / "server"
SERVER_BIN = SERVER_DIR / "target" / "debug" / "open-campus-server"
SYNC_DIR = ROOT.parent / "campus-sync"
SYNC_BIN = SYNC_DIR / "target" / "debug" / "campus-sync"
WEB_DIR = ROOT / "social-app"
SMOKE_SCRIPT = ROOT / "scripts" / "smoke.py"


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_http_ok(url: str, timeout: float = 60.0, label: str = "service") -> bytes:
    deadline = time.monotonic() + timeout
    last_err = None
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=5) as resp:
                if resp.status == 200:
                    return resp.read()
        except Exception as e:
            last_err = e
        time.sleep(0.5)
    raise RuntimeError(f"Timed out waiting for {label} at {url}: {last_err}")


def terminate_proc(proc: subprocess.Popen | None, name: str):
    if proc is None or proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=8)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait(timeout=5)
    print(f"Stopped {name} (pid={proc.pid})")


def check_event_digest(command: list[str], env: dict[str, str], db_path: Path, source: str) -> None:
    # Include all posts fetched in this run, even when the latest upstream post is old.
    with closing(sqlite3.connect(f"{db_path.as_uri()}?mode=ro", uri=True)) as conn:
        oldest_hours = conn.execute(
            """SELECT (julianday('now') - MIN(julianday(created_at))) * 24
                 FROM posts
                WHERE source_key = ? AND reply_parent_uri IS NULL
                  AND julianday(created_at) <= julianday('now')""",
            (source,),
        ).fetchone()[0]
    if oldest_hours is None:
        raise RuntimeError(f"{source} has no dated root posts for the event digest")

    hours = math.ceil(oldest_hours) + 1
    flags = ["digest", "--events", "--format", "json", "--source", source, "--hours", str(hours)]
    report = json.loads(subprocess.check_output(command + flags, env=env, text=True))
    posts = [
        post
        for event in report["events"]
        for update in event["updates"]
        for post in update["sources"]
    ]
    sources = {post["source_key"] for post in posts}
    if sources != {source}:
        raise RuntimeError(f"event digest for {source} returned unexpected sources: {sources}")

    uri = posts[0]["uri"]
    query = urllib.parse.urlencode({"uris": uri})
    service = env["OPEN_CAMPUS_PUBLIC_URL"]
    response = json.loads(wait_http_ok(
        f"{service}/xrpc/app.bsky.feed.getPosts?{query}",
        timeout=5.0,
        label=f"{source} event post",
    ))
    if [post["uri"] for post in response["posts"]] != [uri]:
        raise RuntimeError(f"server could not resolve {source} event post {uri}")
    print(f"  [OK] Event digest verified for {source} ({len(report['events'])} events)")


def main():
    parser = argparse.ArgumentParser(description="Open Campus full-stack E2E smoke test")
    parser.add_argument("--with-dlxy", action="store_true", help="Enable real dlxy-reader sync check")
    parser.add_argument("--with-xym", action="store_true", help="Enable real xym-reader sync check")
    parser.add_argument("--clear-metro-cache", action="store_true", help="Pass --clear to Expo/Metro")
    args = parser.parse_args()

    expo_bin = WEB_DIR / "node_modules" / ".bin" / "expo"
    if not expo_bin.exists():
        print("ERROR: social-app/node_modules is missing. Run 'just setup' first.", file=sys.stderr)
        sys.exit(1)

    print("Building open-campus-server ...")
    subprocess.run(
        ["cargo", "build", "--manifest-path", str(SERVER_DIR / "Cargo.toml")],
        check=True,
    )
    if args.with_dlxy or args.with_xym:
        if not (SYNC_DIR / "Cargo.toml").exists():
            raise RuntimeError(f"campus-sync repo not found at {SYNC_DIR}")
        print("Building campus-sync ...")
        subprocess.run(
            ["cargo", "build", "--manifest-path", str(SYNC_DIR / "Cargo.toml")],
            check=True,
        )

    backend_port = find_free_port()
    web_port = find_free_port()
    web_url = f"http://localhost:{web_port}"
    data_dir = Path(tempfile.mkdtemp(prefix="open-campus-e2e-"))
    backend_env = isolated_backend_env(data_dir, backend_port)
    backend_url = backend_env["OPEN_CAMPUS_PUBLIC_URL"]

    backend_proc = None
    web_proc = None
    backend_log = None
    web_log = None

    def cleanup(*_args):
        terminate_proc(web_proc, "Expo web server")
        terminate_proc(backend_proc, "Rust backend")
        for log_file in (web_log, backend_log):
            if log_file is not None and not log_file.closed:
                log_file.close()
        shutil.rmtree(data_dir, ignore_errors=True)

    signal.signal(signal.SIGINT, lambda *a: (cleanup(), sys.exit(130)))
    signal.signal(signal.SIGTERM, lambda *a: (cleanup(), sys.exit(143)))

    try:
        # 1. Start Rust backend
        print(f"=== [1/4] Starting Rust backend on {backend_url} (data={data_dir}) ===")
        backend_log = open(data_dir / "backend.log", "w")
        backend_proc = subprocess.Popen(
            [str(SERVER_BIN)],
            env=backend_env,
            stdout=backend_log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        wait_http_ok(f"{backend_url}/health", timeout=20.0, label="Rust backend")
        print(f"  [OK] Rust backend healthy at {backend_url}")

        # 2. Run XRPC smoke suite against backend
        print(f"\n=== [2/4] Running XRPC smoke suite against {backend_url} ===")
        subprocess.run([sys.executable, str(SMOKE_SCRIPT), backend_url], check=True)

        if args.with_dlxy or args.with_xym:
            source_keys = []
            if args.with_dlxy:
                source_keys.append("ncut-dlxy")
            if args.with_xym:
                source_keys.append("ncut-xym")
            print(f"\n=== [2b] Running real campus-sync for {', '.join(source_keys)} ===")
            sync_command = [str(SYNC_BIN), "--config", str(data_dir / "sources.toml")]
            db_path = Path(backend_env["OPEN_CAMPUS_DB_PATH"])
            subprocess.run(sync_command + ["init"], env=backend_env, check=True)
            subprocess.run(
                sync_command + ["sync", *source_keys, "--pages", "1"],
                env=backend_env,
                check=True,
            )
            all_status = json.loads(wait_http_ok(
                backend_url + "/admin/sync/status/all", timeout=5.0, label="sync status",
            ))
            by_key = {entry["sourceKey"]: entry for entry in all_status.get("sources", [])}
            for source in source_keys:
                status = by_key.get(source, {})
                if status.get("lastError") or status.get("postsSynced", 0) <= 0:
                    raise RuntimeError(f"{source} sync failed or returned 0 posts: {status}")
                print(f"  [OK] {source} sync verified via open-campus-server: {status}")
                check_event_digest(sync_command, backend_env, db_path, source)

        # 3. Start Expo/Metro web dev server
        print(f"\n=== [3/4] Starting Expo Web dev server on {web_url} ===")
        web_env = backend_env.copy()
        node24_bin = WEB_DIR / "node_modules" / "node" / "bin"
        if node24_bin.is_dir():
            web_env["PATH"] = f"{node24_bin}:{web_env.get('PATH', '')}"
        web_env.update({
            "BROWSER": "none",
            "CI": "1",
            "EXPO_NO_METRO_LAZY": "1",
            "EXPO_PUBLIC_OPEN_CAMPUS_SERVICE": backend_url,
            "EXPO_PUBLIC_OPEN_CAMPUS_CLOSED": "true",
            "EXPO_PUBLIC_OPEN_CAMPUS_DID": "did:web:campus.local",
            "EXPO_PUBLIC_BLUESKY_PROXY_DID": "did:web:campus.local",
            "EXPO_PUBLIC_PLC_DIRECTORY_URL": f"{backend_url}/plc",
        })
        web_cmd = [str(expo_bin), "start", "--web", "--port", str(web_port)]
        if args.clear_metro_cache:
            web_cmd.append("--clear")
        web_log = open(data_dir / "web.log", "w")
        web_proc = subprocess.Popen(
            web_cmd,
            cwd=str(WEB_DIR),
            env=web_env,
            stdout=web_log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )

        # 4. Verify Web HTML, Metro JS bundle compilation, env injection, and static asset
        print(f"\n=== [4/4] Verifying Web HTML & Metro JS bundle at {web_url} ===")
        html = wait_http_ok(f"{web_url}/", timeout=60.0, label="Expo web server").decode("utf-8", "replace")
        if "<title>Open Campus</title>" not in html:
            raise RuntimeError("Web HTML missing <title>Open Campus</title>")
        print("  [OK] GET / returned Open Campus HTML")

        m = re.search(r'src="([^"]+\.bundle[^"]*)"', html)
        if not m:
            raise RuntimeError("Web HTML missing Metro .bundle <script> tag")
        bundle_path = m.group(1)
        print(f"  Fetching Metro bundle: {bundle_path} ...")

        try:
            with urllib.request.urlopen(f"{web_url}{bundle_path}", timeout=180) as resp:
                ct = resp.headers.get("Content-Type", "")
                bundle = resp.read()
        except urllib.error.HTTPError as e:
            err_body = e.read().decode("utf-8", "replace")[:800]
            raise RuntimeError(f"Metro bundle returned HTTP {e.code}: {err_body}") from e

        if "javascript" not in ct or len(bundle) < 1_000_000:
            raise RuntimeError(f"Unexpected bundle response: content-type={ct}, size={len(bundle)}")
        print(f"  [OK] Metro JS bundle compiled ({len(bundle):,} bytes, {ct})")

        if backend_url.encode("utf-8") not in bundle:
            raise RuntimeError(f"Compiled bundle does not contain injected service URL {backend_url}")
        if b"did:web:campus.local" not in bundle:
            raise RuntimeError("Compiled bundle does not contain did:web:campus.local")
        print(f"  [OK] Bundle contains injected OPEN_CAMPUS_SERVICE={backend_url} & did:web:campus.local")

        font_bytes = wait_http_ok(
            f"{web_url}/assets/assets/fonts/inter/InterVariable.woff2",
            timeout=15.0,
            label="InterVariable font",
        )
        if len(font_bytes) < 10_000:
            raise RuntimeError(f"Unexpected font asset size: {len(font_bytes)}")
        print(f"  [OK] Font asset served ({len(font_bytes):,} bytes)")

        print("\nALL FULL-STACK E2E CHECKS PASSED")
    except Exception:
        print("\n--- E2E FAILED ---")
        for name in ("backend.log", "web.log"):
            p = data_dir / name
            if p.exists():
                tail = p.read_text(errors="replace").splitlines()[-30:]
                if tail:
                    print(f"\n[{name} tail]")
                    print("\n".join(tail))
        raise
    finally:
        cleanup()


if __name__ == "__main__":
    main()
