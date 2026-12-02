use crate::state::AppState;
use crate::xrpc::{bookmark, feed, graph, search, trends};
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        // app.bsky.feed.*
        .route("/xrpc/app.bsky.feed.getTimeline", get(feed::get_timeline))
        .route("/xrpc/app.bsky.feed.getFeed", get(feed::get_feed))
        .route(
            "/xrpc/app.bsky.feed.getFeedGenerator",
            get(feed::get_feed_generator),
        )
        .route(
            "/xrpc/app.bsky.feed.getFeedGenerators",
            get(feed::get_feed_generators),
        )
        .route(
            "/xrpc/app.bsky.feed.getSuggestedFeeds",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.feed.getAuthorFeed",
            get(feed::activity::author_feed),
        )
        .route(
            "/xrpc/app.bsky.feed.getPostThread",
            get(feed::get_post_thread),
        )
        .route("/xrpc/app.bsky.feed.getPosts", get(feed::get_posts))
        .route("/xrpc/app.bsky.feed.getLikes", get(feed::get_likes))
        .route(
            "/xrpc/app.bsky.feed.getRepostedBy",
            get(feed::get_reposted_by),
        )
        .route(
            "/xrpc/app.bsky.feed.getActorLikes",
            get(feed::get_actor_likes),
        )
        .route("/xrpc/app.bsky.feed.searchPosts", get(search::search_posts))
        .route(
            "/xrpc/app.bsky.feed.searchPostsV2",
            get(search::search_posts_v2),
        )
        .route(
            "/xrpc/app.bsky.feed.getActorFeeds",
            get(feed::extras::actor_feeds),
        )
        .route(
            "/xrpc/app.bsky.feed.getListFeed",
            get(feed::extras::list_feed),
        )
        .route("/xrpc/app.bsky.feed.getQuotes", get(feed::extras::quotes))
        .route(
            "/xrpc/app.bsky.feed.describeFeedGenerator",
            get(feed::extras::describe),
        )
        .route(
            "/xrpc/app.bsky.feed.getFeedSkeleton",
            get(feed::extras::skeleton),
        )
        .merge(graph::routes())
        .route(
            "/xrpc/app.bsky.bookmark.getBookmarks",
            get(bookmark::get_bookmarks),
        )
        .route(
            "/xrpc/app.bsky.bookmark.deleteBookmark",
            post(bookmark::delete_bookmark),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getTrendingTopics",
            get(trends::get_topics),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getTrends",
            get(trends::get_trends),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPopularFeedGenerators",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedFeeds",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPostThreadV2",
            get(feed::get_post_thread_v2),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPostThreadOtherV2",
            get(feed::get_post_thread_other_v2),
        )
}
