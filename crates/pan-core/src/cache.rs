//! SQLite cache for groups, headers, state, scores, and the job queue.
//!
//! Uses `rusqlite` with bundled SQLite (ADR 0007). One writer thread owns all
//! writes (ADR 0006); reads run on a [`Cache`] snapshot.

use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::article_number::ArticleNumber;
use crate::message_id::MessageId;
use crate::newsgroup::NewsgroupName;
use crate::numbers::Numbers;

/// The current cache schema version.
pub const SCHEMA_VERSION: i64 = 2;

const MIGRATION_2: &str = "
CREATE TABLE IF NOT EXISTS read_state (
    server TEXT NOT NULL,
    newsgroup TEXT NOT NULL,
    ranges TEXT NOT NULL,
    subscribed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (server, newsgroup)
);
";

const MIGRATIONS: &[&str] = &[MIGRATION_1, MIGRATION_2];

const MIGRATION_1: &str = "
CREATE TABLE IF NOT EXISTS groups (
    server TEXT NOT NULL,
    newsgroup TEXT NOT NULL,
    high_water INTEGER NOT NULL DEFAULT 0,
    low_water INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (server, newsgroup)
);
CREATE TABLE IF NOT EXISTS headers (
    server TEXT NOT NULL,
    newsgroup TEXT NOT NULL,
    article_number INTEGER NOT NULL,
    message_id TEXT NOT NULL,
    subject TEXT NOT NULL DEFAULT '',
    author TEXT NOT NULL DEFAULT '',
    time_posted INTEGER NOT NULL DEFAULT 0,
    lines INTEGER NOT NULL DEFAULT 0,
    raw_headers TEXT NOT NULL DEFAULT '',
    score INTEGER NOT NULL DEFAULT 0,
    read INTEGER NOT NULL DEFAULT 0,
    deleted INTEGER NOT NULL DEFAULT 0,
    flagged INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (server, newsgroup, article_number)
);
CREATE INDEX IF NOT EXISTS headers_message_id ON headers(message_id);
CREATE TABLE IF NOT EXISTS jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'queued',
    payload TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
";

/// A group entry in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRecord {
    pub server: String,
    pub newsgroup: NewsgroupName,
    pub high_water: u64,
    pub low_water: u64,
}

/// One cached article header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderRecord {
    pub server: String,
    pub newsgroup: NewsgroupName,
    pub article_number: ArticleNumber,
    pub message_id: MessageId,
    pub subject: String,
    pub author: String,
    pub time_posted: i64,
    pub lines: u64,
    pub raw_headers: String,
    pub score: i32,
    pub read: bool,
    pub deleted: bool,
    pub flagged: bool,
}

impl HeaderRecord {
    /// Make a header with empty fields and zero counts.
    pub fn new(
        server: impl Into<String>,
        newsgroup: NewsgroupName,
        article_number: ArticleNumber,
        message_id: MessageId,
    ) -> Self {
        HeaderRecord {
            server: server.into(),
            newsgroup,
            article_number,
            message_id,
            subject: String::new(),
            author: String::new(),
            time_posted: 0,
            lines: 0,
            raw_headers: String::new(),
            score: 0,
            read: false,
            deleted: false,
            flagged: false,
        }
    }
}

/// State of one job in the job queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
}

impl JobState {
    fn as_str(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Done => "done",
            JobState::Failed => "failed",
        }
    }

    fn parse(text: &str) -> Result<Self, CacheError> {
        match text {
            "queued" => Ok(JobState::Queued),
            "running" => Ok(JobState::Running),
            "done" => Ok(JobState::Done),
            "failed" => Ok(JobState::Failed),
            other => Err(CacheError::InvalidData(format!(
                "unknown job state '{other}'"
            ))),
        }
    }
}

/// One job in the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRecord {
    pub id: i64,
    pub kind: String,
    pub state: JobState,
    pub payload: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The error for cache operations.
#[derive(Debug)]
pub enum CacheError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    InvalidData(String),
    Cancelled,
    Channel(String),
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::Sqlite(err) => write!(f, "cache SQLite error: {err}"),
            CacheError::Io(err) => write!(f, "cache I/O error: {err}"),
            CacheError::InvalidData(text) => write!(f, "invalid cache data: {text}"),
            CacheError::Cancelled => f.write_str("cache write cancelled"),
            CacheError::Channel(text) => write!(f, "cache writer error: {text}"),
        }
    }
}

impl std::error::Error for CacheError {}

impl From<rusqlite::Error> for CacheError {
    fn from(value: rusqlite::Error) -> Self {
        CacheError::Sqlite(value)
    }
}

impl From<std::io::Error> for CacheError {
    fn from(value: std::io::Error) -> Self {
        CacheError::Io(value)
    }
}

/// A SQLite cache connection.
pub struct Cache {
    conn: Connection,
}

impl Cache {
    /// Open or create the cache at `path` and run migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CacheError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        let mut cache = Cache { conn };
        cache.migrate()?;
        Ok(cache)
    }

    /// Open an in-memory cache and run migrations.
    pub fn open_in_memory() -> Result<Self, CacheError> {
        let conn = Connection::open_in_memory()?;
        let mut cache = Cache { conn };
        cache.migrate()?;
        Ok(cache)
    }

    fn migrate(&mut self) -> Result<(), CacheError> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        for (index, migration) in MIGRATIONS.iter().enumerate() {
            let target = index as i64 + 1;
            if version < target {
                self.conn.execute_batch(migration)?;
                self.conn.pragma_update(None, "user_version", target)?;
            }
        }
        Ok(())
    }

    /// The current schema version.
    pub fn schema_version(&self) -> Result<i64, CacheError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    fn apply_write<F>(&mut self, cancel: Option<&AtomicBool>, f: F) -> Result<(), CacheError>
    where
        F: FnOnce(&Transaction<'_>) -> Result<(), CacheError>,
    {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(CacheError::Cancelled);
        }
        let tx = self.conn.transaction()?;
        f(&tx)?;
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(CacheError::Cancelled);
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert or update one group.
    pub fn upsert_group(&mut self, group: &GroupRecord) -> Result<(), CacheError> {
        self.conn.execute(
            "INSERT INTO groups (server, newsgroup, high_water, low_water)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(server, newsgroup) DO UPDATE SET
                high_water = excluded.high_water,
                low_water = excluded.low_water",
            params![
                group.server,
                group.newsgroup.as_str(),
                group.high_water as i64,
                group.low_water as i64
            ],
        )?;
        Ok(())
    }

    /// Get one group.
    pub fn get_group(
        &self,
        server: &str,
        newsgroup: &NewsgroupName,
    ) -> Result<Option<GroupRecord>, CacheError> {
        let row = self
            .conn
            .query_row(
                "SELECT server, newsgroup, high_water, low_water
                 FROM groups WHERE server = ?1 AND newsgroup = ?2",
                params![server, newsgroup.as_str()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((server, newsgroup, high, low)) => Ok(Some(GroupRecord {
                server,
                newsgroup: parse_newsgroup(&newsgroup)?,
                high_water: high as u64,
                low_water: low as u64,
            })),
        }
    }

    /// List all groups, sorted by server then Newsgroup.
    pub fn list_groups(&self) -> Result<Vec<GroupRecord>, CacheError> {
        let mut stmt = self.conn.prepare(
            "SELECT server, newsgroup, high_water, low_water
             FROM groups ORDER BY server, newsgroup",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut groups = Vec::new();
        for row in rows {
            let (server, newsgroup, high, low) = row?;
            groups.push(GroupRecord {
                server,
                newsgroup: parse_newsgroup(&newsgroup)?,
                high_water: high as u64,
                low_water: low as u64,
            });
        }
        Ok(groups)
    }

    fn put_headers(tx: &Transaction<'_>, headers: &[HeaderRecord]) -> Result<(), CacheError> {
        let mut stmt = tx.prepare(
            "INSERT INTO headers
                (server, newsgroup, article_number, message_id, subject, author,
                 time_posted, lines, raw_headers, score, read, deleted, flagged)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(server, newsgroup, article_number) DO UPDATE SET
                message_id = excluded.message_id,
                subject = excluded.subject,
                author = excluded.author,
                time_posted = excluded.time_posted,
                lines = excluded.lines,
                raw_headers = excluded.raw_headers",
        )?;
        for header in headers {
            stmt.execute(params![
                header.server,
                header.newsgroup.as_str(),
                header.article_number.get() as i64,
                header.message_id.as_str(),
                header.subject,
                header.author,
                header.time_posted,
                header.lines as i64,
                header.raw_headers,
                header.score,
                header.read as i64,
                header.deleted as i64,
                header.flagged as i64,
            ])?;
        }
        Ok(())
    }

    /// Insert or update headers in one transaction.
    pub fn upsert_headers(&mut self, headers: &[HeaderRecord]) -> Result<(), CacheError> {
        self.apply_write(None, |tx| Self::put_headers(tx, headers))
    }

    /// Insert or update headers in one transaction. If `cancel` is set before
    /// the commit, the transaction rolls back.
    pub fn upsert_headers_cancellable(
        &mut self,
        headers: &[HeaderRecord],
        cancel: &AtomicBool,
    ) -> Result<(), CacheError> {
        self.apply_write(Some(cancel), |tx| Self::put_headers(tx, headers))
    }

    fn header_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HeaderRecord> {
        let server: String = row.get(0)?;
        let newsgroup: String = row.get(1)?;
        let newsgroup = newsgroup.parse::<NewsgroupName>().map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(err))
        })?;
        let article_number = row.get::<_, i64>(2)? as u64;
        let message_id: String = row.get(3)?;
        let message_id = message_id.parse::<MessageId>().map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(err))
        })?;
        Ok(HeaderRecord {
            server,
            newsgroup,
            article_number: ArticleNumber(article_number),
            message_id,
            subject: row.get(4)?,
            author: row.get(5)?,
            time_posted: row.get(6)?,
            lines: row.get::<_, i64>(7)? as u64,
            raw_headers: row.get(8)?,
            score: row.get(9)?,
            read: row.get::<_, i64>(10)? != 0,
            deleted: row.get::<_, i64>(11)? != 0,
            flagged: row.get::<_, i64>(12)? != 0,
        })
    }

    const HEADER_COLUMNS: &'static str = "server, newsgroup, article_number, message_id, subject, author, time_posted, lines, raw_headers, score, read, deleted, flagged";

    /// Get one cached header.
    pub fn get_header(
        &self,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
    ) -> Result<Option<HeaderRecord>, CacheError> {
        let sql = format!(
            "SELECT {} FROM headers
             WHERE server = ?1 AND newsgroup = ?2 AND article_number = ?3",
            Self::HEADER_COLUMNS
        );
        let row = self
            .conn
            .query_row(
                &sql,
                params![server, newsgroup.as_str(), article_number.get() as i64],
                Self::header_from_row,
            )
            .optional()?;
        Ok(row)
    }

    /// List headers in one group with Article Numbers from `low` to `high`,
    /// ordered by Article Number.
    pub fn list_headers(
        &self,
        server: &str,
        newsgroup: &NewsgroupName,
        low: ArticleNumber,
        high: ArticleNumber,
    ) -> Result<Vec<HeaderRecord>, CacheError> {
        let sql = format!(
            "SELECT {} FROM headers
             WHERE server = ?1 AND newsgroup = ?2
               AND article_number >= ?3 AND article_number <= ?4
             ORDER BY article_number",
            Self::HEADER_COLUMNS
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![
                server,
                newsgroup.as_str(),
                low.get() as i64,
                high.get() as i64
            ],
            Self::header_from_row,
        )?;
        let mut headers = Vec::new();
        for row in rows {
            headers.push(row?);
        }
        Ok(headers)
    }

    fn update_flag(
        &mut self,
        column: &str,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
        value: impl rusqlite::ToSql,
    ) -> Result<bool, CacheError> {
        let sql = format!(
            "UPDATE headers SET {column} = ?1
             WHERE server = ?2 AND newsgroup = ?3 AND article_number = ?4"
        );
        let changed = self.conn.execute(
            &sql,
            params![
                value,
                server,
                newsgroup.as_str(),
                article_number.get() as i64
            ],
        )?;
        Ok(changed > 0)
    }

    /// Set the read state of one header.
    pub fn mark_read(
        &mut self,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
        read: bool,
    ) -> Result<bool, CacheError> {
        self.update_flag("read", server, newsgroup, article_number, read as i64)
    }

    /// Set the deleted state of one header.
    pub fn mark_deleted(
        &mut self,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
        deleted: bool,
    ) -> Result<bool, CacheError> {
        self.update_flag("deleted", server, newsgroup, article_number, deleted as i64)
    }

    /// Set the flagged state of one header.
    pub fn set_flagged(
        &mut self,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
        flagged: bool,
    ) -> Result<bool, CacheError> {
        self.update_flag("flagged", server, newsgroup, article_number, flagged as i64)
    }

    /// Set the score of one header.
    pub fn set_score(
        &mut self,
        server: &str,
        newsgroup: &NewsgroupName,
        article_number: ArticleNumber,
        score: i32,
    ) -> Result<bool, CacheError> {
        self.update_flag("score", server, newsgroup, article_number, score)
    }

    /// Store the read state and subscription flag for one group.
    pub fn set_read_state(
        &mut self,
        server: &str,
        newsgroup: &NewsgroupName,
        numbers: &Numbers,
        subscribed: bool,
    ) -> Result<(), CacheError> {
        self.conn.execute(
            "INSERT INTO read_state (server, newsgroup, ranges, subscribed)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(server, newsgroup) DO UPDATE SET
                ranges = excluded.ranges,
                subscribed = excluded.subscribed",
            params![
                server,
                newsgroup.as_str(),
                numbers.to_string(),
                subscribed as i64
            ],
        )?;
        Ok(())
    }

    /// Get the read state and subscription flag for one group.
    pub fn get_read_state(
        &self,
        server: &str,
        newsgroup: &NewsgroupName,
    ) -> Result<Option<(Numbers, bool)>, CacheError> {
        let row = self
            .conn
            .query_row(
                "SELECT ranges, subscribed FROM read_state
                 WHERE server = ?1 AND newsgroup = ?2",
                params![server, newsgroup.as_str()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((ranges, subscribed)) => {
                let numbers = ranges
                    .parse::<Numbers>()
                    .map_err(|err| CacheError::InvalidData(err.to_string()))?;
                Ok(Some((numbers, subscribed != 0)))
            }
        }
    }

    /// Add one job to the queue.
    pub fn enqueue_job(&mut self, kind: &str, payload: &str) -> Result<i64, CacheError> {
        let now = unix_now();
        self.conn.execute(
            "INSERT INTO jobs (kind, state, payload, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![kind, JobState::Queued.as_str(), payload, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// List jobs in queue order.
    pub fn list_jobs(&self) -> Result<Vec<JobRecord>, CacheError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, state, payload, created_at, updated_at
             FROM jobs ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut jobs = Vec::new();
        for row in rows {
            let (id, kind, state, payload, created_at, updated_at) = row?;
            jobs.push(JobRecord {
                id,
                kind,
                state: JobState::parse(&state)?,
                payload,
                created_at,
                updated_at,
            });
        }
        Ok(jobs)
    }

    /// Set the state of one job.
    pub fn set_job_state(&mut self, id: i64, state: JobState) -> Result<bool, CacheError> {
        let changed = self.conn.execute(
            "UPDATE jobs SET state = ?1, updated_at = ?2 WHERE id = ?3",
            params![state.as_str(), unix_now(), id],
        )?;
        Ok(changed > 0)
    }
}

fn parse_newsgroup(text: &str) -> Result<NewsgroupName, CacheError> {
    text.parse::<NewsgroupName>()
        .map_err(|err| CacheError::InvalidData(err.to_string()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

type WriteFn = Box<dyn FnOnce(&mut Cache) -> Result<(), CacheError> + Send + 'static>;

enum WriterMessage {
    Execute(WriteFn, mpsc::Sender<Result<(), CacheError>>),
    Shutdown(mpsc::Sender<()>),
}

/// One writer thread that owns all cache writes.
pub struct CacheWriter {
    tx: mpsc::Sender<WriterMessage>,
    handle: Option<thread::JoinHandle<()>>,
}

impl CacheWriter {
    /// Start the writer thread for the cache at `path`.
    pub fn spawn(path: impl AsRef<Path>) -> Result<Self, CacheError> {
        let mut cache = Cache::open(path)?;
        let (tx, rx) = mpsc::channel::<WriterMessage>();
        let handle = thread::Builder::new()
            .name("pan-cache-writer".to_string())
            .spawn(move || {
                while let Ok(message) = rx.recv() {
                    match message {
                        WriterMessage::Execute(f, reply) => {
                            let _ = reply.send(f(&mut cache));
                        }
                        WriterMessage::Shutdown(reply) => {
                            let _ = reply.send(());
                            break;
                        }
                    }
                }
            })
            .map_err(CacheError::Io)?;
        Ok(CacheWriter {
            tx,
            handle: Some(handle),
        })
    }

    /// Run one write closure on the writer thread and wait for the result.
    pub fn execute<F>(&self, f: F) -> Result<(), CacheError>
    where
        F: FnOnce(&mut Cache) -> Result<(), CacheError> + Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WriterMessage::Execute(Box::new(f), reply_tx))
            .map_err(|_| CacheError::Channel("writer thread stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| CacheError::Channel("writer thread stopped".to_string()))?
    }

    /// Stop the writer thread and wait for it to finish.
    pub fn shutdown(mut self) -> Result<(), CacheError> {
        self.stop()
    }

    fn stop(&mut self) -> Result<(), CacheError> {
        if let Some(handle) = self.handle.take() {
            let (reply_tx, reply_rx) = mpsc::channel();
            let _ = self.tx.send(WriterMessage::Shutdown(reply_tx));
            let _ = reply_rx.recv();
            handle
                .join()
                .map_err(|_| CacheError::Channel("writer thread panicked".to_string()))?;
        }
        Ok(())
    }
}

impl Drop for CacheWriter {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn group(name: &str) -> NewsgroupName {
        name.parse().unwrap()
    }

    fn mid(text: &str) -> MessageId {
        text.parse().unwrap()
    }

    fn temp_db(name: &str) -> std::path::PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "pan-rs-cache-test-{}-{}-{}.sqlite",
            name,
            std::process::id(),
            unique
        ))
    }

    fn sample_header(number: u64) -> HeaderRecord {
        let mut header = HeaderRecord::new(
            "srv",
            group("comp.lang.rust"),
            ArticleNumber(number),
            mid("<a@example.org>"),
        );
        header.subject = format!("subject {number}");
        header.author = "Alice <alice@example.org>".to_string();
        header.lines = 10;
        header.raw_headers = "Subject: test\n".to_string();
        header
    }

    #[test]
    fn migration_is_idempotent() {
        let mut cache = Cache::open_in_memory().unwrap();
        assert_eq!(cache.schema_version().unwrap(), SCHEMA_VERSION);
        cache.migrate().unwrap();
        assert_eq!(cache.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(cache.list_groups().unwrap().is_empty());
        assert!(cache.list_jobs().unwrap().is_empty());
    }

    #[test]
    fn groups_round_trip() {
        let mut cache = Cache::open_in_memory().unwrap();
        let a = GroupRecord {
            server: "srv2".to_string(),
            newsgroup: group("alt.test"),
            high_water: 20,
            low_water: 10,
        };
        let b = GroupRecord {
            server: "srv1".to_string(),
            newsgroup: group("comp.lang.rust"),
            high_water: 100,
            low_water: 1,
        };
        cache.upsert_group(&a).unwrap();
        cache.upsert_group(&b).unwrap();
        assert_eq!(
            cache.get_group("srv2", &group("alt.test")).unwrap(),
            Some(a.clone())
        );
        assert_eq!(cache.list_groups().unwrap(), vec![b, a.clone()]);

        let updated = GroupRecord {
            high_water: 25,
            low_water: 10,
            ..a
        };
        cache.upsert_group(&updated).unwrap();
        assert_eq!(
            cache.get_group("srv2", &group("alt.test")).unwrap(),
            Some(updated)
        );
        assert_eq!(cache.get_group("srv2", &group("missing")).unwrap(), None);
    }

    #[test]
    fn headers_round_trip_and_state_updates() {
        let mut cache = Cache::open_in_memory().unwrap();
        let mut h1 = sample_header(1);
        h1.time_posted = 1234;
        let mut h2 = sample_header(2);
        h2.message_id = mid("<b@example.org>");
        h2.read = true;
        cache.upsert_headers(&[h1.clone(), h2.clone()]).unwrap();

        assert_eq!(
            cache
                .get_header("srv", &group("comp.lang.rust"), ArticleNumber(1))
                .unwrap(),
            Some(h1.clone())
        );
        let listed = cache
            .list_headers(
                "srv",
                &group("comp.lang.rust"),
                ArticleNumber(1),
                ArticleNumber(2),
            )
            .unwrap();
        assert_eq!(listed, vec![h1.clone(), h2.clone()]);

        assert!(cache
            .mark_read("srv", &group("comp.lang.rust"), ArticleNumber(1), true)
            .unwrap());
        assert!(cache
            .mark_deleted("srv", &group("comp.lang.rust"), ArticleNumber(1), true)
            .unwrap());
        assert!(cache
            .set_flagged("srv", &group("comp.lang.rust"), ArticleNumber(1), true)
            .unwrap());
        assert!(cache
            .set_score("srv", &group("comp.lang.rust"), ArticleNumber(1), 42)
            .unwrap());
        let updated = cache
            .get_header("srv", &group("comp.lang.rust"), ArticleNumber(1))
            .unwrap()
            .unwrap();
        assert!(updated.read);
        assert!(updated.deleted);
        assert!(updated.flagged);
        assert_eq!(updated.score, 42);

        // Upserting fresh headers keeps user state.
        cache.upsert_headers(&[h1]).unwrap();
        let kept = cache
            .get_header("srv", &group("comp.lang.rust"), ArticleNumber(1))
            .unwrap()
            .unwrap();
        assert!(kept.read && kept.deleted && kept.flagged);
        assert_eq!(kept.score, 42);

        assert!(!cache
            .mark_read("srv", &group("comp.lang.rust"), ArticleNumber(99), true)
            .unwrap());
        assert!(cache
            .list_headers(
                "srv",
                &group("comp.lang.rust"),
                ArticleNumber(2),
                ArticleNumber(9),
            )
            .unwrap()
            .iter()
            .all(|h| h.article_number == ArticleNumber(2)));
    }

    #[test]
    fn cancelled_batch_rolls_back() {
        let mut cache = Cache::open_in_memory().unwrap();
        let cancel = AtomicBool::new(true);
        let result = cache.upsert_headers_cancellable(&[sample_header(1)], &cancel);
        assert!(matches!(result, Err(CacheError::Cancelled)));
        assert!(cache
            .list_headers(
                "srv",
                &group("comp.lang.rust"),
                ArticleNumber(0),
                ArticleNumber(10),
            )
            .unwrap()
            .is_empty());

        let cancel = AtomicBool::new(false);
        let result = cache.apply_write(Some(&cancel), |tx| {
            tx.execute(
                "INSERT INTO groups (server, newsgroup, high_water, low_water)
                 VALUES ('srv', 'alt.test', 1, 1)",
                [],
            )?;
            cancel.store(true, Ordering::Relaxed);
            Ok(())
        });
        assert!(matches!(result, Err(CacheError::Cancelled)));
        assert!(cache.list_groups().unwrap().is_empty());
    }

    #[test]
    fn read_state_round_trip() {
        let mut cache = Cache::open_in_memory().unwrap();
        let numbers: Numbers = "1-20,100".parse().unwrap();
        cache
            .set_read_state("srv", &group("comp.lang.rust"), &numbers, true)
            .unwrap();
        let (got, subscribed) = cache
            .get_read_state("srv", &group("comp.lang.rust"))
            .unwrap()
            .unwrap();
        assert_eq!(got, numbers);
        assert!(subscribed);
        let empty = Numbers::new();
        cache
            .set_read_state("srv", &group("comp.lang.rust"), &empty, false)
            .unwrap();
        let (got, subscribed) = cache
            .get_read_state("srv", &group("comp.lang.rust"))
            .unwrap()
            .unwrap();
        assert!(got.ranges().is_empty());
        assert!(!subscribed);
        assert!(cache
            .get_read_state("srv", &group("missing"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn jobs_round_trip() {
        let mut cache = Cache::open_in_memory().unwrap();
        let id1 = cache.enqueue_job("download", "nzb-1").unwrap();
        let id2 = cache.enqueue_job("post", "article-1").unwrap();
        assert!(id2 > id1);
        let jobs = cache.list_jobs().unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].kind, "download");
        assert_eq!(jobs[0].payload, "nzb-1");
        assert_eq!(jobs[0].state, JobState::Queued);
        assert!(cache.set_job_state(id1, JobState::Running).unwrap());
        assert!(cache.set_job_state(id1, JobState::Done).unwrap());
        assert!(!cache.set_job_state(999, JobState::Done).unwrap());
        let jobs = cache.list_jobs().unwrap();
        assert_eq!(jobs[0].state, JobState::Done);
        assert_eq!(jobs[1].state, JobState::Queued);
    }

    #[test]
    fn writer_thread_owns_writes() {
        let path = temp_db("writer");
        let writer = CacheWriter::spawn(&path).unwrap();
        writer
            .execute(|cache| {
                cache.upsert_group(&GroupRecord {
                    server: "srv".to_string(),
                    newsgroup: group("alt.test"),
                    high_water: 7,
                    low_water: 1,
                })
            })
            .unwrap();
        writer
            .execute(|cache| cache.upsert_headers(&[sample_header(1)]))
            .unwrap();
        writer.shutdown().unwrap();

        let reopened = Cache::open(&path).unwrap();
        assert_eq!(
            reopened
                .get_group("srv", &group("alt.test"))
                .unwrap()
                .unwrap()
                .high_water,
            7
        );
        assert!(reopened
            .get_header("srv", &group("comp.lang.rust"), ArticleNumber(1))
            .unwrap()
            .is_some());
        drop(reopened);
        let _ = fs::remove_file(&path);
    }
}
