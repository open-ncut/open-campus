CREATE TABLE video_jobs (
    id TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON UPDATE CASCADE ON DELETE CASCADE,
    name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes BETWEEN 1 AND 300000000),
    state TEXT NOT NULL CHECK (state IN ('created', 'queued', 'processing', 'completed', 'failed', 'aborted', 'expired')),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    worker TEXT,
    lease_until INTEGER,
    progress INTEGER CHECK (progress BETWEEN 0 AND 100),
    result_cid TEXT,
    failure_code TEXT,
    failure_reason TEXT,
    UNIQUE (owner_did, name)
);
CREATE INDEX video_jobs_queue ON video_jobs(state, created_at, id);
CREATE INDEX video_jobs_owner_quota ON video_jobs(owner_did, created_at);

CREATE TABLE video_parts (
    job_id TEXT NOT NULL REFERENCES video_jobs(id) ON DELETE CASCADE,
    part_number INTEGER NOT NULL,
    cid TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes > 0),
    PRIMARY KEY (job_id, part_number)
);

CREATE TABLE video_media (
    cid TEXT PRIMARY KEY REFERENCES blobs(cid) ON DELETE CASCADE,
    thumbnail_cid TEXT NOT NULL REFERENCES blobs(cid),
    width INTEGER NOT NULL CHECK (width > 0),
    height INTEGER NOT NULL CHECK (height > 0)
);
