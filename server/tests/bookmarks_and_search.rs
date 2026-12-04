use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use open_campus_server::{
    auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc::build_router,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tower::ServiceExt;
use urlencoding::encode;

const ALICE: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const BOB: &str = "did:plc:bbbbbbbbbbbbbbbbbbbbbbbb";
const DAY: &str = "2025-03-01T00:00:00Z";
const CREATE: &str = "app.bsky.bookmark.createBookmark";
const DELETE: &str = "app.bsky.bookmark.deleteBookmark";
const LIST: &str = "app.bsky.bookmark.getBookmarks";
const SEARCH: &str = "app.bsky.feed.searchPosts";
const SEARCH_V2: &str = "app.bsky.feed.searchPostsV2";

struct Campus {
    db: Db,
    router: Router,
    alice: String,
    bob: String,
}

impl Campus {
    fn new() -> Self {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle) in [(ALICE, "alice.campus.test"), (BOB, "bob.campus.test")] {
                conn.execute(
                    "INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, ?3)",
                    params![did, handle, DAY],
                )
                .unwrap();
            }
        });
        Self::from_db(db)
    }

    fn from_db(db: Db) -> Self {
        let cfg = Config::from_env();
        let token = |did| issue_tokens(did, &cfg.jwt_secret).unwrap().0;
        let (alice, bob) = (token(ALICE), token(BOB));
        let router = build_router(AppState::new(cfg, db.clone()));
        Self {
            db,
            router,
            alice,
            bob,
        }
    }

    fn post(&self, author: &str, key: &str, text: &str, time: &str) -> String {
        let uri = format!("at://{author}/app.bsky.feed.post/{key}");
        self.db.with_conn(|conn| conn.execute(
            "INSERT INTO posts(uri, rkey, cid, author_did, text, created_at) VALUES (?1, ?2, 'test-cid', ?3, ?4, ?5)",
            params![uri, key, author, text, time],
        ).unwrap());
        uri
    }

    async fn call(
        &self,
        method: &str,
        token: Option<&str>,
        body: Option<Value>,
        expected: StatusCode,
    ) -> Value {
        let path = format!("/xrpc/{method}");
        let mut req = if body.is_some() {
            Request::post(path)
        } else {
            Request::get(path)
        };
        if let Some(token) = token {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let req = req
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |v| Body::from(v.to_string())))
            .unwrap();
        let response = self.router.clone().oneshot(req).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
        assert_eq!(
            status,
            expected,
            "{method}: {}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn get(&self, method: &str, token: Option<&str>) -> Value {
        self.call(method, token, None, StatusCode::OK).await
    }

    async fn save(&self, uri: &str, cid: &str) {
        let response = self
            .call(
                CREATE,
                Some(&self.alice),
                Some(json!({"uri": uri, "cid": cid})),
                StatusCode::OK,
            )
            .await;
        assert_eq!(response, json!({}));
    }

    async fn search(&self, text: &str, filters: &str) -> Value {
        self.get(&format!("{SEARCH}?q={}&{filters}", encode(text)), None)
            .await
    }

    async fn results(&self, text: &str, filters: &str) -> Vec<String> {
        post_uris(&self.search(text, filters).await)
    }
}

fn post_uris(page: &Value) -> Vec<String> {
    page["posts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["uri"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn private_bookmarks_use_canonical_uris_and_surface_viewer_state() {
    let c = Campus::new();
    let uri = c.post(BOB, "one", "租房信息", DAY);
    let old = format!("at://{BOB}/app.bsky.feed.post/old-key");
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO uri_redirects VALUES (?1, ?2, ?3)",
            params![old, uri, DAY],
        )
        .unwrap()
    });
    c.save("at://bob.campus.test/app.bsky.feed.post/one", "first")
        .await;
    let initial = c.get(LIST, Some(&c.alice)).await;
    c.save(&old, "test-cid").await;
    c.save(&uri, "test-cid").await;
    let page = c.get(LIST, Some(&c.alice)).await;
    assert_eq!(page["bookmarks"].as_array().unwrap().len(), 1);
    assert!(page.get("cursor").is_none());
    let saved = &page["bookmarks"][0];
    assert_eq!(saved["subject"], json!({"uri":uri, "cid":"test-cid"}));
    assert_eq!(saved["createdAt"], initial["bookmarks"][0]["createdAt"]);
    assert_eq!(saved["item"]["$type"], "app.bsky.feed.defs#postView");
    assert_eq!(saved["item"]["uri"], uri);
    assert_eq!(saved["item"]["bookmarkCount"], 1);
    assert_eq!(saved["item"]["viewer"]["bookmarked"], true);

    assert_eq!(c.get(LIST, Some(&c.bob)).await, json!({"bookmarks":[]}));
    c.call(
        DELETE,
        Some(&c.bob),
        Some(json!({"uri":uri})),
        StatusCode::OK,
    )
    .await;
    let lookup = format!("app.bsky.feed.getPosts?uris={}", encode(&uri));
    let other = c.get(&lookup, Some(&c.bob)).await;
    assert_eq!(other["posts"][0]["bookmarkCount"], 1);
    assert_eq!(other["posts"][0]["viewer"]["bookmarked"], false);
    assert!(
        c.get(&lookup, None).await["posts"][0]["viewer"]
            .get("bookmarked")
            .is_none()
    );
    let feed = c
        .get(
            "app.bsky.feed.getAuthorFeed?actor=bob.campus.test",
            Some(&c.alice),
        )
        .await;
    assert_eq!(feed["feed"][0]["post"]["viewer"]["bookmarked"], true);

    for target in [&old, &uri] {
        assert_eq!(
            c.call(
                DELETE,
                Some(&c.alice),
                Some(json!({"uri":target})),
                StatusCode::OK
            )
            .await,
            json!({})
        );
    }
    let post = &c.get(&lookup, Some(&c.alice)).await["posts"][0];
    assert_eq!(post["bookmarkCount"], 0);
    assert_eq!(post["viewer"]["bookmarked"], false);
    assert_eq!(c.get(LIST, Some(&c.alice)).await, json!({"bookmarks":[]}));
}

#[tokio::test]
async fn rehoming_posts_deduplicates_bookmarks_and_keeps_them_deletable_by_old_uri() {
    let c = Campus::new();
    let old = c.post(BOB, "moved", "校园新闻", DAY);
    let new = format!("at://{ALICE}/app.bsky.feed.post/moved");
    c.save(&old, "test-cid").await;
    c.save(&new, "test-cid").await;
    c.db.with_conn_mut(|conn| {
        let tx = conn.transaction().unwrap();
        open_campus_server::db::rehome_user_data_tx(&tx, BOB, ALICE, DAY).unwrap();
        tx.commit().unwrap();
    });
    let page = c.get(LIST, Some(&c.alice)).await;
    assert_eq!(page["bookmarks"].as_array().unwrap().len(), 1);
    assert_eq!(page["bookmarks"][0]["subject"]["uri"], new);
    assert_eq!(page["bookmarks"][0]["item"]["bookmarkCount"], 1);
    c.call(
        DELETE,
        Some(&c.alice),
        Some(json!({"uri":old})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(c.get(LIST, Some(&c.alice)).await, json!({"bookmarks":[]}));
}

#[tokio::test]
async fn saved_strong_refs_paginate_across_ties_and_survive_deletion() {
    let c = Campus::new();
    let mut uris = Vec::new();
    for key in ["a", "b", "c", "d"] {
        let uri = c.post(BOB, key, "活动", DAY);
        c.save(&uri, "original-cid").await;
        uris.push(uri);
    }
    c.db.with_conn(|conn| {
        conn.execute("UPDATE bookmarks SET created_at = ?1", [DAY])
            .unwrap();
        conn.execute("DELETE FROM posts WHERE uri = ?1", [&uris[2]])
            .unwrap();
    });
    let first = c.get(&format!("{LIST}?limit=2"), Some(&c.alice)).await;
    assert_eq!(first["bookmarks"][0]["subject"]["uri"], uris[3]);
    let deleted = &first["bookmarks"][1];
    assert_eq!(
        deleted["subject"],
        json!({"uri":uris[2],"cid":"original-cid"})
    );
    assert_eq!(
        deleted["item"],
        json!({"$type":"app.bsky.feed.defs#notFoundPost","uri":uris[2],"notFound":true})
    );
    let cursor = first["cursor"].as_str().unwrap();
    assert_eq!(cursor, format!("{DAY}|{}", uris[2]));
    let last = c
        .get(
            &format!("{LIST}?limit=2&cursor={}", encode(cursor)),
            Some(&c.alice),
        )
        .await;
    assert_eq!(last["bookmarks"].as_array().unwrap().len(), 2);
    assert_eq!(last["bookmarks"][0]["subject"]["uri"], uris[1]);
    assert_eq!(last["bookmarks"][1]["subject"]["uri"], uris[0]);
    assert!(last.get("cursor").is_none());
}

#[tokio::test]
async fn bookmark_auth_collection_and_input_errors() {
    let c = Campus::new();
    let unsupported = json!({"uri":"at://bob.campus.test/app.bsky.feed.like/one","cid":"cid"});
    for method in [CREATE, DELETE] {
        let err = c
            .call(
                method,
                Some(&c.alice),
                Some(unsupported.clone()),
                StatusCode::BAD_REQUEST,
            )
            .await;
        assert_eq!(err["error"], "UnsupportedCollection");
    }
    for (method, body) in [
        (CREATE, Some(unsupported.clone())),
        (DELETE, Some(unsupported)),
        (LIST, None),
    ] {
        assert_eq!(
            c.call(method, None, body, StatusCode::UNAUTHORIZED).await["error"],
            "AuthenticationRequired"
        );
    }
    for input in [
        json!({"uri":"at://bob.campus.test/app.bsky.feed.post/one"}),
        json!({"uri":"at://bob.campus.test/app.bsky.feed.post/one","cid":" "}),
        json!({"uri":"http://bob.campus.test/app.bsky.feed.post/one","cid":"cid"}),
        json!({"uri":"at://bob.campus.test/app.bsky.feed.post/one/extra","cid":"cid"}),
    ] {
        assert_eq!(
            c.call(CREATE, Some(&c.alice), Some(input), StatusCode::BAD_REQUEST)
                .await["error"],
            "InvalidRequest"
        );
    }
    for query in ["limit=0", "limit=101", "limit=no", "cursor=broken"] {
        c.call(
            &format!("{LIST}?{query}"),
            Some(&c.alice),
            None,
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
}

#[tokio::test]
async fn search_combines_trigrams_short_terms_and_literal_phrases() {
    let c = Campus::new();
    let hit = c.post(ALICE, "a", "校园二手市场 red fox 猫", DAY);
    let other = c.post(BOB, "b", "二手 red small fox", DAY);
    c.post(BOB, "c", "无需匹配", DAY);
    for q in [
        "二手市场",
        "二手市场 猫",
        "二手 猫",
        "市场 red",
        "\"red fox\"",
        "red fox 猫",
    ] {
        assert_eq!(c.results(q, "").await, [hit.as_str()], "{q}");
    }
    assert_eq!(c.results("二手", "").await, [other.clone(), hit.clone()]);
    assert_eq!(c.results("red fox", "").await, [other.clone(), hit.clone()]);
    assert_eq!(c.search("   ", "").await, json!({"posts":[]}));

    // Remove this document from the index only. The same live endpoint must now
    // miss its trigram but still find its two-character substring in posts.text.
    c.db.with_conn(|conn| conn.execute(
        "INSERT INTO posts_fts(posts_fts,rowid,text) SELECT 'delete',rowid,text FROM posts WHERE uri = ?1", [&hit],
    ).unwrap());
    assert!(c.results("二手市场", "").await.is_empty());
    assert_eq!(c.results("二手", "").await, [other, hit]);
}

#[tokio::test]
async fn operators_quotes_and_like_wildcards_are_literals() {
    let c = Campus::new();
    let literal = c.post(
        ALICE,
        "a",
        r#"OR NEAR NOT * a"b 50% _ tag:word back\slash"#,
        DAY,
    );
    c.post(BOB, "b", "a b tag random", DAY);
    for query in [
        "OR",
        "NEAR",
        "NOT",
        "*",
        "%",
        "_",
        "\"",
        "a\"b",
        "\"a\"\"b\"",
        "tag:word",
        "\" OR *",
        "\\",
        "50%",
    ] {
        assert_eq!(c.results(query, "").await, [literal.as_str()], "{query}");
    }
    for query in ["absent OR random", "tag:*", "NEAR(random)"] {
        assert!(c.results(query, "").await.is_empty(), "{query}");
    }
}

#[tokio::test]
async fn search_filters_actor_date_and_repeated_tags_before_pagination() {
    let c = Campus::new();
    let old = c.post(ALICE, "old", "校园信息 #旧书", DAY);
    let tagged = c.post(
        ALICE,
        "tagged",
        "校园信息 #旧书",
        "2025-03-02T08:00:00.123456789+08:00",
    );
    let plain = c.post(
        BOB,
        "plain",
        "校园信息 #旧书 #MarketPlace",
        "2025-03-03T00:00:00Z",
    );
    let facets = json!([{"features":[{"$type":"app.bsky.richtext.facet#tag","tag":"Market"}]}]);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET facets_json = ?1 WHERE uri = ?2",
            params![facets.to_string(), tagged],
        )
        .unwrap()
    });
    for actor in [ALICE, "alice.campus.test"] {
        assert_eq!(
            c.results("校园信息", &format!("author={actor}")).await,
            [tagged.clone(), old.clone()]
        );
    }
    assert!(c.results("校园信息", "author=absent.test").await.is_empty());
    assert_eq!(
        c.results("校园信息", "since=2025-03-01&until=2025-03-03")
            .await,
        [tagged.clone(), old.clone()]
    );
    let inclusive = "since=2025-03-02T00:00:00.123456789Z&until=2025-03-02T00:00:00.123456790Z";
    assert_eq!(c.results("校园信息", inclusive).await, [tagged.as_str()]);
    assert_eq!(
        c.results("校园信息", "until=2025-03-02T00:00:00.123456789Z")
            .await,
        [old]
    );
    let tags = format!("tag=%23mArKeT&tag={}&limit=1", encode("旧书"));
    let page = c.search("校园信息", &tags).await;
    assert_eq!(post_uris(&page), [tagged]);
    assert!(page.get("cursor").is_none());
    assert_eq!(c.results("校园信息", "tag=MARKETPLACE").await, [plain]);
}

#[tokio::test]
async fn web_search_v2_accepts_keyword_tags_and_recent_cursor() {
    let c = Campus::new();
    let first = c.post(ALICE, "a", "求助 #校园", DAY);
    let second = c.post(BOB, "b", "求助 #旧书", "2025-03-02T00:00:00Z");
    c.post(ALICE, "c", "无关帖子 #校园生活", DAY);

    let search = format!(
        "{SEARCH_V2}?query={}&sort=recent&limit=1&allTime=true",
        encode("求助")
    );
    let page = c.get(&search, None).await;
    assert_eq!(post_uris(&page), [second.as_str()]);
    let cursor = encode(page["cursor"].as_str().unwrap());
    assert_eq!(
        post_uris(&c.get(&format!("{search}&cursor={cursor}"), None).await),
        [first.as_str()]
    );

    let tags = format!(
        "{SEARCH_V2}?query=&hashtags={}&hashtags={}",
        encode("校园"),
        encode("旧书")
    );
    assert_eq!(
        post_uris(&c.get(&tags, None).await),
        [second.as_str(), first.as_str()]
    );
    let filtered = format!("{tags}&excludeAuthors=bob.campus.test");
    assert_eq!(post_uris(&c.get(&filtered, None).await), [first.as_str()]);
    assert_eq!(
        post_uris(
            &c.get(&format!("{SEARCH_V2}?query=from%3Ame"), Some(&c.bob))
                .await
        )
        .len(),
        1
    );
    let from_me = c
        .get(
            &format!("{SEARCH_V2}?query={}%20from%3Ame", encode("求助")),
            Some(&c.alice),
        )
        .await;
    assert_eq!(post_uris(&from_me), [first]);
}

#[tokio::test]
async fn tag_search_matches_full_facets_and_ignores_url_fragments() {
    let c = Campus::new();
    let tag = "live house🚲";
    let display = format!("#{tag}");
    let body = format!("🦊 {display}，＃校园＃ https://example.org/#anchor");
    let tagged = c.post(ALICE, "full-tag", &body, DAY);
    let short = c.post(BOB, "short-tag", "#live", DAY);
    let start = body.find('#').unwrap();
    let facets = json!([{
        "index": {"byteStart": start, "byteEnd": start + display.len()},
        "features": [{"$type": "app.bsky.richtext.facet#tag", "tag": tag}]
    }]);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET facets_json = ?1 WHERE uri = ?2",
            params![facets.to_string(), tagged],
        )
        .unwrap()
    });

    for (search, expected) in [
        (tag, vec![tagged.as_str()]),
        ("live", vec![short.as_str()]),
        ("＃校园", vec![tagged.as_str()]),
        ("anchor", vec![]),
    ] {
        let path = format!("{SEARCH_V2}?query=&hashtags={}", encode(search));
        let page = c.get(&path, None).await;
        assert_eq!(post_uris(&page), expected, "tag {search}");
        if search == tag {
            assert_eq!(page["posts"][0]["record"]["facets"], facets);
        }
    }
}

#[tokio::test]
async fn search_applies_link_mention_language_and_quote_filters_before_pagination() {
    let c = Campus::new();
    let quoted = c.post(BOB, "quoted", "Original", DAY);
    let article = c.post(ALICE, "article", "Seminar news", DAY);
    let followup = c.post(
        ALICE,
        "followup",
        "Seminar followup",
        "2025-03-02T00:00:00Z",
    );
    let other = c.post(BOB, "other", "Seminar notes", "2025-03-03T00:00:00Z");
    let article_link = "https://library.campus.example/talk?a=1&b=2";
    let followup_link = "https://campus.example/notes";
    let facets = json!([{"features":[
        {"$type":"app.bsky.richtext.facet#link","uri":article_link},
        {"$type":"app.bsky.richtext.facet#mention","did":BOB},
    ]}]);
    let external = |uri| {
        json!({
            "$type":"app.bsky.embed.external",
            "external":{"uri":uri,"title":"Campus seminar","description":""},
        })
    };
    let quote = json!({
        "$type":"app.bsky.embed.record",
        "record":{"uri":quoted,"cid":"test-cid"},
    });
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET facets_json = ?1 WHERE uri = ?2",
            params![facets.to_string(), article],
        )
        .unwrap();
        for (uri, link) in [
            (&followup, followup_link),
            (&other, "https://notcampus.example"),
        ] {
            conn.execute(
                "UPDATE posts SET embed_json = ?1 WHERE uri = ?2",
                params![external(link).to_string(), uri],
            )
            .unwrap();
        }
        for (uri, record) in [
            (&article, json!({"langs":["en-US"],"embed":quote})),
            (&followup, json!({"langs":["en"]})),
        ] {
            conn.execute(
                "INSERT INTO post_records(uri, record_json) VALUES (?1, ?2)",
                params![uri, record.to_string()],
            )
            .unwrap();
        }
    });

    let base = format!("{SEARCH_V2}?query=Seminar&sort=recent");
    let domain = format!("{base}&domains=CAMPUS.EXAMPLE&languages=en&limit=1");
    let page = c.get(&domain, None).await;
    assert_eq!(post_uris(&page), [followup.as_str()]);
    let cursor = encode(page["cursor"].as_str().unwrap());
    let page = c.get(&format!("{domain}&cursor={cursor}"), None).await;
    assert_eq!(post_uris(&page), [article.as_str()]);
    assert!(page.get("cursor").is_none());

    for filters in [
        format!(
            "urls={}&urls={}",
            encode(article_link),
            encode(followup_link)
        ),
        "domains=campus.example".into(),
        "languages=en".into(),
    ] {
        let page = c.get(&format!("{base}&{filters}"), None).await;
        assert_eq!(post_uris(&page), [followup.as_str(), article.as_str()]);
    }
    for filters in [
        "mentions=bob.campus.test".into(),
        format!("mentions={BOB}"),
        format!("urls={}", encode(article_link)),
        format!("embeddedAtUris={}", encode(&quoted)),
        "domains=campus.example&excludeDomains=notcampus.example&excludeUrls=".to_owned()
            + &encode(followup_link),
    ] {
        let page = c.get(&format!("{base}&{filters}"), None).await;
        assert_eq!(post_uris(&page), [article.as_str()]);
    }
    for filters in [
        "excludeMentions=bob.campus.test".into(),
        "excludeLanguages=en-us".into(),
        format!("excludeEmbeddedAtUris={}", encode(&quoted)),
    ] {
        let page = c.get(&format!("{base}&{filters}"), None).await;
        assert_eq!(post_uris(&page), [other.as_str(), followup.as_str()]);
    }
    let mentioned_me = format!("{SEARCH_V2}?query=mentions%3Ame");
    assert_eq!(
        post_uris(&c.get(&mentioned_me, Some(&c.bob)).await),
        [article.as_str()]
    );
    assert!(post_uris(&c.get(&mentioned_me, None).await).is_empty());
    let excluded_words = format!("{SEARCH_V2}?query=Seminar%20-followup%20-no");
    assert_eq!(
        post_uris(&c.get(&excluded_words, None).await),
        [article.as_str()]
    );
    assert_eq!(
        c.results(
            "Seminar",
            &format!(
                "mentions={BOB}&domain=campus.example&lang=en&url={}",
                encode(article_link)
            )
        )
        .await,
        [article],
    );
}

#[tokio::test]
async fn fractional_bounds_include_equivalent_utc_and_offset_timestamps() {
    let c = Campus::new();
    let utc = c.post(ALICE, "utc", "校园图书馆", "2025-03-02T00:00:00.500000001z");
    let east = c.post(
        ALICE,
        "east",
        "校园图书馆",
        "2025-03-02T08:00:00.500000001+08:00",
    );
    c.post(
        ALICE,
        "before",
        "校园图书馆",
        "2025-03-02T00:00:00.500000000z",
    );
    c.post(
        ALICE,
        "after",
        "校园图书馆",
        "2025-03-02T08:00:00.500000002+08:00",
    );
    let bounds = "since=2025-03-02T08:00:00.500000001%2B08:00&until=2025-03-02T00:00:00.500000002z";
    let mut hits = c.results("图书馆", bounds).await;
    hits.sort();
    assert_eq!(hits, [east, utc]);
}

#[tokio::test]
async fn invalid_search_parameters_report_bad_query_string() {
    let c = Campus::new();
    for query in [
        "",
        "q=a&sort=hot",
        "q=a&since=2025-02-30",
        "q=a&until=tomorrow",
        "q=a&cursor=garbage",
        "q=a&limit=no",
        "q=%FF",
        "q=%00",
        "q=a&cursor=99%7C2025-03-01T00:00:00Z%7Cat://actor/record",
    ] {
        assert_eq!(
            c.call(
                &format!("{SEARCH}?{query}"),
                None,
                None,
                StatusCode::BAD_REQUEST
            )
            .await["error"],
            "BadQueryString",
            "{query}"
        );
    }
}

#[tokio::test]
async fn latest_and_top_seek_through_equal_timestamps_and_scores() {
    let c = Campus::new();
    let mut uris = Vec::new();
    for key in ["a", "b", "c", "d"] {
        uris.push(c.post(ALICE, key, "排行榜", DAY));
    }
    let recent = c.post(BOB, "recent", "排行榜", "2025-03-02T00:00:00Z");
    let reply = c.post(BOB, "reply", "评论", DAY);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET reply_parent_uri = ?1 WHERE uri = ?2",
            params![uris[0], reply],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO likes(uri, rkey, user_did, post_uri, created_at) VALUES ('like', '1', ?1, ?2, ?3)",
            params![BOB, uris[0], DAY],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reposts(uri, rkey, user_did, post_uri, created_at) VALUES ('repost', '1', ?1, ?2, ?3)",
            params![BOB, uris[0], DAY],
        )
        .unwrap();
        conn.execute(
            "UPDATE posts SET external_like_count = 2 WHERE uri IN (?1,?2)",
            params![uris[2], uris[3]],
        )
        .unwrap();
    });
    let latest = [&recent, &uris[3], &uris[2], &uris[1], &uris[0]];
    let top = [&uris[0], &uris[3], &uris[2], &recent, &uris[1]];
    for (sort, expected) in [("latest", latest), ("top", top)] {
        let mut seen = Vec::new();
        let mut filters = format!("sort={sort}&limit=2");
        for page_no in 0..3 {
            let page = c.search("排行榜", &filters).await;
            seen.extend(post_uris(&page));
            if page_no == 2 {
                assert!(page.get("cursor").is_none());
            } else {
                let cursor = page["cursor"].as_str().unwrap();
                assert_eq!(cursor.split('|').count(), if sort == "top" { 3 } else { 2 });
                filters = format!("sort={sort}&limit=2&cursor={}", encode(cursor));
            }
        }
        assert_eq!(seen, expected.map(Clone::clone));
    }
    assert_eq!(c.results("排行榜", "limit=0").await, [recent]);
    assert_eq!(c.results("排行榜", "limit=999").await.len(), 5);
    let page = c.search("排行榜", "sort=top&limit=1").await;
    assert_eq!(page["cursor"], format!("3|{DAY}|{}", uris[0]));
}

fn assert_index_consistent(conn: &Connection) {
    conn.execute(
        "INSERT INTO posts_fts(posts_fts,rank) VALUES ('integrity-check',1)",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn upsert_replace_and_delete_remove_old_trigrams() {
    let c = Campus::new();
    let uri = c.post(ALICE, "a", "二手市场", DAY);
    for (sql, old, new) in [
        ("INSERT INTO posts(uri,rkey,cid,author_did,text,created_at) VALUES (?1,'a','cid',?2,?3,?4)
          ON CONFLICT(uri) DO UPDATE SET text = excluded.text", "二手市场", "图书交换"),
        ("INSERT OR REPLACE INTO posts(uri,rkey,cid,author_did,text,created_at) VALUES (?1,'a','cid',?2,?3,?4)", "图书交换", "宿舍出租"),
    ] {
        c.db.with_conn(|conn| {
            conn.execute(sql, params![uri, ALICE, new, DAY]).unwrap();
            assert_index_consistent(conn);
        });
        assert!(c.results(old, "").await.is_empty());
        assert_eq!(c.results(new, "").await, [uri.as_str()]);
    }
    c.db.with_conn(|conn| {
        conn.execute("DELETE FROM posts WHERE uri = ?1", [&uri])
            .unwrap();
        assert_index_consistent(conn);
    });
    assert!(c.results("宿舍出租", "").await.is_empty());
}

#[tokio::test]
async fn version_zero_upgrade_indexes_history_once_and_keeps_bookmarks() {
    let path = std::env::temp_dir().join(format!("campus-{}.db", uuid::Uuid::new_v4()));
    let uri = format!("at://{ALICE}/app.bsky.feed.post/first");
    {
        let legacy = Connection::open(&path).unwrap();
        legacy
            .execute_batch(include_str!("fixtures/legacy_tables.sql"))
            .unwrap();
        legacy.execute("INSERT INTO users(did,handle,is_external,created_at) VALUES (?1,'alice.campus.test',1,?2)", params![ALICE, DAY]).unwrap();
        legacy.execute("INSERT INTO posts(uri,rkey,cid,author_did,text,created_at) VALUES (?1,'first','cid',?2,'历史图书馆',?3)", params![uri,ALICE,DAY]).unwrap();
    }
    for first_open in [true, false] {
        let c = Campus::from_db(Db::open(&path).unwrap());
        c.db.with_conn(|conn| {
            let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
            assert_eq!(version, 12);
            if !first_open {
                assert_eq!(conn.total_changes(), 0, "reopen must not rebuild or backfill");
            }
            let shadow: bool = conn.query_row("SELECT account_type='shadow' AND lifecycle_state='shadow' FROM users WHERE did=?1", [ALICE], |r| r.get(0)).unwrap();
            assert!(shadow);
            assert_index_consistent(conn);
        });
        assert_eq!(c.results("史图书", "").await, [uri.as_str()]);
        if first_open {
            c.save(&uri, "cid").await;
        } else {
            assert_eq!(
                c.get(LIST, Some(&c.alice)).await["bookmarks"][0]["item"]["uri"],
                uri
            );
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_interrupted_upgrade_leaves_the_previous_version_retryable() {
    let path = std::env::temp_dir().join(format!("campus-{}.db", uuid::Uuid::new_v4()));
    let legacy = Connection::open(&path).unwrap();
    legacy
        .execute_batch(include_str!("fixtures/legacy_tables.sql"))
        .unwrap();
    // A conflicting object forces the FTS backfill to fail after the column upgrades.
    legacy
        .execute_batch("CREATE TABLE posts_fts(unrelated TEXT)")
        .unwrap();
    assert!(Db::open(&path).is_err());
    let version: i32 = legacy
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 0);
    let upgraded: bool = legacy
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('users') WHERE name = 'account_type')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!upgraded);
    legacy.execute_batch("DROP TABLE posts_fts").unwrap();
    drop(legacy);
    let db = Db::open(&path).unwrap();
    db.with_conn(assert_index_consistent);
    drop(db);
    std::fs::remove_file(path).unwrap();
}
