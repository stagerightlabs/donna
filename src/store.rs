//! The SQLite database.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use jiff::Timestamp;
use rusqlite::types::{Type, ValueRef};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};

use crate::item::{Attention, Item, ItemRef, Progress, Urgency};

/// Migration N takes the database from version N to N + 1. Only add to the end.
const MIGRATIONS: &[&str] = &[
    "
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
",
    "
    ALTER TABLE tasks ADD COLUMN in_progress INTEGER NOT NULL DEFAULT 0
        CHECK (in_progress IN (0, 1));
",
    // The urgency `now` becomes the day it was probably chosen.
    "
    CREATE TABLE new_attention (
        ref          TEXT PRIMARY KEY,
        due          TEXT,
        planned_for  TEXT,
        attention_at TEXT,
        urgency      TEXT CHECK (urgency IN ('soon', 'later')),
        waiting_on   TEXT,
        last_touched TEXT NOT NULL
    ) STRICT;
    INSERT INTO new_attention
    SELECT ref, due, iif(urgency = 'now', date(last_touched, 'localtime'), NULL),
           attention_at, nullif(urgency, 'now'), waiting_on, last_touched
    FROM attention;
    DROP TABLE attention;
    ALTER TABLE new_attention RENAME TO attention;
",
];

const SELECT_TASK: &str = "
    SELECT t.id, t.title, t.link, t.created_at, t.done_at, t.in_progress,
           a.due, a.planned_for, a.attention_at, a.urgency, a.waiting_on, a.last_touched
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

    pub fn add_task(
        &mut self,
        title: &str,
        link: Option<&str>,
        created_at: Timestamp,
        attention: &Attention,
    ) -> Result<Item> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO tasks (title, link, created_at) VALUES (?1, ?2, ?3)",
            params![title, link, created_at.to_string()],
        )?;
        let item_ref = ItemRef::Task(tx.last_insert_rowid());
        save_attention(&tx, &item_ref, attention)?;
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
        find_task(&self.conn, item_ref)
    }

    /// Lets `change` edit a task's progress and attention record, inside one write lock.
    /// Nothing is saved when it fails. Returns `None` when the task does not exist.
    pub fn update_task(
        &mut self,
        item_ref: &ItemRef,
        change: impl FnOnce(&mut Item) -> Result<()>,
    ) -> Result<Option<Item>> {
        let ItemRef::Task(id) = item_ref;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(mut item) = find_task(&tx, item_ref)? else {
            return Ok(None);
        };
        change(&mut item)?;
        tx.execute(
            "UPDATE tasks SET in_progress = ?2 WHERE id = ?1",
            params![id, item.progress == Progress::InProgress],
        )?;
        save_attention(&tx, item_ref, &item.attention)?;
        tx.commit()?;
        Ok(Some(item))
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
            tx.execute(
                "UPDATE attention SET last_touched = ?2 WHERE ref = ?1",
                params![item_ref.to_string(), now.to_string()],
            )?;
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

fn save_attention(conn: &Connection, item_ref: &ItemRef, attention: &Attention) -> Result<()> {
    conn.execute(
        "REPLACE INTO attention (ref, due, planned_for, attention_at, urgency, waiting_on, last_touched)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            item_ref.to_string(),
            attention.due.map(|date| date.to_string()),
            attention.planned_for.map(|date| date.to_string()),
            attention.attention_at.map(|date| date.to_string()),
            attention.urgency.map(Urgency::as_str),
            attention.waiting_on,
            attention.last_touched.to_string(),
        ],
    )?;
    Ok(())
}

fn find_task(conn: &Connection, item_ref: &ItemRef) -> Result<Option<Item>> {
    let ItemRef::Task(id) = item_ref;
    let query = format!("{SELECT_TASK} WHERE t.id = ?1");
    Ok(conn.query_row(&query, [id], read_task).optional()?)
}

fn read_task(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        item_ref: ItemRef::Task(row.get(0)?),
        title: row.get(1)?,
        link: row.get(2)?,
        created_at: parse(row, 3, str::parse)?,
        done_at: parse_optional(row, 4, str::parse)?,
        progress: if row.get(5)? { Progress::InProgress } else { Progress::NotStarted },
        attention: Attention {
            due: parse_optional(row, 6, str::parse)?,
            planned_for: parse_optional(row, 7, str::parse)?,
            attention_at: parse_optional(row, 8, str::parse)?,
            urgency: parse_optional(row, 9, |text| Urgency::from_str(text, false))?,
            waiting_on: row.get(10)?,
            last_touched: parse(row, 11, str::parse)?,
        },
    })
}

type BoxedError = Box<dyn std::error::Error + Send + Sync>;

fn parse<T, E: Into<BoxedError>>(
    row: &Row,
    column: usize,
    read: impl Fn(&str) -> Result<T, E>,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    read(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, e.into()))
}

fn parse_optional<T, E: Into<BoxedError>>(
    row: &Row,
    column: usize,
    read: impl Fn(&str) -> Result<T, E>,
) -> rusqlite::Result<Option<T>> {
    match row.get_ref(column)? {
        ValueRef::Null => Ok(None),
        _ => parse(row, column, read).map(Some),
    }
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
        let first =
            store.add_task("first", Some("ENG-1"), created, &Attention::new(created)).unwrap();
        store.add_task("second", None, created, &Attention::new(created)).unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.open_tasks().unwrap()[0], first);
        assert!(store.finish_task(&first.item_ref, finished).unwrap());
        assert!(!store.finish_task(&first.item_ref, at("2026-02-01T00:00:00Z")).unwrap());
        assert!(!store.finish_task(&ItemRef::Task(99), finished).unwrap());

        let done = store.task(&first.item_ref).unwrap().unwrap();
        assert_eq!((done.done_at, done.attention.last_touched), (Some(finished), finished));
        let open: Vec<_> = store.open_tasks().unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(open, ["second"]);
        assert_eq!(store.task(&ItemRef::Task(99)).unwrap(), None);
    }

    #[test]
    fn updates_are_saved_whole_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("donna.db")).unwrap();
        let created = at("2026-01-02T03:04:05Z");
        let added = store.add_task("task", None, created, &Attention::new(created)).unwrap();

        let full = Attention {
            due: Some("2026-02-01".parse().unwrap()),
            planned_for: Some("2026-01-10".parse().unwrap()),
            attention_at: Some("2026-01-20".parse().unwrap()),
            urgency: Some(Urgency::Soon),
            waiting_on: Some("Sam".into()),
            last_touched: at("2026-01-03T00:00:00Z"),
        };
        let updated = store.update_task(&added.item_ref, |item| {
            item.progress = Progress::InProgress;
            item.attention = full.clone();
            Ok(())
        });
        let updated = updated.unwrap().unwrap();
        assert_eq!((&updated.attention, updated.progress), (&full, Progress::InProgress));
        assert_eq!(store.task(&added.item_ref).unwrap().unwrap(), updated);

        let failed = store.update_task(&added.item_ref, |item| {
            item.attention.due = None;
            bail!("no")
        });
        assert!(failed.is_err());
        assert_eq!(store.task(&added.item_ref).unwrap().unwrap(), updated);
        assert_eq!(store.update_task(&ItemRef::Task(99), |_| Ok(())).unwrap(), None);
    }

    #[test]
    fn upgrades_a_database_from_the_first_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.execute_batch(
            "INSERT INTO tasks (title, created_at) VALUES ('old', '2026-01-02T03:04:05Z');
             INSERT INTO attention (ref, last_touched) VALUES ('task:1', '2026-01-02T03:04:05Z');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(old);

        let items = Store::open(&path).unwrap().open_tasks().unwrap();
        assert_eq!((items.len(), items[0].title.as_str()), (1, "old"));
        assert_eq!(items[0].progress, Progress::NotStarted);
        assert_eq!(items[0].attention, Attention::new(at("2026-01-02T03:04:05Z")));
    }

    #[test]
    fn the_urgency_now_becomes_a_planned_day() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        let old = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..2] {
            old.execute_batch(sql).unwrap();
        }
        old.execute_batch(
            "INSERT INTO tasks (title, created_at, in_progress)
             VALUES ('a', '2026-01-02T03:04:05Z', 1), ('b', '2026-01-02T03:04:05Z', 0);
             INSERT INTO attention (ref, due, attention_at, urgency, waiting_on, last_touched)
             VALUES ('task:1', '2026-02-01', '2026-01-20', 'now', 'Sam', '2026-01-05T12:00:00Z'),
                    ('task:2', NULL, NULL, 'soon', NULL, '2026-01-06T12:00:00Z');
             PRAGMA user_version = 2;",
        )
        .unwrap();
        drop(old);

        let items = Store::open(&path).unwrap().open_tasks().unwrap();
        let touched = at("2026-01-05T12:00:00Z");
        let expected = Attention {
            due: Some("2026-02-01".parse().unwrap()),
            planned_for: Some(touched.to_zoned_datetime(jiff::tz::TimeZone::system()).date()),
            attention_at: Some("2026-01-20".parse().unwrap()),
            urgency: None,
            waiting_on: Some("Sam".into()),
            last_touched: touched,
        };
        assert_eq!((&items[0].attention, items[0].progress), (&expected, Progress::InProgress));
        let mut soon = Attention::new(at("2026-01-06T12:00:00Z"));
        soon.urgency = Some(Urgency::Soon);
        assert_eq!(items[1].attention, soon);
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
                        let epoch = Timestamp::UNIX_EPOCH;
                        store.add_task("task", None, epoch, &Attention::new(epoch)).unwrap();
                    }
                });
            }
        });
        assert_eq!(Store::open(&path).unwrap().open_tasks().unwrap().len(), 40);
    }
}
