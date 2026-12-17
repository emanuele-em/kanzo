//! The database uses a rollback journal (`journal_mode = TRUNCATE`), not WAL. With a
//! connection per operation, WAL would set up and tear down its `-wal` and `-shm` files
//! on every request; the rollback journal makes a read touch no extra files at all and
//! measured about 3x faster per operation.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

/// The oldest schema version whose Kanzo can still use a database at the latest one.
/// Adding a table or a column with a default leaves older versions working, so a board
/// synced from a newer Kanzo still opens in an older one. Raise it to the new version
/// only for a migration that older code can't live with, like a renamed column.
const COMPATIBLE_FROM: usize = 4;

const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    "ALTER TABLE projects ADD COLUMN color TEXT;",
    "ALTER TABLE tasks ADD COLUMN tags TEXT NOT NULL DEFAULT '';",
    // The old projects.repo column stays, empty: SQLite can only drop it by rebuilding the table.
    "CREATE TABLE project_repos (
         repo       TEXT PRIMARY KEY,
         project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE
     );
     CREATE INDEX project_repos_by_project ON project_repos(project_id);
     INSERT INTO project_repos (repo, project_id) SELECT repo, id FROM projects WHERE repo IS NOT NULL;
     UPDATE projects SET repo = NULL;
     CREATE TRIGGER project_repos_insert AFTER INSERT ON project_repos BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;
     CREATE TRIGGER project_repos_delete AFTER DELETE ON project_repos BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;",
    "CREATE TABLE images (
         id         INTEGER PRIMARY KEY AUTOINCREMENT,
         task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
         comment_id INTEGER REFERENCES comments(id) ON DELETE CASCADE,
         file       TEXT NOT NULL,
         created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
     );
     CREATE INDEX images_by_task ON images(task_id);
     CREATE TRIGGER images_insert AFTER INSERT ON images BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;
     CREATE TRIGGER images_delete AFTER DELETE ON images BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;",
    "ALTER TABLE tasks ADD COLUMN human INTEGER NOT NULL DEFAULT 0;",
    "ALTER TABLE tasks ADD COLUMN url TEXT NOT NULL DEFAULT '';",
    "CREATE TABLE task_waits (
         task_id     INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
         waits_on_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
         PRIMARY KEY (task_id, waits_on_id)
     ) WITHOUT ROWID;
     CREATE INDEX task_waits_by_blocker ON task_waits(waits_on_id);
     CREATE TRIGGER task_waits_insert AFTER INSERT ON task_waits BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;
     CREATE TRIGGER task_waits_delete AFTER DELETE ON task_waits BEGIN UPDATE meta SET value = value + 1 WHERE key = 'changes'; END;",
    "ALTER TABLE projects ADD COLUMN position REAL;",
    // What changed, for services that react to the board (`/api/events`). Written by the
    // same transaction as the change, so no change is lost and none is reported twice.
    // Task and project are plain ids: an event outlives a deleted task.
    "CREATE TABLE events (
         id          INTEGER PRIMARY KEY AUTOINCREMENT,
         at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
         kind        TEXT NOT NULL,
         task_id     INTEGER NOT NULL,
         project_id  INTEGER NOT NULL,
         project     TEXT NOT NULL DEFAULT '',
         status_from TEXT,
         status_to   TEXT,
         author      TEXT,
         -- Tells this board's event apart from one with the same id in another copy of the board.
         nonce       INTEGER NOT NULL DEFAULT (random())
     );
     CREATE INDEX events_by_project ON events(project_id, id);
     CREATE TRIGGER events_task_created AFTER INSERT ON tasks BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_to)
         VALUES ('task.created', new.id, new.project_id, (SELECT slug FROM projects WHERE id = new.project_id), new.status);
     END;
     CREATE TRIGGER events_task_moved AFTER UPDATE OF status ON tasks WHEN old.status IS NOT new.status BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_from, status_to)
         VALUES ('task.moved', new.id, new.project_id, (SELECT slug FROM projects WHERE id = new.project_id),
                 old.status, new.status);
     END;
     CREATE TRIGGER events_task_updated AFTER UPDATE ON tasks
     WHEN old.status IS new.status AND (old.title IS NOT new.title OR old.description IS NOT new.description
         OR old.tags IS NOT new.tags OR old.url IS NOT new.url OR old.human IS NOT new.human
         OR old.project_id IS NOT new.project_id) BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_to)
         VALUES ('task.updated', new.id, new.project_id, (SELECT slug FROM projects WHERE id = new.project_id), new.status);
     END;
     -- A deleted project reports its tasks before they go, while its slug is still known.
     CREATE TRIGGER events_project_deleted BEFORE DELETE ON projects BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_from)
         SELECT 'task.deleted', t.id, t.project_id, old.slug, t.status FROM tasks t WHERE t.project_id = old.id ORDER BY t.id;
     END;
     CREATE TRIGGER events_task_deleted AFTER DELETE ON tasks
     WHEN EXISTS (SELECT 1 FROM projects WHERE id = old.project_id) BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_from)
         VALUES ('task.deleted', old.id, old.project_id, (SELECT slug FROM projects WHERE id = old.project_id), old.status);
     END;
     CREATE TRIGGER events_comment_added AFTER INSERT ON comments BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_to, author)
         SELECT 'comment.added', t.id, t.project_id, p.slug, t.status, new.author
         FROM tasks t JOIN projects p ON p.id = t.project_id WHERE t.id = new.task_id;
     END;
     -- Edits to Waits on write their one event in update_task. This covers the other way they
     -- change: a task it waits on was deleted, while the waiting task stays.
     CREATE TRIGGER events_blocker_deleted AFTER DELETE ON task_waits
     WHEN NOT EXISTS (SELECT 1 FROM tasks WHERE id = old.waits_on_id) BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_to)
         SELECT 'task.updated', t.id, t.project_id, p.slug, t.status
         FROM tasks t JOIN projects p ON p.id = t.project_id WHERE t.id = old.task_id;
     END;
     -- Keeps the last `events_kept` (Settings), 1000 when unset.
     CREATE TRIGGER events_keep_recent AFTER INSERT ON events BEGIN
         DELETE FROM events
         WHERE id <= new.id - coalesce((SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'events_kept'), 1000);
     END;",
    // An agent handed the task to the user; its next move to another column clears it.
    "ALTER TABLE tasks ADD COLUMN escalated INTEGER NOT NULL DEFAULT 0;",
    // Where a repo lives, like gitlab.com, for links to it. Empty is GitHub, as for a repo
    // linked as owner/repo, or before this.
    "ALTER TABLE project_repos ADD COLUMN host TEXT;",
    // A task's priority: 0 for P0, the highest, to 3 for P3. NULL, as on most tasks, is none.
    // events_task_updated lists the columns it watches, so it learns this one too.
    "ALTER TABLE tasks ADD COLUMN priority INTEGER;
     DROP TRIGGER events_task_updated;
     CREATE TRIGGER events_task_updated AFTER UPDATE ON tasks
     WHEN old.status IS new.status AND (old.title IS NOT new.title OR old.description IS NOT new.description
         OR old.tags IS NOT new.tags OR old.url IS NOT new.url OR old.human IS NOT new.human
         OR old.project_id IS NOT new.project_id OR old.priority IS NOT new.priority) BEGIN
         INSERT INTO events (kind, task_id, project_id, project, status_to)
         VALUES ('task.updated', new.id, new.project_id, (SELECT slug FROM projects WHERE id = new.project_id), new.status);
     END;",
    // When the user archived the project; NULL for a project in use.
    "ALTER TABLE projects ADD COLUMN archived_at TEXT;",
    // A project's open and total task counts come from the index alone, without reading
    // every task. It still finds a project's tasks, as the index it replaces did.
    "DROP INDEX tasks_by_project;
     CREATE INDEX tasks_by_project_status ON tasks(project_id, status);",
    // A project's newest done tasks come from the index in order, so a small project on a
    // board with a long done history doesn't read every done task to find its own.
    "DROP INDEX tasks_by_project_status;
     CREATE INDEX tasks_by_project_status ON tasks(project_id, status, position);",
    // Who took a task in doing, like an agent's client name; NULL for none. However the task
    // leaves doing (an edit, a drag, a group move), the trigger clears it, so it never outlives the work.
    "ALTER TABLE tasks ADD COLUMN taken_by TEXT;
     CREATE TRIGGER tasks_taken_by_ends AFTER UPDATE OF status ON tasks
     WHEN new.status <> 'doing' AND new.taken_by IS NOT NULL BEGIN
         UPDATE tasks SET taken_by = NULL WHERE id = new.id;
     END;",
    // Image bytes, for `image_storage = "blob"`. NULL on rows whose bytes are in images/,
    // so older Kanzo versions keep reading the table and the files.
    "ALTER TABLE images ADD COLUMN data BLOB;",
];

const PROJECT_COLORS: &[&str] = &["gray", "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink"];

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// What a lookup error says when projects exist but none is in sight, so it names no slug.
pub const ALL_ARCHIVED: &str = "every project is archived, so none is listed";

#[derive(Debug)]
pub enum Error {
    NotFound(String),
    Invalid(String),
    Busy(String),
    Db(rusqlite::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(m) | Error::Invalid(m) | Error::Busy(m) => f.write_str(m),
            Error::Db(e) => write!(f, "database error: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Db(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub repos: Vec<String>,
    /// Each repo's page, in the order of `repos`.
    pub repo_urls: Vec<String>,
    pub color: Option<String>,
    pub created_at: String,
    /// When the user archived the project; only Restore clears it.
    pub archived_at: Option<String>,
    pub open: i64,
    pub total: i64,
}

impl Project {
    /// Archived, with every task done: left out of the sidebar's list and of agents' replies.
    /// An open task brings it back, and `archived_at` stays set, so it goes away again
    /// when that task is done.
    pub fn out_of_sight(&self) -> bool {
        self.archived_at.is_some() && self.open == 0
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Task {
    pub id: i64,
    pub project: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    /// A link to anything, like the task's pull request; empty when there is none.
    pub url: String,
    pub human: bool,
    /// 0 for P0, the highest, to 3. Left out when there is none, as on most tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    /// An agent handed it to the user, until it next moves to another column. Left out when not, as on most tasks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub escalated: bool,
    /// Who took it, while it's in doing. Left out when no one did, as on most tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_by: Option<String>,
    pub status: String,
    pub position: f64,
    pub created_at: String,
    pub updated_at: String,
    pub comments: i64,
    /// The tasks this one waits on that aren't done yet. Left out when there are none, as on most tasks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting_on: Vec<i64>,
}

impl Task {
    pub fn key(&self) -> String {
        format!("{}#{}", self.project, self.id)
    }
}

/// Events `/api/events` keeps unless Settings says otherwise: enough for a reader that
/// was away a while, about 80 KB on disk.
pub const EVENTS_KEPT: i64 = 1000;
const EVENTS_KEPT_RANGE: std::ops::RangeInclusive<i64> = 100..=100_000;

/// A page of events after a reader's cursor.
#[derive(Debug, Clone, Serialize)]
pub struct EventPage {
    pub events: Vec<Event>,
    /// The cursor to pass as `since` next time.
    pub last: String,
    /// The cursor names no event of this board: it was dropped (only the last `events_kept`
    /// are kept), or the board was replaced, as by `kanzo sync`. Read the board again, then
    /// go on from `last`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
}

/// `0` before the first event, else `<id>.<nonce in hex>`.
fn cursor(id: i64, nonce: i64) -> String {
    if id == 0 { "0".into() } else { format!("{id}.{:x}", nonce as u64) }
}

/// One change on the board, as `/api/events` reports it.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub id: i64,
    pub at: String,
    /// `task.created`, `task.moved`, `task.updated`, `task.deleted` or `comment.added`.
    pub kind: String,
    /// Like `api#12`, with the project's slug when the event was written.
    pub task: String,
    pub project: String,
    /// The column before a move or a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The column after the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Who wrote the comment, for `comment.added`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// A task another one waits on or blocks.
#[derive(Debug, Clone, Serialize)]
pub struct TaskLink {
    pub id: i64,
    pub project: String,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comment {
    pub id: i64,
    pub task_id: i64,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Image {
    pub id: i64,
    pub task_id: i64,
    pub comment_id: Option<i64>,
    pub file: String,
}

#[derive(Debug, Default)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub project_id: Option<i64>,
    pub tags: Option<String>,
    pub url: Option<String>,
    pub human: Option<bool>,
    /// P0 to P3, or 0 to 3; "" clears it.
    pub priority: Option<String>,
    /// Task keys, comma-separated; it replaces the list.
    pub waits_on: Option<String>,
    /// Without it, a move to another column clears it.
    pub escalated: Option<bool>,
    /// Who takes it, on a move to doing. Leaving doing clears it.
    pub taken_by: Option<String>,
}

/// The most a comment saved with a task edit (`update_task`'s `comment`) can hold: 16 KiB of
/// UTF-8, after trimming. Enough for a short Completed / Remaining / Verified / Next step note.
/// `add_comment` keeps having no limit of its own.
pub const HANDOFF_MAX: usize = 16 * 1024;

/// A comment saved in the same write as a task edit.
pub struct NewComment<'a> {
    pub author: &'a str,
    pub body: &'a str,
}

const STATUSES: [&str; 4] = ["todo", "doing", "review", "done"];

pub const DONE: &str = STATUSES[3];

pub const BACKLOG: &str = "backlog";

/// Put aside without being done. A column after done, once Settings turns it on.
pub const CLOSED: &str = "closed";

/// A task there is no longer open: nothing waits on it, and its project doesn't count it.
/// The SQL below names the two too, and the list relies on closed sorting before done.
pub const FINISHED: [&str; 2] = [DONE, CLOSED];

/// What a task shows besides its id, title and status; each can be turned off in Settings.
const PROPERTIES: [&str; 10] =
    ["description", "priority", "tags", "url", "human", "waiting", "created", "updated", "comments", "images"];

/// How next_task ranks before the column's order: a task without a priority counts as P2, the usual
/// middle, so P0 and P1 go before it, P3 after, and P2 by its place in the column.
const BY_PRIORITY: &str = "coalesce(t.priority, 2), ";

pub struct Store {
    conn: Connection,
    statuses: Vec<String>,
    /// Folder staged image files are read from when their bytes move into the database.
    images_dir: PathBuf,
    /// Whether newly attached images keep their bytes in the `data` column instead of a file.
    blob_images: bool,
    /// Declared after `conn` so it is released after the connection closes.
    _lock: Option<std::fs::File>,
}

impl Store {
    pub fn open(path: &Path, lock: Option<std::fs::File>) -> Result<Self> {
        Self::open_with_images(path, lock, false, Self::sibling_images_dir(path))
    }

    /// The images folder beside a database file, for callers that open a store without a Home.
    fn sibling_images_dir(path: &Path) -> PathBuf {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.join("images"))
            .unwrap_or_else(|| PathBuf::from("images"))
    }

    /// Like open, for a board whose config sets `image_storage = "blob"`: the caller
    /// passes its images folder, so a moved database never silently reads staged
    /// files from a folder that only happens to sit beside the old one.
    pub(crate) fn open_with_images(
        path: &Path,
        lock: Option<std::fs::File>,
        blob_images: bool,
        images_dir: PathBuf,
    ) -> Result<Self> {
        let conn = Connection::open(path)?;
        // The board and any number of agents share this file; wait instead of failing.
        conn.busy_timeout(Duration::from_secs(5))?;
        // Per connection, not stored in the file. Also turns a WAL database from an
        // older kanzo back into a rollback-journal one once nothing else has it open.
        // `synchronous` stays at SQLite's default FULL, which keeps the file intact
        // when a board loses power.
        conn.pragma_update_and_check(None, "journal_mode", "TRUNCATE", |_| Ok(()))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // Before the first migration there is no meta table, and so neither column.
        let on = |column| {
            conn.query_row("SELECT value FROM meta WHERE key = ?1", [column], |r| r.get::<_, String>(0))
                .is_ok_and(|v| v == "1")
                .then_some(column)
        };
        let statuses = on(BACKLOG).into_iter().chain(STATUSES).chain(on(CLOSED)).map(String::from).collect();
        Ok(Self { conn, statuses, images_dir, blob_images, _lock: lock })
    }

    pub fn statuses(&self) -> &[String] {
        &self.statuses
    }

    /// Turns `BACKLOG` or `CLOSED` on or off.
    pub fn set_column(&self, column: &str, on: bool) -> Result<()> {
        self.write(|c| {
            let left: i64 = c.query_row("SELECT count(*) FROM tasks WHERE status = ?1", [column], |r| r.get(0))?;
            if !on && left > 0 {
                return Err(Error::Invalid(format!("move the {left} {} out of {column} first", tasks(left))));
            }
            c.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [column, if on { "1" } else { "0" }],
            )?;
            // Other open boards redraw their columns.
            c.execute("UPDATE meta SET value = value + 1 WHERE key = 'changes'", [])?;
            Ok(())
        })
    }

    /// The properties turned off in Settings: off the board, and out of what agents get.
    pub fn hidden_properties(&self) -> Result<Vec<String>> {
        let hidden: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'hidden_properties'", [], |r| r.get(0))
            .optional()?;
        Ok(hidden.unwrap_or_default().split(',').filter(|p| !p.is_empty()).map(String::from).collect())
    }

    pub fn set_property(&self, property: &str, visible: bool) -> Result<()> {
        if !PROPERTIES.contains(&property) {
            return Err(Error::Invalid(format!("unknown property {property:?}")));
        }
        self.write(|c| {
            let mut hidden = self.hidden_properties()?;
            hidden.retain(|p| p != property);
            if !visible {
                hidden.push(property.to_string());
            }
            c.execute(
                "INSERT INTO meta (key, value) VALUES ('hidden_properties', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [hidden.join(",")],
            )?;
            // Other open boards redraw their tasks.
            c.execute("UPDATE meta SET value = value + 1 WHERE key = 'changes'", [])?;
            Ok(())
        })
    }

    /// Immediate, so concurrent writers queue up on the busy timeout instead of failing halfway.
    fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(&self.conn) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Writes nothing when up to date, so starting `kanzo mcp` for every agent session
    /// costs no disk write.
    pub fn migrate(&self) -> Result<()> {
        let meta = |c: &Connection, key: &str| -> rusqlite::Result<Option<usize>> {
            Ok(c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get::<_, String>(0))
                .optional()?
                .and_then(|v| v.parse().ok()))
        };
        let latest = MIGRATIONS.len();
        let current =
            (meta(&self.conn, "schema_version").unwrap_or(None), meta(&self.conn, "compatible").unwrap_or(None));
        if current == (Some(latest), Some(COMPATIBLE_FROM)) {
            return Ok(());
        }
        self.write(|c| {
            c.execute("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)", [])?;
            let version = meta(c, "schema_version")?.unwrap_or(0);
            if version > latest {
                // From a newer Kanzo, maybe synced from another machine: use it as it is
                // when this version can, without touching its schema.
                if meta(c, "compatible")?.is_some_and(|oldest| oldest <= latest) {
                    return Ok(());
                }
                return Err(Error::Invalid(
                    "this board was saved by a newer version of Kanzo; update this one with `kanzo update`".into(),
                ));
            }
            for sql in &MIGRATIONS[version..] {
                c.execute_batch(sql)?;
            }
            c.execute(
                "INSERT INTO meta (key, value) VALUES ('schema_version', ?1), ('compatible', ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [latest.to_string(), COMPATIBLE_FROM.to_string()],
            )?;
            Ok(())
        })
    }

    pub fn changes(&self) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'changes'")?
            .query_row([], |r| r.get(0))?)
    }

    /// The events after the id `since`, oldest first, at most `limit`. Readers come through
    /// `events_after`, which also checks that their cursor names an event of this board.
    pub fn events_since(&self, since: i64, project_id: Option<i64>, limit: usize) -> Result<Vec<Event>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, at, kind, task_id, project, status_from, status_to, author FROM events
             WHERE id > ?1 AND (?2 IS NULL OR project_id = ?2)
             ORDER BY id LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![since, project_id, limit as i64], |r| {
            let project: String = r.get(4)?;
            Ok(Event {
                id: r.get(0)?,
                at: r.get(1)?,
                kind: r.get(2)?,
                task: format!("{project}#{}", r.get::<_, i64>(3)?),
                project,
                from: r.get(5)?,
                to: r.get(6)?,
                author: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    #[cfg(test)]
    pub fn conn_for_tests(&self) -> &Connection {
        &self.conn
    }

    /// The id of the newest event, 0 when there is none.
    #[cfg(test)]
    pub fn last_event(&self) -> Result<i64> {
        Ok(self.conn.prepare_cached("SELECT coalesce(max(id), 0) FROM events")?.query_row([], |r| r.get(0))?)
    }

    /// How many of the newest events `/api/events` keeps.
    pub fn events_kept(&self) -> Result<i64> {
        let kept: Option<i64> = self
            .conn
            .query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'events_kept'", [], |r| r.get(0))
            .optional()?;
        Ok(kept.unwrap_or(EVENTS_KEPT))
    }

    pub fn set_events_kept(&self, kept: i64) -> Result<()> {
        if !EVENTS_KEPT_RANGE.contains(&kept) {
            let (min, max) = (EVENTS_KEPT_RANGE.start(), EVENTS_KEPT_RANGE.end());
            return Err(Error::Invalid(format!("keep between {min} and {max} events")));
        }
        self.write(|c| {
            c.execute(
                "INSERT INTO meta (key, value) VALUES ('events_kept', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [kept.to_string()],
            )?;
            // Fewer at once, not only when the next event comes.
            c.execute("DELETE FROM events WHERE id <= (SELECT max(id) FROM events) - ?1", [kept])?;
            c.execute("UPDATE meta SET value = value + 1 WHERE key = 'changes'", [])?;
            Ok(())
        })
    }

    /// The events after `since`, a cursor from an earlier page; without one, an empty page
    /// that says where to start. Read in one transaction, so the page and its cursor agree.
    pub fn events_after(&self, since: Option<&str>, project_id: Option<i64>, limit: usize) -> Result<EventPage> {
        let _read = self.conn.unchecked_transaction()?;
        let newest: (i64, i64) = self.conn.query_row(
            "SELECT coalesce(max(id), 0), coalesce((SELECT nonce FROM events ORDER BY id DESC LIMIT 1), 0) FROM events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let newest = cursor(newest.0, newest.1);
        let Some(since) = since else {
            return Ok(EventPage { events: Vec::new(), last: newest, reset: false });
        };
        let after = if since == "0" {
            // `0` came from a board with no events yet; if some were dropped since, the
            // reader missed them.
            let oldest: i64 = self.conn.query_row("SELECT coalesce(min(id), 1) FROM events", [], |r| r.get(0))?;
            if oldest > 1 {
                return Ok(EventPage { events: Vec::new(), last: newest, reset: true });
            }
            0
        } else {
            let parsed = since
                .split_once('.')
                .and_then(|(id, nonce)| Some((id.parse::<i64>().ok()?, u64::from_str_radix(nonce, 16).ok()? as i64)));
            let Some((id, nonce)) = parsed else {
                return Err(Error::Invalid(format!("since {since:?} is not a cursor from /api/events")));
            };
            let found: Option<i64> =
                self.conn.query_row("SELECT nonce FROM events WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            if found != Some(nonce) {
                return Ok(EventPage { events: Vec::new(), last: newest, reset: true });
            }
            id
        };
        let events = self.events_since(after, project_id, limit)?;
        let last = match events.last() {
            Some(e) => {
                let nonce: i64 = self.conn.query_row("SELECT nonce FROM events WHERE id = ?1", [e.id], |r| r.get(0))?;
                cursor(e.id, nonce)
            }
            // Nothing for this reader up to the newest event.
            None => newest,
        };
        Ok(EventPage { events, last, reset: false })
    }

    /// The ids of the oldest and the newest kept event, both 0 when there is none.
    #[cfg(test)]
    pub fn event_range(&self) -> Result<(i64, i64)> {
        Ok(self
            .conn
            .prepare_cached("SELECT coalesce(min(id), 0), coalesce(max(id), 0) FROM events")?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    pub fn now(&self) -> Result<String> {
        Ok(self.conn.query_row(&format!("SELECT {NOW}"), [], |r| r.get(0))?)
    }

    /// Makes `kanzo.db` complete on its own: rolls back a write that a crashed process
    /// left half done, and folds in a WAL left by an older kanzo.
    pub fn settle(&self) -> Result<()> {
        self.conn.query_row("SELECT count(*) FROM meta", [], |r| r.get::<_, i64>(0))?;
        Ok(())
    }

    const PROJECT_SELECT: &str = "SELECT p.id, p.slug, p.name,
            (SELECT group_concat(repo, ',' ORDER BY r.rowid) FROM project_repos r WHERE r.project_id = p.id),
            p.color, p.created_at,
            (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.status <> ?1 AND t.status <> 'closed'),
            (SELECT count(*) FROM tasks t WHERE t.project_id = p.id),
            (SELECT group_concat(
                CASE WHEN host LIKE '%://%' THEN host ELSE 'https://' || coalesce(host, 'github.com') END
                    || '/' || repo, ',' ORDER BY r.rowid)
             FROM project_repos r WHERE r.project_id = p.id),
            p.archived_at
        FROM projects p";

    fn project_row(r: &Row) -> rusqlite::Result<Project> {
        let list = |i| -> rusqlite::Result<Vec<String>> {
            Ok(r.get::<_, Option<String>>(i)?.map(|s| s.split(',').map(String::from).collect()).unwrap_or_default())
        };
        Ok(Project {
            id: r.get(0)?,
            slug: r.get(1)?,
            name: r.get(2)?,
            repos: list(3)?,
            repo_urls: list(8)?,
            color: r.get(4)?,
            created_at: r.get(5)?,
            open: r.get(6)?,
            total: r.get(7)?,
            archived_at: r.get(9)?,
        })
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        let sql = format!("{} ORDER BY p.position IS NULL, p.position, p.slug", Self::PROJECT_SELECT);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([DONE], Self::project_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn project_where(&self, clause: &str, value: &str) -> Result<Option<Project>> {
        let sql = format!("{} WHERE {clause}", Self::PROJECT_SELECT);
        Ok(self.conn.query_row(&sql, params![DONE, value], Self::project_row).optional()?)
    }

    pub fn project_by_slug(&self, slug: &str) -> Result<Option<Project>> {
        self.project_where("p.slug = ?2", &slug.trim().to_ascii_lowercase())
    }

    pub fn project_by_repo(&self, repo: &str) -> Result<Option<Project>> {
        match repo_from_url(repo) {
            Some(repo) => self.project_where("p.id = (SELECT project_id FROM project_repos WHERE repo = ?2)", &repo),
            None => Ok(None),
        }
    }

    pub fn find_project(&self, name: &str) -> Result<Project> {
        let found = match self.project_by_slug(name)? {
            Some(p) => Some(p),
            None if name.contains('/') => self.project_by_repo(name)?,
            None => None,
        };
        found.ok_or_else(|| {
            let known = self.list_projects().unwrap_or_default();
            let names: Vec<_> = known.iter().filter(|p| !p.out_of_sight()).map(|p| p.slug.as_str()).collect();
            let hint = if !names.is_empty() {
                format!("projects: {}", names.join(", "))
            } else if known.is_empty() {
                "there are no projects yet".to_string()
            } else {
                ALL_ARCHIVED.to_string()
            };
            Error::NotFound(format!("no project {name:?} ({hint})"))
        })
    }

    pub fn create_project(&self, slug: &str, name: &str, repo: Option<&str>) -> Result<Project> {
        let slug = slug.trim().to_ascii_lowercase();
        if !valid_slug(&slug) {
            return Err(Error::Invalid(format!(
                "project slug {slug:?} must be 1-32 lowercase letters, digits or -, starting with a letter or digit"
            )));
        }
        let name = match name.trim() {
            "" => slug.clone(),
            n => n.to_string(),
        };
        let repo = repo.map(str::trim).filter(|r| !r.is_empty());
        let host = repo.and_then(origin_from_url);
        let repo = repo.map(clean_repo).transpose()?;
        // Checked in the write's transaction, so nobody can take the slug or the repo in between.
        self.write(|c| {
            if self.project_by_slug(&slug)?.is_some() {
                return Err(Error::Invalid(format!("project {slug} already exists")));
            }
            if let Some(r) = &repo {
                self.check_repo_free(r)?;
            }
            c.execute("INSERT INTO projects (slug, name) VALUES (?1, ?2)", params![slug, name])?;
            if let Some(r) = &repo {
                c.execute(
                    "INSERT INTO project_repos (repo, project_id, host) VALUES (?1, ?2, ?3)",
                    params![r, c.last_insert_rowid(), host],
                )?;
            }
            Ok(())
        })?;
        self.find_project(&slug)
    }

    pub fn link_repo(&self, slug: &str, repo: &str) -> Result<Project> {
        let project = self.find_project(slug)?;
        let host = origin_from_url(repo);
        let repo = clean_repo(repo)?;
        if project.repos.contains(&repo) {
            return Ok(project);
        }
        self.write(|c| {
            self.check_repo_free(&repo)?;
            c.execute(
                "INSERT INTO project_repos (repo, project_id, host) VALUES (?1, ?2, ?3)",
                params![repo, project.id, host],
            )?;
            Ok(())
        })?;
        self.find_project(&project.slug)
    }

    pub fn unlink_repo(&self, slug: &str, repo: &str) -> Result<Project> {
        let project = self.find_project(slug)?;
        let repo = repo_from_url(repo).unwrap_or_else(|| repo.trim().to_ascii_lowercase());
        let removed = self
            .conn
            .execute("DELETE FROM project_repos WHERE repo = ?1 AND project_id = ?2", params![repo, project.id])?;
        if removed == 0 {
            return Err(Error::NotFound(format!("repo {repo} is not linked to project {}", project.slug)));
        }
        self.find_project(&project.slug)
    }

    fn check_repo_free(&self, repo: &str) -> Result<()> {
        match self.project_by_repo(repo)? {
            Some(other) => Err(Error::Invalid(format!("repo {repo} is already linked to project {}", other.slug))),
            None => Ok(()),
        }
    }

    pub fn rename_project(&self, slug: &str, name: &str) -> Result<Project> {
        let name = squash(name);
        if name.is_empty() {
            return Err(Error::Invalid("project name is empty".into()));
        }
        let project = self.find_project(slug)?;
        self.conn.execute("UPDATE projects SET name = ?1 WHERE id = ?2", params![name, project.id])?;
        self.find_project(&project.slug)
    }

    pub fn set_project_color(&self, slug: &str, color: &str) -> Result<Project> {
        if !PROJECT_COLORS.contains(&color) {
            return Err(Error::Invalid(format!("unknown color {color:?}; use one of: {}", PROJECT_COLORS.join(", "))));
        }
        let project = self.find_project(slug)?;
        self.conn.execute("UPDATE projects SET color = ?1 WHERE id = ?2", params![color, project.id])?;
        self.find_project(&project.slug)
    }

    /// Before `before`, or last. A project never moved has no position and comes after those that
    /// have one, by slug, so only a move that lands among those has to number them all.
    pub fn move_project(&self, slug: &str, before: Option<&str>) -> Result<Project> {
        let project = self.find_project(slug)?;
        let before = before.map(|b| self.find_project(b)).transpose()?;
        if before.as_ref().is_some_and(|b| b.id == project.id) {
            return Ok(project);
        }
        self.write(|c| {
            let mut others: Vec<(i64, Option<f64>)> = c
                .prepare("SELECT id, position FROM projects WHERE id <> ?1 ORDER BY position IS NULL, position, slug")?
                .query_map([project.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let at = before.and_then(|b| others.iter().position(|o| o.0 == b.id)).unwrap_or(others.len());
            let position = match (at.checked_sub(1).map(|i| others[i].1), others.get(at).map(|o| o.1)) {
                (None, Some(Some(next))) => Some(next - 1.0),
                (None, _) => Some(1.0),
                (Some(Some(prev)), Some(Some(next))) if next - prev >= 1e-9 => Some((prev + next) / 2.0),
                (Some(Some(prev)), Some(None) | None) => Some(prev + 1.0),
                _ => None,
            };
            let mut update = c.prepare("UPDATE projects SET position = ?1 WHERE id = ?2")?;
            if let Some(position) = position {
                update.execute(params![position, project.id])?;
            } else {
                others.insert(at, (project.id, None));
                for (i, (id, _)) in others.iter().enumerate() {
                    update.execute(params![(i + 1) as f64, id])?;
                }
            }
            Ok(())
        })?;
        self.find_project(&project.slug)
    }

    /// Archives a project, or restores it. The tasks stay; see `Project::out_of_sight`.
    pub fn set_project_archived(&self, slug: &str, archived: bool) -> Result<Project> {
        let project = self.find_project(slug)?;
        // Archiving again keeps the date of the first time.
        let value = if archived { format!("coalesce(archived_at, {NOW})") } else { "NULL".to_string() };
        self.conn.execute(&format!("UPDATE projects SET archived_at = {value} WHERE id = ?1"), [project.id])?;
        self.find_project(&project.slug)
    }

    pub fn delete_project(&self, slug: &str) -> Result<Project> {
        let project = self.find_project(slug)?;
        // Tasks and comments go with it through ON DELETE CASCADE.
        self.conn.execute("DELETE FROM projects WHERE id = ?1", [project.id])?;
        Ok(project)
    }

    const TASK_SELECT: &str = "SELECT t.id, p.slug, t.title, t.description, t.status, t.position,
            t.created_at, t.updated_at, (SELECT count(*) FROM comments c WHERE c.task_id = t.id), t.tags, t.human,
            t.url, t.escalated, t.priority, t.taken_by
        FROM tasks t JOIN projects p ON p.id = t.project_id";

    fn task_row(r: &Row) -> rusqlite::Result<Task> {
        Ok(Task {
            id: r.get(0)?,
            project: r.get(1)?,
            title: r.get(2)?,
            description: r.get(3)?,
            tags: r.get::<_, String>(9)?.split(',').filter(|t| !t.is_empty()).map(String::from).collect(),
            url: r.get(11)?,
            human: r.get(10)?,
            priority: r.get(13)?,
            escalated: r.get(12)?,
            taken_by: r.get(14)?,
            status: r.get(4)?,
            position: r.get(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
            comments: r.get(8)?,
            waiting_on: Vec::new(),
        })
    }

    /// One query for all of them, not a subquery per task: on a board of 3,000 tasks that took
    /// /api/board from 5.3 ms to 7.3 ms even with nothing waiting. Now tasks pay only for actual links.
    fn add_waiting(&self, tasks: &mut [Task]) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT w.task_id, w.waits_on_id FROM task_waits w JOIN tasks b ON b.id = w.waits_on_id
             WHERE b.status <> 'done' AND b.status <> 'closed' ORDER BY w.waits_on_id",
        )?;
        let mut rows = stmt.query([])?;
        let mut waiting: HashMap<i64, Vec<i64>> = HashMap::new();
        while let Some(r) = rows.next()? {
            waiting.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
        if !waiting.is_empty() {
            for t in tasks {
                t.waiting_on = waiting.remove(&t.id).unwrap_or_default();
            }
        }
        Ok(())
    }

    pub fn list_tasks(&self, project_id: Option<i64>, status: Option<&str>) -> Result<Vec<Task>> {
        Ok(self.list_tasks_keeping_done(project_id, status, None)?.0)
    }

    /// The list in parts, so each one searches an index and a long done or closed history
    /// isn't read. The ranges around done, and around closed when it is a column, keep a task
    /// whose status is no longer a column, as `<> done` did. With `keep`, the newest `?3`
    /// tasks of each; without, every one. With a project, they come from
    /// `tasks_by_project_status`; `?1 IS NULL OR` would keep SQLite off it.
    fn list_sql(keep: bool, project: bool, closed: bool) -> String {
        let in_project = if project { "project_id = ?1" } else { "?1 IS NULL" };
        let finished = |status| match (keep, project) {
            (true, _) => format!(
                "t.id IN (SELECT id FROM tasks WHERE {in_project} AND status = '{status}' ORDER BY position DESC LIMIT ?3)"
            ),
            (false, true) => format!("t.project_id = ?1 AND t.status = '{status}'"),
            (false, false) => format!("?1 IS NULL AND t.status = '{status}'"),
        };
        let open = if closed {
            "t.status < 'closed' OR (t.status > 'closed' AND t.status < 'done') OR t.status > 'done'"
        } else {
            "t.status < 'done' OR t.status > 'done'"
        };
        let mut parts = vec![format!("(?1 IS NULL OR t.project_id = ?1) AND ({open})"), finished(DONE)];
        if closed {
            parts.push(finished(CLOSED));
        }
        let select = format!("{} WHERE (?2 IS NULL OR t.status = ?2) AND ", Self::TASK_SELECT);
        let parts: Vec<_> = parts.iter().map(|tasks| format!("{select}{tasks}")).collect();
        format!("SELECT * FROM ({}) ORDER BY position", parts.join(" UNION ALL "))
    }

    /// Two queries, not one with `?2 IS NULL OR`, so each counts from an index alone: one that
    /// SQLite has to plan for both cases reads every done task to check its project.
    const DONE_COUNT: &str = "SELECT count(*) FROM tasks WHERE status = ?1";
    const DONE_IN_PROJECT: &str = "SELECT count(*) FROM tasks WHERE status = ?1 AND project_id = ?2";

    /// The done and closed columns only grow, so only the newest `keep_done` tasks of each
    /// are read. Also returns how many of each, in the order of `FINISHED`, were left out.
    pub fn list_tasks_keeping_done(
        &self,
        project_id: Option<i64>,
        status: Option<&str>,
        keep_done: Option<usize>,
    ) -> Result<(Vec<Task>, [usize; 2])> {
        // A board without the column pays nothing for it.
        let closed = self.statuses().iter().any(|s| s == CLOSED);
        let mut stmt = self.conn.prepare(&Self::list_sql(keep_done.is_some(), project_id.is_some(), closed))?;
        let rows = match keep_done {
            Some(keep) => stmt.query_map(params![project_id, status, keep as i64], Self::task_row)?,
            None => stmt.query_map(params![project_id, status], Self::task_row)?,
        };
        let mut tasks: Vec<Task> = rows.collect::<rusqlite::Result<_>>()?;
        self.add_waiting(&mut tasks)?;
        let column = |t: &Task| self.statuses().iter().position(|s| *s == t.status).unwrap_or(usize::MAX);
        tasks.sort_by_key(column);
        let mut hidden = [0; 2];
        for (hidden, finished) in hidden.iter_mut().zip(FINISHED) {
            if let Some(keep) = keep_done
                && status.is_none_or(|s| s == finished)
                && (closed || finished == DONE)
            {
                let all: i64 = match project_id {
                    Some(id) => self.conn.query_row(Self::DONE_IN_PROJECT, params![finished, id], |r| r.get(0))?,
                    None => self.conn.query_row(Self::DONE_COUNT, [finished], |r| r.get(0))?,
                };
                *hidden = usize::try_from(all).unwrap_or(0).saturating_sub(keep);
            }
        }
        Ok((tasks, hidden))
    }

    // SQLite's LIKE ignores case only for ASCII. Registered per query, not in open, because
    // every operation opens a connection and only filters need this.
    fn add_has_word(&self) -> Result<()> {
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        self.conn.create_scalar_function("has_word", 2, flags, |c| {
            Ok(c.get_raw(0).as_str()?.to_lowercase().contains(c.get_raw(1).as_str()?))
        })?;
        Ok(())
    }

    /// The tasks agents have escalated to the user, as id, project and title, for the board's
    /// push notifications.
    pub fn escalated(&self) -> Result<Vec<(i64, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, p.slug, t.title FROM tasks t JOIN projects p ON p.id = t.project_id
             WHERE t.escalated ORDER BY t.id",
        )?;
        Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn search(&self, query: &str, limit: Option<usize>) -> Result<Vec<Task>> {
        self.search_seeing(query, limit, &[])
    }

    /// Finds nothing through a property Settings hides from agents.
    pub fn search_for_agent(&self, query: &str) -> Result<Vec<Task>> {
        self.search_seeing(query, None, &self.hidden_properties()?)
    }

    fn search_seeing(&self, query: &str, limit: Option<usize>, hidden: &[String]) -> Result<Vec<Task>> {
        self.add_has_word()?;
        let filter = Filter::new(query, 2, hidden);
        // SQLite reads a negative LIMIT as no limit.
        let limit = limit.map_or(-1, |n| n as i64);
        let sql = format!(
            "{} WHERE 1{} ORDER BY t.status = ?1 OR t.status = 'closed', t.updated_at DESC, t.id DESC LIMIT {limit}",
            Self::TASK_SELECT,
            filter.sql
        );
        let mut values: Vec<String> = vec![DONE.to_string()];
        values.extend(filter.values);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values.iter()), Self::task_row)?;
        let mut tasks: Vec<Task> = rows.collect::<rusqlite::Result<_>>()?;
        self.add_waiting(&mut tasks)?;
        Ok(tasks)
    }

    pub fn get_task(&self, id: i64) -> Result<Task> {
        let sql = format!("{} WHERE t.id = ?1", Self::TASK_SELECT);
        let mut task = self
            .conn
            .prepare_cached(&sql)?
            .query_row([id], Self::task_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no task #{id}")))?;
        task.waiting_on = self
            .task_links(id, false)?
            .into_iter()
            .filter(|t| !FINISHED.contains(&t.status.as_str()))
            .map(|t| t.id)
            .collect();
        Ok(task)
    }

    pub fn find_task(&self, key: &str) -> Result<Task> {
        let (slug, id) = parse_task_key(key)?;
        let task = self.get_task(id)?;
        if let Some(slug) = slug
            && slug != task.project
        {
            return Err(Error::NotFound(format!("no task {key} (#{id} is {})", task.key())));
        }
        Ok(task)
    }

    pub fn check_status(&self, status: &str) -> Result<()> {
        if self.statuses().iter().any(|s| s == status) {
            Ok(())
        } else {
            Err(Error::Invalid(format!("unknown status {status:?}; use one of: {}", self.statuses().join(", "))))
        }
    }

    fn end_of_column(c: &Connection, status: &str, except: i64) -> Result<f64> {
        let max: Option<f64> = c.query_row(
            "SELECT max(position) FROM tasks WHERE status = ?1 AND id <> ?2",
            params![status, except],
            |r| r.get(0),
        )?;
        Ok(max.map_or(1.0, |m| m.floor() + 1.0))
    }

    #[cfg(test)]
    pub fn create_task(&self, project: i64, title: &str, description: &str) -> Result<Task> {
        self.create_task_in(project, title, TaskPatch { description: Some(description.into()), ..Default::default() })
    }

    // One write, or an agent could take a task before it's human, or before it waits.
    // Uses description, status, tags, human, priority, waits_on.
    pub fn create_task_in(&self, project_id: i64, title: &str, patch: TaskPatch) -> Result<Task> {
        let title = clean_title(title)?;
        let status = patch.status.as_deref().unwrap_or(STATUSES[0]);
        self.check_status(status)?;
        let description = patch.description.as_deref().unwrap_or("").trim();
        let tags = clean_tags(patch.tags.as_deref().unwrap_or("")).join(",");
        let priority = patch.priority.as_deref().map(clean_priority).transpose()?.flatten();
        let id = self.write(|c| {
            let position = Self::end_of_column(c, status, 0)?;
            c.execute(
                "INSERT INTO tasks (project_id, title, description, status, position, tags, human, priority) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![project_id, title, description, status, position, tags, patch.human.unwrap_or(false), priority],
            )?;
            let id = c.last_insert_rowid();
            if let Some(keys) = &patch.waits_on {
                // Part of task.created.
                self.set_waits(c, id, keys)?;
            }
            Ok(id)
        })?;
        self.get_task(id)
    }

    /// Replaces what a task waits on. Part of the task's write, so a refused list changes nothing.
    /// Whether it changed anything.
    fn set_waits(&self, c: &Connection, id: i64, keys: &str) -> Result<bool> {
        let mut ids = Vec::new();
        for key in keys.split(',').map(str::trim).filter(|k| !k.is_empty()) {
            ids.push(self.find_task(key)?.id);
        }
        ids.sort_unstable();
        ids.dedup();
        if ids.iter().copied().eq(self.task_links(id, false)?.iter().map(|t| t.id)) {
            return Ok(false);
        }
        c.execute("DELETE FROM task_waits WHERE task_id = ?1", [id])?;
        for other in ids {
            let loops: bool = c.query_row(
                "WITH RECURSIVE chain(id) AS (
                     SELECT ?1 UNION SELECT w.waits_on_id FROM task_waits w JOIN chain ON w.task_id = chain.id
                 ) SELECT EXISTS (SELECT 1 FROM chain WHERE id = ?2)",
                [other, id],
                |r| r.get(0),
            )?;
            if loops {
                return Err(Error::Invalid(format!("#{id} can't wait on #{other}: that would make a loop")));
            }
            c.execute("INSERT INTO task_waits (task_id, waits_on_id) VALUES (?1, ?2)", [id, other])?;
        }
        c.execute(&format!("UPDATE tasks SET updated_at = {NOW} WHERE id = ?1"), [id])?;
        Ok(true)
    }

    /// What a task waits on, done or not, or with `blocks`, the tasks waiting on it.
    pub fn task_links(&self, id: i64, blocks: bool) -> Result<Vec<TaskLink>> {
        let (this, other) = if blocks { ("waits_on_id", "task_id") } else { ("task_id", "waits_on_id") };
        let sql = format!(
            "SELECT t.id, p.slug, t.title, t.status FROM task_waits w JOIN tasks t ON t.id = w.{other}
             JOIN projects p ON p.id = t.project_id WHERE w.{this} = ?1 ORDER BY t.id"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([id], |r| {
            Ok(TaskLink { id: r.get(0)?, project: r.get(1)?, title: r.get(2)?, status: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_task(&self, id: i64, patch: TaskPatch) -> Result<Task> {
        self.update_task_with_comment(id, patch, None)
    }

    /// The edit and the comment, if any, are one write: both are saved or neither, and a refused
    /// comment or edit changes nothing, not even the change counter.
    pub fn update_task_with_comment(&self, id: i64, patch: TaskPatch, comment: Option<NewComment<'_>>) -> Result<Task> {
        let edit = self.check_edit(&patch)?;
        let comment = comment.as_ref().map(check_handoff).transpose()?;
        self.write(|c| {
            self.apply_edit(c, id, &edit)?;
            if let Some(comment) = &comment {
                Self::insert_comment(c, id, comment.author, comment.body)?;
            }
            Ok(())
        })?;
        self.get_task(id)
    }

    /// Refuses what is wrong with a patch before a write begins, so nothing waits on the lock for it.
    fn check_edit<'a>(&self, patch: &'a TaskPatch) -> Result<Edit<'a>> {
        let title = patch.title.as_deref().map(clean_title).transpose()?;
        let url = patch.url.as_deref().map(clean_url).transpose()?;
        if let Some(s) = &patch.status {
            self.check_status(s)?;
        }
        let tags = patch.tags.as_deref().map(|t| clean_tags(t).join(","));
        let priority = patch.priority.as_deref().map(clean_priority).transpose()?;
        Ok(Edit { patch, title, url, tags, priority })
    }

    /// Runs in the caller's write, on its connection `c`: a later failure there undoes it.
    fn apply_edit(&self, c: &Connection, id: i64, edit: &Edit) -> Result<()> {
        let patch = edit.patch;
        let current = self.get_task(id)?;
        let before: i64 = c.query_row("SELECT coalesce(max(id), 0) FROM events", [], |r| r.get(0))?;
        // Only what the patch changes is written, and only then is the task newer.
        let status = patch.status.as_deref().filter(|s| *s != current.status);
        let position = status.map(|s| Self::end_of_column(c, s, id)).transpose()?;
        // A move ends an escalation, unless the same edit escalates again.
        let escalated = patch.escalated.or(status.map(|_| false));
        let taken_by = patch.taken_by.as_deref().map(str::trim).filter(|name| !name.is_empty());
        // One statement, so one edit is one event: task.moved when the status changes too.
        c.execute(
            &format!(
                "UPDATE tasks SET title = coalesce(?1, title), project_id = coalesce(?2, project_id),
                   human = coalesce(?3, human), tags = coalesce(?4, tags),
                   description = coalesce(?5, description), url = coalesce(?7, url),
                   status = coalesce(?8, status), position = coalesce(?9, position),
                   escalated = coalesce(?10, escalated), priority = iif(?11, ?12, priority),
                   taken_by = coalesce(?13, taken_by), updated_at = {NOW}
                 WHERE id = ?6 AND (coalesce(?1, title), coalesce(?2, project_id), coalesce(?3, human),
                   coalesce(?4, tags), coalesce(?5, description), coalesce(?7, url), coalesce(?8, status),
                   coalesce(?10, escalated), iif(?11, ?12, priority), coalesce(?13, taken_by))
                   -- IS NOT, as a priority or taken_by can be NULL, which <> can't tell apart.
                   IS NOT (title, project_id, human, tags, description, url, status, escalated, priority, taken_by)"
            ),
            params![
                edit.title,
                patch.project_id,
                patch.human,
                edit.tags,
                patch.description.as_deref().map(str::trim),
                id,
                edit.url,
                status,
                position,
                escalated,
                edit.priority.is_some(),
                edit.priority.flatten(),
                taken_by
            ],
        )?;
        // The events trigger doesn't watch escalated: one that changes in place is written here.
        let escalation = status.is_none() && escalated.is_some_and(|e| e != current.escalated);
        let waits = match &patch.waits_on {
            Some(keys) => self.set_waits(c, id, keys)?,
            None => false,
        };
        if escalation || waits {
            // One event per edit: only when the rest of the patch wrote none.
            c.execute(
                "INSERT INTO events (kind, task_id, project_id, project, status_to)
                 SELECT 'task.updated', t.id, t.project_id, p.slug, t.status FROM tasks t
                 JOIN projects p ON p.id = t.project_id
                 WHERE t.id = ?1 AND NOT EXISTS (SELECT 1 FROM events WHERE id > ?2 AND task_id = ?1)",
                [id, before],
            )?;
        }
        Ok(())
    }

    /// In one write: all or nothing, and about 60 times faster than one write per task. Tags are
    /// added and removed, not replaced, so each task keeps its others.
    pub fn update_tasks(&self, ids: &[i64], status: Option<&str>, add_tags: &str, remove_tags: &str) -> Result<()> {
        if let Some(s) = status {
            self.check_status(s)?;
        }
        let (add, remove) = (clean_tags(add_tags), clean_tags(remove_tags));
        self.write(|c| {
            for &id in ids {
                let task = self.get_task(id)?;
                let mut tags = task.tags.clone();
                tags.retain(|t| !remove.contains(t));
                for tag in &add {
                    if !tags.contains(tag) {
                        tags.push(tag.clone());
                    }
                }
                let moved = status.filter(|s| *s != task.status);
                if tags == task.tags && moved.is_none() {
                    continue;
                }
                let position = moved.map(|s| Self::end_of_column(c, s, id)).transpose()?;
                // One statement per task, so one event per task.
                c.execute(
                    &format!(
                        "UPDATE tasks SET tags = ?1, status = coalesce(?2, status), position = coalesce(?3, position),
                           escalated = escalated AND ?2 IS NULL, updated_at = {NOW} WHERE id = ?4"
                    ),
                    params![tags.join(","), moved, position, id],
                )?;
            }
            Ok(())
        })
    }

    pub fn move_task(&self, id: i64, status: &str, before: Option<i64>) -> Result<Task> {
        self.check_status(status)?;
        self.write(|c| self.place(c, id, status, before))?;
        self.get_task(id)
    }

    /// In one write, so nobody sees the group half moved. They keep the order of `ids`.
    pub fn move_tasks(&self, ids: &[i64], status: &str, before: Option<i64>) -> Result<()> {
        self.check_status(status)?;
        let before = before.filter(|b| !ids.contains(b));
        self.write(|c| ids.iter().try_for_each(|&id| self.place(c, id, status, before)))
    }

    fn place(&self, c: &Connection, id: i64, status: &str, before: Option<i64>) -> Result<()> {
        let current = self.get_task(id)?;
        let before = before.filter(|b| *b != id);
        let anchor: Option<(i64, f64)> = match before {
            Some(b) => c
                .query_row("SELECT position FROM tasks WHERE id = ?1 AND status = ?2", params![b, status], |r| r.get(0))
                .optional()?
                .map(|p| (b, p)),
            None => None,
        };
        let position = match anchor {
            None => Self::end_of_column(c, status, id)?,
            Some((before, mut next)) => {
                let prev_of = |next: f64| -> Result<Option<f64>> {
                    Ok(c.query_row(
                        "SELECT max(position) FROM tasks WHERE status = ?1 AND position < ?2 AND id <> ?3",
                        params![status, next, id],
                        |r| r.get(0),
                    )?)
                };
                let mut prev = prev_of(next)?;
                if prev.is_some_and(|p| next - p < 1e-9) {
                    // Out of float room between two neighbours.
                    Self::renumber(c, status)?;
                    next = c.query_row("SELECT position FROM tasks WHERE id = ?1", [before], |r| r.get(0))?;
                    prev = prev_of(next)?;
                }
                match prev {
                    Some(p) => (p + next) / 2.0,
                    None => next - 1.0,
                }
            }
        };
        // Another column makes the task newer and ends its escalation; a new place in the same one doesn't.
        let touched =
            if current.status != status { format!(", escalated = 0, updated_at = {NOW}") } else { String::new() };
        c.execute(
            &format!("UPDATE tasks SET status = ?1, position = ?2{touched} WHERE id = ?3"),
            params![status, position, id],
        )?;
        Ok(())
    }

    fn renumber(c: &Connection, status: &str) -> Result<()> {
        let ids: Vec<i64> = c
            .prepare("SELECT id FROM tasks WHERE status = ?1 ORDER BY position")?
            .query_map([status], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut update = c.prepare("UPDATE tasks SET position = ?1 WHERE id = ?2")?;
        for (i, id) in ids.iter().enumerate() {
            update.execute(params![(i + 1) as f64, id])?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn next_task(&self, project_id: Option<i64>) -> Result<Option<Task>> {
        self.next_task_matching(project_id, "", None)
    }

    /// The todo tasks for agents that match `query`, from FROM on, with its values. `hidden` is
    /// what Settings turns off, which agents can't filter through.
    fn agents_todo(&self, project_id: Option<i64>, query: &str, hidden: &[String]) -> Result<(String, Vec<Value>)> {
        let filter = if query.trim().is_empty() {
            Filter::default()
        } else {
            self.add_has_word()?;
            Filter::new(query, 3, hidden)
        };
        let sql = format!(
            "FROM tasks t JOIN projects p ON p.id = t.project_id
             WHERE t.status = ?1 AND t.human = 0 AND (?2 IS NULL OR t.project_id = ?2){}",
            filter.sql
        );
        let mut values: Vec<Value> = vec![STATUSES[0].to_string().into(), project_id.into()];
        values.extend(filter.values.into_iter().map(Value::from));
        Ok((sql, values))
    }

    /// How many tasks `next_task` skips because they wait on others.
    pub fn waiting_in_todo(&self, project_id: Option<i64>, query: &str) -> Result<i64> {
        let (todo, values) = self.agents_todo(project_id, query, &self.hidden_properties()?)?;
        let sql = format!("SELECT count(*) {todo} AND {WAITING}");
        Ok(self.conn.query_row(&sql, rusqlite::params_from_iter(values), |r| r.get(0))?)
    }

    /// Higher priorities first, then the top of the column. With priority hidden in Settings, only
    /// the column, as agents can't see it then.
    /// `taken_by` records who took it, like an agent's client name.
    pub fn next_task_matching(
        &self,
        project_id: Option<i64>,
        query: &str,
        taken_by: Option<&str>,
    ) -> Result<Option<Task>> {
        let taken_by = taken_by.map(str::trim).filter(|n| !n.is_empty());
        let hidden = self.hidden_properties()?;
        let (todo, values) = self.agents_todo(project_id, query, &hidden)?;
        let first = if hidden.iter().any(|p| p == "priority") { "" } else { BY_PRIORITY };
        let to = STATUSES[1];
        let id = self.write(|c| {
            let sql = format!("SELECT t.id {todo} AND NOT {WAITING} ORDER BY {first}t.position LIMIT 1");
            let id: Option<i64> = c.query_row(&sql, rusqlite::params_from_iter(values), |r| r.get(0)).optional()?;
            if let Some(id) = id {
                let position = Self::end_of_column(c, to, id)?;
                c.execute(
                    &format!(
                        "UPDATE tasks SET status = ?1, position = ?2, escalated = 0, taken_by = ?4, updated_at = {NOW}
                         WHERE id = ?3"
                    ),
                    params![to, position, id, taken_by],
                )?;
            }
            Ok(id)
        })?;
        id.map(|id| self.get_task(id)).transpose()
    }

    pub fn delete_task(&self, id: i64) -> Result<Task> {
        let task = self.get_task(id)?;
        self.conn.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        Ok(task)
    }

    pub fn delete_tasks(&self, ids: &[i64]) -> Result<()> {
        self.write(|c| {
            for id in ids {
                c.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
            }
            Ok(())
        })
    }

    pub fn list_comments(&self, task_id: i64) -> Result<Vec<Comment>> {
        let mut stmt = self.conn.prepare_cached(&format!("{} WHERE task_id = ?1 ORDER BY id", Self::COMMENT_SELECT))?;
        let rows = stmt.query_map([task_id], Self::comment_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    const COMMENT_SELECT: &str = "SELECT id, task_id, author, body, created_at FROM comments";

    fn comment_row(r: &Row) -> rusqlite::Result<Comment> {
        Ok(Comment { id: r.get(0)?, task_id: r.get(1)?, author: r.get(2)?, body: r.get(3)?, created_at: r.get(4)? })
    }

    pub fn add_comment(&self, task_id: i64, author: &str, body: &str, images: &[String]) -> Result<Comment> {
        let body = body.trim();
        if body.is_empty() && images.is_empty() {
            return Err(Error::Invalid("comment body is empty".into()));
        }
        images.iter().try_for_each(|f| check_image(f))?;
        let author = clean_author(author);
        self.get_task(task_id)?;
        // In blob mode the bytes move into the database with the rows below;
        // reading them first keeps a missing file from starting the write.
        let blobs: Vec<Option<Vec<u8>>> = images.iter().map(|file| self.blob_data(file)).collect::<Result<_>>()?;
        let id = self.write(|c| {
            let id = Self::insert_comment(c, task_id, author, body)?;
            for (file, data) in images.iter().zip(&blobs) {
                Self::insert_image(c, task_id, Some(id), file, data.as_deref())?;
            }
            Ok(id)
        })?;
        for file in images {
            self.remove_staged(file);
        }
        self.get_comment(id)
    }

    /// Runs in the caller's write, on its connection `c`. `author` and `body` are already clean.
    fn insert_comment(c: &Connection, task_id: i64, author: &str, body: &str) -> Result<i64> {
        let sql = "INSERT INTO comments (task_id, author, body) VALUES (?1, ?2, ?3)";
        c.execute(sql, params![task_id, author, body])?;
        Ok(c.last_insert_rowid())
    }

    fn get_comment(&self, id: i64) -> Result<Comment> {
        self.conn
            .query_row(&format!("{} WHERE id = ?1", Self::COMMENT_SELECT), [id], Self::comment_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no comment {id}")))
    }

    pub fn delete_comment(&self, id: i64) -> Result<Comment> {
        let comment = self.get_comment(id)?;
        self.conn.execute("DELETE FROM comments WHERE id = ?1", [id])?;
        Ok(comment)
    }

    /// The bytes to store with a newly attached image: the staged file's bytes in blob
    /// mode, and nothing in file mode. A name whose bytes are already in the database
    /// (the staged file was moved there by an earlier attach) also gives nothing:
    /// serving finds the blob by name, so the new row needs no second copy.
    fn blob_data(&self, file: &str) -> Result<Option<Vec<u8>>> {
        if !self.blob_images {
            return Ok(None);
        }
        match std::fs::read(self.images_dir.join(file)) {
            Ok(bytes) => Ok(Some(bytes)),
            // No staged file: an earlier attach may already have moved these bytes into
            // the database under this name, and serving finds them there. When neither
            // exists the name was never saved, so refusing here beats writing a row
            // that points at missing bytes and only fails later, as a 404.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.image_blob(file)?.is_none() => {
                Err(Error::Invalid(format!("no saved image {file:?}")))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Invalid(format!("cannot read the saved image {file:?}: {e}"))),
        }
    }

    /// The bytes stored in the database for an image file name, if it has any.
    pub fn image_blob(&self, file: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row("SELECT data FROM images WHERE file = ?1 AND data IS NOT NULL LIMIT 1", [file], |r| {
                r.get::<_, Vec<u8>>(0)
            })
            .optional()?)
    }

    /// One images row, with its bytes in blob mode and without them in file mode.
    /// Blob mode stores a copy per row; file mode stores each image once, named by its hash.
    fn insert_image(
        c: &Connection,
        task_id: i64,
        comment_id: Option<i64>,
        file: &str,
        data: Option<&[u8]>,
    ) -> Result<i64> {
        match data {
            Some(bytes) => {
                c.execute(
                    "INSERT INTO images (task_id, comment_id, file, data) VALUES (?1, ?2, ?3, ?4)",
                    params![task_id, comment_id, file, bytes],
                )?;
            }
            None => {
                c.execute(
                    "INSERT INTO images (task_id, comment_id, file) VALUES (?1, ?2, ?3)",
                    params![task_id, comment_id, file],
                )?;
            }
        }
        Ok(c.last_insert_rowid())
    }

    /// Drops the staged file after its bytes moved into the database, unless a
    /// file-backed row still names it.
    fn remove_staged(&self, file: &str) {
        if !self.blob_images {
            return;
        }
        let by_file: i64 = self
            .conn
            .query_row("SELECT count(*) FROM images WHERE file = ?1 AND data IS NULL", [file], |r| r.get(0))
            .unwrap_or(0);
        if by_file == 0 {
            let _ = std::fs::remove_file(self.images_dir.join(file));
        }
    }

    pub fn add_image(&self, task_id: i64, file: &str) -> Result<Image> {
        check_image(file)?;
        self.get_task(task_id)?;
        let data = self.blob_data(file)?;
        let id = Self::insert_image(&self.conn, task_id, None, file, data.as_deref())?;
        self.remove_staged(file);
        Ok(Image { id, task_id, comment_id: None, file: file.into() })
    }

    pub fn list_images(&self, task_id: i64) -> Result<Vec<Image>> {
        let mut stmt = self.conn.prepare_cached(&format!("{} WHERE task_id = ?1 ORDER BY id", Self::IMAGE_SELECT))?;
        let rows = stmt.query_map([task_id], Self::image_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    const IMAGE_SELECT: &str = "SELECT id, task_id, comment_id, file FROM images";

    fn image_row(r: &Row) -> rusqlite::Result<Image> {
        Ok(Image { id: r.get(0)?, task_id: r.get(1)?, comment_id: r.get(2)?, file: r.get(3)? })
    }

    pub fn delete_image(&self, id: i64) -> Result<Image> {
        let image = self
            .conn
            .query_row(&format!("{} WHERE id = ?1", Self::IMAGE_SELECT), [id], Self::image_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no image {id}")))?;
        self.conn.execute("DELETE FROM images WHERE id = ?1", [id])?;
        Ok(image)
    }

    pub fn image_files(&self, of: ImagesOf) -> Result<Vec<String>> {
        let (sql, id) = match of {
            ImagesOf::Tasks(ids) => {
                let mut files = Vec::new();
                for id in ids {
                    files.extend(self.image_files(ImagesOf::Task(id))?);
                }
                return Ok(files);
            }
            ImagesOf::Image(id) => ("SELECT file FROM images WHERE id = ?1", id),
            ImagesOf::Comment(id) => ("SELECT DISTINCT file FROM images WHERE comment_id = ?1", id),
            ImagesOf::Task(id) => ("SELECT DISTINCT file FROM images WHERE task_id = ?1", id),
            ImagesOf::Project(id) => {
                ("SELECT DISTINCT i.file FROM images i JOIN tasks t ON t.id = i.task_id WHERE t.project_id = ?1", id)
            }
        };
        let mut stmt = self.conn.prepare_cached(sql)?;
        let rows = stmt.query_map([id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn unused_images(&self, files: Vec<String>) -> Result<Vec<String>> {
        let mut used = self.conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM images WHERE file = ?1)")?;
        let mut unused = Vec::new();
        for file in files {
            if !used.query_row([&file], |r| r.get::<_, bool>(0))? {
                unused.push(file);
            }
        }
        Ok(unused)
    }
}

pub enum ImagesOf {
    Image(i64),
    Comment(i64),
    Task(i64),
    Tasks(Vec<i64>),
    Project(i64),
}

pub const IMAGE_TYPES: [(&str, &str); 4] =
    [("png", "image/png"), ("jpg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp")];

/// The largest image Kanzo takes, in bytes.
/// Default for `image_limit` in config.toml, in MiB.
pub const DEFAULT_IMAGE_LIMIT_MB: u64 = 25;

/// The extension of an image, read from its first bytes: agents name images by path, so the
/// extension alone would let a renamed file in. None if it isn't a PNG, JPEG, GIF or WebP.
pub fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    let webp = bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP";
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if webp {
        Some("webp")
    } else {
        None
    }
}

pub fn tasks(n: i64) -> &'static str {
    if n == 1 { "task" } else { "tasks" }
}

pub fn valid_image_file(file: &str) -> bool {
    match file.split_once('.') {
        Some((hash, ext)) => {
            hash.len() == 16
                && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && IMAGE_TYPES.iter().any(|(e, _)| *e == ext)
        }
        None => false,
    }
}

fn check_image(file: &str) -> Result<()> {
    if valid_image_file(file) { Ok(()) } else { Err(Error::Invalid(format!("{file:?} is not an image Kanzo saved"))) }
}

fn valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

pub fn short_time(ts: &str) -> String {
    match (ts.get(..10), ts.get(11..16)) {
        (Some(d), Some(t)) => format!("{d} {t} UTC"),
        _ => ts.to_string(),
    }
}

const COMMENT_COUNT: &str = "(SELECT count(*) FROM comments WHERE task_id = t.id)";
const IMAGE_COUNT: &str = "(SELECT count(*) FROM images WHERE task_id = t.id)";
/// Computed, never stored: reopening a task blocks what waits on it again, with nothing to keep in step.
const WAITING: &str = "EXISTS (SELECT 1 FROM task_waits w JOIN tasks b ON b.id = w.waits_on_id
    WHERE w.task_id = t.id AND b.status <> 'done' AND b.status <> 'closed')";
const QUALIFIERS: [&str; 16] = [
    "tag",
    "status",
    "project",
    "title",
    "description",
    "url",
    "comment",
    "id",
    "comments",
    "images",
    "created",
    "updated",
    "priority",
    "is",
    "has",
    "no",
];

/// A query as SQL to add to a WHERE clause: every part must match. A part is a word,
/// `"some words"`, or a qualifier from the README's table, which `-` negates. Anything that
/// isn't a complete qualifier, like `http://x` or `created:soon`, is a word.
#[derive(Default)]
struct Filter {
    sql: String,
    values: Vec<String>,
    first: usize,
}

impl Filter {
    fn new(query: &str, first: usize, hidden: &[String]) -> Self {
        let mut filter = Self { first, ..Default::default() };
        for (part, quoted) in query_parts(query).into_iter().take(10) {
            let part = part.to_lowercase();
            let qualifier = if quoted { None } else { filter.qualifier(&part, hidden) };
            let clause = qualifier.unwrap_or_else(|| filter.word(&part, hidden));
            if !clause.is_empty() {
                filter.sql.push_str(&format!(" AND {clause}"));
            }
        }
        filter
    }

    fn bind(&mut self, value: &str) -> String {
        self.values.push(value.to_string());
        format!("?{}", self.first + self.values.len() - 1)
    }

    fn word(&mut self, word: &str, hidden: &[String]) -> String {
        let seen = |property: &str| !hidden.iter().any(|h| h == property);
        let n = self.bind(word);
        let mut text = String::from("p.slug || '#' || t.id || ' ' || t.title");
        if seen("description") {
            text.push_str(" || ' ' || t.description");
        }
        if seen("tags") {
            text.push_str(" || ' ' || t.tags");
        }
        let mut sql = format!("has_word({text}, {n})");
        if seen("comments") {
            sql.push_str(&format!(" OR t.id IN (SELECT task_id FROM comments WHERE has_word(body, {n}))"));
        }
        format!("({sql})")
    }

    /// `None` when `part` is a plain word. Empty while its value is still being typed.
    fn qualifier(&mut self, part: &str, hidden: &[String]) -> Option<String> {
        let (negated, part) = part.strip_prefix('-').map_or((false, part), |rest| (true, rest));
        let (name, value) = part.split_once(':')?;
        let property = match name {
            "tag" => "tags",
            "comment" => "comments",
            "is" | "has" | "no" => value,
            other => other,
        };
        if hidden.iter().any(|h| h == property) {
            return None;
        }
        if value.is_empty() && QUALIFIERS.contains(&name) {
            return Some(String::new());
        }
        let sql = match (name, value) {
            ("tag", tag) => format!("has_word(',' || t.tags || ',', {})", self.bind(&format!(",{tag},"))),
            ("status", status) => format!("t.status = {}", self.bind(status)),
            ("project", slug) => format!("p.slug = {}", self.bind(slug)),
            ("title", word) => format!("has_word(t.title, {})", self.bind(word)),
            ("description", word) => format!("has_word(t.description, {})", self.bind(word)),
            ("url", word) => format!("has_word(t.url, {})", self.bind(word)),
            ("comment", word) => {
                format!("t.id IN (SELECT task_id FROM comments WHERE has_word(body, {}))", self.bind(word))
            }
            ("id", range) => range_sql("t.id", range, number)?,
            ("comments", range) => range_sql(COMMENT_COUNT, range, number)?,
            ("images", range) => range_sql(IMAGE_COUNT, range, number)?,
            ("created", range) => range_sql("substr(t.created_at, 1, 10)", range, date)?,
            ("updated", range) => range_sql("substr(t.updated_at, 1, 10)", range, date)?,
            // Never NULL, so a task without one matches -priority:P0.
            ("priority", range) => {
                let level = |text: &str| priority_level(text).map(|n| n.to_string());
                format!("coalesce({}, 0)", range_sql("t.priority", range, level)?)
            }
            ("is", "human") => "t.human".to_string(),
            ("is", "waiting") => WAITING.to_string(),
            ("is", "escalated") => "t.escalated".to_string(),
            ("has" | "no", "description") => "t.description <> ''".to_string(),
            ("has" | "no", "tags") => "t.tags <> ''".to_string(),
            ("has" | "no", "url") => "t.url <> ''".to_string(),
            ("has" | "no", "priority") => "t.priority IS NOT NULL".to_string(),
            ("has" | "no", "comments") => format!("{COMMENT_COUNT} > 0"),
            ("has" | "no", "images") => format!("{IMAGE_COUNT} > 0"),
            _ => return None,
        };
        Some(if negated != (name == "no") { format!("NOT ({sql})") } else { sql })
    }
}

/// Splits on spaces outside double quotes, and drops the quotes: `tag:"needs review"` is one
/// part. True when the part starts with a quote, which makes it a word whatever it says.
fn query_parts(query: &str) -> Vec<(String, bool)> {
    let mut parts = Vec::new();
    let (mut part, mut quoted, mut starts_quoted) = (String::new(), false, false);
    for c in query.chars() {
        match c {
            '"' => {
                starts_quoted |= part.is_empty() && !quoted;
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !part.is_empty() {
                    parts.push((std::mem::take(&mut part), starts_quoted));
                }
                starts_quoted = false;
            }
            c => part.push(c),
        }
    }
    if !part.is_empty() {
        parts.push((part, starts_quoted));
    }
    parts
}

/// `5`, `>5`, `>=5`, `<5`, `<=5` or `5..9`. `side` only lets through what's safe in SQL.
fn range_sql(column: &str, range: &str, side: fn(&str) -> Option<String>) -> Option<String> {
    if let Some((from, to)) = range.split_once("..") {
        return Some(format!("{column} BETWEEN {} AND {}", side(from)?, side(to)?));
    }
    for op in [">=", "<=", ">", "<"] {
        if let Some(rest) = range.strip_prefix(op) {
            return Some(format!("{column} {op} {}", side(rest)?));
        }
    }
    Some(format!("{column} = {}", side(range)?))
}

fn number(text: &str) -> Option<String> {
    text.parse::<i64>().ok().map(|n| n.to_string())
}

fn date(text: &str) -> Option<String> {
    let dashes = |i: usize, b: u8| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() };
    (text.len() == 10 && text.bytes().enumerate().all(|(i, b)| dashes(i, b))).then(|| format!("'{text}'"))
}

fn clean_tags(input: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in input.split(',') {
        let tag = squash(tag).to_lowercase();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// Any site will do, but only http and https: the board makes it a link people click.
fn clean_url(input: &str) -> Result<String> {
    let url = input.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    let host = url
        .split_once("://")
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next());
    if host.is_none_or(str::is_empty) || url.chars().any(char::is_whitespace) {
        return Err(Error::Invalid(format!("URL {url:?} should start with http:// or https://")));
    }
    Ok(url.to_string())
}

fn clean_repo(repo: &str) -> Result<String> {
    repo_from_url(repo).ok_or_else(|| Error::Invalid(format!("repo {:?} should look like owner/repo", repo.trim())))
}

fn squash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn clean_title(title: &str) -> Result<String> {
    let title = squash(title);
    if title.is_empty() {
        return Err(Error::Invalid("task title is empty".into()));
    }
    Ok(title)
}

fn clean_author(author: &str) -> &str {
    match author.trim() {
        "" => "me",
        a => a,
    }
}

/// An explicitly passed handoff comment must have something in it and fit `HANDOFF_MAX` bytes.
fn check_handoff<'a>(comment: &NewComment<'a>) -> Result<NewComment<'a>> {
    let body = comment.body.trim();
    if body.is_empty() {
        return Err(Error::Invalid("comment is empty".into()));
    }
    if body.len() > HANDOFF_MAX {
        let (size, most) = (body.len(), HANDOFF_MAX);
        return Err(Error::Invalid(format!("comment is {size} bytes; the most is {most} (16 KiB)")));
    }
    Ok(NewComment { author: clean_author(comment.author), body })
}

/// A patch with its text cleaned and its status checked.
struct Edit<'a> {
    patch: &'a TaskPatch,
    title: Option<String>,
    url: Option<String>,
    tags: Option<String>,
    /// Some(None) clears it.
    priority: Option<Option<i64>>,
}

/// A priority as typed, in a task or a query: `P1`, `p1` or `1` is 1.
fn priority_level(text: &str) -> Option<i64> {
    match text.strip_prefix(['P', 'p']).unwrap_or(text) {
        "0" => Some(0),
        "1" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        _ => None,
    }
}

/// A task's priority, P0 to P3; empty is none.
fn clean_priority(input: &str) -> Result<Option<i64>> {
    let text = input.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match priority_level(text) {
        Some(n) => Ok(Some(n)),
        None => Err(Error::Invalid(format!("unknown priority {text:?}; use one of: P0 (highest), P1, P2, P3"))),
    }
}

fn parse_task_key(key: &str) -> Result<(Option<String>, i64)> {
    let key = key.trim();
    let (slug, num) = match key.rsplit_once('#') {
        Some((s, n)) => (Some(s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()), n),
        None => (None, key),
    };
    let id = num
        .trim()
        .parse::<i64>()
        .map_err(|_| Error::Invalid(format!("{key:?} is not a task id; use a form like api#12 or 12")))?;
    Ok((slug, id))
}

pub fn repo_from_url(input: &str) -> Option<String> {
    let s = input.trim();
    let (host, path) = if let Some((_, rest)) = s.split_once("://") {
        rest.split_once('/')?
    } else {
        s.split_once(':').unwrap_or(("", s))
    };
    // A repo is its whole path, as GitLab nests them. A pasted page goes past it: on GitLab
    // after /-/, and on GitHub after owner/repo.
    let mut parts: Vec<&str> = path.split("/-/").next()?.split('/').filter(|p| !p.is_empty()).collect();
    if host.to_ascii_lowercase().ends_with("github.com") {
        parts.truncate(2);
    }
    let last = parts.last_mut()?;
    *last = last.strip_suffix(".git").unwrap_or(*last);
    let ok = |p: &str| p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    (parts.len() >= 2 && parts.iter().all(|p| ok(p))).then(|| parts.join("/").to_ascii_lowercase())
}

/// The website a repo's URL names, like https://gitlab.com, without the user or password. An
/// http(s) URL keeps its scheme and port, like http://192.168.1.5:3001, as that is where its pages
/// are; an SSH URL's port is for SSH, so its site is https on the default port. None for
/// owner/repo, and for an SSH alias from ~/.ssh/config, like github-work: it has no dot.
pub fn origin_from_url(input: &str) -> Option<String> {
    let s = input.trim();
    let (scheme, authority) = match s.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest.split('/').next()?),
        None => (String::new(), s.split_once(':')?.0),
    };
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    let ok = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'));
    if !ok {
        return None;
    }
    let host = host.to_ascii_lowercase();
    match (scheme.as_str(), port) {
        ("http" | "https", Some(p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            Some(format!("{scheme}://{host}:{p}"))
        }
        ("http", _) => Some(format!("http://{host}")),
        _ => Some(format!("https://{host}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        store.migrate().unwrap();
        (dir, store)
    }

    fn titles(tasks: &[Task]) -> Vec<&str> {
        tasks.iter().map(|t| t.title.as_str()).collect()
    }

    fn kinds(s: &Store, since: i64) -> Vec<(String, String, Option<String>, Option<String>)> {
        s.events_since(since, None, 100).unwrap().into_iter().map(|e| (e.kind, e.task, e.from, e.to)).collect()
    }

    #[test]
    fn events_report_what_changed_once() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "first", "").unwrap();
        let key = format!("api#{}", t.id);
        let todo = || Some("todo".to_string());
        assert_eq!(kinds(&s, 0), [("task.created".into(), key.clone(), None, todo())]);

        let start = s.last_event().unwrap();
        s.move_task(t.id, "doing", None).unwrap();
        s.update_task(t.id, TaskPatch { title: Some("renamed".into()), ..Default::default() }).unwrap();
        s.add_comment(t.id, "agent", "[Start] here", &[]).unwrap();
        let events = s.events_since(start, None, 100).unwrap();
        let doing = Some("doing".to_string());
        assert_eq!(
            events.iter().map(|e| (e.kind.as_str(), e.from.clone(), e.to.clone())).collect::<Vec<_>>(),
            [
                ("task.moved", todo(), doing.clone()),
                ("task.updated", None, doing.clone()),
                ("comment.added", None, doing)
            ]
        );
        assert_eq!(events[2].author.as_deref(), Some("agent"));
        assert!(events.windows(2).all(|w| w[0].id < w[1].id));

        let start = s.last_event().unwrap();
        s.move_task(t.id, "doing", None).unwrap();
        assert!(kinds(&s, start).is_empty(), "reordering in the same column is no event");

        s.delete_task(t.id).unwrap();
        assert_eq!(kinds(&s, start), [("task.deleted".into(), key, Some("doing".into()), None)]);
    }

    #[test]
    fn events_filter_by_project_and_limit() {
        let (_dir, s) = store();
        let a = s.create_project("api", "", None).unwrap();
        let b = s.create_project("web", "", None).unwrap();
        for i in 0..3 {
            s.create_task(a.id, &format!("a{i}"), "").unwrap();
            s.create_task(b.id, &format!("b{i}"), "").unwrap();
        }
        let web = s.events_since(0, Some(b.id), 100).unwrap();
        assert_eq!(web.len(), 3);
        assert!(web.iter().all(|e| e.project == "web"));
        let first_two = s.events_since(0, None, 2).unwrap();
        assert_eq!(first_two.len(), 2);
        assert_eq!(s.events_since(first_two[1].id, None, 100).unwrap().len(), 4);
        assert_eq!(s.last_event().unwrap(), s.events_since(0, None, 100).unwrap().last().unwrap().id);
    }

    #[test]
    fn editing_waits_on_is_one_update() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let blocked = s.create_task(p.id, "blocked", "").unwrap();
        let b = s.create_task(p.id, "b", "").unwrap();
        let c = s.create_task(p.id, "c", "").unwrap();
        let key = format!("api#{}", blocked.id);
        let updated = || vec![("task.updated".to_string(), key.clone(), None, Some("todo".to_string()))];

        let start = s.last_event().unwrap();
        s.update_task(blocked.id, waits(&format!("#{}", b.id))).unwrap();
        assert_eq!(kinds(&s, start), updated());

        let start = s.last_event().unwrap();
        s.update_task(blocked.id, waits(&format!("#{}, #{}", b.id, c.id))).unwrap();
        assert_eq!(kinds(&s, start), updated(), "replacing the list is still one event");

        let start = s.last_event().unwrap();
        s.update_task(blocked.id, waits(&format!("#{}, #{}", c.id, b.id))).unwrap();
        assert!(kinds(&s, start).is_empty(), "the same list is no change");

        let start = s.last_event().unwrap();
        let patch = TaskPatch { title: Some("renamed".into()), waits_on: Some(String::new()), ..Default::default() };
        s.update_task(blocked.id, patch).unwrap();
        assert_eq!(kinds(&s, start), updated(), "title and waits on together are one event");

        s.update_task(blocked.id, waits(&format!("#{}", b.id))).unwrap();
        let start = s.last_event().unwrap();
        s.delete_task(b.id).unwrap();
        let after = kinds(&s, start);
        assert_eq!(after.len(), 2);
        assert!(after.iter().any(|e| e.0 == "task.deleted" && e.1 == format!("api#{}", b.id)));
        assert!(after.contains(&updated()[0]), "losing what it waits on is an update");
    }

    #[test]
    fn a_bulk_edit_with_a_move_is_one_event_per_task() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let a = s.create_task(p.id, "a", "").unwrap();
        let b = s.create_task(p.id, "b", "").unwrap();
        let start = s.last_event().unwrap();
        s.update_tasks(&[a.id, b.id], Some("doing"), "bug", "").unwrap();
        let events = kinds(&s, start);
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.0 == "task.moved"));
        let start = s.last_event().unwrap();
        s.update_tasks(&[a.id, b.id], None, "", "bug").unwrap();
        assert!(kinds(&s, start).iter().all(|e| e.0 == "task.updated"));
        let start = s.last_event().unwrap();
        s.update_tasks(&[a.id], Some("doing"), "", "").unwrap();
        assert!(kinds(&s, start).is_empty(), "no change, no event");
    }

    #[test]
    fn deleting_a_project_reports_its_tasks_with_its_slug() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t1 = s.create_task(p.id, "one", "").unwrap();
        let t2 = s.create_task(p.id, "two", "").unwrap();
        s.update_task(t2.id, waits(&format!("#{}", t1.id))).unwrap();
        let start = s.last_event().unwrap();
        s.delete_project("api").unwrap();
        let todo = Some("todo".to_string());
        assert_eq!(
            kinds(&s, start),
            [
                ("task.deleted".into(), format!("api#{}", t1.id), todo.clone(), None),
                ("task.deleted".into(), format!("api#{}", t2.id), todo, None),
            ]
        );
    }

    #[test]
    fn only_the_last_events_kept_in_settings_are_kept() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let add = |n: i64| {
            s.conn
                .execute_batch(&format!(
                    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {n})
                     INSERT INTO events (kind, task_id, project_id, project) SELECT 'task.created', i, {}, 'api' FROM n;",
                    p.id
                ))
                .unwrap();
        };
        add(1050);
        assert_eq!(s.events_kept().unwrap(), 1000);
        assert_eq!(s.event_range().unwrap(), (51, 1050));

        // More is kept from now on, fewer at once.
        s.set_events_kept(2000).unwrap();
        add(1500);
        assert_eq!(s.event_range().unwrap(), (551, 2550));
        s.set_events_kept(300).unwrap();
        assert_eq!(s.event_range().unwrap(), (2251, 2550));
        assert_eq!(s.events_kept().unwrap(), 300);

        assert!(matches!(s.set_events_kept(99), Err(Error::Invalid(_))));
        assert!(matches!(s.set_events_kept(100_001), Err(Error::Invalid(_))));
    }

    #[test]
    fn a_reader_at_zero_starts_over_once_events_were_dropped() {
        let (_dir, s) = store();
        let start = s.events_after(None, None, 500).unwrap();
        assert_eq!(start.last, "0");
        let p = s.create_project("api", "", None).unwrap();
        s.create_task(p.id, "one", "").unwrap();
        assert_eq!(s.events_after(Some("0"), None, 500).unwrap().events.len(), 1);

        s.set_events_kept(100).unwrap();
        for i in 0..100 {
            s.create_task(p.id, &format!("t{i}"), "").unwrap();
        }
        let page = s.events_after(Some("0"), None, 500).unwrap();
        assert!(page.reset && page.events.is_empty());
        assert_ne!(page.last, "0");
    }

    #[test]
    fn migrate_is_idempotent() {
        let (_dir, s) = store();
        s.migrate().unwrap();
        let v: String =
            s.conn.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.len().to_string());
    }

    fn waits(keys: &str) -> TaskPatch {
        TaskPatch { waits_on: Some(keys.into()), ..Default::default() }
    }

    #[test]
    fn next_task_skips_a_task_until_what_it_waits_on_is_done() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let blocked = s.create_task_in(p.id, "blocked", TaskPatch { tags: Some("bug".into()), ..Default::default() });
        let blocked = blocked.unwrap();
        let blocker = s.create_task(p.id, "blocker", "").unwrap();
        let other = s.create_task(p.id, "other", "").unwrap();
        s.move_task(blocker.id, "review", None).unwrap();
        s.update_task(blocked.id, waits(&format!("#{}, api#{}", blocker.id, other.id))).unwrap();
        assert_eq!(s.get_task(blocked.id).unwrap().waiting_on, [blocker.id, other.id]);

        assert_eq!(s.next_task_matching(None, "tag:bug", None).unwrap().map(|t| t.id), None);
        assert_eq!(s.waiting_in_todo(None, "tag:bug").unwrap(), 1);
        assert_eq!(s.waiting_in_todo(None, "tag:nope").unwrap(), 0);
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), Some(other.id));
        s.move_task(other.id, "done", None).unwrap();
        assert_eq!(s.get_task(blocked.id).unwrap().waiting_on, [blocker.id]);
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), None, "review isn't done");

        s.move_task(blocker.id, "done", None).unwrap();
        assert!(s.get_task(blocked.id).unwrap().waiting_on.is_empty());
        s.move_task(blocker.id, "doing", None).unwrap();
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), None, "reopening blocks it again");
        s.move_task(blocker.id, "done", None).unwrap();
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), Some(blocked.id));
    }

    #[test]
    fn a_loop_or_a_bad_key_changes_nothing() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|t| s.create_task(p.id, t, "").unwrap().id);
        s.update_task(a, waits(&b.to_string())).unwrap();
        s.update_task(b, waits(&c.to_string())).unwrap();
        for keys in [a.to_string(), format!("{c}"), "999".to_string(), format!("nope#{a}")] {
            assert!(s.update_task(c, waits(&keys)).is_err(), "{keys}");
            assert!(s.get_task(c).unwrap().waiting_on.is_empty(), "{keys}");
        }
        assert!(s.update_task(a, waits(&format!("{c}, {a}"))).is_err());
        assert_eq!(s.get_task(a).unwrap().waiting_on, [b], "a refused list keeps the old one");

        let new = TaskPatch { waits_on: Some("999".into()), ..Default::default() };
        assert!(s.create_task_in(p.id, "bad", new).is_err());
        assert_eq!(s.list_tasks(None, None).unwrap().len(), 3, "a bad key creates no task");

        s.update_task(a, waits("")).unwrap();
        assert!(s.get_task(a).unwrap().waiting_on.is_empty());
    }

    /// All a task edit with a comment could change: the change counter, the task and its comments.
    fn state(s: &Store, id: i64) -> (i64, String, usize) {
        (s.changes().unwrap(), format!("{:?}", s.get_task(id).unwrap()), s.list_comments(id).unwrap().len())
    }

    fn handoff() -> TaskPatch {
        TaskPatch {
            status: Some("review".into()),
            escalated: Some(true),
            tags: Some("handoff".into()),
            ..Default::default()
        }
    }

    fn note(body: &str) -> Option<NewComment<'_>> {
        Some(NewComment { author: "codex", body })
    }

    #[test]
    fn a_handoff_saves_the_edit_the_escalation_and_the_comment_together() {
        let (dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap();
        let before = s.changes().unwrap();
        let start = s.last_event().unwrap();

        let after = s.update_task_with_comment(t.id, handoff(), note("  Completed: a\nRemaining: b \n")).unwrap();
        assert_eq!((after.status.as_str(), after.escalated, after.comments), ("review", true, 1));
        assert!(!after.human, "the human flag is left as it was");
        assert_eq!(after.tags, ["handoff"]);
        assert!(s.changes().unwrap() > before);
        let kinds: Vec<String> = kinds(&s, start).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, ["task.moved", "comment.added"]);

        // A new connection, as after a restart, finds all of it.
        let again = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        let task = again.get_task(t.id).unwrap();
        assert_eq!((task.status.as_str(), task.escalated), ("review", true));
        let comments = again.list_comments(t.id).unwrap();
        assert_eq!(comments.len(), 1);
        assert_eq!((comments[0].author.as_str(), comments[0].body.as_str()), ("codex", "Completed: a\nRemaining: b"));
    }

    #[test]
    fn a_comment_can_go_with_an_edit_that_changes_nothing() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap();
        let note = Some(NewComment { author: " ", body: "Still on it" });
        s.update_task_with_comment(t.id, TaskPatch::default(), note).unwrap();
        assert_eq!(s.get_task(t.id).unwrap().status, "todo");
        assert_eq!(s.list_comments(t.id).unwrap()[0].author, "me", "a blank author is `me`, as in add_comment");
    }

    #[test]
    fn a_refused_comment_changes_nothing_not_even_the_counter() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap();
        let before = state(&s, t.id);

        // 8193 characters, but 16386 bytes: the limit counts bytes.
        let wide = "é".repeat(HANDOFF_MAX / 2 + 1);
        assert!(wide.chars().count() < HANDOFF_MAX);
        let long = "x".repeat(HANDOFF_MAX + 1);
        for body in ["", " \n\t ", long.as_str(), wide.as_str()] {
            let err = s.update_task_with_comment(t.id, handoff(), note(body)).unwrap_err();
            assert!(matches!(err, Error::Invalid(_)), "{err}");
            assert_eq!(state(&s, t.id), before, "{} bytes", body.len());
        }

        // Exactly the limit fits, measured after trimming; add_comment keeps its own, no limit.
        let fits = format!("  {}\n", "é".repeat(HANDOFF_MAX / 2));
        s.update_task_with_comment(t.id, TaskPatch::default(), note(&fits)).unwrap();
        assert_eq!(s.list_comments(t.id).unwrap()[0].body.len(), HANDOFF_MAX);
        s.add_comment(t.id, "me", &long, &[]).unwrap();
    }

    #[test]
    fn a_refused_edit_changes_nothing_and_saves_no_comment() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let [a, b] = ["a", "b"].map(|t| s.create_task(p.id, t, "").unwrap().id);
        s.update_task(a, waits(&b.to_string())).unwrap();
        let before = state(&s, b);

        // The status and the escalation are written before the list of waits is refused.
        let patches = [
            TaskPatch { waits_on: Some(a.to_string()), ..handoff() },
            TaskPatch { waits_on: Some("999".into()), ..handoff() },
            TaskPatch { status: Some("nope".into()), ..handoff() },
            TaskPatch { title: Some("  ".into()), ..handoff() },
            TaskPatch { url: Some("not a link".into()), ..handoff() },
        ];
        for patch in patches {
            assert!(s.update_task_with_comment(b, patch, note("Completed: x")).is_err());
            assert_eq!(state(&s, b), before);
        }
        assert!(s.update_task_with_comment(999, handoff(), note("Completed: x")).is_err());
        assert_eq!(state(&s, b), before);
    }

    #[test]
    fn a_comment_that_cannot_be_saved_undoes_the_edit() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let [t, other] = ["t", "other"].map(|t| s.create_task(p.id, t, "").unwrap().id);
        let trigger = "CREATE TRIGGER stop BEFORE INSERT ON comments BEGIN SELECT RAISE(ABORT, 'closed'); END;";
        s.conn.execute_batch(trigger).unwrap();
        let before = state(&s, t);

        let patch = TaskPatch { waits_on: Some(other.to_string()), ..handoff() };
        let err = s.update_task_with_comment(t, patch, note("Completed: x")).unwrap_err();
        assert!(matches!(err, Error::Db(_)) && err.to_string().contains("closed"), "{err}");
        assert_eq!(state(&s, t), before, "status, escalation, tags and waits are undone with it");

        // The connection is still usable, and the same edit without a comment goes through.
        let patch = TaskPatch { waits_on: Some(other.to_string()), ..handoff() };
        let after = s.update_task(t, patch).unwrap();
        assert_eq!((after.status.as_str(), after.escalated, after.waiting_on), ("review", true, vec![other]));
    }

    #[test]
    fn an_escalation_lasts_until_the_task_moves_and_leaves_it_to_agents_after() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap().id;
        let escalated = || s.get_task(t).unwrap().escalated;

        s.update_task_with_comment(t, handoff(), note("Next step: decide")).unwrap();
        assert!(escalated());
        // Edits that leave it in review keep it, and so does a new place in the same column.
        let rename =
            TaskPatch { title: Some("Ship it now".into()), status: Some("review".into()), ..Default::default() };
        s.update_task(t, rename).unwrap();
        s.move_task(t, "review", None).unwrap();
        s.update_tasks(&[t], Some("review"), "looked", "").unwrap();
        assert!(escalated());

        // Dragged back to todo on the board, it is an agent's task again.
        s.move_task(t, "todo", None).unwrap();
        assert!(!escalated());
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), Some(t));
    }

    #[test]
    fn taking_a_task_records_who_until_it_leaves_doing() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let [a, b] = ["a", "b"].map(|t| s.create_task(p.id, t, "").unwrap().id);
        let by = |id| s.get_task(id).unwrap().taken_by;

        assert_eq!(s.next_task_matching(None, "", Some(" worker-1 ")).unwrap().map(|t| t.id), Some(a));
        assert_eq!(by(a).as_deref(), Some("worker-1"));
        assert_eq!(s.next_task_matching(None, "", None).unwrap().map(|t| t.id), Some(b));
        assert_eq!(by(b), None, "next_task without a name records none");

        let take = |name: &str| TaskPatch { taken_by: Some(name.into()), ..Default::default() };
        s.update_task(b, take("Worker-2")).unwrap();
        assert_eq!(by(b).as_deref(), Some("Worker-2"));
        s.update_task(b, take(" ")).unwrap();
        assert_eq!(by(b).as_deref(), Some("Worker-2"), "no name leaves it as it was");
    }

    #[test]
    fn every_way_a_task_leaves_doing_clears_who_took_it() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap().id;
        let to = |status: &str| TaskPatch { status: Some(status.into()), ..Default::default() };
        let take = || {
            s.update_task(t, TaskPatch { taken_by: Some("worker".into()), ..to("doing") }).unwrap();
            assert_eq!(s.get_task(t).unwrap().taken_by.as_deref(), Some("worker"));
        };
        let by = || s.get_task(t).unwrap().taken_by;

        take();
        s.update_task(t, TaskPatch { title: Some("Ship it now".into()), ..Default::default() }).unwrap();
        s.move_task(t, "doing", None).unwrap();
        assert!(by().is_some(), "edits and a new place in doing keep it");
        s.update_task(t, to("review")).unwrap();
        assert_eq!(by(), None, "update_task");
        take();
        s.move_task(t, "todo", None).unwrap();
        assert_eq!(by(), None, "a card dragged on the board");
        take();
        s.move_tasks(&[t], "review", None).unwrap();
        assert_eq!(by(), None, "a group dragged on the board");
        take();
        s.update_tasks(&[t], Some("todo"), "", "").unwrap();
        assert_eq!(by(), None, "a group moved from the selection bar");
    }

    #[test]
    fn every_way_a_task_moves_ends_its_escalation() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap().id;
        let escalated = || s.get_task(t).unwrap().escalated;
        let to = |status: &str| TaskPatch { status: Some(status.into()), ..Default::default() };
        let escalate = || s.update_task(t, TaskPatch { escalated: Some(true), ..Default::default() }).unwrap();

        escalate();
        s.update_task(t, to("doing")).unwrap();
        assert!(!escalated(), "update_task");
        escalate();
        s.move_tasks(&[t], "review", None).unwrap();
        assert!(!escalated(), "a group dragged on the board");
        escalate();
        s.update_tasks(&[t], Some("todo"), "", "").unwrap();
        assert!(!escalated(), "a group moved from the selection bar");
        escalate();
        s.next_task(None).unwrap();
        assert!(!escalated(), "next_task");

        // Escalated again by the same edit that moves it, or cleared where it is.
        escalate();
        s.update_task(t, TaskPatch { escalated: Some(true), ..to("review") }).unwrap();
        assert!(escalated());
        s.update_task(t, TaskPatch { escalated: Some(false), ..Default::default() }).unwrap();
        assert!(!escalated());
    }

    #[test]
    fn an_escalation_is_one_event_with_the_rest_of_its_edit() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Ship it", "").unwrap().id;
        let start = s.last_event().unwrap();
        let escalate = |more: TaskPatch| s.update_task(t, TaskPatch { escalated: Some(true), ..more }).unwrap();

        escalate(TaskPatch::default());
        let changes = s.changes().unwrap();
        escalate(TaskPatch::default());
        assert_eq!(s.changes().unwrap(), changes, "already escalated: nothing to write");
        s.update_task(t, TaskPatch { escalated: Some(false), ..Default::default() }).unwrap();
        escalate(TaskPatch { title: Some("renamed".into()), ..Default::default() });
        escalate(TaskPatch { status: Some("review".into()), ..Default::default() });
        s.move_task(t, "todo", None).unwrap();

        let kinds: Vec<String> = kinds(&s, start).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, ["task.updated", "task.updated", "task.updated", "task.moved", "task.moved"]);
    }

    #[test]
    fn deleting_what_a_task_waits_on_frees_it() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let blocker = s.create_task(p.id, "blocker", "").unwrap();
        s.move_task(blocker.id, "doing", None).unwrap();
        let new = TaskPatch { waits_on: Some(blocker.id.to_string()), ..Default::default() };
        let task = s.create_task_in(p.id, "task", new).unwrap();
        assert_eq!(task.waiting_on, [blocker.id]);
        assert_eq!(s.task_links(blocker.id, true).unwrap()[0].id, task.id);
        assert_eq!(s.task_links(task.id, false).unwrap()[0].id, blocker.id);
        s.delete_task(blocker.id).unwrap();
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), Some(task.id));
    }

    #[test]
    fn editing_the_same_list_changes_nothing() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let blocker = s.create_task(p.id, "blocker", "").unwrap();
        let task = s.create_task(p.id, "task", "").unwrap();
        s.update_task(task.id, waits(&blocker.id.to_string())).unwrap();
        let before = s.changes().unwrap();
        s.update_task(task.id, waits(&format!("#{}", blocker.id))).unwrap();
        assert_eq!(s.changes().unwrap(), before);
    }

    #[test]
    fn filters_by_waiting_and_leaves_it_out_of_json_when_empty() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let blocker = s.create_task(p.id, "blocker", "").unwrap();
        let task = s.create_task(p.id, "task", "").unwrap();
        s.update_task(task.id, waits(&blocker.id.to_string())).unwrap();
        assert_eq!(titles(&s.search("is:waiting", None).unwrap()), ["task"]);
        assert_eq!(s.search("is:waiting", None).unwrap()[0].waiting_on, [blocker.id]);
        assert_eq!(s.list_tasks(None, None).unwrap()[1].waiting_on, [blocker.id]);
        assert!(s.list_tasks(None, None).unwrap()[0].waiting_on.is_empty());
        assert_eq!(titles(&s.search("-is:waiting", None).unwrap()), ["blocker"]);
        let json = serde_json::to_value(s.get_task(blocker.id).unwrap()).unwrap();
        assert!(json.get("waiting_on").is_none(), "{json}");
        let json = serde_json::to_value(s.get_task(task.id).unwrap()).unwrap();
        assert_eq!(json["waiting_on"], serde_json::json!([blocker.id]));

        s.set_property("waiting", false).unwrap();
        assert_eq!(s.search_for_agent("is:waiting").unwrap().len(), 0, "a hidden property finds nothing");
    }

    #[test]
    fn changes_many_tasks_at_once_or_not_at_all() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let task = |title, tags: &str| {
            let tags = Some(tags.to_string());
            s.create_task_in(p.id, title, TaskPatch { tags, ..Default::default() }).unwrap().id
        };
        let (a, b, c) = (task("a", "bug, ui"), task("b", "ui"), task("c", "keep"));

        s.update_tasks(&[a, b], Some("doing"), "New, bug", "ui").unwrap();
        let tags = |id| s.get_task(id).unwrap().tags;
        assert_eq!(
            (tags(a), tags(b), tags(c)),
            (vec!["bug".into(), "new".into()], vec!["new".into(), "bug".into()], vec!["keep".into()])
        );
        assert_eq!(titles(&s.list_tasks(None, Some("doing")).unwrap()), ["a", "b"], "they keep their order");

        let before = s.changes().unwrap();
        assert!(s.update_tasks(&[c, 999], Some("done"), "x", "").is_err());
        assert!(s.update_tasks(&[c], Some("nope"), "", "").is_err());
        assert_eq!(
            (s.get_task(c).unwrap().status.as_str(), tags(c), s.changes().unwrap()),
            ("todo", vec!["keep".into()], before)
        );

        let before = s.get_task(a).unwrap();
        s.update_tasks(&[a], Some("doing"), "bug", "absent").unwrap();
        assert_eq!(s.get_task(a).unwrap().position, before.position, "nothing to change moves nothing");

        s.delete_tasks(&[a, 999, b]).unwrap();
        assert_eq!(titles(&s.list_tasks(None, None).unwrap()), ["c"]);
    }

    #[test]
    fn projects_keep_the_order_they_are_moved_to() {
        let (_dir, s) = store();
        for slug in ["a", "b", "c", "d"] {
            s.create_project(slug, "", None).unwrap();
        }
        let order = || s.list_projects().unwrap().into_iter().map(|p| p.slug).collect::<Vec<_>>().join("");
        let move_to = |slug, before| s.move_project(slug, before).unwrap();
        assert_eq!(order(), "abcd", "never moved: by slug");

        move_to("c", Some("a"));
        assert_eq!(order(), "cabd", "first");
        let positioned: i64 = s.conn.query_row("SELECT count(position) FROM projects", [], |r| r.get(0)).unwrap();
        assert_eq!(positioned, 1, "only the moved project needed a position");

        move_to("d", Some("b"));
        assert_eq!(order(), "cadb", "among projects with no position");
        move_to("c", None);
        assert_eq!(order(), "adbc", "last");
        move_to("b", Some("d"));
        assert_eq!(order(), "abdc", "between two");
        move_to("b", Some("b"));
        assert_eq!(order(), "abdc", "onto itself");

        s.create_project("0new", "", None).unwrap();
        assert_eq!(order(), "abdc0new", "a new project goes last");
        move_to("0new", Some("b"));
        assert_eq!(order(), "a0newbdc");

        for _ in 0..80 {
            // Out of float room between two neighbours: numbers them again.
            move_to("c", Some("b"));
            move_to("d", Some("b"));
        }
        assert_eq!(order(), "a0newcdb");
        assert!(s.move_project("a", Some("nope")).is_err());
        assert!(s.move_project("nope", None).is_err());
    }

    #[test]
    fn keeps_only_the_newest_done_tasks() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        s.create_task(p.id, "open", "").unwrap();
        for title in ["d1", "d2", "d3", "d4"] {
            let t = s.create_task(p.id, title, "").unwrap();
            s.move_task(t.id, "done", None).unwrap();
        }
        let (tasks, hidden) = s.list_tasks_keeping_done(None, None, Some(2)).unwrap();
        assert_eq!((titles(&tasks), hidden), (vec!["open", "d3", "d4"], [2, 0]));
        let (tasks, hidden) = s.list_tasks_keeping_done(Some(p.id), Some("done"), Some(0)).unwrap();
        assert_eq!((tasks.len(), hidden), (0, [4, 0]));
        assert_eq!(s.list_tasks_keeping_done(None, Some("todo"), Some(0)).unwrap().1, [0, 0]);
        let (all, hidden) = s.list_tasks_keeping_done(None, None, None).unwrap();
        assert_eq!((titles(&all), hidden), (vec!["open", "d1", "d2", "d3", "d4"], [0, 0]));
    }

    #[test]
    fn a_status_that_is_no_longer_a_column_is_still_listed() {
        let (dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        // One sorts before closed, one between it and done and one after, as the list reads
        // each side of the two apart. Closed itself is no column until Settings turns it on.
        for status in ["archive", "closed", "cut", "zzz"] {
            let t = s.create_task(p.id, status, "").unwrap();
            s.conn.execute("UPDATE tasks SET status = ?1 WHERE id = ?2", params![status, t.id]).unwrap();
        }
        let d = s.create_task(p.id, "d", "").unwrap();
        s.move_task(d.id, "done", None).unwrap();
        for keep in [Some(5), None] {
            let (tasks, _) = s.list_tasks_keeping_done(None, None, keep).unwrap();
            assert_eq!(titles(&tasks), vec!["d", "archive", "closed", "cut", "zzz"], "{keep:?}");
        }
        s.set_column(CLOSED, true).unwrap();
        let s = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        for keep in [Some(5), None] {
            let (tasks, _) = s.list_tasks_keeping_done(None, None, keep).unwrap();
            assert_eq!(titles(&tasks), vec!["d", "closed", "archive", "cut", "zzz"], "{keep:?}");
        }
    }

    #[test]
    fn the_list_reads_no_whole_table() {
        let (_dir, s) = store();
        for (keep, project, closed) in [(true, false), (false, false), (true, true), (false, true)]
            .into_iter()
            .flat_map(|(k, p)| [(k, p, false), (k, p, true)])
        {
            let sql = format!("EXPLAIN QUERY PLAN {}", Store::list_sql(keep, project, closed));
            let mut stmt = s.conn.prepare(&sql).unwrap();
            let id = project.then_some(1);
            let detail = |r: &Row| r.get::<_, String>(3);
            let plan: Vec<String> = if keep {
                stmt.query_map(params![id, None::<String>, 50], detail)
            } else {
                stmt.query_map(params![id, None::<String>], detail)
            }
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
            assert!(!plan.iter().any(|d| d.starts_with("SCAN")), "{keep} {project} {closed}: {plan:?}");
            let by_project = plan.iter().any(|d| d.contains("tasks_by_project_status"));
            assert_eq!(by_project, project, "{keep} {project} {closed}: {plan:?}");
        }
        let explain = |sql: &str| format!("EXPLAIN QUERY PLAN {sql}");
        for done in FINISHED {
            let all: String = s.conn.query_row(&explain(Store::DONE_COUNT), [done], |r| r.get(3)).unwrap();
            assert!(all.contains("COVERING INDEX tasks_by_column"), "{all}");
            let one: String =
                s.conn.query_row(&explain(Store::DONE_IN_PROJECT), params![done, 1], |r| r.get(3)).unwrap();
            assert!(one.contains("COVERING INDEX tasks_by_project_status"), "{one}");
        }
        // The list tells open tasks from finished ones by where their status sorts.
        assert!(CLOSED < DONE);
    }

    #[test]
    fn opens_a_board_from_a_newer_kanzo_when_it_can() {
        let (_dir, s) = store();
        let set = |version: usize, compatible: usize| {
            s.conn
                .execute_batch(&format!(
                    "UPDATE meta SET value = '{version}' WHERE key = 'schema_version';
                     UPDATE meta SET value = '{compatible}' WHERE key = 'compatible';"
                ))
                .unwrap();
        };
        let newer = MIGRATIONS.len() + 1;
        set(newer, MIGRATIONS.len());
        s.migrate().unwrap();
        s.create_project("api", "", None).unwrap();
        let v: String =
            s.conn.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, newer.to_string());
        set(newer, newer);
        assert!(s.migrate().unwrap_err().to_string().contains("kanzo update"));
    }

    #[test]
    fn projects() {
        let (_dir, s) = store();
        let p = s.create_project("API", "API server", Some("https://github.com/Me/Api.git")).unwrap();
        assert_eq!((p.slug.as_str(), p.repos.as_slice()), ("api", ["me/api".to_string()].as_slice()));
        assert_eq!(s.find_project("me/api").unwrap().id, p.id);
        assert_eq!(s.project_by_repo("git@github.com:me/api.git").unwrap().unwrap().id, p.id);
        assert!(s.create_project("api", "", None).unwrap_err().to_string().contains("already exists"));
        assert!(s.create_project("web", "", Some("me/api")).unwrap_err().to_string().contains("already linked"));
        assert!(s.create_project("bad slug", "", None).is_err());
        let web = s.create_project("web", "", None).unwrap();
        assert_eq!((web.name.as_str(), web.color.as_deref()), ("web", None));
        assert_eq!(s.set_project_color("web", "teal").unwrap().color.as_deref(), Some("teal"));
        assert!(s.set_project_color("web", "#ff0000").is_err());
        let renamed = s.rename_project("web", "  Web   site ").unwrap();
        assert_eq!((renamed.slug.as_str(), renamed.name.as_str()), ("web", "Web site"));
        assert!(s.rename_project("web", "  ").is_err());
        assert!(s.find_project("nope").unwrap_err().to_string().contains("api, web"));
    }

    #[test]
    fn a_new_board_has_no_archived_project() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        assert_eq!(p.archived_at, None);
        assert_eq!(s.list_projects().unwrap()[0].archived_at, None);
    }

    #[test]
    fn archive_sets_archived_at_and_restore_clears_it() {
        let (_dir, s) = store();
        s.create_project("api", "", None).unwrap();
        let changes = s.changes().unwrap();
        let archived = s.set_project_archived("api", true).unwrap();
        assert!(archived.archived_at.is_some_and(|t| t.ends_with('Z')));
        assert!(s.changes().unwrap() > changes, "the board reloads");
        assert!(s.find_project("api").unwrap().archived_at.is_some());
        s.conn.execute("UPDATE projects SET archived_at = '2020-01-01T00:00:00Z'", []).unwrap();
        let again = s.set_project_archived("api", true).unwrap().archived_at;
        assert_eq!(again.as_deref(), Some("2020-01-01T00:00:00Z"), "archiving again keeps the date");
        assert_eq!(s.set_project_archived("api", false).unwrap().archived_at, None);
        assert_eq!(s.find_project("api").unwrap().archived_at, None);
        assert!(s.set_project_archived("nope", true).is_err());
    }

    #[test]
    fn an_archived_project_without_open_tasks_is_out_of_sight() {
        let (_dir, s) = store();
        s.create_project("api", "", None).unwrap();
        assert!(!s.find_project("api").unwrap().out_of_sight(), "not archived");
        assert!(s.set_project_archived("api", true).unwrap().out_of_sight());
        assert!(!s.set_project_archived("api", false).unwrap().out_of_sight(), "restored");
    }

    #[test]
    fn an_archived_project_with_an_open_task_shows_again() {
        let (dir, s) = store();
        s.set_column(BACKLOG, true).unwrap();
        let s = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        let p = s.create_project("api", "", None).unwrap();
        s.set_project_archived("api", true).unwrap();
        let status = |s: &str| TaskPatch { status: Some(s.into()), ..Default::default() };
        let todo = s.create_task(p.id, "todo", "").unwrap();
        assert!(!s.find_project("api").unwrap().out_of_sight(), "a todo task");
        s.move_task(todo.id, "done", None).unwrap();
        assert!(s.find_project("api").unwrap().out_of_sight(), "its last open task is done");
        s.create_task_in(p.id, "later", status("backlog")).unwrap();
        let again = s.find_project("api").unwrap();
        assert!(!again.out_of_sight(), "a backlog task is open too");
        assert!(again.archived_at.is_some(), "still archived");
    }

    #[test]
    fn an_archived_project_stays_out_of_sight_when_it_gets_a_done_task() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        s.set_project_archived("api", true).unwrap();
        s.create_task_in(p.id, "finished elsewhere", TaskPatch { status: Some("done".into()), ..Default::default() })
            .unwrap();
        let archived = s.find_project("api").unwrap();
        assert_eq!((archived.open, archived.total), (0, 1));
        assert!(archived.out_of_sight());
    }

    #[test]
    fn find_project_still_finds_an_archived_project() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", Some("me/api")).unwrap();
        s.create_project("old", "", None).unwrap();
        let busy = s.create_project("busy", "", None).unwrap();
        s.create_task(busy.id, "still open", "").unwrap();
        s.set_project_archived("api", true).unwrap();
        s.set_project_archived("old", true).unwrap();
        s.set_project_archived("busy", true).unwrap();
        assert_eq!(s.find_project("api").unwrap().id, api.id, "by slug");
        assert_eq!(s.find_project("me/api").unwrap().id, api.id, "by repo");
        assert_eq!(s.project_by_repo("me/api").unwrap().unwrap().id, api.id);
        assert_eq!(s.list_projects().unwrap().len(), 3, "the store lists them all");
        let hint = s.find_project("nope").unwrap_err().to_string();
        assert_eq!(hint, "no project \"nope\" (projects: busy)");
    }

    #[test]
    fn the_hint_tells_an_empty_board_from_one_where_every_project_is_archived() {
        let (_dir, s) = store();
        let empty = s.find_project("nope").unwrap_err().to_string();
        assert_eq!(empty, "no project \"nope\" (there are no projects yet)");
        s.create_project("old", "", None).unwrap();
        s.set_project_archived("old", true).unwrap();
        let archived = s.find_project("nope").unwrap_err().to_string();
        assert_eq!(archived, "no project \"nope\" (every project is archived, so none is listed)");
    }

    #[test]
    fn task_counts_read_only_the_index() {
        let (_dir, s) = store();
        let plan: Vec<String> = s
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {}", Store::PROJECT_SELECT))
            .unwrap()
            .query_map([DONE], |r| r.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let tasks: Vec<_> = plan.iter().filter(|d| d.starts_with("SEARCH t ")).collect();
        assert_eq!(tasks.len(), 2, "{plan:?}");
        assert!(tasks.iter().all(|d| d.contains("COVERING INDEX tasks_by_project_status")), "{plan:?}");
    }

    #[test]
    fn many_repos_per_project() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", Some("me/api")).unwrap();
        s.create_project("web", "", None).unwrap();
        assert_eq!(s.link_repo("api", "https://github.com/Me/API-docs.git").unwrap().repos, ["me/api", "me/api-docs"]);
        assert_eq!(s.find_project("me/api-docs").unwrap().id, api.id);
        assert_eq!(s.link_repo("api", "me/api").unwrap().repos.len(), 2, "linking twice changes nothing");
        assert!(s.link_repo("web", "me/api-docs").unwrap_err().to_string().contains("already linked to project api"));
        assert!(s.link_repo("api", "not a repo").is_err());
        assert_eq!(s.unlink_repo("api", "me/api").unwrap().repos, ["me/api-docs"]);
        assert!(s.project_by_repo("me/api").unwrap().is_none());
        assert!(s.unlink_repo("api", "me/api").is_err());
        s.delete_project("api").unwrap();
        assert_eq!(s.link_repo("web", "me/api-docs").unwrap().repos, ["me/api-docs"]);
    }

    #[test]
    fn search() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let web = s.create_project("web", "", None).unwrap();
        let login = s.create_task(api.id, "Fix login", "Users loop on /login").unwrap();
        let old = s.create_task(web.id, "Login page copy", "").unwrap();
        s.update_task(old.id, TaskPatch { status: Some("done".into()), ..Default::default() }).unwrap();
        let other = s.create_task(web.id, "Pricing 100%", "").unwrap();
        s.update_task(other.id, TaskPatch { tags: Some("ui".into()), ..Default::default() }).unwrap();
        let titles = |q: &str| s.search(q, Some(10)).unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert_eq!(titles("LOGIN"), ["Fix login", "Login page copy"], "any project, open first, done too");
        assert_eq!(titles("login api"), ["Fix login"], "every word must match, the project too");
        assert_eq!(titles(&format!("web#{}", other.id)), ["Pricing 100%"], "by key");
        assert_eq!(titles("ui"), ["Pricing 100%"], "by tag");
        s.add_comment(old.id, "you", "Needs the new logo", &[]).unwrap();
        assert_eq!(titles("logo login"), ["Login page copy"], "by comment, with the task's own words");
        assert_eq!(titles("100%"), ["Pricing 100%"], "% is a plain character");
        assert!(titles("nothing-like-this").is_empty());
        assert_eq!(s.search("", Some(10)).unwrap().len(), 3, "no words: the latest changes");
        assert_eq!(s.search("login", Some(1)).unwrap()[0].id, login.id);
    }

    #[test]
    fn filter_by_any_property() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let web = s.create_project("web", "", None).unwrap();
        let patch = |tags: &str, status: &str| TaskPatch {
            tags: Some(tags.into()),
            status: Some(status.into()),
            description: Some("Users loop on /login".into()),
            ..Default::default()
        };
        let login = s.create_task_in(api.id, "Fix login", patch("Bug, needs review", "doing")).unwrap();
        let debug = s.create_task_in(api.id, "Debug tools", patch("debugger", "todo")).unwrap();
        let human = s.create_task(web.id, "Call the Bank", "").unwrap();
        s.update_task(
            human.id,
            TaskPatch { human: Some(true), url: Some("https://x.dev/1".into()), ..Default::default() },
        )
        .unwrap();
        s.add_comment(debug.id, "you", "Needs the new logo", &[]).unwrap();
        s.add_comment(debug.id, "you", "Soon", &[]).unwrap();
        s.conn.execute("INSERT INTO images (task_id, file) VALUES (?1, 'a.png')", [human.id]).unwrap();
        s.conn
            .execute("UPDATE tasks SET created_at = '2026-01-15T10:00:00Z', updated_at = '2026-03-01T10:00:00Z'", [])
            .unwrap();
        s.conn.execute("UPDATE tasks SET created_at = '2026-02-01T10:00:00Z' WHERE id = ?1", [login.id]).unwrap();

        let ids = |q: &str| {
            let mut ids: Vec<i64> = s.search(q, None).unwrap().into_iter().map(|t| t.id).collect();
            ids.sort_unstable();
            ids
        };
        let (l, d, h) = (login.id, debug.id, human.id);
        for (q, want) in [
            ("tag:bug", vec![l]),
            ("TAG:BUG", vec![l]),
            ("tag:debug", vec![]),
            ("tag:\"needs review\"", vec![l]),
            ("-tag:bug", vec![d, h]),
            ("status:doing", vec![l]),
            ("status:DOING", vec![l]),
            ("project:api", vec![l, d]),
            ("-project:api", vec![h]),
            ("title:login", vec![l]),
            ("title:loop", vec![]),
            ("description:loop", vec![l, d]),
            ("url:x.dev", vec![h]),
            ("comment:logo", vec![d]),
            (&format!("id:{l}"), vec![l]),
            (&format!("id:>{l}"), vec![d, h]),
            (&format!("id:{l}..{d}"), vec![l, d]),
            ("comments:2", vec![d]),
            ("comments:>=1", vec![d]),
            ("comments:<1", vec![l, h]),
            ("images:1", vec![h]),
            ("created:2026-02-01", vec![l]),
            ("created:<2026-02-01", vec![d, h]),
            ("created:>=2026-02-01", vec![l]),
            ("created:2026-01-01..2026-01-31", vec![d, h]),
            ("updated:2026-03-01", vec![l, d, h]),
            ("is:human", vec![h]),
            ("-is:human", vec![l, d]),
            ("has:url", vec![h]),
            ("no:url", vec![l, d]),
            ("-has:url", vec![l, d]),
            ("-no:url", vec![h]),
            ("has:tags", vec![l, d]),
            ("has:description", vec![l, d]),
            ("has:comments", vec![d]),
            ("no:images", vec![l, d]),
            ("tag:bug status:doing", vec![l]),
            ("tag:bug status:todo", vec![]),
            ("project:api fix", vec![l]),
            ("project:api -status:doing", vec![d]),
            // Being typed: filters nothing yet.
            ("tag:", vec![l, d, h]),
            ("-status:", vec![l, d, h]),
            ("has:", vec![l, d, h]),
            // Not a complete qualifier: a word.
            ("created:soon", vec![]),
            ("comments:many", vec![]),
            ("is:nothing", vec![]),
            ("has:nothing", vec![]),
            ("http://x.dev", vec![]),
            ("-login", vec![]),
            // Quotes make a phrase, or text that only looks like a qualifier.
            ("\"loop on\"", vec![l, d]),
            ("\"tag:bug\"", vec![]),
        ] {
            assert_eq!(ids(q), want, "{q}");
        }
        s.update_task(l, TaskPatch { description: Some("status:doing is the text".into()), ..Default::default() })
            .unwrap();
        assert_eq!(ids("\"status:doing\""), [l]);
    }

    #[test]
    fn is_escalated_finds_what_agents_handed_to_the_user() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let plain = s.create_task(api.id, "Plain", "").unwrap().id;
        let handed = s.create_task(api.id, "Handed over", "").unwrap().id;
        let escalate = TaskPatch { status: Some("review".into()), escalated: Some(true), ..Default::default() };
        s.update_task(handed, escalate).unwrap();
        let ids = |q: &str| s.search(q, None).unwrap().iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!((ids("is:escalated"), ids("-is:escalated")), (vec![handed], vec![plain]));
        s.move_task(handed, "todo", None).unwrap();
        assert!(ids("is:escalated").is_empty(), "a move ends it");
    }

    #[test]
    fn priority_filters_take_a_level_or_a_range() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let task = |title: &str, priority: Option<&str>| {
            let patch = TaskPatch { priority: priority.map(String::from), ..Default::default() };
            s.create_task_in(api.id, title, patch).unwrap().id
        };
        let (a, b, c, d) = (task("a", Some("P0")), task("b", Some("P1")), task("c", Some("P3")), task("d", None));
        let ids = |q: &str| {
            let mut ids: Vec<i64> = s.search(q, None).unwrap().iter().map(|t| t.id).collect();
            ids.sort();
            ids
        };
        for (q, want) in [
            ("priority:P0", vec![a]),
            ("priority:p1", vec![b]),
            ("priority:3", vec![c]),
            ("priority:<=P1", vec![a, b]),
            ("priority:>P0", vec![b, c]),
            ("priority:P1..P3", vec![b, c]),
            ("-priority:P0", vec![b, c, d]),
            ("-priority:<P3", vec![c, d]),
            ("has:priority", vec![a, b, c]),
            ("no:priority", vec![d]),
            ("priority:", vec![a, b, c, d]),
            ("priority:P4", vec![]),
            ("priority:high", vec![]),
        ] {
            assert_eq!(ids(q), want, "{q}");
        }

        s.set_property("priority", false).unwrap();
        assert!(s.search_for_agent("priority:P0").unwrap().is_empty(), "agents can't filter through it hidden");
        assert_eq!(ids("priority:P0"), [a], "the board still can");
    }

    #[test]
    fn filter_values_cannot_change_the_sql() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        s.create_task(api.id, "Keep me", "").unwrap();
        for q in [
            "tag:x'OR'1'='1",
            "created:2026-01-01'OR'1'='1",
            "created:'OR'1'='1'--",
            "id:1)OR(1=1",
            "comments:1;DROP",
            "created:2026-01-0'",
            "title:'",
            "status:'--",
            "priority:1'OR'1",
        ] {
            assert!(s.search(q, None).unwrap().is_empty(), "{q}");
        }
        assert_eq!(s.search("", None).unwrap().len(), 1);
    }

    #[test]
    fn next_task_takes_the_top_match_and_never_a_human_one() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let tagged = |title: &str, human: bool| {
            let patch = TaskPatch { tags: Some("billing".into()), human: Some(human), ..Default::default() };
            s.create_task_in(api.id, title, patch).unwrap();
        };
        s.create_task(api.id, "Not in the epic", "").unwrap();
        tagged("For the user", true);
        tagged("First in the epic", false);
        tagged("Second in the epic", false);

        let next = |q: &str| s.next_task_matching(Some(api.id), q, None).unwrap().map(|t| t.title);
        assert_eq!(next("is:human"), None);
        assert_eq!(next("tag:nope"), None);
        assert_eq!(next("tag:billing").as_deref(), Some("First in the epic"));
        assert_eq!(next("TAG:billing second").as_deref(), Some("Second in the epic"));
        assert_eq!(next("tag:billing"), None, "the human one stays");
        assert_eq!(next("  ").as_deref(), Some("Not in the epic"));
    }

    #[test]
    fn agents_cannot_filter_through_hidden_properties() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let patch = TaskPatch { tags: Some("secret".into()), ..Default::default() };
        let t = s.create_task_in(api.id, "Plain title", patch).unwrap();
        s.add_comment(t.id, "you", "whisper", &[]).unwrap();
        let found = |q: &str| s.search_for_agent(q).unwrap().len();
        assert_eq!((found("tag:secret"), found("secret"), found("comment:whisper"), found("whisper")), (1, 1, 1, 1));

        s.set_property("tags", false).unwrap();
        s.set_property("comments", false).unwrap();
        assert_eq!((found("tag:secret"), found("secret"), found("comment:whisper"), found("whisper")), (0, 0, 0, 0));
        assert_eq!(found("has:tags"), 0);
        assert_eq!(s.next_task_matching(None, "tag:secret", None).unwrap().map(|t| t.id), None);
        assert_eq!(found("plain"), 1, "what stays visible still matches");
        assert_eq!(s.search("tag:secret", None).unwrap().len(), 1, "the board still sees them");
    }

    #[test]
    fn search_ignores_case_beyond_ascii() {
        let (_dir, s) = store();
        let web = s.create_project("web", "", None).unwrap();
        s.create_task(web.id, "Über café", "").unwrap();
        for q in ["über", "ÜBER", "Über", "café", "CAFÉ", "web#1"] {
            assert_eq!(s.search(q, None).unwrap().len(), 1, "{q}");
        }
    }

    #[test]
    fn blob_images_live_in_the_database_not_in_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("images");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("0123456789abcdef.png"), [1, 2, 3]).unwrap();
        let store = Store::open_with_images(&tmp.path().join("kanzo.db"), None, true, dir.clone()).unwrap();
        store.migrate().unwrap();
        let project = store.create_project("api", "", None).unwrap();
        let task = store.create_task(project.id, "Ship it", "").unwrap();
        store.add_image(task.id, "0123456789abcdef.png").unwrap();
        assert!(!dir.join("0123456789abcdef.png").exists(), "the staged file moved into the database");
        assert_eq!(store.image_blob("0123456789abcdef.png").unwrap(), Some(vec![1, 2, 3]));
        // The same name again: its bytes are already in the database, so attaching
        // it needs no staged file and still resolves to the stored bytes.
        store.add_image(task.id, "0123456789abcdef.png").unwrap();
        assert_eq!(store.image_blob("0123456789abcdef.png").unwrap(), Some(vec![1, 2, 3]));
        // A valid name with neither a staged file nor stored bytes is refused,
        // not stored as a reference to nothing.
        let refused = store.add_image(task.id, "abcdef0123456789.png").unwrap_err();
        assert!(matches!(refused, Error::Invalid(_)), "{refused}");
        store.delete_task(task.id).unwrap();
        assert_eq!(store.image_blob("0123456789abcdef.png").unwrap(), None);
    }

    #[test]
    fn images() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Bug", "").unwrap();
        let shot = "0123456789abcdef.png".to_string();
        let on_task = s.add_image(t.id, &shot).unwrap();
        assert!(s.add_image(t.id, "../../etc/passwd").is_err());
        assert!(s.add_image(t.id + 1, &shot).is_err());
        let c = s.add_comment(t.id, "me", "", &["fedcba9876543210.jpg".into(), shot.clone()]).unwrap();
        assert!(s.add_comment(t.id, "me", "x", &["evil.svg".into()]).is_err());
        let all: Vec<_> = s.list_images(t.id).unwrap().into_iter().map(|i| (i.comment_id, i.file)).collect();
        assert_eq!(
            all,
            [(None, shot.clone()), (Some(c.id), "fedcba9876543210.jpg".into()), (Some(c.id), shot.clone())]
        );
        assert_eq!(s.image_files(ImagesOf::Task(t.id)).unwrap(), [shot.clone(), "fedcba9876543210.jpg".into()]);
        assert_eq!(s.image_files(ImagesOf::Project(p.id)).unwrap().len(), 2);
        s.delete_image(on_task.id).unwrap();
        assert!(s.unused_images(vec![shot.clone()]).unwrap().is_empty());
        let files = s.image_files(ImagesOf::Comment(c.id)).unwrap();
        s.delete_comment(c.id).unwrap();
        assert!(s.list_images(t.id).unwrap().is_empty());
        assert_eq!(s.unused_images(files).unwrap(), ["fedcba9876543210.jpg".to_string(), shot.clone()]);
        assert!(valid_image_file("6fec521a01297ab5.webp"));
        assert!(!valid_image_file("6FEC521A01297AB5.png") && !valid_image_file("6fec521a01297ab5.svg"));
        assert_eq!(image_ext(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(image_ext(b"\xff\xd8\xffrest"), Some("jpg"));
        assert_eq!(image_ext(b"GIF89arest"), Some("gif"));
        assert_eq!(image_ext(b"RIFF\0\0\0\0WEBPrest"), Some("webp"));
        assert_eq!(image_ext(b"<html>"), None);
    }

    #[test]
    fn migration_moves_repos_to_their_own_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kanzo.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)").unwrap();
            for sql in &MIGRATIONS[..3] {
                c.execute_batch(sql).unwrap();
            }
            c.execute_batch(
                "INSERT INTO meta VALUES ('schema_version', '3');
                 INSERT INTO projects (slug, name, repo) VALUES ('api', 'api', 'me/api'), ('web', 'web', NULL);",
            )
            .unwrap();
        }
        let s = Store::open(&path, None).unwrap();
        s.migrate().unwrap();
        assert_eq!(s.find_project("api").unwrap().repos, ["me/api"]);
        assert!(s.find_project("web").unwrap().repos.is_empty());
        assert_eq!(s.find_project("me/api").unwrap().slug, "api");
    }

    #[test]
    fn task_lifecycle() {
        let (_dir, s) = store();
        let p = s.create_project("api", "API", None).unwrap();
        let t = s.create_task(p.id, "  Fix   login ", "Steps:\n1. log in\n").unwrap();
        assert_eq!((t.title.as_str(), t.status.as_str(), t.key()), ("Fix login", "todo", format!("api#{}", t.id)));
        assert_eq!(s.find_task(&t.key()).unwrap().id, t.id);
        assert!(s.find_task(&format!("web#{}", t.id)).is_err());

        let t = s
            .update_task(
                t.id,
                TaskPatch { status: Some("review".into()), title: Some("Fix login bug".into()), ..Default::default() },
            )
            .unwrap();
        assert_eq!((t.title.as_str(), t.status.as_str()), ("Fix login bug", "review"));
        assert!(s.update_task(t.id, TaskPatch { status: Some("nope".into()), ..Default::default() }).is_err());
        assert!(s.update_task(t.id, TaskPatch { title: Some("  ".into()), ..Default::default() }).is_err());
        let web = s.create_project("web", "", None).unwrap();
        let moved = s.update_task(t.id, TaskPatch { project_id: Some(web.id), ..Default::default() }).unwrap();
        assert_eq!((moved.key(), moved.status.as_str()), (format!("web#{}", t.id), "review"));
        let t = s.update_task(t.id, TaskPatch { project_id: Some(p.id), ..Default::default() }).unwrap();

        s.add_comment(t.id, "claude-code", "Done, see PR", &[]).unwrap();
        s.add_comment(t.id, "", "thanks", &[]).unwrap();
        let comments = s.list_comments(t.id).unwrap();
        assert_eq!(comments.iter().map(|c| c.author.as_str()).collect::<Vec<_>>(), ["claude-code", "me"]);
        assert!(s.add_comment(t.id, "me", " ", &[]).is_err());
        assert_eq!(s.get_task(t.id).unwrap().comments, 2);
        let tagged =
            s.update_task(t.id, TaskPatch { tags: Some(" Bug, UI,bug ,, needs  review".into()), ..Default::default() });
        assert_eq!(tagged.unwrap().tags, ["bug", "ui", "needs review"]);
        assert!(
            s.update_task(t.id, TaskPatch { tags: Some(" , ".into()), ..Default::default() }).unwrap().tags.is_empty()
        );
        let gone = s.add_comment(t.id, "me", "typo", &[]).unwrap();
        assert_eq!(s.delete_comment(gone.id).unwrap().body, "typo");
        assert!(s.delete_comment(gone.id).is_err());
        assert_eq!(s.get_task(t.id).unwrap().comments, 2);
        assert_eq!(s.find_project("api").unwrap().open, 1);

        s.delete_task(t.id).unwrap();
        assert!(s.get_task(t.id).is_err());
        let orphans: i64 = s.conn.query_row("SELECT count(*) FROM comments", [], |r| r.get(0)).unwrap();
        assert_eq!(orphans, 0);
        // Ids are never reused, so api#12 always means the same task.
        let t2 = s.create_task(p.id, "Another", "").unwrap();
        assert!(t2.id > t.id);
    }

    #[test]
    fn delete_project_removes_its_tasks_and_comments() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", Some("me/api")).unwrap();
        let web = s.create_project("web", "", None).unwrap();
        let t = s.create_task(api.id, "a", "").unwrap();
        s.add_comment(t.id, "me", "hi", &[]).unwrap();
        let kept = s.create_task(web.id, "b", "").unwrap();
        s.add_comment(kept.id, "me", "hello", &[]).unwrap();

        assert_eq!(s.delete_project("api").unwrap().id, api.id);
        assert!(s.find_project("api").is_err());
        assert!(s.get_task(t.id).is_err());
        let count = |table: &str| -> i64 {
            s.conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
        };
        assert_eq!((count("projects"), count("tasks"), count("comments")), (1, 1, 1));
        assert!(s.delete_project("api").is_err());
        s.create_project("api", "", Some("me/api")).unwrap();
    }

    #[test]
    fn ordering_and_moves() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let a = s.create_task(p.id, "a", "").unwrap();
        let b = s.create_task(p.id, "b", "").unwrap();
        let c = s.create_task(p.id, "c", "").unwrap();
        assert_eq!(titles(&s.list_tasks(Some(p.id), None).unwrap()), ["a", "b", "c"]);

        s.move_task(c.id, "todo", Some(a.id)).unwrap();
        assert_eq!(titles(&s.list_tasks(None, Some("todo")).unwrap()), ["c", "a", "b"]);
        s.move_task(c.id, "todo", None).unwrap();
        assert_eq!(titles(&s.list_tasks(None, Some("todo")).unwrap()), ["a", "b", "c"]);
        s.move_task(a.id, "doing", None).unwrap();
        s.move_task(b.id, "doing", Some(a.id)).unwrap();
        assert_eq!(titles(&s.list_tasks(None, None).unwrap()), ["c", "b", "a"]);

        // Many inserts at the same spot run out of float room and trigger a renumber.
        let mut moving = [b.id, c.id];
        for _ in 0..80 {
            s.move_task(moving[0], "doing", Some(a.id)).unwrap();
            moving.swap(0, 1);
        }
        assert_eq!(titles(&s.list_tasks(None, Some("doing")).unwrap()).last(), Some(&"a"));
        assert!(s.move_task(a.id, "nope", None).is_err());
    }

    #[test]
    fn a_task_keeps_its_priority_until_it_is_cleared() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let set = |id: i64, priority: &str| {
            s.update_task(id, TaskPatch { priority: Some(priority.into()), ..Default::default() })
        };
        let urgent = TaskPatch { priority: Some(" P1 ".into()), ..Default::default() };
        let t = s.create_task_in(p.id, "Fix login", urgent).unwrap();
        assert_eq!(t.priority, Some(1));
        let later = s.create_task(p.id, "Later", "").unwrap();
        assert_eq!(later.priority, None);
        let changes = s.changes().unwrap();
        set(later.id, " ").unwrap();
        assert_eq!(s.changes().unwrap(), changes, "clearing none writes nothing");

        assert_eq!(set(t.id, "p3").unwrap().priority, Some(3));
        assert_eq!(set(t.id, "0").unwrap().priority, Some(0));
        let renamed = s.update_task(t.id, TaskPatch { title: Some("Fix the login".into()), ..Default::default() });
        assert_eq!(renamed.unwrap().priority, Some(0), "an edit without it keeps it");
        assert_eq!(set(t.id, "").unwrap().priority, None);
        assert_eq!(set(t.id, "P2").unwrap().priority, Some(2));

        let before = (s.changes().unwrap(), s.get_task(t.id).unwrap().updated_at);
        for wrong in ["P4", "-1", "high", "P", "p1x"] {
            let err = set(t.id, wrong).unwrap_err();
            assert!(err.to_string().contains("P0 (highest)"), "{wrong}: {err}");
        }
        set(t.id, "P2").unwrap();
        assert_eq!((s.changes().unwrap(), s.get_task(t.id).unwrap().updated_at), before, "nothing to write");
        let bad = TaskPatch { priority: Some("urgent".into()), ..Default::default() };
        assert!(s.create_task_in(p.id, "Nope", bad).is_err());
    }

    #[test]
    fn a_new_priority_is_one_task_updated_event_and_none_is_left_out_of_the_json() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        let t = s.create_task(p.id, "Fix login", "").unwrap();
        let json = serde_json::to_value(&t).unwrap();
        assert!(json.get("priority").is_none(), "{json}");

        let start = s.last_event().unwrap();
        let t = s.update_task(t.id, TaskPatch { priority: Some("P0".into()), ..Default::default() }).unwrap();
        assert_eq!(serde_json::to_value(&t).unwrap()["priority"], 0);
        s.update_task(t.id, TaskPatch { priority: Some("".into()), ..Default::default() }).unwrap();
        let moved = TaskPatch { priority: Some("P1".into()), status: Some("doing".into()), ..Default::default() };
        s.update_task(t.id, moved).unwrap();
        let kinds: Vec<String> = kinds(&s, start).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, ["task.updated", "task.updated", "task.moved"]);
    }

    #[test]
    fn next_task_takes_higher_priorities_first_and_none_as_p2() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let task = |title: &str, priority: &str| {
            let patch = TaskPatch { priority: Some(priority.into()), ..Default::default() };
            s.create_task_in(api.id, title, patch).unwrap();
        };
        // In the column's order, top first.
        task("low", "P3");
        task("plain", "");
        task("normal", "P2");
        task("urgent", "P0");
        task("soon", "P1");
        task("urgent too", "P0");
        let human = TaskPatch { priority: Some("P0".into()), human: Some(true), ..Default::default() };
        s.create_task_in(api.id, "for the user", human).unwrap();
        let mut taken = Vec::new();
        while let Some(t) = s.next_task(None).unwrap() {
            taken.push(t.title);
        }
        assert_eq!(taken, ["urgent", "urgent too", "soon", "plain", "normal", "low"]);
    }

    #[test]
    fn next_task_keeps_to_the_column_while_priority_is_hidden() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        s.create_task(api.id, "top", "").unwrap();
        let urgent = TaskPatch { priority: Some("P0".into()), ..Default::default() };
        s.create_task_in(api.id, "urgent", urgent).unwrap();
        s.set_property("priority", false).unwrap();
        assert_eq!(s.next_task(None).unwrap().unwrap().title, "top");
        s.set_property("priority", true).unwrap();
        assert_eq!(s.next_task(None).unwrap().unwrap().title, "urgent");
    }

    #[test]
    fn next_task_takes_top_todo() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let web = s.create_project("web", "", None).unwrap();
        s.create_task(web.id, "web first", "").unwrap();
        let changes = s.changes().unwrap();
        let patch = TaskPatch { human: Some(true), tags: Some("Bug, bug".into()), ..Default::default() };
        let human = s.create_task_in(api.id, "Call the bank", patch).unwrap();
        assert!(human.human && human.tags == ["bug"] && s.changes().unwrap() == changes + 1, "all in one write");
        s.create_task(api.id, "api first", "").unwrap();
        s.create_task(api.id, "api second", "").unwrap();

        let t = s.next_task(Some(api.id)).unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.status.as_str()), ("api first", "doing"));
        assert_eq!(s.next_task(None).unwrap().unwrap().title, "web first");
        assert_eq!(s.next_task(Some(api.id)).unwrap().unwrap().title, "api second");
        assert!(s.next_task(Some(api.id)).unwrap().is_none());
        assert_eq!(s.get_task(human.id).unwrap().status, "todo");
        assert!(!s.update_task(human.id, TaskPatch { human: Some(false), ..Default::default() }).unwrap().human);
    }

    #[test]
    fn backlog_is_a_column_agents_skip() {
        let (dir, s) = store();
        assert_eq!(s.statuses(), STATUSES);
        s.set_column(BACKLOG, true).unwrap();
        let s = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        assert_eq!(s.statuses(), ["backlog", "todo", "doing", "review", "done"]);
        let api = s.create_project("api", "", None).unwrap();
        let status = |s: &str| TaskPatch { status: Some(s.into()), ..Default::default() };
        let backlog = s.create_task_in(api.id, "later", status("backlog")).unwrap();
        assert_eq!(backlog.status, "backlog");
        assert!(s.create_task_in(api.id, "x", status("nope")).is_err());
        assert_eq!(s.create_task(api.id, "now", "").unwrap().status, "todo");

        let t = s.next_task(None).unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.status.as_str()), ("now", "doing"));
        assert!(s.next_task(None).unwrap().is_none());
        assert_eq!(s.get_task(backlog.id).unwrap().status, "backlog");

        assert!(s.set_column(BACKLOG, false).is_err());
        s.delete_task(backlog.id).unwrap();
        s.set_column(BACKLOG, false).unwrap();
    }

    #[test]
    fn a_closed_task_is_finished_until_it_is_reopened() {
        let (dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let wont = s.create_task(api.id, "wont", "").unwrap();
        assert!(s.move_task(wont.id, "closed", None).is_err(), "no such column until Settings turns it on");
        s.set_column(CLOSED, true).unwrap();
        let s = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        assert_eq!(s.statuses(), ["todo", "doing", "review", "done", "closed"]);

        let waiter = s.create_task_in(api.id, "waiter", waits(&wont.key())).unwrap();
        assert_eq!(waiter.waiting_on, [wont.id]);
        s.add_comment(wont.id, "me", "not worth it", &[]).unwrap();
        s.move_task(wont.id, "closed", None).unwrap();
        assert_eq!(s.get_task(wont.id).unwrap().comments, 1, "closing keeps what deleting would lose");
        assert!(s.get_task(waiter.id).unwrap().waiting_on.is_empty());
        assert!(s.list_tasks(None, None).unwrap().iter().all(|t| t.waiting_on.is_empty()));
        assert_eq!(s.find_project("api").unwrap().open, 1);
        assert_eq!(s.search("wont", None).unwrap().len(), 1);
        assert!(s.search("is:waiting", None).unwrap().is_empty());
        assert_eq!(s.next_task(None).unwrap().map(|t| t.id), Some(waiter.id), "never the closed one");

        s.move_task(waiter.id, "todo", None).unwrap();
        s.move_task(wont.id, "review", None).unwrap();
        assert_eq!(s.get_task(waiter.id).unwrap().waiting_on, [wont.id], "reopening blocks it again");
        assert_eq!(s.find_project("api").unwrap().open, 2);
        assert!(s.next_task(None).unwrap().is_none());

        s.move_task(wont.id, "closed", None).unwrap();
        s.move_task(waiter.id, "closed", None).unwrap();
        s.set_project_archived("api", true).unwrap();
        assert!(s.find_project("api").unwrap().out_of_sight(), "no open task is left");
        assert!(s.set_column(CLOSED, false).is_err());
        s.move_tasks(&[wont.id, waiter.id], "done", None).unwrap();
        s.set_column(CLOSED, false).unwrap();
    }

    #[test]
    fn keeps_only_the_newest_closed_tasks() {
        let (dir, s) = store();
        s.set_column(CLOSED, true).unwrap();
        let s = Store::open(&dir.path().join("kanzo.db"), None).unwrap();
        let p = s.create_project("api", "", None).unwrap();
        s.create_task(p.id, "open", "").unwrap();
        for (title, status) in [("c1", "closed"), ("d1", "done"), ("c2", "closed"), ("d2", "done"), ("c3", "closed")] {
            let t = s.create_task(p.id, title, "").unwrap();
            s.move_task(t.id, status, None).unwrap();
        }
        for project in [None, Some(p.id)] {
            let (tasks, hidden) = s.list_tasks_keeping_done(project, None, Some(1)).unwrap();
            assert_eq!((titles(&tasks), hidden), (vec!["open", "d2", "c3"], [1, 2]), "{project:?}");
            let (tasks, hidden) = s.list_tasks_keeping_done(project, Some("closed"), Some(2)).unwrap();
            assert_eq!((titles(&tasks), hidden), (vec!["c2", "c3"], [0, 1]), "{project:?}");
            let (tasks, hidden) = s.list_tasks_keeping_done(project, Some("done"), Some(0)).unwrap();
            assert_eq!((tasks.len(), hidden), (0, [2, 0]), "{project:?}");
            let (all, hidden) = s.list_tasks_keeping_done(project, None, None).unwrap();
            assert_eq!((titles(&all), hidden), (vec!["open", "d1", "d2", "c1", "c2", "c3"], [0, 0]), "{project:?}");
        }
    }

    #[test]
    fn hidden_properties_keep_their_data() {
        let (_dir, s) = store();
        assert!(s.hidden_properties().unwrap().is_empty());
        let api = s.create_project("api", "", None).unwrap();
        let t = s.create_task(api.id, "x", "Why").unwrap();
        let before = s.changes().unwrap();

        s.set_property("description", false).unwrap();
        s.set_property("tags", false).unwrap();
        s.set_property("tags", false).unwrap();
        assert_eq!(s.hidden_properties().unwrap(), ["description", "tags"]);
        assert!(s.changes().unwrap() > before, "other open boards redraw");
        assert_eq!(s.get_task(t.id).unwrap().description, "Why");

        s.set_property("description", true).unwrap();
        assert_eq!(s.hidden_properties().unwrap(), ["tags"]);
        for always in ["title", "status", "nope"] {
            assert!(s.set_property(always, false).is_err(), "{always}");
        }
    }

    #[test]
    fn change_counter_moves_on_every_write() {
        let (_dir, s) = store();
        let c0 = s.changes().unwrap();
        let p = s.create_project("api", "", None).unwrap();
        let c1 = s.changes().unwrap();
        let t = s.create_task(p.id, "x", "").unwrap();
        let c2 = s.changes().unwrap();
        s.add_comment(t.id, "me", "hi", &[]).unwrap();
        let c3 = s.changes().unwrap();
        assert!(c0 < c1 && c1 < c2 && c2 < c3);
    }

    #[test]
    fn a_task_links_to_one_url_on_any_site() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", None).unwrap();
        let t = s.create_task(api.id, "Fix login", "").unwrap();
        assert_eq!(t.url, "");
        let set = |url: &str| s.update_task(t.id, TaskPatch { url: Some(url.into()), ..Default::default() });
        for url in [
            "https://github.com/Me/Api/pull/12",
            "https://gitlab.example.com/a/b/-/merge_requests/3?x=1#y",
            "http://intranet",
        ] {
            assert_eq!(set(&format!("  {url} ")).unwrap().url, url);
        }
        for bad in [
            "#12",
            "owner/repo#12",
            "github.com/a/b",
            "javascript:alert(1)",
            "javascript://x",
            "https://",
            "https://a b",
        ] {
            assert!(set(bad).unwrap_err().to_string().contains("should start with"), "{bad}");
        }
        assert_eq!(s.get_task(t.id).unwrap().url, "http://intranet", "a bad URL changes nothing");
        assert_eq!(
            s.update_task(t.id, TaskPatch { title: Some("Fix".into()), ..Default::default() }).unwrap().url,
            "http://intranet"
        );
        assert_eq!(set("").unwrap().url, "");
    }

    #[test]
    fn task_keys() {
        assert_eq!(parse_task_key("api#12").unwrap(), (Some("api".into()), 12));
        assert_eq!(parse_task_key("#12").unwrap(), (None, 12));
        assert_eq!(parse_task_key(" 12 ").unwrap(), (None, 12));
        assert!(parse_task_key("api#x").is_err());
    }

    #[test]
    fn repos() {
        for url in [
            "owner/repo",
            "Owner/Repo",
            "https://github.com/owner/repo",
            "https://github.com/owner/repo.git",
            "git@github.com:owner/repo.git",
            "ssh://git@github.com/owner/repo.git",
            "git@github-work:owner/repo.git",
            "https://github.com/owner/repo/",
            "https://github.com/owner/repo/tree/main",
            "https://github.com/owner/repo/pull/3",
            "https://gitea.example.com/owner/repo.git",
            "git@gitea.example.com:owner/repo.git",
            "ssh://git@gitea.example.com:2222/owner/repo.git",
        ] {
            assert_eq!(repo_from_url(url).as_deref(), Some("owner/repo"), "{url}");
        }
        for url in [
            "acme/backend/api",
            "https://gitlab.com/acme/backend/api",
            "https://gitlab.com/acme/backend/api.git",
            "git@gitlab.com:acme/backend/api.git",
            "ssh://git@gitlab.com/acme/backend/api.git",
            "https://gitlab.com/acme/backend/api/-/merge_requests/3",
        ] {
            assert_eq!(repo_from_url(url).as_deref(), Some("acme/backend/api"), "{url}");
        }
        assert_eq!(repo_from_url("repo"), None);
        assert_eq!(repo_from_url("own er/repo"), None);
    }

    #[test]
    fn origins() {
        for (url, origin) in [
            ("https://gitlab.com/acme/backend/api", Some("https://gitlab.com")),
            ("git@gitlab.com:acme/api.git", Some("https://gitlab.com")),
            ("ssh://git@git.example.com:2222/acme/api.git", Some("https://git.example.com")),
            ("https://me:token@GitLab.example.com/acme/api.git", Some("https://gitlab.example.com")),
            ("https://github.com/owner/repo/pull/3", Some("https://github.com")),
            ("http://192.168.178.221:3001/alf/central", Some("http://192.168.178.221:3001")),
            ("HTTPS://git.example.com:8443/acme/api.git", Some("https://git.example.com:8443")),
            ("http://gitea.lan.example/acme/api", Some("http://gitea.lan.example")),
            ("git@github-work:owner/repo.git", None),
            ("owner/repo", None),
            ("acme/backend/api", None),
        ] {
            assert_eq!(origin_from_url(url).as_deref(), origin, "{url}");
        }
    }

    #[test]
    fn repo_links_go_to_their_host() {
        let (_dir, s) = store();
        s.create_project("api", "", Some("git@gitlab.example.com:acme/backend/api.git")).unwrap();
        s.link_repo("api", "me/api-docs").unwrap();
        s.link_repo("api", "https://gitlab.com/acme/web").unwrap();
        let p = s.link_repo("api", "http://192.168.178.221:3001/alf/central").unwrap();
        assert_eq!(p.repos, ["acme/backend/api", "me/api-docs", "acme/web", "alf/central"]);
        assert_eq!(
            p.repo_urls,
            [
                "https://gitlab.example.com/acme/backend/api",
                "https://github.com/me/api-docs",
                "https://gitlab.com/acme/web",
                "http://192.168.178.221:3001/alf/central"
            ]
        );
    }

    #[test]
    fn repo_links_saved_as_a_bare_host_still_work() {
        let (_dir, s) = store();
        let p = s.create_project("api", "", None).unwrap();
        s.conn
            .execute(
                "INSERT INTO project_repos (repo, project_id, host) VALUES ('acme/api', ?1, 'gitlab.com')",
                params![p.id],
            )
            .unwrap();
        assert_eq!(s.find_project("api").unwrap().repo_urls, ["https://gitlab.com/acme/api"]);
    }

    #[test]
    fn repos_nested_in_one_group_are_different_repos() {
        let (_dir, s) = store();
        let api = s.create_project("api", "", Some("https://gitlab.com/acme/backend/api.git")).unwrap();
        let web = s.create_project("web", "", Some("git@gitlab.com:acme/backend/web.git")).unwrap();
        assert_eq!(api.repos, ["acme/backend/api"]);
        assert_eq!(s.project_by_repo("acme/backend/web").unwrap().unwrap().id, web.id);
        assert!(s.create_project("api2", "", Some("acme/backend/api")).is_err(), "still one project per repo");
    }

    #[test]
    fn moves_several_tasks_in_one_write() {
        let (_tmp, s) = store();
        let p = s.create_project("api", "", None).unwrap().id;
        let task = |title: &str| s.create_task(p, title, "").unwrap().id;
        let (a, b, c, d, x, y) = (task("a"), task("b"), task("c"), task("d"), task("x"), task("y"));
        s.move_tasks(&[x, y], "doing", None).unwrap();
        let order =
            |status: &str| -> Vec<i64> { s.list_tasks(None, Some(status)).unwrap().iter().map(|t| t.id).collect() };

        s.move_tasks(&[c, a], "doing", Some(y)).unwrap();
        assert_eq!(order("doing"), [x, c, a, y]);
        assert_eq!(order("todo"), [b, d]);

        // To the end, within a column, and past an anchor that's moving too.
        s.move_tasks(&[x, c], "doing", None).unwrap();
        assert_eq!(order("doing"), [a, y, x, c]);
        s.move_tasks(&[a, y], "doing", Some(a)).unwrap();
        assert_eq!(order("doing"), [x, c, a, y]);

        // More moves than there is float room between two neighbours.
        let many: Vec<i64> = (0..80).map(|i| task(&format!("m{i}"))).collect();
        s.move_tasks(&many, "doing", Some(y)).unwrap();
        let doing = order("doing");
        assert_eq!(&doing[3..83], &many[..]);
        assert_eq!(doing.last(), Some(&y));

        // All or nothing.
        assert!(s.move_tasks(&[b, 99999], "doing", None).is_err());
        assert!(order("todo").contains(&b));
        assert!(s.move_tasks(&[b], "nope", None).is_err());
    }
}
