#!/usr/bin/env python3
"""Live HTTP smoke test for the Open Campus XRPC backend.

Usage:
    python3 scripts/smoke.py [BASE_URL]
    python3 scripts/smoke.py --ephemeral
    BASE_URL=http://localhost:3000 python3 scripts/smoke.py
"""
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

BASE = os.environ.get("BASE_URL", "http://localhost:3000").rstrip("/")
FAILURES = []


def _find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def isolated_backend_env(data_dir: Path, port: int) -> dict[str, str]:
    env = {key: value for key, value in os.environ.items() if not key.startswith("OPEN_CAMPUS_")}
    env.update({
        "OPEN_CAMPUS_HOST": "127.0.0.1",
        "OPEN_CAMPUS_PORT": str(port),
        "OPEN_CAMPUS_PUBLIC_URL": f"http://127.0.0.1:{port}",
        "OPEN_CAMPUS_ENV": "development",
        "OPEN_CAMPUS_DATA_DIR": str(data_dir),
        "OPEN_CAMPUS_DB_PATH": str(data_dir / "open-campus.db"),
        "OPEN_CAMPUS_BLOB_DIR": str(data_dir / "blobs"),
    })
    return env


def _run_ephemeral() -> None:
    global BASE
    root = Path(__file__).resolve().parent.parent
    manifest = root / "Cargo.toml"
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    server_bin = target_dir / "debug" / "open-campus-server"
    subprocess.run(
        ["cargo", "build", "--manifest-path", str(manifest), "--bin", "open-campus-server"],
        check=True,
    )

    port = _find_free_port()
    data_dir = Path(tempfile.mkdtemp(prefix="open-campus-smoke-"))
    env = isolated_backend_env(data_dir, port)
    BASE = env["OPEN_CAMPUS_PUBLIC_URL"]
    log_path = data_dir / "server.log"
    proc = None
    try:
        with open(log_path, "w") as log_file:
            proc = subprocess.Popen(
                [str(server_bin)],
                env=env,
                stdout=log_file,
                stderr=subprocess.STDOUT,
            )
            deadline = time.monotonic() + 15.0
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    raise RuntimeError(f"open-campus-server exited early:\n{log_path.read_text(errors='replace')}")
                try:
                    with urllib.request.urlopen(f"{BASE}/health", timeout=2) as r:
                        if r.status == 200:
                            break
                except Exception:
                    time.sleep(0.1)
            else:
                raise RuntimeError(f"Timed out waiting for {BASE}/health")
            run_suite()
    finally:
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=3)
        shutil.rmtree(data_dir, ignore_errors=True)


def req(method, path, body=None, token=None, content_type="application/json", expect_status=200):
    url = BASE + path
    headers = {}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    data = None
    if body is not None:
        if isinstance(body, (dict, list)):
            data = json.dumps(body).encode("utf-8")
            headers["Content-Type"] = content_type
        elif isinstance(body, bytes):
            data = body
            headers["Content-Type"] = content_type
        else:
            data = str(body).encode("utf-8")
            headers["Content-Type"] = content_type

    r = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(r, timeout=15) as resp:
            raw = resp.read()
            status = resp.status
            ct = resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as e:
        raw = e.read()
        status = e.code
        ct = e.headers.get("Content-Type", "")
    except Exception as e:
        FAILURES.append(f"{method} {path}: {e}")
        return None, 0, ""

    parsed = raw
    if "application/json" in ct:
        try:
            parsed = json.loads(raw.decode("utf-8"))
        except Exception as e:
            FAILURES.append(f"{method} {path}: invalid JSON ({e})")
            return None, status, ct

    if expect_status is not None and status != expect_status:
        FAILURES.append(f"{method} {path}: expected {expect_status}, got {status}: {str(parsed)[:200]}")
    return parsed, status, ct


def check(cond, label):
    if cond:
        print(f"  [OK] {label}")
    else:
        print(f"  [FAIL] {label}")
        FAILURES.append(label)


def run_suite():
    suffix = uuid.uuid4().hex[:8]
    print(f"Running Open Campus smoke test against {BASE} (run={suffix})")

    # 1. Health & Sync
    health, _, _ = req("GET", "/health")
    check(isinstance(health, dict) and health.get("status") == "ok", "GET /health")

    all_status, _, _ = req("GET", "/admin/sync/status/all")
    check(
        isinstance(all_status, dict)
        and all_status.get("dlxy", {}).get("source") == "dlxy"
        and all_status.get("xym", {}).get("source") == "xym",
        f"GET /admin/sync/status/all ({all_status})",
    )

    desc, _, _ = req("GET", "/xrpc/com.atproto.server.describeServer")
    check(isinstance(desc, dict) and bool(desc.get("availableUserDomains")), "describeServer")

    # 2. Auth flow
    handle_a = f"smokea{suffix}.campus.local"
    handle_b = f"smokeb{suffix}.campus.local"
    a, _, _ = req("POST", "/xrpc/com.atproto.server.createAccount", {
        "handle": handle_a,
        "email": f"smokea{suffix}@campus.local",
        "password": "password123",
    })
    b, _, _ = req("POST", "/xrpc/com.atproto.server.createAccount", {
        "handle": handle_b,
        "email": f"smokeb{suffix}@campus.local",
        "password": "password123",
    })
    check(bool(a and a.get("accessJwt")), f"createAccount {handle_a}")
    check(bool(b and b.get("accessJwt")), f"createAccount {handle_b}")
    if not (a and b and a.get("accessJwt") and b.get("accessJwt")):
        sys.exit(1)

    tok_a, did_a = a["accessJwt"], a["did"]
    tok_b, did_b = b["accessJwt"], b["did"]

    sess, _, _ = req("POST", "/xrpc/com.atproto.server.createSession", {
        "identifier": handle_a,
        "password": "password123",
    })
    check(bool(sess and sess.get("did") == did_a), "createSession")

    gs, _, _ = req("GET", "/xrpc/com.atproto.server.getSession", token=tok_a)
    check(bool(gs and gs.get("did") == did_a), "getSession")

    rf, _, _ = req("POST", "/xrpc/com.atproto.server.refreshSession", token=a["refreshJwt"])
    check(bool(rf and rf.get("accessJwt")), "refreshSession")

    # 2b. Self-hosted PLC, did:web, updateHandle + alias, App Passwords, Labeler & Migration search
    wk, _, _ = req("GET", "/.well-known/did.json")
    check(isinstance(wk, dict) and str(wk.get("id", "")).startswith("did:web:"), "GET /.well-known/did.json")

    plc_doc, _, _ = req("GET", f"/plc/{did_a}")
    check(isinstance(plc_doc, dict) and plc_doc.get("id") == did_a, "GET /plc/{did}")

    new_handle_a = f"smokea2{suffix}.campus.local"
    _, st_uh, _ = req("POST", "/xrpc/com.atproto.identity.updateHandle", {"handle": new_handle_a}, token=tok_a)
    check(st_uh == 200, "updateHandle")
    rh_old, _, _ = req("GET", f"/xrpc/com.atproto.identity.resolveHandle?{urllib.parse.urlencode({'handle': handle_a})}")
    check(isinstance(rh_old, dict) and rh_old.get("did") == did_a, "resolveHandle via old alias")
    handle_a = new_handle_a

    ap, _, _ = req("POST", "/xrpc/com.atproto.server.createAppPassword", {"name": f"bot-{suffix}"}, token=tok_a)
    check(isinstance(ap, dict) and bool(ap.get("password")), "createAppPassword")
    if isinstance(ap, dict) and ap.get("password"):
        ap_sess, _, _ = req("POST", "/xrpc/com.atproto.server.createSession", {
            "identifier": handle_a,
            "password": ap["password"],
        })
        check(bool(ap_sess and ap_sess.get("accessJwt")), "createSession via app password")
        req("POST", "/xrpc/com.atproto.server.revokeAppPassword", {"name": f"bot-{suffix}"}, token=tok_a)

    def is_canonical_cidv1_raw(cid):
        alphabet = "abcdefghijklmnopqrstuvwxyz234567"
        return (
            isinstance(cid, str)
            and len(cid) == 59
            and cid.startswith("bafkrei")
            and all(ch in alphabet for ch in cid[1:])
            and alphabet.index(cid[7]) < 8
            and (alphabet.index(cid[-1]) & 0b11) == 0
        )

    lbl, _, _ = req("GET", "/xrpc/app.bsky.labeler.getServices")
    check(
        isinstance(lbl, dict)
        and len(lbl.get("views", [])) >= 1
        and all(is_canonical_cidv1_raw(v.get("cid")) for v in lbl.get("views", [])),
        "getLabelerServices returns Campus Labeler with canonical CID",
    )

    fgs, _, _ = req("GET", "/xrpc/app.bsky.feed.getFeedGenerators")
    check(
        isinstance(fgs, dict)
        and len(fgs.get("feeds", [])) >= 4
        and all(is_canonical_cidv1_raw(f.get("cid")) for f in fgs.get("feeds", [])),
        "getFeedGenerators returns canonical CIDs",
    )

    sh, _, _ = req("GET", f"/xrpc/org.openncut.migration.searchShadow?{urllib.parse.urlencode({'q': 'test'})}")
    check(isinstance(sh, dict) and isinstance(sh.get("shadows"), list), "org.openncut.migration.searchShadow")

    # 3. Blob upload & serve
    png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde"
    blob_res, _, _ = req("POST", "/xrpc/com.atproto.repo.uploadBlob", body=png, token=tok_a, content_type="image/png")
    blob_cid = blob_res["blob"]["ref"]["$link"] if isinstance(blob_res, dict) else None
    check(bool(blob_cid), "uploadBlob")
    raw_blob, st_b, _ = req("GET", f"/blobs/{blob_cid}")
    check(st_b == 200 and raw_blob == png, "GET /blobs/{cid}")

    # 4. applyWrites (the path social-app composer uses to post/reply/update)
    rkey = f"3ksmoke{suffix[:6]}"
    aw, _, _ = req("POST", "/xrpc/com.atproto.repo.applyWrites", {
        "repo": did_a,
        "validate": True,
        "writes": [
            {
                "$type": "com.atproto.repo.applyWrites#create",
                "collection": "app.bsky.feed.post",
                "rkey": rkey,
                "value": {
                    "$type": "app.bsky.feed.post",
                    "text": f"Smoke post {suffix}",
                    "embed": {
                        "$type": "app.bsky.embed.images",
                        "images": [{
                            "alt": "smoke",
                            "image": {"$type": "blob", "ref": {"$link": blob_cid}},
                        }],
                    },
                },
            },
            {
                "$type": "com.atproto.repo.applyWrites#create",
                "collection": "app.bsky.feed.post",
                "rkey": f"3kgallery{suffix[:6]}",
                "value": {
                    "$type": "app.bsky.feed.post",
                    "text": f"Smoke gallery {suffix}",
                    "embed": {
                        "$type": "app.bsky.embed.gallery",
                        "items": [
                            {
                                "$type": "app.bsky.embed.gallery#image",
                                "alt": f"gallery {i}",
                                "image": {"$type": "blob", "ref": {"$link": blob_cid}},
                                "aspectRatio": {"width": 100 + i, "height": 100},
                            }
                            for i in range(5)
                        ],
                    },
                },
            },
            {
                "$type": "com.atproto.repo.applyWrites#update",
                "collection": "app.bsky.actor.profile",
                "rkey": "self",
                "value": {
                    "$type": "app.bsky.actor.profile",
                    "displayName": f"SmokeA {suffix}",
                },
            },
        ],
    }, token=tok_a)
    post_uri = aw["results"][0]["uri"] if isinstance(aw, dict) and aw.get("results") else None
    post_cid = aw["results"][0]["cid"] if isinstance(aw, dict) and aw.get("results") else None
    gallery_uri = aw["results"][1]["uri"] if isinstance(aw, dict) and aw.get("results") else None
    check(bool(post_uri and post_cid), "applyWrites create post + update profile")
    check(bool(gallery_uri), "applyWrites create gallery post")
    if gallery_uri:
        gallery_rkey = gallery_uri.rsplit("/", 1)[-1]
        rec, _, _ = req(
            "GET",
            f"/xrpc/com.atproto.repo.getRecord?{urllib.parse.urlencode({'repo': did_a, 'collection': 'app.bsky.feed.post', 'rkey': gallery_rkey})}",
        )
        rec_embed = rec.get("value", {}).get("embed", {}) if isinstance(rec, dict) else {}
        check(
            rec_embed.get("$type") == "app.bsky.embed.gallery"
            and len(rec_embed.get("items", [])) == 5
            and all(
                item.get("$type") == "app.bsky.embed.gallery#image"
                for item in rec_embed.get("items", [])
            ),
            "getRecord preserves gallery embed",
        )

    # 5. Interactions (follow, like, repost, reply) + notifications
    req("POST", "/xrpc/com.atproto.repo.createRecord", {
        "repo": did_b,
        "collection": "app.bsky.graph.follow",
        "record": {"$type": "app.bsky.graph.follow", "subject": did_a},
    }, token=tok_b)
    lk, _, _ = req("POST", "/xrpc/com.atproto.repo.createRecord", {
        "repo": did_b,
        "collection": "app.bsky.feed.like",
        "record": {"$type": "app.bsky.feed.like", "subject": {"uri": post_uri, "cid": post_cid}},
    }, token=tok_b)
    req("POST", "/xrpc/com.atproto.repo.applyWrites", {
        "repo": did_b,
        "writes": [
            {
                "$type": "com.atproto.repo.applyWrites#create",
                "collection": "app.bsky.feed.post",
                "value": {
                    "$type": "app.bsky.feed.post",
                    "text": f"Smoke reply 1 {suffix}",
                    "reply": {
                        "root": {"uri": post_uri, "cid": post_cid},
                        "parent": {"uri": post_uri, "cid": post_cid},
                    },
                },
            },
            {
                "$type": "com.atproto.repo.applyWrites#create",
                "collection": "app.bsky.feed.post",
                "value": {
                    "$type": "app.bsky.feed.post",
                    "text": f"Smoke reply 2 {suffix}",
                    "reply": {
                        "root": {"uri": post_uri, "cid": post_cid},
                        "parent": {"uri": post_uri, "cid": post_cid},
                    },
                },
            },
        ],
    }, token=tok_b)

    unread, _, _ = req("GET", "/xrpc/app.bsky.notification.getUnreadCount", token=tok_a)
    check(isinstance(unread, dict) and unread.get("count", 0) >= 4, f"unread notifications >= 4 ({unread})")

    # 5b. Image poll (create -> getPosts -> votePoll -> endPoll)
    poll_uri = None
    if blob_cid:
        blob_ref = (
            blob_res["blob"]
            if isinstance(blob_res, dict) and isinstance(blob_res.get("blob"), dict)
            else {
                "$type": "blob",
                "ref": {"$link": blob_cid},
                "mimeType": "image/png",
                "size": len(png),
            }
        )
        closes_at = (datetime.now(timezone.utc) + timedelta(hours=2)).isoformat().replace("+00:00", "Z")
        poll_rec, _, _ = req("POST", "/xrpc/com.atproto.repo.createRecord", {
            "repo": did_a,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": f"Smoke image poll {suffix}",
                "embed": {
                    "$type": "social.opencampus.embed.poll",
                    "options": [
                        {
                            "text": "Option A",
                            "image": {
                                "image": blob_ref,
                                "aspectRatio": {"width": 1, "height": 1},
                            },
                        },
                        {"text": "Option B"},
                    ],
                    "closesAt": closes_at,
                },
            },
        }, token=tok_a)
        poll_uri = poll_rec.get("uri") if isinstance(poll_rec, dict) else None
        check(bool(poll_uri), "createRecord image poll")

        if poll_uri:
            gp, _, _ = req(
                "GET",
                f"/xrpc/app.bsky.feed.getPosts?{urllib.parse.urlencode({'uris': poll_uri})}",
                token=tok_b,
            )
            poll_post = gp["posts"][0] if isinstance(gp, dict) and gp.get("posts") else {}
            poll_embed = poll_post.get("embed", {}) if isinstance(poll_post, dict) else {}
            poll_opts = poll_embed.get("options", []) if isinstance(poll_embed.get("options"), list) else []
            check(
                poll_embed.get("$type") == "social.opencampus.embed.poll#view"
                and len(poll_opts) == 2
                and poll_opts[0].get("image", {}).get("thumb", "").endswith(f"/blobs/{blob_cid}")
                and poll_opts[1].get("image") is None,
                "getPosts returns image poll view with option image",
            )
            check(
                poll_embed.get("showResults") is False and poll_embed.get("totalVotes") is None,
                "getPosts hides image poll results before voting",
            )

            vp, _, _ = req("POST", "/xrpc/social.opencampus.feed.votePoll", {
                "post": poll_uri,
                "option": 0,
            }, token=tok_b)
            voted_poll = vp.get("poll", {}) if isinstance(vp, dict) else {}
            voted_opts = voted_poll.get("options", []) if isinstance(voted_poll.get("options"), list) else []
            check(
                voted_poll.get("showResults") is True
                and voted_poll.get("totalVotes") == 1
                and voted_poll.get("viewerVote") == 0
                and len(voted_opts) == 2
                and voted_opts[0].get("votes") == 1,
                "votePoll reveals results and counts option 0",
            )

            ep_res, _, _ = req("POST", "/xrpc/social.opencampus.feed.endPoll", {
                "post": poll_uri,
            }, token=tok_a)
            ended_poll = ep_res.get("poll", {}) if isinstance(ep_res, dict) else {}
            ended_opts = ended_poll.get("options", []) if isinstance(ended_poll.get("options"), list) else []
            check(
                ended_poll.get("isClosed") is True
                and len(ended_opts) == 2
                and ended_opts[0].get("image", {}).get("thumb", "").endswith(f"/blobs/{blob_cid}"),
                "endPoll closes image poll and keeps option image",
            )

    # 6. Feeds, ThreadV2 (with handle URI & branchingFactor=1), Search
    tl, _, _ = req("GET", "/xrpc/app.bsky.feed.getTimeline", token=tok_b)
    check(isinstance(tl, dict) and any(i["post"]["uri"] == post_uri for i in tl.get("feed", [])), "getTimeline contains smoke post")
    gallery_post = next(
        (i["post"] for i in tl.get("feed", []) if i["post"]["uri"] == gallery_uri),
        None,
    ) if isinstance(tl, dict) else None
    gallery_view = (gallery_post or {}).get("embed", {})
    check(
        gallery_view.get("$type") == "app.bsky.embed.gallery#view"
        and len(gallery_view.get("items", [])) == 5
        and all(
            item.get("$type") == "app.bsky.embed.gallery#viewImage"
            and item.get("thumbnail", "").endswith(blob_cid)
            and item.get("fullsize", "").endswith(blob_cid)
            and item.get("aspectRatio", {}).get("width", 0) > 0
            for item in gallery_view.get("items", [])
        ),
        "getTimeline renders gallery view",
    )

    handle_uri = f"at://{handle_a}/app.bsky.feed.post/{rkey}"
    t2_qs = urllib.parse.urlencode({"anchor": handle_uri, "below": 10, "branchingFactor": 1, "sort": "oldest"})
    t2, _, _ = req("GET", f"/xrpc/app.bsky.unspecced.getPostThreadV2?{t2_qs}", token=tok_b)
    check(isinstance(t2, dict) and len(t2.get("thread", [])) == 3, "getPostThreadV2 (branchingFactor=1 returns root + both replies)")

    sp, _, _ = req("GET", f"/xrpc/app.bsky.feed.searchPosts?{urllib.parse.urlencode({'q': suffix})}", token=tok_b)
    check(isinstance(sp, dict) and len(sp.get("posts", [])) >= 2, "searchPosts")

    # 7. v1.139 social-app endpoints
    for ep in [
        "/xrpc/app.bsky.ageassurance.getConfig",
        "/xrpc/app.bsky.ageassurance.getState",
        "/xrpc/app.bsky.notification.getGroupedNotifications",
        "/xrpc/app.bsky.unspecced.getTrends",
        "/xrpc/app.bsky.unspecced.getSuggestedFeeds",
        "/xrpc/app.bsky.draft.getDrafts",
        "/xrpc/app.bsky.bookmark.getBookmarks",
    ]:
        _, st, _ = req("GET", ep, token=tok_a)
        check(st == 200, f"GET {ep}")

    # 8. External image proxy is gone; only local /blobs/<cid> is served
    _, st, _ = req(
        "GET",
        f"/proxy/image?{urllib.parse.urlencode({'url': 'https://example.com/pic.jpg'})}",
        expect_status=404,
    )
    check(st == 404, "external image proxy is disabled")

    # 8b. Backend translation endpoint requires auth and returns 503 until configured
    _, st, _ = req(
        "POST",
        "/xrpc/app.openncut.translate.text",
        {"text": "Hello", "targetLanguage": "zh-CN"},
        expect_status=401,
    )
    check(st == 401, "app.openncut.translate.text requires auth")
    tr, st, _ = req(
        "POST",
        "/xrpc/app.openncut.translate.text",
        {"text": "Hello", "targetLanguage": "zh-CN"},
        token=tok_a,
        expect_status=None,
    )
    check(
        (st == 503 and isinstance(tr, dict) and tr.get("error") == "ServiceUnavailable")
        or (st == 200 and isinstance(tr, dict) and bool(tr.get("translatedText"))),
        "app.openncut.translate.text returns 503 when unconfigured (or 200 when configured)",
    )

    # 9. Cleanup like & post via applyWrites delete
    like_rkey = lk["uri"].rsplit("/", 1)[-1]
    req("POST", "/xrpc/com.atproto.repo.applyWrites", {
        "repo": did_b,
        "writes": [{"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.like", "rkey": like_rkey}],
    }, token=tok_b)
    req("POST", "/xrpc/com.atproto.repo.applyWrites", {
        "repo": did_a,
        "writes": [{"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.post", "rkey": rkey}],
    }, token=tok_a)
    if gallery_uri:
        req("POST", "/xrpc/com.atproto.repo.applyWrites", {
            "repo": did_a,
            "writes": [{"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.post", "rkey": gallery_uri.rsplit("/", 1)[-1]}],
        }, token=tok_a)
    if poll_uri:
        req("POST", "/xrpc/com.atproto.repo.applyWrites", {
            "repo": did_a,
            "writes": [{"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.post", "rkey": poll_uri.rsplit("/", 1)[-1]}],
        }, token=tok_a)
    check(True, "applyWrites delete cleanup")

    check_bookmarks_and_search(suffix, did_a, tok_a, tok_b)
    check_moderation(did_a, did_b, tok_b)

    if FAILURES:
        print(f"\nFAILED ({len(FAILURES)} failures):")
        for f in FAILURES:
            print(f"  - {f}")
        sys.exit(1)
    print("\nALL SMOKE CHECKS PASSED")


def check_bookmarks_and_search(suffix, author, author_token, viewer_token):
    post, _, _ = req("POST", "/xrpc/com.atproto.repo.createRecord", {
        "repo": author,
        "collection": "app.bsky.feed.post",
        "record": {"$type": "app.bsky.feed.post", "text": f"校园二手市场 {suffix} #交换"},
    }, token=author_token)
    if not isinstance(post, dict) or not post.get("uri"):
        check(False, "create Chinese search fixture")
        return
    subject = {"uri": post["uri"], "cid": post["cid"]}
    hot, _, _ = req("GET", "/xrpc/app.bsky.feed.getFeed?feed=hot-24h")
    check(isinstance(hot, dict) and isinstance(hot.get("feed"), list) and bool(hot["feed"]),
          "hot-24h returns ranked posts")
    for method, field in [("getTrends", "trends"), ("getTrendingTopics", "topics")]:
        result, _, _ = req("GET", f"/xrpc/app.bsky.unspecced.{method}?limit=25")
        check(isinstance(result, dict) and any(t.get("link", "").startswith("/search?q=%23")
              for t in result.get(field, [])), f"{method} returns linked hashtags")
    for term in ["二手市场", "二手"]:
        query = urllib.parse.urlencode({"q": f"{term} {suffix}", "author": author, "tag": "交换"})
        result, _, _ = req("GET", f"/xrpc/app.bsky.feed.searchPosts?{query}")
        check(isinstance(result, dict) and [p["uri"] for p in result["posts"]] == [post["uri"]],
              f"searchPosts matches {term} with author and tag filters")

    bookmarks_url = "/xrpc/app.bsky.bookmark.getBookmarks"
    req("GET", bookmarks_url, expect_status=401)
    for _ in range(2):
        req("POST", "/xrpc/app.bsky.bookmark.createBookmark", subject, token=viewer_token)
    page, _, _ = req("GET", bookmarks_url, token=viewer_token)
    saved = page.get("bookmarks", []) if isinstance(page, dict) else []
    check(len(saved) == 1 and saved[0]["subject"] == subject
          and saved[0]["item"]["$type"] == "app.bsky.feed.defs#postView"
          and saved[0]["item"]["bookmarkCount"] == 1 and saved[0]["item"]["viewer"]["bookmarked"],
          "duplicate bookmark returns one typed post with viewer state")
    private, _, _ = req("GET", bookmarks_url, token=author_token)
    check(private == {"bookmarks": []}, "bookmarks are private to their owner")

    req("POST", "/xrpc/com.atproto.repo.deleteRecord", {
        "repo": author, "collection": "app.bsky.feed.post", "rkey": post["uri"].rsplit("/", 1)[-1],
    }, token=author_token)
    removed, _, _ = req("GET", bookmarks_url, token=viewer_token)
    missing = {"$type": "app.bsky.feed.defs#notFoundPost", "uri": post["uri"], "notFound": True}
    check(isinstance(removed, dict) and any(b["subject"] == subject and b["item"] == missing
          for b in removed.get("bookmarks", [])), "deleted post retains its bookmarked strong reference")
    req("POST", "/xrpc/app.bsky.bookmark.deleteBookmark", {"uri": post["uri"]}, token=viewer_token)
    empty, _, _ = req("GET", bookmarks_url, token=viewer_token)
    check(empty == {"bookmarks": []}, "deleteBookmark clears the saved reference")


def check_moderation(subject, viewer, token):
    req("POST", "/xrpc/app.bsky.graph.muteActor", {"actor": subject}, token=token)
    muted, _, _ = req("GET", "/xrpc/app.bsky.graph.getMutes", token=token)
    check(any(p["did"] == subject for p in muted["mutes"]), "getMutes includes muted actor")
    req("POST", "/xrpc/app.bsky.graph.unmuteActor", {"actor": subject}, token=token)

    collection = "app.bsky.graph.block"
    block, _, _ = req("POST", "/xrpc/com.atproto.repo.createRecord", {
        "repo": viewer, "collection": collection, "record": {"$type": collection, "subject": subject},
    }, token=token)
    blocked, _, _ = req("GET", "/xrpc/app.bsky.graph.getBlocks", token=token)
    check(any(p["viewer"].get("blocking") == block["uri"] for p in blocked["blocks"]), "getBlocks returns block URI")
    req("POST", "/xrpc/com.atproto.repo.deleteRecord", {
        "repo": viewer, "collection": collection, "rkey": block["uri"].rsplit("/", 1)[-1],
    }, token=token)

    report, _, _ = req("POST", "/xrpc/com.atproto.moderation.createReport", {
        "reasonType": "com.atproto.moderation.defs#reasonOther",
        "reason": "End-to-end smoke check", "subject": {"$type": "com.atproto.admin.defs#repoRef", "did": subject},
    }, token=token)
    check(isinstance(report.get("id"), int) and report.get("reportedBy") == viewer, "createReport recorded")


def main():
    global BASE
    if len(sys.argv) > 1 and sys.argv[1] == "--ephemeral":
        _run_ephemeral()
        return
    if len(sys.argv) > 1:
        BASE = sys.argv[1].rstrip("/")
    run_suite()


if __name__ == "__main__":
    main()
