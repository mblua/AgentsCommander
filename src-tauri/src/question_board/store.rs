//! Question board store: sole owner of `question-board.sqlite3`, its schema and its SQL.
//!
//! Includes opening, migration, every read and write, and the managed app state. Does not
//! include directory creation (setup creates the config directory) or any notice delivery.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::{
    split_fqn, turn, turn_after, validate_new, validate_pick, validate_text, Author, MessageView,
    NewQuestion, NoticeKind, NoticeTarget, Owner, PendingNotice, QuestionBoardError, QuestionState,
    QuestionView, Turn,
};

const DB_FILENAME: &str = "question-board.sqlite3";
const SCHEMA_VERSION: i64 = 1;

const SCHEMA_V1: &str = "
CREATE TABLE questions(
  id INTEGER PRIMARY KEY AUTOINCREMENT, owner_fqn TEXT NOT NULL, owner_root TEXT NOT NULL,
  project TEXT NOT NULL, room TEXT, agent TEXT NOT NULL, question TEXT NOT NULL,
  level1 TEXT NOT NULL, level2 TEXT NOT NULL, options_json TEXT NOT NULL,
  multiple INTEGER NOT NULL, blocking INTEGER NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('open','closed-by-agent','closed-by-user')),
  created_at TEXT NOT NULL, closed_at TEXT);
CREATE TABLE question_messages(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  question_id INTEGER NOT NULL REFERENCES questions(id),
  author TEXT NOT NULL CHECK (author IN ('agent','user','system')),
  text TEXT NOT NULL, picked_json TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE INDEX question_messages_by_question ON question_messages(question_id, id);
";

/// Added without a version bump (#5904): an older build ignores the table and keeps working.
const PENDING_NOTICES: &str = "
CREATE TABLE IF NOT EXISTS question_pending_notices(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  question_id INTEGER NOT NULL REFERENCES questions(id),
  kind TEXT NOT NULL CHECK (kind IN ('answered','closed-by-user')),
  created_at TEXT NOT NULL);
";

const QUESTION_COLUMNS: &str = "id, owner_fqn, project, room, agent, question, level1, \
     level2, options_json, multiple, blocking, state, created_at, closed_at";

impl From<rusqlite::Error> for QuestionBoardError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

impl From<serde_json::Error> for QuestionBoardError {
    fn from(error: serde_json::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

fn timestamp(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parse_state(text: &str) -> Result<QuestionState, QuestionBoardError> {
    QuestionState::parse(text)
        .ok_or_else(|| QuestionBoardError::Storage(format!("unknown question state {text}")))
}

/// The columns every check and notice needs, read inside the caller's transaction.
struct Head {
    owner_fqn: String,
    owner_root: String,
    agent: String,
    state: QuestionState,
    options: Vec<String>,
    multiple: bool,
}

impl Head {
    fn read(tx: &Transaction<'_>, id: i64) -> Result<Self, QuestionBoardError> {
        let row = tx
            .query_row(
                "SELECT owner_fqn, owner_root, agent, state, options_json, multiple \
                 FROM questions WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, bool>(5)?,
                    ))
                },
            )
            .optional()?;
        let (owner_fqn, owner_root, agent, state, options, multiple) =
            row.ok_or(QuestionBoardError::NotFound(id))?;
        Ok(Self {
            owner_fqn,
            owner_root,
            agent,
            state: parse_state(&state)?,
            options: serde_json::from_str(&options)?,
            multiple,
        })
    }

    fn require_owner(&self, id: i64, owner_fqn: &str) -> Result<(), QuestionBoardError> {
        if self.owner_fqn == owner_fqn {
            Ok(())
        } else {
            Err(QuestionBoardError::NotOwner(id))
        }
    }

    fn require_state(&self, id: i64, allowed: &[QuestionState]) -> Result<(), QuestionBoardError> {
        if allowed.contains(&self.state) {
            Ok(())
        } else {
            Err(QuestionBoardError::WrongState {
                id,
                state: self.state.as_str(),
            })
        }
    }

    fn notice_target(self) -> NoticeTarget {
        NoticeTarget {
            owner_fqn: self.owner_fqn,
            owner_root: self.owner_root,
            agent: self.agent,
        }
    }
}

fn insert_message(
    tx: &Transaction<'_>,
    id: i64,
    author: Author,
    text: &str,
    picked: &[String],
    now: DateTime<Utc>,
) -> Result<(), QuestionBoardError> {
    tx.execute(
        "INSERT INTO question_messages(question_id, author, text, picked_json, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            author.as_str(),
            text,
            serde_json::to_string(picked)?,
            timestamp(now)
        ],
    )?;
    Ok(())
}

fn set_state(
    tx: &Transaction<'_>,
    id: i64,
    state: QuestionState,
    closed_at: Option<String>,
) -> Result<(), QuestionBoardError> {
    tx.execute(
        "UPDATE questions SET state = ?2, closed_at = ?3 WHERE id = ?1",
        params![id, state.as_str(), closed_at],
    )?;
    if !matches!(state, QuestionState::Open) {
        prune_hidden_rooms(tx)?;
    }
    Ok(())
}

/// Records a notice as pending; used only inside a `write` transaction.
fn insert_pending(
    tx: &Transaction<'_>,
    id: i64,
    kind: NoticeKind,
    target: NoticeTarget,
    now: DateTime<Utc>,
) -> Result<PendingNotice, QuestionBoardError> {
    tx.execute(
        "INSERT INTO question_pending_notices(question_id, kind, created_at) \
         VALUES (?1, ?2, ?3)",
        params![id, kind.as_str(), timestamp(now)],
    )?;
    Ok(PendingNotice {
        id: tx.last_insert_rowid(),
        question_id: id,
        kind,
        target,
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoardStatus {
    open_count: u64,
    has_blocking: bool,
    rooms: Vec<RoomCount>,
    projects: Vec<ProjectCount>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RoomCount {
    room_key: String,
    count: u64,
    blocking: bool,
    /// Text of one question waiting for the user: a blocking one first, then the oldest.
    question: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
}

/// The questions of one project that `open_count` includes.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectCount {
    project_key: String,
    count: u64,
    blocking: bool,
}

fn normalized_path(root: &str, depth: usize) -> Option<(String, bool)> {
    let drive = |path: &str| {
        let bytes = path.as_bytes();
        matches!(bytes, [c, b':', b'/' | b'\\', ..] if c.is_ascii_alphabetic())
    };
    let windows = drive(root) || root.starts_with("//") || root.starts_with(r"\\");
    let normalized;
    let (prefix, path, minimum) = if windows {
        normalized = root.replace('\\', "/").to_ascii_lowercase();
        if let Some(path) = normalized.strip_prefix("//?/unc/") {
            ("//", path, 2)
        } else if let Some(path) = normalized.strip_prefix("//?/") {
            drive(path).then_some(("", path, 2))?
        } else if let Some(path) = normalized.strip_prefix("//") {
            ("//", path, 2)
        } else {
            ("", normalized.as_str(), 2)
        }
    } else {
        ("/", root.strip_prefix('/')?, 1)
    };
    let parts: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    (parts.len() >= minimum + depth).then(|| (format!("{prefix}{}", parts.join("/")), windows))
}

pub(crate) struct ArchivedProjects {
    destinations: HashSet<String>,
    excluded: HashSet<String>,
}

fn project_key(path: &str) -> Option<(String, bool)> {
    let (key, windows) = normalized_path(path, 0)?;
    if key.contains('\0') || key.split('/').any(|p| p == "." || (windows && p == "..")) {
        return None;
    }
    Some((key, windows))
}

fn valid_room_name(room: &str) -> bool {
    room.strip_prefix("room-")
        .or_else(|| room.strip_prefix("wg-"))
        .is_some_and(|suffix| !suffix.is_empty())
}

fn owner_project(root: &str) -> Option<(&str, String, bool)> {
    let (path, windows) = project_key(root)?;
    let named = |s: &str, prefix: &str| s.starts_with(prefix) && s.len() > prefix.len();
    let mut parts = path.rsplit('/');
    let agent = parts.next()?;
    let depth = if named(agent, "__agent_") {
        let room = parts.next()?;
        if !valid_room_name(room) {
            return None;
        }
        3
    } else if named(agent, "_agent_") {
        2
    } else {
        return None;
    };
    if !crate::config::ac_root::is_ac_root_name(parts.next()?) {
        return None;
    }
    let separator = |c| c == '/' || (windows && c == '\\');
    let mut original = root.trim_end_matches(separator);
    for _ in 0..depth {
        original = original
            .rsplit_once(separator)?
            .0
            .trim_end_matches(separator);
    }
    let (key, _) = project_key(original)?;
    Some((original, key, windows))
}

impl ArchivedProjects {
    pub(crate) fn new<'a>(
        registry: &[String],
        aliases: &[String],
        roots: impl Iterator<Item = &'a str>,
    ) -> Self {
        let mut resolve = crate::filesystem::projects::canonical_project_path;
        let mut projects = Self::from_paths(registry, aliases, &mut resolve);
        projects.prepare(roots, &mut resolve);
        projects
    }

    fn from_paths(
        registry: &[String],
        aliases: &[String],
        resolve: &mut impl FnMut(&Path) -> std::io::Result<PathBuf>,
    ) -> Self {
        let mut destinations = HashSet::new();
        let mut seen = HashSet::new();
        for path in registry {
            let Some((key, windows)) = project_key(path) else {
                continue;
            };
            destinations.insert(key.clone());
            if cfg!(unix) && !windows && key.split('/').any(|p| p == "..") && seen.insert(key) {
                if let Ok(real) = resolve(Path::new(path)) {
                    if let Some((target, _)) = real.to_str().and_then(project_key) {
                        destinations.insert(target);
                    }
                }
            }
        }
        let mut excluded = destinations.clone();
        excluded.extend(aliases.iter().filter_map(|p| project_key(p).map(|v| v.0)));
        Self {
            destinations,
            excluded,
        }
    }

    fn prepare<'a>(
        &mut self,
        roots: impl Iterator<Item = &'a str>,
        resolve: &mut impl FnMut(&Path) -> std::io::Result<PathBuf>,
    ) {
        if self.destinations.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        for (raw, key, windows) in roots.filter_map(owner_project) {
            if windows != cfg!(windows) || self.excluded.contains(&key) || !seen.insert(key.clone())
            {
                continue;
            }
            let Ok(real) = resolve(Path::new(raw)) else {
                continue;
            };
            if let Some((target, _)) = real.to_str().and_then(project_key) {
                if self.destinations.contains(&target) {
                    self.excluded.insert(key);
                }
            }
        }
    }

    pub(crate) fn excludes(&self, root: &str) -> bool {
        owner_project(root).is_some_and(|(_, key, _)| self.excluded.contains(&key))
    }
}

pub(crate) fn path_key(root: &str) -> Option<String> {
    let (path, _) = normalized_path(root, 0)?;
    Some(hash_path(&path))
}

pub(crate) fn board_room_key(root: &str, room: &str) -> Option<String> {
    let (_, project, windows) = owner_project(root)?;
    // Both UNC spellings normalize to //server/share and need a project below the share.
    if let Some(unc) = project.strip_prefix("//") {
        unc.split('/').nth(2)?;
    }
    if project.split('/').any(|part| part == "..") || !valid_room_name(room) {
        return None;
    }
    let mut parts = root
        .rsplit(|c| c == '/' || (windows && c == '\\'))
        .filter(|part| !part.is_empty());
    if parts.next()?.strip_prefix("__agent_")?.is_empty() || !valid_room_name(parts.next()?) {
        return None;
    }
    room_key(root, room)
}

fn room_key(root: &str, room: &str) -> Option<String> {
    let (path, windows) = normalized_path(root, 3)?;
    let (parent, agent) = path.rsplit_once('/')?;
    if agent.strip_prefix("__agent_")?.is_empty() {
        return None;
    }
    let (_, name) = parent.rsplit_once('/')?;
    if !(name == room || windows && name.eq_ignore_ascii_case(room)) {
        return None;
    }
    Some(hash_path(parent))
}

fn hash_path(path: &str) -> String {
    let hash = path
        .bytes()
        .fold(0x6c62272e07bb014262b821756295c58du128, |hash, byte| {
            (hash ^ u128::from(byte)).wrapping_mul(0x1000000000000000000013b)
        });
    format!("{hash:032x}")
}

fn parse_author(author: &str) -> Result<Author, QuestionBoardError> {
    Author::parse(author)
        .ok_or_else(|| QuestionBoardError::Storage(format!("unknown message author {author}")))
}

fn read_messages(tx: &Transaction<'_>, id: i64) -> Result<Vec<MessageView>, QuestionBoardError> {
    let mut statement = tx.prepare(
        "SELECT id, author, text, picked_json, created_at FROM question_messages \
         WHERE question_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map(params![id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut messages = Vec::new();
    for row in rows {
        let (message_id, author, text, picked, created_at) = row?;
        let author = parse_author(&author)?;
        messages.push(MessageView {
            id: message_id,
            author,
            text,
            picked: serde_json::from_str(&picked)?,
            created_at,
        });
    }
    Ok(messages)
}

/// A `questions` row before its messages are attached.
type QuestionRow = (
    (i64, String, String, Option<String>, String, String),
    (String, String, String, bool, bool, String),
    (String, Option<String>),
);

fn question_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QuestionRow> {
    Ok((
        (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        ),
        (
            row.get(6)?,
            row.get(7)?,
            row.get(8)?,
            row.get(9)?,
            row.get(10)?,
            row.get(11)?,
        ),
        (row.get(12)?, row.get(13)?),
    ))
}

fn view(tx: &Transaction<'_>, row: QuestionRow) -> Result<QuestionView, QuestionBoardError> {
    let ((id, owner_fqn, project, room, agent, question), rest, (created_at, closed_at)) = row;
    let (level1, level2, options, multiple, blocking, state) = rest;
    let state = parse_state(&state)?;
    let messages = read_messages(tx, id)?;
    Ok(QuestionView {
        project_key: None,
        room_key: None,
        task_title: None,
        project_color: None,
        id,
        owner_fqn,
        project,
        room,
        agent,
        question,
        level1,
        level2,
        options: serde_json::from_str(&options)?,
        multiple,
        blocking,
        state,
        turn: turn(state, &messages),
        created_at,
        closed_at,
        messages,
    })
}

fn read_view(tx: &Transaction<'_>, id: i64) -> Result<QuestionView, QuestionBoardError> {
    let sql = format!("SELECT {QUESTION_COLUMNS} FROM questions WHERE id = ?1");
    let row = tx.query_row(&sql, params![id], question_row)?;
    view(tx, row)
}

fn open_room_keys(tx: &Transaction<'_>) -> Result<HashSet<String>, QuestionBoardError> {
    let mut statement = tx.prepare(
        "SELECT DISTINCT owner_root, room FROM questions WHERE state='open' AND room IS NOT NULL",
    )?;
    let mut rows = statement.query([])?;
    let mut keys = HashSet::new();
    while let Some(row) = rows.next()? {
        if let Some(key) = board_room_key(&row.get::<_, String>(0)?, &row.get::<_, String>(1)?) {
            keys.insert(key);
        }
    }
    Ok(keys)
}

fn hidden_rooms(tx: &Transaction<'_>) -> Result<HashSet<String>, QuestionBoardError> {
    let mut statement = tx.prepare("SELECT room_key FROM hidden_question_rooms")?;
    let keys = statement.query_map([], |row| row.get(0))?;
    Ok(keys.collect::<rusqlite::Result<_>>()?)
}

fn prune_hidden_rooms(tx: &Transaction<'_>) -> Result<(), QuestionBoardError> {
    let hidden = hidden_rooms(tx)?;
    if hidden.is_empty() {
        return Ok(());
    }
    let open = open_room_keys(tx)?;
    for key in hidden {
        if !open.contains(&key) {
            tx.execute(
                "DELETE FROM hidden_question_rooms WHERE room_key = ?1",
                [key],
            )?;
        }
    }
    Ok(())
}

fn migrate(conn: &Connection) -> Result<(), QuestionBoardError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS question_board_schema(version INTEGER NOT NULL)")?;
    let version: Option<i64> = tx
        .query_row(
            "SELECT version FROM question_board_schema LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match version {
        None => {
            tx.execute_batch(SCHEMA_V1)?;
            tx.execute(
                "INSERT INTO question_board_schema(version) VALUES (?1)",
                params![SCHEMA_VERSION],
            )?;
        }
        Some(SCHEMA_VERSION) => {}
        Some(other) => {
            return Err(QuestionBoardError::Storage(format!(
                "unsupported question board schema version {other}"
            )));
        }
    }
    tx.execute_batch(PENDING_NOTICES)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS hidden_question_rooms(room_key TEXT PRIMARY KEY NOT NULL)",
    )?;
    prune_hidden_rooms(&tx)?;
    tx.commit()?;
    Ok(())
}

type BoardSnapshot = (Vec<(QuestionView, String)>, HashSet<String>);

pub(crate) struct QuestionStore {
    conn: Mutex<Connection>,
}

impl QuestionStore {
    pub(crate) fn at_config_dir() -> Result<Self, QuestionBoardError> {
        let dir = crate::config::config_dir()
            .ok_or_else(|| QuestionBoardError::Storage("no config directory".to_string()))?;
        Self::open(dir.join(DB_FILENAME))
    }

    /// Opens or creates the database file. The parent directory must already exist.
    pub(crate) fn open(path: PathBuf) -> Result<Self, QuestionBoardError> {
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
            | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(&path, flags)?;
        conn.busy_timeout(Duration::from_millis(5000))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Locks once and runs `work` in one transaction, committed only on success.
    fn write<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, QuestionBoardError>,
    ) -> Result<T, QuestionBoardError> {
        let conn = self
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tx = conn.unchecked_transaction()?;
        let value = work(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    pub(crate) fn post(
        &self,
        owner: &Owner,
        new: &NewQuestion,
        now: DateTime<Utc>,
    ) -> Result<i64, QuestionBoardError> {
        validate_new(new)?;
        let options: Vec<&str> = new.options.iter().map(|option| option.trim()).collect();
        let (project, room, agent) = split_fqn(&owner.fqn);
        self.write(|tx| {
            tx.execute(
                "INSERT INTO questions(owner_fqn, owner_root, project, room, agent, question, \
                 level1, level2, options_json, multiple, blocking, state, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    owner.fqn,
                    owner.root,
                    project,
                    room,
                    agent,
                    new.question.trim(),
                    new.level1.trim(),
                    new.level2.trim(),
                    serde_json::to_string(&options)?,
                    new.multiple,
                    new.blocking,
                    QuestionState::Open.as_str(),
                    timestamp(now),
                ],
            )?;
            Ok(tx.last_insert_rowid())
        })
    }

    pub(crate) fn agent_reply(
        &self,
        id: i64,
        owner_fqn: &str,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<(), QuestionBoardError> {
        self.write(|tx| {
            let head = Head::read(tx, id)?;
            head.require_owner(id, owner_fqn)?;
            head.require_state(id, &[QuestionState::Open])?;
            let text = validate_text(text)?;
            if text.is_empty() {
                return Err(QuestionBoardError::Invalid(
                    "reply text is empty".to_string(),
                ));
            }
            insert_message(tx, id, Author::Agent, &text, &[], now)
        })
    }

    pub(crate) fn agent_close(
        &self,
        id: i64,
        owner_fqn: &str,
        now: DateTime<Utc>,
    ) -> Result<(), QuestionBoardError> {
        self.write(|tx| {
            let head = Head::read(tx, id)?;
            head.require_owner(id, owner_fqn)?;
            head.require_state(id, &[QuestionState::Open])?;
            set_state(tx, id, QuestionState::ClosedByAgent, Some(timestamp(now)))
        })
    }

    pub(crate) fn get_owned(
        &self,
        id: i64,
        owner_fqn: &str,
    ) -> Result<QuestionView, QuestionBoardError> {
        self.write(|tx| {
            Head::read(tx, id)?.require_owner(id, owner_fqn)?;
            read_view(tx, id)
        })
    }

    pub(crate) fn user_answer(
        &self,
        id: i64,
        picked: &[String],
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<PendingNotice, QuestionBoardError> {
        self.write(|tx| {
            let head = Head::read(tx, id)?;
            head.require_state(id, &[QuestionState::Open])?;
            validate_pick(&head.options, head.multiple, picked)?;
            let text = validate_text(text)?;
            if picked.is_empty() && text.is_empty() {
                let message = "choose an option or write a text".to_string();
                return Err(QuestionBoardError::Invalid(message));
            }
            insert_message(tx, id, Author::User, &text, picked, now)?;
            insert_pending(tx, id, NoticeKind::Answered, head.notice_target(), now)
        })
    }

    pub(crate) fn user_close(
        &self,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<PendingNotice, QuestionBoardError> {
        self.write(|tx| {
            let head = Head::read(tx, id)?;
            head.require_state(id, &[QuestionState::Open])?;
            set_state(tx, id, QuestionState::ClosedByUser, Some(timestamp(now)))?;
            insert_pending(tx, id, NoticeKind::ClosedByUser, head.notice_target(), now)
        })
    }

    pub(crate) fn reopen(&self, id: i64) -> Result<(), QuestionBoardError> {
        self.write(|tx| {
            let closed = [QuestionState::ClosedByAgent, QuestionState::ClosedByUser];
            Head::read(tx, id)?.require_state(id, &closed)?;
            set_state(tx, id, QuestionState::Open, None)
        })
    }

    pub(crate) fn add_system(
        &self,
        id: i64,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<(), QuestionBoardError> {
        self.write(|tx| {
            Head::read(tx, id)?;
            insert_message(tx, id, Author::System, text, &[], now)
        })
    }

    /// Every notice whose final outcome is not recorded yet, oldest first.
    pub(crate) fn pending_notices(&self) -> Result<Vec<PendingNotice>, QuestionBoardError> {
        self.write(|tx| {
            let mut statement = tx.prepare(
                "SELECT p.id, p.question_id, p.kind, q.owner_fqn, q.owner_root, q.agent \
                 FROM question_pending_notices p JOIN questions q ON q.id = p.question_id \
                 ORDER BY p.id",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    NoticeTarget {
                        owner_fqn: row.get(3)?,
                        owner_root: row.get(4)?,
                        agent: row.get(5)?,
                    },
                ))
            })?;
            let mut notices = Vec::new();
            for row in rows {
                let (id, question_id, kind, target) = row?;
                let kind = NoticeKind::parse(&kind).ok_or_else(|| {
                    QuestionBoardError::Storage(format!("unknown notice kind {kind}"))
                })?;
                notices.push(PendingNotice {
                    id,
                    question_id,
                    kind,
                    target,
                });
            }
            Ok(notices)
        })
    }

    /// Removes the pending row and writes the final thread message in one transaction.
    /// A row that is already gone is not an error.
    pub(crate) fn finish_notice(
        &self,
        notice_id: i64,
        question_id: i64,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<(), QuestionBoardError> {
        self.write(|tx| {
            Head::read(tx, question_id)?;
            tx.execute(
                "DELETE FROM question_pending_notices WHERE id = ?1",
                params![notice_id],
            )?;
            insert_message(tx, question_id, Author::System, text, &[], now)
        })
    }

    #[cfg(test)]
    pub(crate) fn list(&self) -> Result<Vec<QuestionView>, QuestionBoardError> {
        Ok(self
            .list_with_roots()?
            .into_iter()
            .map(|(view, _)| view)
            .collect())
    }

    #[cfg(test)]
    pub(crate) fn list_with_roots(
        &self,
    ) -> Result<Vec<(QuestionView, String)>, QuestionBoardError> {
        self.write(Self::rooted_rows)
    }

    pub(crate) fn board_snapshot(&self) -> Result<BoardSnapshot, QuestionBoardError> {
        self.write(|tx| Ok((Self::rooted_rows(tx)?, hidden_rooms(tx)?)))
    }

    fn rooted_rows(
        tx: &Transaction<'_>,
    ) -> Result<Vec<(QuestionView, String)>, QuestionBoardError> {
        let sql = format!("SELECT {QUESTION_COLUMNS}, owner_root FROM questions ORDER BY id DESC");
        let mut statement = tx.prepare(&sql)?;
        let rows = statement
            .query_map([], |row| Ok((question_row(row)?, row.get(14)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(row, root)| Ok((view(tx, row)?, root)))
            .collect()
    }

    pub(crate) fn set_room_hidden(
        &self,
        key: &str,
        hidden: bool,
    ) -> Result<u64, QuestionBoardError> {
        self.write(|tx| {
            if !open_room_keys(tx)?.contains(key) {
                return Err(QuestionBoardError::Invalid(
                    "No open questions for this room".into(),
                ));
            }
            let sql = if hidden {
                "INSERT OR IGNORE INTO hidden_question_rooms(room_key) VALUES (?1)"
            } else {
                "DELETE FROM hidden_question_rooms WHERE room_key = ?1"
            };
            tx.execute(sql, [key])?;
            Self::count_open(tx)
        })
    }

    pub(crate) fn status(
        &self,
        registry: &[String],
        aliases: &[String],
    ) -> Result<BoardStatus, QuestionBoardError> {
        let (pending, hidden) = self.write(|tx| {
            let mut statement = tx.prepare(
                "SELECT q.owner_root, q.room, q.blocking, q.question, \
                 (SELECT author FROM question_messages \
                  WHERE question_id = q.id AND author != 'system' ORDER BY id DESC LIMIT 1) \
                 FROM questions q WHERE q.state = 'open' ORDER BY q.blocking DESC, q.id",
            )?;
            let mut rows = statement.query([])?;
            let mut pending = Vec::new();
            while let Some(row) = rows.next()? {
                let last: Option<String> = row.get(4)?;
                let author = last.as_deref().map(parse_author).transpose()?;
                if turn_after(QuestionState::Open, author) != Some(Turn::User) {
                    continue;
                }
                let blocking: bool = row.get(2)?;
                let root: String = row.get(0)?;
                let room: Option<String> = row.get(1)?;
                let question: String = row.get(3)?;
                pending.push((root, room, blocking, question));
            }
            Ok((pending, hidden_rooms(tx)?))
        })?;
        let roots = pending.iter().map(|(root, ..)| root.as_str());
        let archived = ArchivedProjects::new(registry, aliases, roots);
        let mut open_count = 0;
        let mut has_blocking = false;
        let mut rooms = BTreeMap::new();
        let mut projects = BTreeMap::new();
        for (root, room, blocking, question) in pending {
            if archived.excludes(&root) {
                continue;
            }
            if let Some(key) = room.and_then(|name| board_room_key(&root, &name)) {
                // `pending` comes in priority order, so the first question of a room stays.
                let group = rooms.entry(key).or_insert_with_key(|key| RoomCount {
                    room_key: key.clone(),
                    count: 0,
                    blocking: false,
                    question,
                    hidden: hidden.contains(key),
                });
                group.count += 1;
                if group.hidden {
                    continue;
                }
                group.blocking |= blocking;
            }
            open_count += 1;
            has_blocking |= blocking;
            if let Some((_, path, _)) = owner_project(&root) {
                let project =
                    projects
                        .entry(hash_path(&path))
                        .or_insert_with_key(|key| ProjectCount {
                            project_key: key.clone(),
                            count: 0,
                            blocking: false,
                        });
                project.count += 1;
                project.blocking |= blocking;
            }
        }
        Ok(BoardStatus {
            open_count,
            has_blocking,
            rooms: rooms.into_values().collect(),
            projects: projects.into_values().collect(),
        })
    }

    pub(crate) fn open_count(&self) -> Result<u64, QuestionBoardError> {
        self.write(Self::count_open)
    }

    fn count_open(tx: &Transaction<'_>) -> Result<u64, QuestionBoardError> {
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM questions WHERE state = ?1",
            params![QuestionState::Open.as_str()],
            |row| row.get(0),
        )?;
        u64::try_from(count).map_err(|error| QuestionBoardError::Storage(error.to_string()))
    }
}

/// Managed app state. An open or migration failure is kept as text so the app keeps running
/// and every later caller gets the same error.
pub(crate) struct QuestionBoardState {
    pub(crate) store: Result<Arc<QuestionStore>, String>,
}

impl QuestionBoardState {
    pub(crate) fn initialize() -> Self {
        let store = QuestionStore::at_config_dir()
            .map(Arc::new)
            .map_err(|error| {
                log::error!("[question-board] store unavailable: {error}");
                error.to_string()
            });
        Self { store }
    }
}

#[cfg(test)]
mod tests;
