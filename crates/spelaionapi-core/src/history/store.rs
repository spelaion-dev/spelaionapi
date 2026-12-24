//! The database of the history. It is given what `redacted` leaves, and nothing else.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, Row, params};
use serde::de::DeserializeOwned;

use super::redacted::{BodyKept, End, KeptBody, Trace};
use super::{Past, state_of};
use crate::send::SendState;

/// In the personal folder.
const FILE: &str = "api/history.db";
/// Goes up with each change of the table.
const VERSION: i64 = 1;
/// The sends that are kept: the oldest go first.
pub const MOST_ENTRIES: usize = 1000;
/// All the requests and the bodies of their answers together, in bytes.
const MOST_BODIES: usize = 50 * 1024 * 1024;

const TABLE: &str = "create table sends (
        id           integer primary key autoincrement,
        at_ms        integer not null,
        request_id   text,
        folder       text,
        environment  text,
        unverified   integer not null check (unverified in (0, 1)),
        method       text not null,
        address      text not null,
        outcome      text not null check (outcome in ('answered', 'failed', 'cancelled')),
        status       integer check ((status is null) = (outcome <> 'answered')),
        total_us     integer not null,
        request      text not null,
        ending       text not null,
        body         text,
        body_kept    text not null
    );";

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("the history: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the history: {0}")]
    Io(#[from] io::Error),
    #[error("a newer version of SpelaionAPI wrote the history")]
    Newer,
    /// Written by another version, or by something else.
    #[error("what the history has of it cannot be read")]
    Unreadable,
}

/// How a send ended, in a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Answered { status: u16 },
    Failed,
    Cancelled,
}

/// A send, as the list has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: i64,
    /// In milliseconds since 1970.
    pub at: i64,
    /// The saved request that it was.
    pub request: Option<String>,
    /// The environment's name.
    pub environment: Option<String>,
    /// Whether its server was not verified.
    pub unverified: bool,
    pub method: String,
    pub address: String,
    pub outcome: Outcome,
    pub took: Duration,
}

/// What was sent before. Every call waits for the disk.
pub struct History {
    database: Mutex<Connection>,
}

impl History {
    /// Of the folder `personal`. It is made if it is not there, for this person alone.
    pub fn open(personal: &Path) -> Result<Self, HistoryError> {
        let file = personal.join(FILE);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        make_private(&file)?;
        let mut database = Connection::open(&file)?;
        // Another SpelaionAPI may be writing.
        database.busy_timeout(Duration::from_secs(5))?;
        // What is deleted is written over, and not only let go.
        database.pragma_update(None, "secure_delete", true)?;
        let change =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match change.pragma_query_value(None, "user_version", |row| row.get(0))? {
            0 => {
                change.execute_batch(TABLE)?;
                change.pragma_update(None, "user_version", VERSION)?;
            }
            VERSION => {}
            newer if newer > VERSION => return Err(HistoryError::Newer),
            _ => return Err(HistoryError::Unreadable),
        }
        change.commit()?;
        Ok(Self {
            database: Mutex::new(database),
        })
    }

    fn database(&self) -> MutexGuard<'_, Connection> {
        self.database.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a send that ended as `state` says; one that has not ended is not. With no
    /// `responses`, nothing that the server said but its status.
    pub fn keep(
        &self,
        trace: &Trace,
        state: &SendState,
        responses: bool,
    ) -> Result<(), HistoryError> {
        self.keep_within(trace, state, responses, MOST_ENTRIES, MOST_BODIES)
    }

    pub(super) fn keep_within(
        &self,
        trace: &Trace,
        state: &SendState,
        responses: bool,
        entries: usize,
        bodies: usize,
    ) -> Result<(), HistoryError> {
        let Some((end, KeptBody { text, kept })) = trace.end(state, responses) else {
            return Ok(());
        };
        let (outcome, status) = match &end {
            End::Done { head, .. } => ("answered", Some(head.status)),
            End::Failed { .. } => ("failed", None),
            End::Cancelled => ("cancelled", None),
        };
        // With the requests that were followed, though they are not kept.
        let took = match state {
            SendState::Done(answer) => answer.timings.total_after(&answer.hops),
            SendState::Failed(failure) => failure.timings.total_after(&failure.hops),
            SendState::Preparing
            | SendState::Connecting { .. }
            | SendState::Asking(_)
            | SendState::Waiting
            | SendState::Downloading { .. }
            | SendState::Cancelled => Duration::ZERO,
        };
        let mut database = self.database();
        let change = database.transaction()?;
        change.execute(
            "insert into sends (at_ms, request_id, folder, environment, method, address, outcome,
                 status, total_us, request, ending, body, body_kept, unverified)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                trace.at,
                trace.request_id,
                trace.folder,
                trace.environment,
                trace.request.method,
                trace.address,
                outcome,
                status,
                i64::try_from(took.as_micros()).unwrap_or(i64::MAX),
                written(&trace.request)?,
                written(&end)?,
                text,
                written(&kept)?,
                trace.unverified,
            ],
        )?;
        change.execute(
            "delete from sends where id <= (select id from sends order by id desc limit 1 offset ?1)",
            [as_number(entries)],
        )?;
        change.execute(
            "update sends set
                 body = null,
                 body_kept = case when body is null then body_kept else ?1 end,
                 request = case when json_extract(request, '$.body') is null then request
                     else json_set(request, '$.body', null, '$.without_body', json('true')) end
             where id in (
                 select id from (
                     select id, sum(octet_length(request) + coalesce(octet_length(body), 0))
                         over (order by id desc) as so_far
                     from sends)
                 where so_far > ?2)
             and (body is not null or json_extract(request, '$.body') is not null)",
            params![written(&BodyKept::MadeRoom)?, as_number(bodies)],
        )?;
        change.commit()?;
        Ok(())
    }

    /// The last ones first, up to `count`, from the one before `before`.
    pub fn list(&self, before: Option<i64>, count: usize) -> Result<Vec<Listed>, HistoryError> {
        let database = self.database();
        let mut query = database.prepare(
            "select id, at_ms, request_id, environment, method, address, outcome, status, total_us,
                 unverified
             from sends where id < ?1 order by id desc limit ?2",
        )?;
        let rows = query.query_map(
            params![before.unwrap_or(i64::MAX), as_number(count)],
            listed,
        )?;
        rows.map(|row| row?.ok_or(HistoryError::Unreadable))
            .collect()
    }

    /// One of them, to be seen again. `None` when it is not there any more.
    pub fn past(&self, id: i64) -> Result<Option<Past>, HistoryError> {
        type Columns = (
            i64,
            Option<String>,
            Option<String>,
            String,
            String,
            Option<String>,
            String,
            bool,
        );
        let columns: Option<Columns> = self
            .database()
            .query_row(
                "select at_ms, environment, folder, request, ending, body, body_kept,
                     unverified
                 from sends where id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((at, environment, folder, request, end, text, kept, unverified)) = columns else {
            return Ok(None);
        };
        let kept = read(&kept)?;
        Ok(Some(Past {
            at,
            environment,
            unverified,
            folder,
            request: read(&request)?,
            state: state_of(read(&end)?, KeptBody { text, kept })?,
            body: kept,
        }))
    }

    pub fn delete(&self, id: i64) -> Result<(), HistoryError> {
        self.database()
            .execute("delete from sends where id = ?1", [id])?;
        Ok(())
    }

    /// Deletes everything.
    pub fn clear(&self) -> Result<(), HistoryError> {
        let database = self.database();
        database.execute("delete from sends", [])?;
        database.execute_batch("vacuum")?;
        Ok(())
    }
}

/// `file` is there, and nobody else reads it. What SQLite writes beside it is as it is.
fn make_private(file: &Path) -> io::Result<()> {
    let mut options = File::options();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file).map(drop)
}

fn as_number(amount: usize) -> i64 {
    i64::try_from(amount).unwrap_or(i64::MAX)
}

fn written(value: &impl serde::Serialize) -> Result<String, HistoryError> {
    serde_json::to_string(value).map_err(|_| HistoryError::Unreadable)
}

/// Not the reader's error: it may quote what is there.
fn read<T: DeserializeOwned>(text: &str) -> Result<T, HistoryError> {
    serde_json::from_str(text).map_err(|_| HistoryError::Unreadable)
}

/// `None` when it says an end that this version does not know.
fn listed(row: &Row<'_>) -> rusqlite::Result<Option<Listed>> {
    let outcome: String = row.get(6)?;
    let status: Option<u16> = row.get(7)?;
    let outcome = match (outcome.as_str(), status) {
        ("answered", Some(status)) => Outcome::Answered { status },
        ("failed", None) => Outcome::Failed,
        ("cancelled", None) => Outcome::Cancelled,
        _ => return Ok(None),
    };
    let took: i64 = row.get(8)?;
    Ok(Some(Listed {
        id: row.get(0)?,
        at: row.get(1)?,
        request: row.get(2)?,
        environment: row.get(3)?,
        method: row.get(4)?,
        address: row.get(5)?,
        outcome,
        took: Duration::from_micros(took.unsigned_abs()),
        unverified: row.get(9)?,
    }))
}
