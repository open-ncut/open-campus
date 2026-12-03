mod candidates;

use super::{XrpcError, XrpcResult};
use crate::{config::Config, views::PostRow};
use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::Connection;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(super) const HEAD_SIZE: usize = 10;
const ORIGINAL_SLOTS: usize = 5;
const MAX_PER_AUTHOR_HEAD: usize = 2;
const MAX_OLDER_ORIGINALS: usize = 1;
const AUTHOR_GAP: usize = 3;
const HALF_LIFE_HOURS: f64 = 16.0;
const ORIGINAL_BONUS: f64 = 0.60;
const EXTERNAL_ENGAGEMENT_WEIGHT: f64 = 0.30;
const LOW_VALUE_MULTIPLIER: f64 = 0.40;
const AUTHOR_REPEAT_DECAY: f64 = 0.55;
const MAX_SNAPSHOTS: usize = 512;
const SNAPSHOT_TTL: Duration = Duration::from_secs(30 * 60);
const CURSOR_PREFIX: &str = "discover-v1|";
const HISTORY_CHUNK: usize = 100;

#[derive(Default)]
pub(crate) struct Snapshots(Mutex<VecDeque<ActiveSession>>);

struct ActiveSession {
    id: Uuid,
    last_used: Instant,
    session: Arc<Session>,
}

struct Session {
    viewer: Option<String>,
    sequence: Mutex<Sequence>,
}

impl Snapshots {
    fn get(&self, id: Uuid, viewer: Option<&str>) -> Option<Arc<Session>> {
        let mut sessions = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        let position = sessions.iter().position(|entry| {
            entry.id == id
                && entry.last_used.elapsed() < SNAPSHOT_TTL
                && entry.session.viewer.as_deref() == viewer
        })?;
        let mut entry = sessions.remove(position)?;
        entry.last_used = Instant::now();
        let session = Arc::clone(&entry.session);
        sessions.push_back(entry);
        Some(session)
    }

    fn insert(&self, viewer: Option<&str>, sequence: Sequence) -> Uuid {
        let mut sessions = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        sessions.retain(|entry| entry.last_used.elapsed() < SNAPSHOT_TTL);
        if sessions.len() == MAX_SNAPSHOTS {
            sessions.pop_front();
        }
        let id = Uuid::new_v4();
        sessions.push_back(ActiveSession {
            id,
            last_used: Instant::now(),
            session: Arc::new(Session {
                viewer: viewer.map(str::to_owned),
                sequence: Mutex::new(sequence),
            }),
        });
        id
    }
}

struct Sequence {
    known_recent: HashSet<String>,
    pending: Vec<String>,
    delivered: Vec<String>,
    batch_ends: Vec<usize>,
    history_before: Option<candidates::HistoryKey>,
}

impl Sequence {
    fn new(pending: Vec<String>, now: DateTime<Utc>) -> Self {
        Self {
            known_recent: pending.iter().cloned().collect(),
            pending,
            delivered: Vec::new(),
            batch_ends: Vec::new(),
            history_before: Some(candidates::HistoryKey::start(now)),
        }
    }

    fn advance(
        &mut self,
        conn: &Connection,
        cfg: &Config,
        viewer: Option<&str>,
        now: DateTime<Utc>,
        limit: usize,
    ) -> rusqlite::Result<Vec<PostRow>> {
        loop {
            let rows = candidates::visible_page(conn, cfg, viewer, &self.pending, now, limit)?;
            if let Some((last_pos, _)) = rows.last() {
                let last_pos = *last_pos;
                let posts: Vec<_> = rows.into_iter().map(|(_, post)| post).collect();
                self.pending.drain(..=last_pos);
                self.delivered
                    .extend(posts.iter().map(|post| post.uri.clone()));
                self.batch_ends.push(self.delivered.len());
                return Ok(posts);
            }
            self.pending.clear();

            let Some(before) = &self.history_before else {
                return Ok(Vec::new());
            };
            let (uris, next) = candidates::history(conn, cfg, viewer, before, HISTORY_CHUNK)?;
            self.pending.extend(
                uris.into_iter()
                    .filter(|uri| self.known_recent.insert(uri.clone())),
            );
            self.history_before = next;
        }
    }

    fn resume(
        &mut self,
        conn: &Connection,
        cfg: &Config,
        viewer: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> XrpcResult<(Vec<PostRow>, usize)> {
        if offset > self.delivered.len() {
            return Err(invalid_cursor());
        }
        let now = Utc::now();
        let mut offset = offset;
        // Keep completed batches in order across retries, checking visibility again.
        let first_batch = self.batch_ends.partition_point(|&end| end <= offset);
        for &end in &self.batch_ends[first_batch..] {
            let rows = candidates::visible_page(
                conn,
                cfg,
                viewer,
                &self.delivered[offset..end],
                now,
                limit,
            )?;
            if let Some((last, _)) = rows.last() {
                let next = if rows.len() == limit {
                    offset + last + 1
                } else {
                    end
                };
                return Ok((rows.into_iter().map(|(_, post)| post).collect(), next));
            }
            offset = end;
        }

        let mut posts = self.advance(conn, cfg, viewer, now, limit)?;
        if posts.is_empty() {
            let mut fresh: Vec<_> = candidates::load(conn, cfg, viewer, now)?
                .into_iter()
                .filter(|post| !self.known_recent.contains(&post.uri))
                .collect();
            if !fresh.is_empty() {
                let ranked = rank(&mut fresh, now);
                self.known_recent.extend(ranked.iter().cloned());
                self.pending.extend(ranked);
                posts = self.advance(conn, cfg, viewer, now, limit)?;
            }
        }
        Ok((posts, self.delivered.len()))
    }
}

pub(super) fn page(
    conn: &Connection,
    cfg: &Config,
    snapshots: &Snapshots,
    viewer: Option<&str>,
    cursor: Option<&str>,
    limit: usize,
) -> XrpcResult<(Vec<PostRow>, Option<String>)> {
    if limit == 0 {
        return Err(XrpcError::bad_request("Limit must be between 1 and 100"));
    }

    if let Some(raw) = cursor {
        let (id, offset) = parse_cursor(raw)?;
        let session = snapshots.get(id, viewer).ok_or_else(invalid_cursor)?;
        let (posts, next) = session
            .sequence
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .resume(conn, cfg, viewer, offset, limit)?;
        let cursor = (!posts.is_empty()).then(|| format!("{CURSOR_PREFIX}{id}|{next}"));
        return Ok((posts, cursor));
    }

    let (posts, sequence) = start(conn, cfg, viewer, limit)?;
    let cursor = (!posts.is_empty()).then(|| {
        let next = sequence.delivered.len();
        let id = snapshots.insert(viewer, sequence);
        format!("{CURSOR_PREFIX}{id}|{next}")
    });
    Ok((posts, cursor))
}

pub(super) fn preview(
    conn: &Connection,
    cfg: &Config,
    limit: usize,
) -> rusqlite::Result<Vec<PostRow>> {
    start(conn, cfg, None, limit).map(|(posts, _)| posts)
}

fn start(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    limit: usize,
) -> rusqlite::Result<(Vec<PostRow>, Sequence)> {
    let now = Utc::now();
    let mut candidates = candidates::load(conn, cfg, viewer, now)?;
    let mut sequence = Sequence::new(rank(&mut candidates, now), now);
    let posts = sequence.advance(conn, cfg, viewer, now, limit)?;
    Ok((posts, sequence))
}

pub(super) fn compare(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    baseline: &[PostRow],
    baseline_time: Duration,
) -> rusqlite::Result<()> {
    let started = Instant::now();
    let now = Utc::now();
    let mut candidates = candidates::load(conn, cfg, viewer, now)?;
    let ranked = rank(&mut candidates, now);
    let ranked_time = started.elapsed();
    let by_uri: HashMap<_, _> = candidates
        .iter()
        .map(|post| (post.uri.as_str(), post))
        .collect();
    let baseline = baseline.iter().take(HEAD_SIZE);
    let ranked = ranked.iter().take(HEAD_SIZE);
    let (baseline_originals, baseline_new_unengaged_originals, baseline_authors) = summarize(
        baseline
            .clone()
            .map(|post| (post.uri.as_str(), post.author_did.as_str())),
        &by_uri,
        now,
    );
    let (ranked_originals, ranked_new_unengaged_originals, ranked_authors) = summarize(
        ranked
            .clone()
            .map(|uri| (uri.as_str(), by_uri[uri.as_str()].author.as_str())),
        &by_uri,
        now,
    );
    tracing::info!(
        baseline_posts = baseline.len(),
        baseline_originals,
        baseline_new_unengaged_originals,
        baseline_authors,
        baseline_ms = baseline_time.as_secs_f64() * 1000.0,
        ranked_posts = ranked.len(),
        ranked_originals,
        ranked_new_unengaged_originals,
        ranked_authors,
        ranked_ms = ranked_time.as_secs_f64() * 1000.0,
        "Discover shadow comparison"
    );
    Ok(())
}

fn summarize<'a>(
    posts: impl Iterator<Item = (&'a str, &'a str)>,
    by_uri: &HashMap<&str, &Candidate>,
    now: DateTime<Utc>,
) -> (usize, usize, usize) {
    let mut originals = 0;
    let mut new_unengaged_originals = 0;
    let mut authors = HashSet::new();
    for (uri, author) in posts {
        authors.insert(author);
        if let Some(post) = by_uri.get(uri).filter(|post| post.original) {
            originals += 1;
            new_unengaged_originals +=
                usize::from(post.engagement == 0 && post.created_at >= now - TimeDelta::hours(24));
        }
    }
    (originals, new_unengaged_originals, authors.len())
}

fn parse_cursor(raw: &str) -> XrpcResult<(Uuid, usize)> {
    let (id, offset) = raw
        .strip_prefix(CURSOR_PREFIX)
        .and_then(|cursor| cursor.split_once('|'))
        .ok_or_else(invalid_cursor)?;
    let id = Uuid::parse_str(id).map_err(|_| invalid_cursor())?;
    let offset = offset
        .parse::<usize>()
        .ok()
        .filter(|offset| *offset > 0)
        .ok_or_else(invalid_cursor)?;
    Ok((id, offset))
}

pub(super) fn invalid_cursor() -> XrpcError {
    XrpcError::bad_request_with_code(
        "InvalidDiscoverCursor",
        "Discover changed. Refresh the feed.",
    )
}

struct Candidate {
    uri: String,
    author: String,
    created_at: DateTime<Utc>,
    original: bool,
    engagement: i64,
    external_engagement: i64,
    low_value: bool,
}

impl Candidate {
    fn base_score(&self, now: DateTime<Utc>) -> f64 {
        let age_hours = ((now - self.created_at).as_seconds_f64() / 3600.0).max(0.0);
        let original_bonus = if self.original { ORIGINAL_BONUS } else { 0.0 };
        let local_engagement = (self.engagement as f64).ln_1p();
        let external_engagement =
            EXTERNAL_ENGAGEMENT_WEIGHT * (self.external_engagement as f64).ln_1p();
        let quality_multiplier = if self.low_value && self.engagement == 0 {
            LOW_VALUE_MULTIPLIER
        } else {
            1.0
        };
        (1.0 + original_bonus + local_engagement + external_engagement)
            * quality_multiplier
            * (-age_hours / HALF_LIFE_HOURS).exp2()
    }
}

struct ScoredCandidate<'a> {
    post: &'a Candidate,
    score: f64,
}

fn rank(candidates: &mut [Candidate], now: DateTime<Utc>) -> Vec<String> {
    let recent = now - candidates::RECENT_LOCAL;
    let exploration_since = now - TimeDelta::hours(24);
    let by_base_rank = |a: &Candidate, b: &Candidate| {
        b.base_score(now)
            .total_cmp(&a.base_score(now))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.uri.cmp(&a.uri))
    };
    candidates.sort_by(by_base_rank);

    let mut author_seen: HashMap<&str, i32> = HashMap::new();
    let mut scored: Vec<ScoredCandidate<'_>> = candidates
        .iter()
        .map(|post| {
            let count = author_seen.entry(post.author.as_str()).or_insert(0);
            let decay = AUTHOR_REPEAT_DECAY.powi(*count);
            *count += 1;
            ScoredCandidate {
                post,
                score: post.base_score(now) * decay,
            }
        })
        .collect();

    let by_effective_rank = |a: &ScoredCandidate<'_>, b: &ScoredCandidate<'_>| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.post.created_at.cmp(&a.post.created_at))
            .then_with(|| b.post.uri.cmp(&a.post.uri))
    };
    scored.sort_by(by_effective_rank);

    let engaged_authors: HashSet<&str> = scored
        .iter()
        .filter(|entry| entry.post.engagement > 0 && entry.post.created_at >= recent)
        .map(|entry| entry.post.author.as_str())
        .collect();

    let mut head = Head::default();
    let mut exploration = Vec::new();
    let mut exploration_authors = HashSet::new();
    for entry in scored.iter().filter(|entry| {
        entry.post.original
            && entry.post.engagement == 0
            && entry.post.created_at >= exploration_since
            && !engaged_authors.contains(entry.post.author.as_str())
    }) {
        if !head.authors.contains_key(entry.post.author.as_str()) && head.reserve(entry.post) {
            exploration_authors.insert(entry.post.author.as_str());
            exploration.push(entry);
            if exploration.len() == 2 {
                break;
            }
        }
    }

    let mut featured = Vec::new();
    for entry in scored
        .iter()
        .filter(|entry| entry.post.original && entry.post.created_at >= recent)
    {
        if head.uris.len() == ORIGINAL_SLOTS {
            break;
        }
        if !exploration_authors.contains(entry.post.author.as_str()) && head.reserve(entry.post) {
            featured.push(entry);
        }
    }
    let older_slots = (ORIGINAL_SLOTS - head.uris.len()).min(MAX_OLDER_ORIGINALS);
    featured.extend(
        scored
            .iter()
            .filter(|entry| {
                entry.post.original
                    && entry.post.created_at < recent
                    && !exploration_authors.contains(entry.post.author.as_str())
            })
            .filter(|entry| head.reserve(entry.post))
            .take(older_slots),
    );
    let remaining_head = HEAD_SIZE - head.uris.len();
    featured.extend(
        scored
            .iter()
            .filter(|entry| {
                entry.post.created_at >= recent
                    && !exploration_authors.contains(entry.post.author.as_str())
            })
            .filter(|entry| head.reserve(entry.post))
            .take(remaining_head),
    );
    featured.sort_by(|a, b| by_effective_rank(a, b));
    let mut ordered = space_by_author(featured, &[], AUTHOR_GAP);

    for (entry, position) in exploration.into_iter().zip([2, 7]) {
        let position = if position <= ordered.len() {
            position
        } else {
            ordered
                .iter()
                .position(|other| by_effective_rank(entry, other).is_lt())
                .unwrap_or(ordered.len())
        };
        ordered.insert(position, entry);
    }

    let tail_recent: Vec<_> = scored
        .iter()
        .filter(|entry| {
            !head.uris.contains(entry.post.uri.as_str()) && entry.post.created_at >= recent
        })
        .collect();
    let tail_older: Vec<_> = scored
        .iter()
        .filter(|entry| {
            !head.uris.contains(entry.post.uri.as_str()) && entry.post.created_at < recent
        })
        .collect();

    let head_tail_authors: Vec<&str> = ordered
        .iter()
        .rev()
        .take(AUTHOR_GAP)
        .map(|entry| entry.post.author.as_str())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let spaced_recent = space_by_author(tail_recent, &head_tail_authors, AUTHOR_GAP);
    ordered.extend(spaced_recent);

    let recent_tail_authors: Vec<&str> = ordered
        .iter()
        .rev()
        .take(AUTHOR_GAP)
        .map(|entry| entry.post.author.as_str())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let spaced_older = space_by_author(tail_older, &recent_tail_authors, AUTHOR_GAP);
    ordered.extend(spaced_older);

    ordered
        .into_iter()
        .map(|entry| entry.post.uri.clone())
        .collect()
}

fn space_by_author<'a>(
    items: Vec<&'a ScoredCandidate<'a>>,
    initial_recent: &[&'a str],
    gap: usize,
) -> Vec<&'a ScoredCandidate<'a>> {
    let mut remaining: VecDeque<&'a ScoredCandidate<'a>> = items.into();
    let mut output = Vec::with_capacity(remaining.len());
    let mut window: VecDeque<&'a str> = initial_recent.iter().copied().collect();
    while window.len() > gap {
        window.pop_front();
    }

    while !remaining.is_empty() {
        let pick = remaining
            .iter()
            .position(|entry| !window.contains(&entry.post.author.as_str()))
            .unwrap_or(0);
        let entry = remaining.remove(pick).expect("remaining is non-empty");
        if gap > 0 {
            if window.len() == gap {
                window.pop_front();
            }
            window.push_back(entry.post.author.as_str());
        }
        output.push(entry);
    }
    output
}

#[derive(Default)]
struct Head<'a> {
    uris: HashSet<&'a str>,
    authors: HashMap<&'a str, usize>,
}

impl<'a> Head<'a> {
    fn reserve(&mut self, post: &'a Candidate) -> bool {
        let count = self.authors.entry(&post.author).or_default();
        if *count == MAX_PER_AUTHOR_HEAD || !self.uris.insert(&post.uri) {
            return false;
        }
        *count += 1;
        true
    }
}
