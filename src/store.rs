//! The SQLite database.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use jiff::Timestamp;
use rusqlite::types::Type;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};

use crate::item::{Item, ItemRef};

/// Migration N takes the database from version N to N + 1. Only add to the end.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE tasks (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        title      TEXT NOT NULL,
        link       TEXT,
        created_at TEXT NOT NULL,
        done_at    TEXT
    ) STRICT;
    CREATE TABLE attention (
        ref          TEXT PRIMARY KEY,
        due          TEXT,
        attention_at TEXT,
        urgency      TEXT CHECK (urgency IN ('now', 'soon', 'later')),
        waiting_on   TEXT,
        last_touched TEXT NOT NULL
    ) STRICT;
"];

const SELECT_TASK: &str = "
    SELECT t.id, t.title, t.link, t.created_at, t.done_at, a.last_touched
    FROM tasks t JOIN attention a ON a.ref = 'task:' || t.id";

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("could not create {}", folder.display()))?;
        }
        Self::connect(path).with_context(|| format!("could not open {}", path.display()))
    }

    fn connect(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        use_wal(&conn)?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn add_task(&mut self, title: &str, link: Option<&str>, now: Timestamp) -> Result<Item> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO tasks (title, link, created_at) VALUES (?1, ?2, ?3)",
            params![title, link, now.to_string()],
        )?;
        let item_ref = ItemRef::Task(tx.last_insert_rowid());
        touch(&tx, &item_ref, now)?;
        tx.commit()?;
        self.task(&item_ref)?.context("the new task is missing")
    }

    /// Open tasks, oldest first.
    pub fn open_tasks(&self) -> Result<Vec<Item>> {
        let mut query =
            self.conn.prepare(&format!("{SELECT_TASK} WHERE t.done_at IS NULL ORDER BY t.id"))?;
        let items = query.query_map([], read_task)?.collect::<Result<_, _>>()?;
        Ok(items)
    }

    pub fn task(&self, item_ref: &ItemRef) -> Result<Option<Item>> {
        let ItemRef::Task(id) = item_ref;
        let item = self
            .conn
            .query_row(&format!("{SELECT_TASK} WHERE t.id = ?1"), [id], read_task)
            .optional()?;
        Ok(item)
    }

    /// Returns false when the task does not exist or was already done.
    pub fn finish_task(&mut self, item_ref: &ItemRef, now: Timestamp) -> Result<bool> {
        let ItemRef::Task(id) = item_ref;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE tasks SET done_at = ?2 WHERE id = ?1 AND done_at IS NULL",
            params![id, now.to_string()],
        )?;
        if changed == 1 {
            touch(&tx, item_ref, now)?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }
}

/// SQLite can skip the busy timeout when it changes the journal mode, so retry here.
fn use_wal(conn: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return Ok(result?),
        }
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let latest = MIGRATIONS.len();
    if version(conn)? == latest {
        return Ok(());
    }
    // Read the version again inside the write lock: another process can migrate first.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = version(&tx)?;
    if current > latest {
        bail!("the database is from a newer Donna (version {current}, this one knows {latest})");
    }
    for sql in &MIGRATIONS[current..] {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", latest as i64)?;
    tx.commit()?;
    Ok(())
}

fn version(conn: &Connection) -> Result<usize> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    usize::try_from(version).context("the database has an invalid version")
}

fn touch(conn: &Connection, item_ref: &ItemRef, now: Timestamp) -> Result<()> {
    conn.execute(
        "INSERT INTO attention (ref, last_touched) VALUES (?1, ?2)
         ON CONFLICT (ref) DO UPDATE SET last_touched = excluded.last_touched",
        params![item_ref.to_string(), now.to_string()],
    )?;
    Ok(())
}

fn read_task(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        item_ref: ItemRef::Task(row.get(0)?),
        title: row.get(1)?,
        link: row.get(2)?,
        created_at: parse_time(3, row.get(3)?)?,
        done_at: row.get::<_, Option<String>>(4)?.map(|t| parse_time(4, t)).transpose()?,
        last_touched: parse_time(5, row.get(5)?)?,
    })
}

fn parse_time(column: usize, text: String) -> rusqlite::Result<Timestamp> {
    text.parse()
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn tasks_survive_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/donna.db");
        let created = at("2026-01-02T03:04:05Z");
        let finished = at("2026-01-03T00:00:00Z");

        let mut store = Store::open(&path).unwrap();
        let first = store.add_task("first", Some("ENG-1"), created).unwrap();
        store.add_task("second", None, created).unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.open_tasks().unwrap()[0], first);
        assert!(store.finish_task(&first.item_ref, finished).unwrap());
        assert!(!store.finish_task(&first.item_ref, at("2026-02-01T00:00:00Z")).unwrap());
        assert!(!store.finish_task(&ItemRef::Task(99), finished).unwrap());

        let done = store.task(&first.item_ref).unwrap().unwrap();
        assert_eq!((done.done_at, done.last_touched), (Some(finished), finished));
        let open: Vec<_> = store.open_tasks().unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(open, ["second"]);
        assert_eq!(store.task(&ItemRef::Task(99)).unwrap(), None);
    }

    #[test]
    fn refuses_a_database_from_a_newer_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        Store::open(&path).unwrap().conn.pragma_update(None, "user_version", 99).unwrap();
        let error = format!("{:#}", Store::open(&path).err().unwrap());
        assert!(error.contains("newer Donna"), "{error}");
    }

    #[test]
    fn many_writers_can_create_and_use_one_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let mut store = Store::open(&path).unwrap();
                    for _ in 0..5 {
                        store.add_task("task", None, Timestamp::UNIX_EPOCH).unwrap();
                    }
                });
            }
        });
        assert_eq!(Store::open(&path).unwrap().open_tasks().unwrap().len(), 40);
    }
}
