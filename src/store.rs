//! The SQLite database.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use jiff::Timestamp;
use rusqlite::types::{Type, ValueRef};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Row, Savepoint, Transaction, TransactionBehavior,
    params,
};

use crate::backup::{AttentionRecord, Backup, DocRecord, Records, TaskRecord};
use crate::blockers::{Blockers, TaskState, saved_ref};
use crate::docs::{self, Doc, DocFile, LinkedTask, Scan};
use crate::item::{AttachedTask, Attention, Item, ItemRef, Progress, Project, Urgency};
use crate::paths::from_home;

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
    "
    ALTER TABLE attention ADD COLUMN project TEXT;
",
    // The first order is the one that TODAY had before: by deadline, then age.
    "
    ALTER TABLE attention ADD COLUMN position INTEGER;
    UPDATE attention SET position = numbered.position
    FROM (
        SELECT a.ref, row_number() OVER (ORDER BY a.due IS NULL, a.due, t.id) AS position
        FROM tasks t JOIN attention a ON a.ref = 'task:' || t.id
        WHERE t.done_at IS NULL
    ) AS numbered
    WHERE attention.ref = numbered.ref;
",
    // An identity is empty when the disk can't tell a file from another one. See `docs.rs`.
    "
    CREATE TABLE docs (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        path        TEXT NOT NULL,
        title       TEXT NOT NULL,
        folder      TEXT,
        created_at  TEXT NOT NULL,
        done_at     TEXT,
        gone_at     TEXT,
        in_progress INTEGER NOT NULL DEFAULT 0 CHECK (in_progress IN (0, 1))
    ) STRICT;
    CREATE TABLE doc_files (
        doc      INTEGER NOT NULL REFERENCES docs (id),
        path     TEXT NOT NULL,
        identity TEXT,
        PRIMARY KEY (doc, path)
    ) STRICT;
",
    // An attached task is the same item as its doc, and the doc has the attention record.
    "
    ALTER TABLE tasks ADD COLUMN doc INTEGER REFERENCES docs (id);
    CREATE UNIQUE INDEX tasks_doc ON tasks (doc);
",
];

/// Tasks and docs in one shape. A task that is attached to a doc is not an item of its own.
const ITEMS: &str = "
    (SELECT 'task:' || id AS ref, 0 AS kind, id, title, link, created_at, done_at, in_progress,
            NULL AS task, NULL AS task_link
     FROM tasks WHERE doc IS NULL
     UNION ALL
     SELECT 'doc:' || d.id, 1, d.id, coalesce(t.title, d.title), d.path,
            coalesce(min(t.created_at, d.created_at), d.created_at), d.done_at, d.in_progress,
            'task:' || t.id, t.link
     FROM docs d LEFT JOIN tasks t ON t.doc = d.id)";

/// A doc has no position while its folder is not a source, or its file is not a plan. It is hidden
/// until that changes back.
const IS_OPEN: &str = "i.done_at IS NULL AND a.position IS NOT NULL";

fn select_items(rest: &str) -> String {
    format!(
        "SELECT i.ref, i.title, i.link, i.created_at, i.done_at, i.in_progress,
                a.due, a.planned_for, a.attention_at, a.urgency, a.waiting_on, a.project,
                a.last_touched, a.position, i.task, i.task_link
         FROM {ITEMS} i JOIN attention a ON a.ref = i.ref {rest}"
    )
}

/// The table that has the item, and its number there. Expects a ref from `resolve`.
fn table(item_ref: &ItemRef) -> (&'static str, i64) {
    match item_ref {
        ItemRef::Task(id) => ("tasks", *id),
        ItemRef::Doc(id) => ("docs", *id),
        ItemRef::Row(row_id) => unreachable!("{row_id} was not resolved"),
    }
}

/// The ref of the item that a ref leads to: the doc for a task that is attached to one, and the
/// only item that has a row ID.
fn resolve(conn: &Connection, item_ref: &ItemRef) -> Result<ItemRef> {
    let row_id = match item_ref {
        ItemRef::Doc(_) => return Ok(item_ref.clone()),
        ItemRef::Task(id) => {
            let doc = "SELECT doc FROM tasks WHERE id = ?1 AND doc IS NOT NULL";
            let doc = conn.query_row(doc, [id], |row| row.get(0)).optional()?;
            return Ok(doc.map_or_else(|| item_ref.clone(), ItemRef::Doc));
        }
        ItemRef::Row(row_id) => row_id,
    };
    let mut found = Vec::new();
    for state in find_blockers(conn)?.with_row(row_id) {
        found.extend(find_item(conn, &state.item_ref)?);
    }
    // The work can have been done before under the same row.
    if found.iter().any(|item| item.done_at.is_none()) {
        found.retain(|item| item.done_at.is_none());
    }
    match found.as_slice() {
        [] => bail!("no task links to {row_id}, and no doc has it in its name"),
        [item] => Ok(item.item_ref.clone()),
        items => {
            let items =
                items.iter().map(|item| format!("\n  {}  {}", item.item_ref.short(), item.title));
            bail!("{row_id} can mean several items. Use one of these:{}", items.collect::<String>())
        }
    }
}

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Store {
    conn: Connection,
    /// The source folders that name a project, from the last scan.
    projects: Projects,
}

type Projects = Vec<(PathBuf, Project)>;

/// One change to the database, which is undone unless it is committed.
enum Write<'a> {
    Whole(Transaction<'a>),
    /// A part of a batch. SQLite refuses a transaction inside another.
    Part(Savepoint<'a>),
}

impl<'a> Write<'a> {
    fn begin(conn: &'a mut Connection) -> rusqlite::Result<Self> {
        if conn.is_autocommit() {
            conn.transaction_with_behavior(TransactionBehavior::Immediate).map(Self::Whole)
        } else {
            conn.savepoint().map(Self::Part)
        }
    }

    fn commit(self) -> rusqlite::Result<()> {
        match self {
            Self::Whole(tx) => tx.commit(),
            Self::Part(savepoint) => savepoint.commit(),
        }
    }
}

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Whole(tx) => tx,
            Self::Part(savepoint) => savepoint,
        }
    }
}

/// Undoes an open batch when it is dropped, also after a panic.
struct Batch<'a, T: AsMut<Store>>(&'a mut T);

impl<T: AsMut<Store>> Drop for Batch<'_, T> {
    fn drop(&mut self) {
        let conn = &self.0.as_mut().conn;
        if !conn.is_autocommit() {
            // Nothing can be done about an error here. Closing the database undoes it too.
            let _ = conn.execute_batch("ROLLBACK");
        }
    }
}

impl AsMut<Store> for Store {
    fn as_mut(&mut self) -> &mut Store {
        self
    }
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
        Ok(Self { conn, projects: Vec::new() })
    }

    /// Saves everything that `work` does as one change, or nothing when it fails. It holds the
    /// write lock from the start, so no other process can change a task halfway through.
    /// `owner` is the store, or whatever holds it.
    pub fn batch<O: AsMut<Store>, T>(
        owner: &mut O,
        work: impl FnOnce(&mut O) -> Result<T>,
    ) -> Result<T> {
        owner.as_mut().conn.execute_batch("BEGIN IMMEDIATE")?;
        let batch = Batch(owner);
        let result = work(batch.0)?;
        batch.0.as_mut().conn.execute_batch("COMMIT")?;
        Ok(result)
    }

    /// Adds a task at the bottom of the order.
    pub fn add_task(
        &mut self,
        title: &str,
        link: Option<&str>,
        created_at: Timestamp,
        attention: &Attention,
    ) -> Result<Item> {
        let tx = Write::begin(&mut self.conn)?;
        tx.execute(
            "INSERT INTO tasks (title, link, created_at) VALUES (?1, ?2, ?3)",
            params![title, link, created_at.to_string()],
        )?;
        let item_ref = ItemRef::Task(tx.last_insert_rowid());
        let attention = Attention { position: Some(bottom(&tx)?), ..attention.clone() };
        save_attention(&tx, &item_ref, &attention)?;
        if link.is_some() {
            attach_tasks(&tx, &self.projects, created_at)?;
        }
        tx.commit()?;
        self.item(&item_ref)?.context("the new task is missing")
    }

    /// Open tasks and docs, in their shared order.
    pub fn open_items(&self) -> Result<Vec<Item>> {
        find_open_items(&self.conn)
    }

    /// Finished tasks and docs, the newest first.
    pub fn finished_items(&self) -> Result<Vec<Item>> {
        let query =
            select_items("WHERE i.done_at IS NOT NULL ORDER BY i.done_at DESC, i.kind, i.id DESC");
        let mut query = self.conn.prepare(&query)?;
        let items = query.query_map([], read_item)?.collect::<Result<_, _>>()?;
        Ok(items)
    }

    /// Lets `change` put the open items in a new order, inside one write lock.
    /// It must return the ref of each one. Nothing is saved when it fails.
    pub fn reorder(
        &mut self,
        change: impl FnOnce(Vec<Item>) -> Result<Vec<ItemRef>>,
    ) -> Result<()> {
        let tx = Write::begin(&mut self.conn)?;
        let order = change(find_open_items(&tx)?)?;
        for (i, item_ref) in order.iter().enumerate() {
            tx.execute(
                "UPDATE attention SET position = ?2 WHERE ref = ?1",
                params![item_ref.to_string(), i as i64 + 1],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Returns `None` for a doc that is hidden, too. The ref of an attached task leads to its doc.
    pub fn item(&self, item_ref: &ItemRef) -> Result<Option<Item>> {
        find_item(&self.conn, &resolve(&self.conn, item_ref)?)
    }

    /// Lets `change` edit an item's title, link, progress and attention record, inside one
    /// write lock. The title and link of a doc come from its file, so they are not saved here. Those
    /// of its task are.
    /// Nothing is saved when it fails. Returns `None` when the item does not exist.
    pub fn update_item(
        &mut self,
        item_ref: &ItemRef,
        change: impl FnOnce(&mut Item) -> Result<()>,
    ) -> Result<Option<Item>> {
        let tx = Write::begin(&mut self.conn)?;
        let main_ref = resolve(&tx, item_ref)?;
        let Some(mut item) = find_item(&tx, &main_ref)? else {
            return Ok(None);
        };
        let task_link = |item: &Item| match &item.task {
            Some(task) => task.link.clone(),
            None => item.link.clone(),
        };
        let old_link = task_link(&item);
        change(&mut item)?;
        let new_link = task_link(&item);
        let (table, id) = table(&main_ref);
        tx.execute(
            &format!("UPDATE {table} SET in_progress = ?2 WHERE id = ?1"),
            params![id, item.progress == Progress::InProgress],
        )?;
        if let ItemRef::Task(id) = item.task.as_ref().map_or(&main_ref, |task| &task.item_ref) {
            tx.execute(
                "UPDATE tasks SET title = ?2, link = ?3 WHERE id = ?1",
                params![id, item.title, new_link],
            )?;
        }
        save_attention(&tx, &main_ref, &item.attention)?;
        if new_link != old_link {
            attach_tasks(&tx, &self.projects, item.attention.last_touched)?;
            // The ref can lead to another item now.
            item = find_item(&tx, &resolve(&tx, item_ref)?)?.context("the item is missing")?;
        }
        tx.commit()?;
        Ok(Some(item))
    }

    /// Returns false when the item does not exist or was already done.
    pub fn finish_item(&mut self, item_ref: &ItemRef, now: Timestamp) -> Result<bool> {
        let tx = Write::begin(&mut self.conn)?;
        let item_ref = &resolve(&tx, item_ref)?;
        let (table, id) = table(item_ref);
        let changed = tx.execute(
            &format!("UPDATE {table} SET done_at = ?2 WHERE id = ?1 AND done_at IS NULL"),
            params![id, now.to_string()],
        )?;
        if changed == 1 {
            tx.execute(
                "UPDATE attention SET last_touched = ?2, position = NULL WHERE ref = ?1",
                params![item_ref.to_string(), now.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Opens a finished item again, at the bottom of the order. Fails for a doc with no files,
    /// because the next scan would close it again.
    /// Returns false when the item does not exist or is open.
    pub fn reopen_item(&mut self, item_ref: &ItemRef, now: Timestamp) -> Result<bool> {
        let tx = Write::begin(&mut self.conn)?;
        let item_ref = &resolve(&tx, item_ref)?;
        let (table, id) = table(item_ref);
        if let ItemRef::Doc(id) = item_ref {
            let gone = "SELECT path FROM docs WHERE id = ?1 AND gone_at IS NOT NULL";
            let gone: Option<String> = tx.query_row(gone, [id], |row| row.get(0)).optional()?;
            if let Some(path) = gone {
                let path = from_home(path);
                bail!(
                    "the files of {item_ref} are gone. To bring it back, restore {path}, \
                     for example from the trash"
                );
            }
        }
        let changed = tx.execute(
            &format!("UPDATE {table} SET done_at = NULL WHERE id = ?1 AND done_at IS NOT NULL"),
            [id],
        )?;
        if changed == 1 {
            tx.execute(
                "UPDATE attention SET last_touched = ?2,
                     position = (SELECT coalesce(max(position), 0) + 1 FROM attention)
                 WHERE ref = ?1",
                params![item_ref.to_string(), now.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Removes a task and its attention record. A doc that it was attached to stays.
    /// Returns false when the task does not exist.
    pub fn delete_task(&mut self, item_ref: &ItemRef) -> Result<bool> {
        let ItemRef::Task(id) = item_ref else { bail!("{item_ref} is not a task") };
        let tx = Write::begin(&mut self.conn)?;
        let changed = tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM attention WHERE ref = ?1", [item_ref.to_string()])?;
        tx.commit()?;
        Ok(changed == 1)
    }

    /// What waits need to know about every task and doc, from the oldest to the newest.
    pub fn blockers(&self) -> Result<Blockers> {
        find_blockers(&self.conn)
    }

    /// The names of the projects, in order. Finished items count only when `all` is set.
    pub fn projects(&self, all: bool) -> Result<Vec<Project>> {
        let mut query = self.conn.prepare(&format!(
            "SELECT DISTINCT a.project FROM {ITEMS} i JOIN attention a ON a.ref = i.ref
                 WHERE a.project IS NOT NULL AND (?1 OR {IS_OPEN}) ORDER BY a.project"
        ))?;
        let projects =
            query.query_map([all], |row| parse(row, 0, str::parse))?.collect::<Result<_, _>>()?;
        Ok(projects)
    }

    /// Saves what a scan found, and attaches tasks to docs. Most scans change nothing, and then
    /// this writes nothing.
    pub fn update_docs(&mut self, scan: &Scan, now: Timestamp) -> Result<()> {
        self.projects.clone_from(&scan.projects);
        let known = find_docs(&self.conn)?;
        let (docs, _) = docs::update(&known, scan, now);
        if docs == known {
            let tasks = find_linked_tasks(&self.conn)?;
            let wanted = docs::attach(&known, &docs, &tasks);
            let mut pairs = tasks.iter().zip(wanted);
            let is_same = pairs.all(|(task, doc)| task.doc == doc.and_then(|i| docs[i].id));
            if is_same && find_touched(&self.conn, &docs, scan, now)?.is_empty() {
                return Ok(());
            }
        }
        let tx = Write::begin(&mut self.conn)?;
        // Another process can save the same scan first.
        let known = find_docs(&tx)?;
        let (docs, moves) = docs::update(&known, scan, now);
        save_docs(&tx, &self.projects, &known, &docs, &moves, now)?;
        for (id, time) in find_touched(&tx, &find_docs(&tx)?, scan, now)? {
            tx.execute(
                "UPDATE attention SET last_touched = ?2 WHERE ref = ?1",
                params![ItemRef::Doc(id).to_string(), time.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The paths of the plans of a doc. Empty when its files are gone.
    pub fn plan_files(&self, doc: i64) -> Result<Vec<String>> {
        let mut query = self.conn.prepare(
            "SELECT f.path FROM doc_files f JOIN docs d ON d.id = f.doc
             WHERE d.id = ?1 AND d.gone_at IS NULL ORDER BY f.path",
        )?;
        let paths = query.query_map([doc], |row| row.get(0))?.collect::<Result<_, _>>()?;
        Ok(paths)
    }

    /// Every task, doc and attention record, as they are at one moment.
    pub fn export(&self) -> Result<Records> {
        let tx = self.conn.unchecked_transaction()?;
        let tasks = tx
            .prepare(
                "SELECT id, title, link, created_at, done_at, in_progress, doc
                 FROM tasks ORDER BY id",
            )?
            .query_map([], |row| {
                Ok(TaskRecord {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    link: row.get(2)?,
                    created_at: parse(row, 3, str::parse)?,
                    done_at: parse_optional(row, 4, str::parse)?,
                    in_progress: row.get(5)?,
                    doc: row.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let docs = tx
            .prepare(
                "SELECT id, path, title, created_at, done_at, gone_at, in_progress
                 FROM docs ORDER BY id",
            )?
            .query_map([], |row| {
                Ok(DocRecord {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    title: row.get(2)?,
                    created_at: parse(row, 3, str::parse)?,
                    done_at: parse_optional(row, 4, str::parse)?,
                    gone_at: parse_optional(row, 5, str::parse)?,
                    in_progress: row.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        // The length puts task:2 before task:10.
        let attention = tx
            .prepare(
                "SELECT ref, due, planned_for, attention_at, urgency, waiting_on, project,
                        last_touched, position
                 FROM attention ORDER BY ref LIKE 'doc:%', length(ref), ref",
            )?
            .query_map([], |row| {
                Ok(AttentionRecord::new(parse(row, 0, str::parse)?, read_attention(row, 1)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(Records { tasks, docs, attention })
    }

    /// Fills an empty database, or changes nothing. Expects a backup that was checked.
    pub fn import(&mut self, backup: &Backup) -> Result<()> {
        let path = self.conn.path().unwrap_or_default().to_owned();
        let tx = Write::begin(&mut self.conn)?;
        let used: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM tasks) OR EXISTS (SELECT 1 FROM docs)
                 OR EXISTS (SELECT 1 FROM attention)",
            [],
            |row| row.get(0),
        )?;
        if used {
            bail!(
                "import needs an empty database, and {path} has tasks or docs. \
                 Move it away first, with its -wal and -shm files."
            );
        }
        let Backup { tasks, docs, attention, .. } = backup;
        // The next scan finds the files again by their paths.
        for doc in docs {
            tx.execute(
                "INSERT INTO docs (id, path, title, created_at, done_at, gone_at, in_progress)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    doc.id,
                    doc.path,
                    doc.title,
                    doc.created_at.to_string(),
                    doc.done_at.map(|time| time.to_string()),
                    doc.gone_at.map(|time| time.to_string()),
                    doc.in_progress,
                ],
            )?;
        }
        for task in tasks {
            tx.execute(
                "INSERT INTO tasks (id, title, link, created_at, done_at, in_progress, doc)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    task.id,
                    task.title,
                    task.link,
                    task.created_at.to_string(),
                    task.done_at.map(|time| time.to_string()),
                    task.in_progress,
                    task.doc,
                ],
            )?;
        }
        for record in attention {
            save_attention(&tx, &record.item_ref, &record.attention())?;
        }
        // A wait can name a deleted task. A new task must not get that number.
        let waits = attention.iter().filter_map(|record| record.waiting_on.as_deref());
        let deleted = waits.filter_map(saved_ref).filter_map(|item_ref| match item_ref {
            ItemRef::Task(id) => Some(id),
            ItemRef::Doc(_) | ItemRef::Row(_) => None,
        });
        if let Some(id) = deleted.max() {
            tx.execute("UPDATE sqlite_sequence SET seq = max(seq, ?1) WHERE name = 'tasks'", [id])?;
        }
        tx.commit()?;
        Ok(())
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
        "REPLACE INTO attention (ref, due, planned_for, attention_at, urgency, waiting_on, project,
                                 last_touched, position)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            item_ref.to_string(),
            attention.due.map(|date| date.to_string()),
            attention.planned_for.map(|date| date.to_string()),
            attention.attention_at.map(|date| date.to_string()),
            attention.urgency.map(Urgency::as_str),
            attention.waiting_on,
            attention.project.as_ref().map(|project| project.to_string()),
            attention.last_touched.to_string(),
            attention.position,
        ],
    )?;
    Ok(())
}

/// The position below every item.
fn bottom(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT coalesce(max(position), 0) + 1 FROM attention", [], |row| row.get(0))
}

fn find_open_items(conn: &Connection) -> Result<Vec<Item>> {
    let query = select_items(&format!("WHERE {IS_OPEN} ORDER BY a.position, i.kind, i.id"));
    let items = conn.prepare(&query)?.query_map([], read_item)?.collect::<Result<_, _>>()?;
    Ok(items)
}

fn find_item(conn: &Connection, item_ref: &ItemRef) -> Result<Option<Item>> {
    let query = select_items(&format!("WHERE i.ref = ?1 AND (i.done_at IS NOT NULL OR {IS_OPEN})"));
    Ok(conn.query_row(&query, [item_ref.to_string()], read_item).optional()?)
}

fn read_item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        item_ref: parse(row, 0, str::parse)?,
        title: row.get(1)?,
        link: row.get(2)?,
        task: parse_optional(row, 14, str::parse)?
            .map(|item_ref| Ok::<_, rusqlite::Error>(AttachedTask { item_ref, link: row.get(15)? }))
            .transpose()?,
        created_at: parse(row, 3, str::parse)?,
        done_at: parse_optional(row, 4, str::parse)?,
        progress: if row.get(5)? { Progress::InProgress } else { Progress::NotStarted },
        attention: read_attention(row, 6)?,
    })
}

fn find_docs(conn: &Connection) -> Result<Vec<Doc>> {
    let mut docs = conn
        .prepare(
            "SELECT d.id, d.path, d.title, d.folder, d.done_at, d.gone_at, a.position IS NOT NULL
             FROM docs d JOIN attention a ON a.ref = 'doc:' || d.id ORDER BY d.id",
        )?
        .query_map([], |row| {
            Ok(Doc {
                id: row.get(0)?,
                place: docs::Place {
                    path: row.get(1)?,
                    title: row.get(2)?,
                    folder: row.get(3)?,
                    files: Vec::new(),
                },
                done_at: parse_optional(row, 4, str::parse)?,
                gone_at: parse_optional(row, 5, str::parse)?,
                is_listed: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut query =
        conn.prepare("SELECT path, identity FROM doc_files WHERE doc = ?1 ORDER BY path")?;
    for doc in &mut docs {
        let files = query
            .query_map([doc.id], |row| Ok(DocFile { path: row.get(0)?, identity: row.get(1)? }))?;
        doc.place.files = files.collect::<Result<_, _>>()?;
    }
    Ok(docs)
}

/// The open docs with a plan that changed after the doc was touched, and when. An edit of a plan
/// is work on it.
fn find_touched(
    conn: &Connection,
    docs: &[Doc],
    scan: &Scan,
    now: Timestamp,
) -> Result<Vec<(i64, Timestamp)>> {
    let mut touched = Vec::new();
    for doc in docs.iter().filter(|doc| doc.is_listed) {
        let times = doc.place.files.iter().filter_map(|file| scan.modified.get(&file.path));
        let (Some(id), Some(newest)) = (doc.id, times.max()) else { continue };
        // A clock can be wrong, and a time in the future would hide a stale doc.
        let newest = (*newest).min(now);
        if find_attention(conn, &ItemRef::Doc(id))?.last_touched < newest {
            touched.push((id, newest));
        }
    }
    Ok(touched)
}

fn find_blockers(conn: &Connection) -> Result<Blockers> {
    let docs = find_docs(conn)?;
    let mut query = conn.prepare(&format!(
        "SELECT i.ref, i.task, iif(i.kind = 0, i.link, i.task_link), a.waiting_on,
                i.done_at IS NOT NULL
         FROM {ITEMS} i JOIN attention a ON a.ref = i.ref ORDER BY i.kind, i.id"
    ))?;
    let states = query.query_map([], |row| {
        let item_ref = parse(row, 0, str::parse)?;
        let doc = docs.iter().find(|doc| doc.id.map(ItemRef::Doc).as_ref() == Some(&item_ref));
        Ok(TaskState {
            item_ref,
            task: parse_optional(row, 1, str::parse)?,
            link: row.get(2)?,
            rows: doc.map(|doc| doc.place.row_ids()).unwrap_or_default(),
            waiting_on: row.get(3)?,
            is_done: row.get(4)?,
        })
    })?;
    Ok(Blockers::new(states.collect::<Result<_, _>>()?))
}

fn find_linked_tasks(conn: &Connection) -> Result<Vec<LinkedTask>> {
    let mut query = conn.prepare(
        "SELECT id, coalesce(link, ''), doc, done_at IS NOT NULL FROM tasks
         WHERE link IS NOT NULL OR doc IS NOT NULL ORDER BY id",
    )?;
    let tasks = query.query_map([], |row| {
        Ok(LinkedTask {
            id: row.get(0)?,
            link: row.get(1)?,
            doc: row.get(2)?,
            is_done: row.get(3)?,
        })
    })?;
    Ok(tasks.collect::<Result<_, _>>()?)
}

/// Attaches tasks to docs after the link of a task changed.
fn attach_tasks(conn: &Connection, projects: &Projects, now: Timestamp) -> Result<()> {
    let docs = find_docs(conn)?;
    save_docs(conn, projects, &docs, &docs, &[], now)
}

/// The project that a doc at `path` starts in.
fn first_project(projects: &Projects, path: &str) -> Option<Project> {
    let found = projects.iter().find(|(folder, _)| Path::new(path).starts_with(folder));
    found.map(|(_, project)| project.clone())
}

/// Saves the docs after a scan, with the links and the tasks that follow them.
fn save_docs(
    conn: &Connection,
    projects: &Projects,
    known: &[Doc],
    docs: &[Doc],
    moves: &[(String, String)],
    now: Timestamp,
) -> Result<()> {
    let mut tasks = find_linked_tasks(conn)?;
    for task in &mut tasks {
        if let Some(link) = docs::moved_link(&task.link, moves) {
            conn.execute("UPDATE tasks SET link = ?2 WHERE id = ?1", params![task.id, link])?;
            task.link = link;
        }
    }
    let wanted = docs::attach(known, docs, &tasks);
    let changed: Vec<_> = tasks
        .iter()
        .zip(wanted)
        .filter(|(task, doc)| {
            task.doc.is_some() != doc.is_some() || task.doc != doc.and_then(|i| docs[i].id)
        })
        .collect();
    // Before a doc is hidden or closed, because the task takes its place in the order.
    for (task, _) in &changed {
        if let Some(id) = task.doc {
            let doc = docs.iter().find(|doc| doc.id == Some(id));
            let project = doc.and_then(|doc| first_project(projects, &doc.place.path));
            detach(conn, task.id, id, project)?;
        }
    }
    let mut ids = Vec::new();
    for (i, doc) in docs.iter().enumerate() {
        let old = known.get(i);
        ids.push(match doc.id {
            Some(id) if old == Some(doc) => id,
            _ => save_doc(conn, projects, doc, old.is_some_and(|doc| doc.is_listed), now)?,
        });
    }
    for (task, doc) in &changed {
        if let Some(i) = doc {
            join(conn, task.id, ids[*i], first_project(projects, &docs[*i].place.path))?;
        }
    }
    Ok(())
}

fn find_attention(conn: &Connection, item_ref: &ItemRef) -> Result<Attention> {
    let query = "SELECT due, planned_for, attention_at, urgency, waiting_on, project, last_touched,
                        position
                 FROM attention WHERE ref = ?1";
    Ok(conn.query_row(query, [item_ref.to_string()], |row| read_attention(row, 0))?)
}

/// Attaches a task to a doc, which gets one record from the two. A choice about the doc wins over
/// one about the task, except that the earlier deadline counts. The project of its folder, which
/// is `first`, is no choice.
fn join(conn: &Connection, task: i64, doc: i64, first: Option<Project>) -> Result<()> {
    let refs = [ItemRef::Task(task), ItemRef::Doc(doc)];
    let (of_task, of_doc) = (find_attention(conn, &refs[0])?, find_attention(conn, &refs[1])?);
    let started = "SELECT in_progress FROM docs WHERE id = ?1";
    let is_chosen = conn.query_row(started, [doc], |row| row.get::<_, bool>(0))?
        || of_doc.planned_for.is_some()
        || of_doc.attention_at.is_some()
        || of_doc.urgency.is_some()
        || of_doc.waiting_on.is_some();
    let due = [of_task.due, of_doc.due].into_iter().flatten().min();
    let chosen = of_doc.project.clone().filter(|project| Some(project) != first.as_ref());
    let project = chosen.or(of_task.project.clone()).or(of_doc.project.clone());
    let last_touched = of_task.last_touched;
    let mut attention = if is_chosen { of_doc } else { of_task };
    (attention.due, attention.project) = (due, project);
    // Now they are one item, which can't wait on itself.
    attention.waiting_on =
        attention.waiting_on.filter(|who| saved_ref(who).is_none_or(|who| !refs.contains(&who)));
    if !is_chosen {
        conn.execute(
            "UPDATE docs SET in_progress = (SELECT in_progress FROM tasks WHERE id = ?1)
             WHERE id = ?2",
            [task, doc],
        )?;
    }
    save_attention(conn, &refs[1], &attention)?;
    save_attention(conn, &refs[0], &Attention::new(last_touched))?;
    conn.execute("UPDATE tasks SET doc = ?2, in_progress = 0 WHERE id = ?1", [task, doc])?;
    Ok(())
}

/// Makes a task its own item again. It takes the record with it, because it is the work that the
/// choices were about, and the doc starts over, in `project`.
fn detach(conn: &Connection, task: i64, doc: i64, project: Option<Project>) -> Result<()> {
    let doc_ref = ItemRef::Doc(doc);
    let mut attention = find_attention(conn, &doc_ref)?;
    let mut blank = Attention { project, ..Attention::new(attention.last_touched) };
    if attention.position.is_some() {
        blank.position = Some(bottom(conn)?);
    } else {
        // A backup can have a hidden doc.
        attention.position = Some(bottom(conn)?);
    }
    save_attention(conn, &doc_ref, &blank)?;
    save_attention(conn, &ItemRef::Task(task), &attention)?;
    conn.execute(
        "UPDATE tasks SET doc = NULL, in_progress = (SELECT in_progress FROM docs WHERE id = ?2)
         WHERE id = ?1",
        [task, doc],
    )?;
    conn.execute("UPDATE docs SET in_progress = 0 WHERE id = ?1", [doc])?;
    Ok(())
}

/// Saves a doc that is new or that changed. A doc that starts to be listed goes to the bottom.
/// Returns its number.
fn save_doc(
    conn: &Connection,
    projects: &Projects,
    doc: &Doc,
    was_listed: bool,
    now: Timestamp,
) -> Result<i64> {
    let id = match doc.id {
        Some(id) => id,
        None => {
            conn.execute(
                "INSERT INTO docs (path, title, created_at) VALUES ('', '', ?1)",
                [now.to_string()],
            )?;
            let id = conn.last_insert_rowid();
            let project = first_project(projects, &doc.place.path);
            save_attention(conn, &ItemRef::Doc(id), &Attention { project, ..Attention::new(now) })?;
            id
        }
    };
    let time = |time: Option<Timestamp>| time.map(|time| time.to_string());
    conn.execute(
        "UPDATE docs SET path = ?2, title = ?3, folder = ?4, done_at = ?5, gone_at = ?6
         WHERE id = ?1",
        params![
            id,
            doc.place.path,
            doc.place.title,
            doc.place.folder,
            time(doc.done_at),
            time(doc.gone_at)
        ],
    )?;
    conn.execute("DELETE FROM doc_files WHERE doc = ?1", [id])?;
    for file in &doc.place.files {
        conn.execute(
            "INSERT INTO doc_files (doc, path, identity) VALUES (?1, ?2, ?3)",
            params![id, file.path, file.identity],
        )?;
    }
    if was_listed != doc.is_listed {
        let position = if doc.is_listed { Some(bottom(conn)?) } else { None };
        conn.execute(
            "UPDATE attention SET position = ?2 WHERE ref = ?1",
            params![ItemRef::Doc(id).to_string(), position],
        )?;
    }
    Ok(id)
}

/// Reads the columns from `due` to `position`. `due` is column `first`.
fn read_attention(row: &Row, first: usize) -> rusqlite::Result<Attention> {
    Ok(Attention {
        due: parse_optional(row, first, str::parse)?,
        planned_for: parse_optional(row, first + 1, str::parse)?,
        attention_at: parse_optional(row, first + 2, str::parse)?,
        urgency: parse_optional(row, first + 3, |text| Urgency::from_str(text, false))?,
        waiting_on: row.get(first + 4)?,
        project: parse_optional(row, first + 5, str::parse)?,
        last_touched: parse(row, first + 6, str::parse)?,
        position: row.get(first + 7)?,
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
    use crate::sources::Folder;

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
        assert_eq!(store.open_items().unwrap()[0], first);
        assert!(store.finish_item(&first.item_ref, finished).unwrap());
        assert!(!store.finish_item(&first.item_ref, at("2026-02-01T00:00:00Z")).unwrap());
        assert!(!store.finish_item(&ItemRef::Task(99), finished).unwrap());

        let done = store.item(&first.item_ref).unwrap().unwrap();
        assert_eq!((done.done_at, done.attention.last_touched), (Some(finished), finished));
        let open: Vec<_> = store.open_items().unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(open, ["second"]);
        assert_eq!(store.item(&ItemRef::Task(99)).unwrap(), None);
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
            project: Some("home".parse().unwrap()),
            last_touched: at("2026-01-03T00:00:00Z"),
            position: Some(1),
        };
        let updated = store.update_item(&added.item_ref, |item| {
            item.title = "renamed".into();
            item.link = Some("ENG-1".into());
            item.progress = Progress::InProgress;
            item.attention = full.clone();
            Ok(())
        });
        let updated = updated.unwrap().unwrap();
        assert_eq!((&updated.attention, updated.progress), (&full, Progress::InProgress));
        assert_eq!((updated.title.as_str(), updated.link.as_deref()), ("renamed", Some("ENG-1")));
        assert_eq!(store.item(&added.item_ref).unwrap().unwrap(), updated);

        let failed = store.update_item(&added.item_ref, |item| {
            item.attention.due = None;
            bail!("no")
        });
        assert!(failed.is_err());
        assert_eq!(store.item(&added.item_ref).unwrap().unwrap(), updated);
        assert_eq!(store.update_item(&ItemRef::Task(99), |_| Ok(())).unwrap(), None);
    }

    #[test]
    fn a_batch_is_saved_whole_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        let mut store = Store::open(&path).unwrap();
        let now = at("2026-01-02T03:04:05Z");
        for title in ["a", "b", "c"] {
            store.add_task(title, None, now, &Attention::new(now)).unwrap();
        }
        let before = store.export().unwrap();
        // Every kind of write, and then a failure in the last one.
        let work = |store: &mut Store| {
            store.finish_item(&ItemRef::Task(1), now)?;
            store.reopen_item(&ItemRef::Task(1), now)?;
            store.delete_task(&ItemRef::Task(2))?;
            store.add_task("d", None, now, &Attention::new(now))?;
            store.reorder(|items| Ok(items.into_iter().rev().map(|i| i.item_ref).collect()))?;
            store.update_item(&ItemRef::Task(3), |item| {
                item.title = "renamed".into();
                Ok(())
            })
        };
        let failed = Store::batch(&mut store, |store| {
            work(store)?;
            store.update_item(&ItemRef::Task(1), |_| bail!("no"))
        });
        assert_eq!(failed.unwrap_err().to_string(), "no");
        assert_eq!(store.export().unwrap(), before);

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Store::batch(&mut store, |store| -> Result<()> {
                work(store)?;
                panic!("on purpose")
            })
        }));
        assert!(panicked.is_err());
        assert_eq!(store.export().unwrap(), before);

        // The same connection still works, and so does another one.
        Store::batch(&mut store, work).unwrap();
        assert_eq!(titles(&store), ["d", "a", "renamed"]);
        assert_eq!(titles(&Store::open(&path).unwrap()), ["d", "a", "renamed"]);
        store.finish_item(&ItemRef::Task(1), now).unwrap();
        assert_eq!(titles(&Store::open(&path).unwrap()), ["d", "renamed"]);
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

        let items = Store::open(&path).unwrap().open_items().unwrap();
        assert_eq!((items.len(), items[0].title.as_str()), (1, "old"));
        assert_eq!(items[0].progress, Progress::NotStarted);
        let attention = Attention::new(at("2026-01-02T03:04:05Z"));
        assert_eq!(items[0].attention, Attention { position: Some(1), ..attention });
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

        let items = Store::open(&path).unwrap().open_items().unwrap();
        let touched = at("2026-01-05T12:00:00Z");
        let expected = Attention {
            due: Some("2026-02-01".parse().unwrap()),
            planned_for: Some(touched.to_zoned_datetime(jiff::tz::TimeZone::system()).date()),
            attention_at: Some("2026-01-20".parse().unwrap()),
            urgency: None,
            waiting_on: Some("Sam".into()),
            project: None,
            last_touched: touched,
            position: Some(1),
        };
        assert_eq!((&items[0].attention, items[0].progress), (&expected, Progress::InProgress));
        let mut soon = Attention::new(at("2026-01-06T12:00:00Z"));
        soon.urgency = Some(Urgency::Soon);
        soon.position = Some(2);
        assert_eq!(items[1].attention, soon);
    }

    #[test]
    fn an_export_restores_every_task() {
        let dir = tempfile::tempdir().unwrap();
        let now = jiff::ZonedDateTime::now();
        crate::fixtures::write(&dir.path().join("old"), 1, 40, &now).unwrap();
        let old = Store::open(&dir.path().join("old/donna.db")).unwrap();
        let backup = Backup::new(now.timestamp(), old.export().unwrap());
        assert_eq!((backup.tasks.len(), backup.attention.len()), (40, 40));

        let text = serde_json::to_string(&backup).unwrap();
        let mut new = Store::open(&dir.path().join("new.db")).unwrap();
        new.import(&Backup::parse(&text).unwrap()).unwrap();
        for id in 1..=40 {
            let item_ref = ItemRef::Task(id);
            assert_eq!(
                new.item(&item_ref).unwrap().unwrap(),
                old.item(&item_ref).unwrap().unwrap()
            );
        }
        let created = now.timestamp();
        let next = new.add_task("next", None, created, &Attention::new(created)).unwrap();
        assert_eq!(next.item_ref, ItemRef::Task(41));
    }

    #[test]
    fn an_import_needs_an_empty_database_and_saves_all_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("donna.db")).unwrap();
        let mut backup = Backup::parse(include_str!("../tests/data/export-v3.json")).unwrap();

        // `parse` refuses this one, so it fails here only on the last task.
        let good = backup.clone();
        backup.tasks.push(backup.tasks[0].clone());
        assert!(store.import(&backup).is_err());
        assert_eq!(store.export().unwrap(), Records::default());

        let created = at("2026-01-02T03:04:05Z");
        let task = store.add_task("done", None, created, &Attention::new(created)).unwrap();
        store.finish_item(&task.item_ref, created).unwrap();
        let before = store.export().unwrap();
        let error = store.import(&good).unwrap_err().to_string();
        assert!(error.contains("donna.db has tasks or docs"), "{error}");
        assert_eq!(store.export().unwrap(), before);
    }

    #[test]
    fn an_upgrade_orders_open_tasks_by_deadline_then_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        let old = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..4] {
            old.execute_batch(sql).unwrap();
        }
        old.execute_batch(
            "INSERT INTO tasks (title, created_at, done_at)
             VALUES ('a', '2026-01-02T03:04:05Z', NULL), ('b', '2026-01-02T03:04:05Z', NULL),
                    ('c', '2026-01-02T03:04:05Z', '2026-01-03T03:04:05Z'),
                    ('d', '2026-01-02T03:04:05Z', NULL), ('e', '2026-01-02T03:04:05Z', NULL);
             INSERT INTO attention (ref, due, last_touched)
             VALUES ('task:1', NULL, '2026-01-05T12:00:00Z'),
                    ('task:2', '2026-03-01', '2026-01-05T12:00:00Z'),
                    ('task:3', '2026-01-01', '2026-01-05T12:00:00Z'),
                    ('task:4', NULL, '2026-01-05T12:00:00Z'),
                    ('task:5', '2026-02-01', '2026-01-05T12:00:00Z');
             PRAGMA user_version = 4;",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();
        assert_eq!(titles(&store), ["e", "b", "a", "d"]);
        assert_eq!(store.item(&ItemRef::Task(3)).unwrap().unwrap().attention.position, None);
    }

    fn titles(store: &Store) -> Vec<String> {
        store.open_items().unwrap().into_iter().map(|item| item.title).collect()
    }

    #[test]
    fn new_tasks_go_to_the_bottom_and_finished_ones_leave_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("donna.db")).unwrap();
        let created = at("2026-01-02T03:04:05Z");
        for title in ["a", "b", "c"] {
            store.add_task(title, None, created, &Attention::new(created)).unwrap();
        }
        let to_refs = |items: Vec<Item>| items.into_iter().rev().map(|i| i.item_ref).collect();
        store.reorder(|items| Ok(to_refs(items))).unwrap();
        assert_eq!(titles(&store), ["c", "b", "a"]);
        assert!(store.reorder(|_| bail!("no")).is_err());

        store.finish_item(&ItemRef::Task(3), created).unwrap();
        store.add_task("d", None, created, &Attention::new(created)).unwrap();
        assert_eq!(titles(&store), ["b", "a", "d"]);
        assert_eq!(store.item(&ItemRef::Task(3)).unwrap().unwrap().attention.position, None);
    }

    #[test]
    fn moves_at_the_same_time_do_not_mix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("donna.db");
        let epoch = Timestamp::UNIX_EPOCH;
        for _ in 0..6 {
            let mut store = Store::open(&path).unwrap();
            store.add_task("task", None, epoch, &Attention::new(epoch)).unwrap();
        }
        std::thread::scope(|scope| {
            for by in 1..=4 {
                let path = &path;
                scope.spawn(move || {
                    let mut store = Store::open(path).unwrap();
                    for _ in 0..5 {
                        let turn = |items: Vec<Item>| {
                            let mut refs: Vec<_> = items.into_iter().map(|i| i.item_ref).collect();
                            refs.rotate_left(by);
                            Ok(refs)
                        };
                        store.reorder(turn).unwrap();
                    }
                });
            }
        });
        // The turns add up to 50, and 50 turns of six items is the same as 2.
        let items = Store::open(&path).unwrap().open_items().unwrap();
        let order: Vec<_> = items.iter().map(|item| item.item_ref.short()).collect();
        assert_eq!(order, ["3", "4", "5", "6", "1", "2"]);
        let positions: Vec<_> = items.iter().filter_map(|i| i.attention.position).collect();
        assert_eq!(positions, [1, 2, 3, 4, 5, 6]);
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
    fn a_doc_keeps_its_record_and_hides_with_its_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("plans");
        std::fs::create_dir_all(root.join("a")).unwrap();
        let plan = "# Build a kite\n**Status**: Not started.\n";
        std::fs::write(root.join("a/one.md"), plan).unwrap();
        std::fs::write(root.join("b.md"), plan).unwrap();
        let now = at("2026-01-02T03:04:05Z");
        // Else the edit of the files is newer than each scan, and touches the docs.
        for name in ["a/one.md", "b.md"] {
            let file = std::fs::File::options().write(true).open(root.join(name)).unwrap();
            let seconds = Duration::from_secs(now.as_second().try_into().unwrap());
            file.set_modified(std::time::UNIX_EPOCH + seconds).unwrap();
        }
        let mut store = Store::open(&dir.path().join("donna.db")).unwrap();
        let link = root.join("a/notes.txt").to_str().unwrap().to_owned();
        store.add_task("task", Some(&link), now, &Attention::new(now)).unwrap();
        let scan = |store: &mut Store, roots: &[&Path], time: &str| {
            let roots: Vec<_> =
                roots.iter().map(|root| Folder::new(root.to_path_buf(), None)).collect();
            store.update_docs(&docs::scan(&roots), at(time)).unwrap();
        };
        scan(&mut store, &[&root], "2026-01-03T00:00:00Z");
        let refs = |store: &Store| -> Vec<String> {
            store.open_items().unwrap().iter().map(|item| item.item_ref.to_string()).collect()
        };
        assert_eq!(refs(&store), ["task:1", "doc:1", "doc:2"]);
        let due = Some("2026-02-01".parse().unwrap());
        let set_due = |item: &mut Item| {
            item.attention.due = due;
            item.progress = Progress::InProgress;
            Ok(())
        };
        store.update_item(&ItemRef::Doc(1), set_due).unwrap();

        // Nothing is written when nothing changed.
        let before = store.conn.total_changes();
        scan(&mut store, &[&root], "2026-01-04T00:00:00Z");
        assert_eq!(store.conn.total_changes(), before);

        std::fs::rename(root.join("a"), root.join("z")).unwrap();
        scan(&mut store, &[&root], "2026-01-05T00:00:00Z");
        let doc = store.item(&ItemRef::Doc(1)).unwrap().unwrap();
        assert_eq!((doc.attention.due, doc.progress), (due, Progress::InProgress));
        assert_eq!(doc.link.as_deref(), root.join("z").to_str());
        let task = store.item(&ItemRef::Task(1)).unwrap().unwrap();
        assert_eq!(task.link.as_deref(), root.join("z/notes.txt").to_str());

        scan(&mut store, &[], "2026-01-06T00:00:00Z");
        assert_eq!(
            (refs(&store), store.item(&ItemRef::Doc(1)).unwrap()),
            (vec!["task:1".into()], None)
        );
        // A hidden doc is in a backup, and comes back with its record.
        let backup = Backup::new(now, store.export().unwrap());
        let backup = Backup::parse(&serde_json::to_string(&backup).unwrap()).unwrap();
        let mut new = Store::open(&dir.path().join("new.db")).unwrap();
        new.import(&backup).unwrap();
        for store in [&mut store, &mut new] {
            scan(store, &[&root], "2026-01-07T00:00:00Z");
            assert_eq!(refs(store), ["task:1", "doc:1", "doc:2"]);
            assert_eq!(store.item(&ItemRef::Doc(1)).unwrap().unwrap().attention.due, due);
        }

        std::fs::remove_file(root.join("b.md")).unwrap();
        scan(&mut store, &[&root], "2026-01-08T00:00:00Z");
        assert_eq!(refs(&store), ["task:1", "doc:1"]);
        let error = store.reopen_item(&ItemRef::Doc(2), now).unwrap_err().to_string();
        assert!(error.contains("the files of doc:2 are gone"), "{error}");
        assert!(store.finish_item(&ItemRef::Doc(1), now).unwrap());
        scan(&mut store, &[&root], "2026-01-09T00:00:00Z");
        assert_eq!(refs(&store), ["task:1"]);
        assert!(store.reopen_item(&ItemRef::Doc(1), now).unwrap());
        assert_eq!(refs(&store), ["task:1", "doc:1"]);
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
        assert_eq!(Store::open(&path).unwrap().open_items().unwrap().len(), 40);
    }
}
