use super::migrations;
use crate::error::{AppError, AppResult};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

// Both the worker and every Discover read compare the current body, including
// edits made by the separate sync process while a snapshot is in use.
fn register_text_hash(conn: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    use sha2::{Digest, Sha256};
    conn.create_scalar_function(
        "post_text_hash",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            Ok(hex::encode(Sha256::digest(
                ctx.get_raw(0).as_str()?.as_bytes(),
            )))
        },
    )
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    readers: Option<Arc<ReadPool>>,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        Self::open_with_readers(path, 4)
    }

    /// Open a WAL database with at least one reader. SQLite memory databases share the writer.
    pub fn open_with_readers(path: &Path, readers: usize) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut db = Self::initialize(Connection::open(path)?)?;
        db.readers = db.with_conn(|conn| {
            let file = match conn.path() {
                Some("") => return Ok(None), // SQLite temporary or memory database
                Some(name) => Path::new(name),
                None => path, // Non-UTF-8 filesystem path
            };
            ReadPool::open(file, readers.max(1)).map(|pool| Some(Arc::new(pool)))
        })?;
        db.with_conn(crate::auth::load_revoked_tokens);
        Ok(db)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(mut conn: Connection) -> rusqlite::Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        migrations::run(&mut conn)?;
        register_text_hash(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            readers: None,
        })
    }

    pub fn with_conn<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&Connection) -> R,
    {
        self.with_conn_mut(|conn| f(conn))
    }

    pub fn with_conn_mut<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut Connection) -> R,
    {
        let mut guard = self.conn.lock().unwrap_or_else(|poison| {
            tracing::error!("SQLite connection mutex poisoned; recovering inner connection");
            poison.into_inner()
        });
        f(&mut guard)
    }

    /// Run a read against one consistent SQLite snapshot on a blocking thread.
    pub async fn read<F, R>(&self, f: F) -> AppResult<R>
    where
        F: FnOnce(&Connection) -> AppResult<R> + Send + 'static,
        R: Send + 'static,
    {
        let db = self.clone();
        let accepted = crate::labels::current_accepted_labelers();
        tokio::task::spawn_blocking(move || {
            crate::labels::scope_blocking_accepted_labelers(accepted, move || {
                let snapshot = |conn: &Connection| {
                    let tx = conn.unchecked_transaction()?;
                    let result = f(&tx)?;
                    tx.commit()?;
                    Ok(result)
                };
                match &db.readers {
                    Some(pool) => pool.with_connection(snapshot),
                    None => db.with_conn(snapshot),
                }
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn write<F, R>(&self, f: F) -> AppResult<R>
    where
        F: FnOnce(&mut Connection) -> AppResult<R> + Send + 'static,
        R: Send + 'static,
    {
        let db = self.clone();
        let accepted = crate::labels::current_accepted_labelers();
        tokio::task::spawn_blocking(move || {
            crate::labels::scope_blocking_accepted_labelers(accepted, move || db.with_conn_mut(f))
        })
        .await
        .map_err(join_error)?
    }
}

fn join_error(error: tokio::task::JoinError) -> AppError {
    tracing::error!(%error, "SQLite worker failed");
    AppError::internal("Database worker failed")
}

struct ReadPool {
    idle: Mutex<Vec<Connection>>,
    available: Condvar,
}

impl ReadPool {
    fn open(path: &Path, size: usize) -> rusqlite::Result<Self> {
        let mut connections = Vec::new();
        for _ in 0..size {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let conn = Connection::open_with_flags(path, flags)?;
            conn.busy_timeout(Duration::from_secs(5))?;
            conn.pragma_update(None, "query_only", true)?;
            register_text_hash(&conn)?;
            connections.push(conn);
        }
        Ok(Self {
            idle: Mutex::new(connections),
            available: Condvar::new(),
        })
    }

    fn with_connection<R>(&self, read: impl FnOnce(&Connection) -> R) -> R {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let guard = ReadGuard {
                pool: self,
                conn: idle.pop(),
            };
            if let Some(conn) = &guard.conn {
                drop(idle);
                return read(conn);
            }
            idle = self
                .available
                .wait(idle)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct ReadGuard<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool
                .idle
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(conn);
            self.pool.available.notify_one();
        }
    }
}
