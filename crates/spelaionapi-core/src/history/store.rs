//! The database of the history. It is given what `redacted` leaves, and nothing else.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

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
pub const MOST_ENTRIES: usize = 100_000;
/// All the requests that have a body and the bodies of the answers together, in bytes.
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

/// What makes a history of [`MOST_ENTRIES`] answer at once. They change nothing of what is there,
/// so a file of before gets them too, and its version stays.
/// - `sends_listed` has all that the list shows, so looking for something reads no request.
/// - `sends_bodies` has how much each one that has a body takes, to make room.
const INDEXES: &str = "
    create index if not exists sends_listed on sends (
        id, at_ms, request_id, environment, method, address, outcome, status, total_us, unverified);
    create index if not exists sends_bodies on sends (
        id, octet_length(request) + coalesce(octet_length(body), 0))
        where body is not null or json_extract(request, '$.body') is not null;";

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

/// Every one of a request, or of all with none. The words are looked for in Rust: SQLite takes
/// only the letters of English for the same with and without capitals.
pub(super) const FIND: &str = "select id, at_ms, request_id, environment, method, address, outcome,
         status, total_us, unverified
     from sends indexed by sends_listed
     where id < ?1 and (?2 is null or request_id = ?2) order by id desc";
const OLDER: &str = "select id from sends indexed by sends_listed
     where id < ?1 and request_id = ?2 order by id desc limit 1";
const NEWER: &str = "select id from sends indexed by sends_listed
     where id > ?1 and request_id = ?2 order by id limit 1";

/// What the bodies take together. It is asked at every send, so it reads the index alone and only
/// adds: which ones have to go is asked when some have to.
pub(super) const TAKEN: &str =
    "select coalesce(sum(octet_length(request) + coalesce(octet_length(body), 0)), 0)
     from sends indexed by sends_bodies
     where body is not null or json_extract(request, '$.body') is not null";
const OLDEST_BODIES: &str = "select id, octet_length(request) + coalesce(octet_length(body), 0)
     from sends indexed by sends_bodies
     where id > ?1 and (body is not null or json_extract(request, '$.body') is not null)
     order by id";
const DROP_BODIES: &str = "update sends set
         body = null,
         body_kept = case when body is null then body_kept else ?1 end,
         request = case when json_extract(request, '$.body') is null then request
             else json_set(request, '$.body', null, '$.without_body', json('true')) end
     where id in (
         select id from sends indexed by sends_bodies
         where id <= ?2 and (body is not null or json_extract(request, '$.body') is not null))";

/// The sends that are deleted at once. While they are written nobody else can read the file, so
/// many are deleted in parts.
pub(super) const PART: usize = 5_000;
/// What the bodies of a part take, in bytes, give or take one: to write over them is most of the
/// time.
pub(super) const PART_BODIES: usize = 10 * 1024 * 1024;
const DELETE_PART: &str = "delete from sends where id in (
         select id from sends indexed by sends_listed
         where id > ?1 and id <= ?2 and at_ms < ?3 order by id limit ?4)
     returning id";

/// Quick while there is one, as the oldest go first. With none it reads the index, and nothing else.
const ANY_BEFORE: &str = "select exists (
         select 1 from sends indexed by sends_listed where at_ms < ?1)";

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

impl Listed {
    /// Whether each of the `words`, which have no capitals, is in something that is shown of it.
    fn has(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let status = match self.outcome {
            Outcome::Answered { status } => status.to_string(),
            Outcome::Failed | Outcome::Cancelled => String::new(),
        };
        let shown = [
            self.address.to_lowercase(),
            self.method.to_lowercase(),
            self.environment.as_deref().unwrap_or("").to_lowercase(),
            status,
        ];
        words
            .iter()
            .all(|word| shown.iter().any(|text| text.contains(word)))
    }
}

/// What is looked for in the history: only in what the list shows, which has no secret in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sought {
    /// Every word of it is in the address, the method, the status or the environment's name, in
    /// capitals or not.
    pub text: String,
    /// The saved request that it was.
    pub request: Option<String>,
}

impl Sought {
    fn words(&self) -> Vec<String> {
        let words = self.text.split_whitespace();
        words.map(str::to_lowercase).collect()
    }
}

/// The sends of the same saved request that go before and after one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Beside {
    pub older: Option<i64>,
    pub newer: Option<i64>,
}

/// Lets go of the oldest bodies until all of them take up to `most` bytes.
fn make_room(database: &Connection, most: usize) -> Result<(), HistoryError> {
    let taken: i64 = database.query_row(TAKEN, [], |row| row.get(0))?;
    let mut over = taken.saturating_sub(as_number(most));
    if over <= 0 {
        return Ok(());
    }
    let mut last = 0i64;
    let mut query = database.prepare(OLDEST_BODIES)?;
    let mut rows = query.query([0i64])?;
    while over > 0
        && let Some(row) = rows.next()?
    {
        last = row.get(0)?;
        over -= row.get::<_, i64>(1)?;
    }
    drop(rows);
    database.execute(DROP_BODIES, params![written(&BodyKept::MadeRoom)?, last])?;
    Ok(())
}

/// What came of asking for the old ones to be deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldSends {
    /// There was none.
    None,
    /// There is none any more.
    Deleted,
    /// It stopped before the end, so there may be some still: another time was chosen, or somebody
    /// else asked for it and goes on. `any`: some went.
    Stopped { any: bool },
}

/// What was sent before. Every call waits for the disk.
pub struct History {
    database: Mutex<Connection>,
    /// Held while the old ones are deleted. It has the send after which one that stopped was, and
    /// who takes it over goes on.
    deleting_old: Mutex<i64>,
    /// How many times it was asked for: the last one who asked is who does it.
    pub(super) asked_old: Mutex<u64>,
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
        change.execute_batch(INDEXES)?;
        change.commit()?;
        Ok(Self {
            database: Mutex::new(database),
            deleting_old: Mutex::new(0),
            asked_old: Mutex::new(0),
        })
    }

    pub(super) fn database(&self) -> MutexGuard<'_, Connection> {
        self.database.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a send that ended as `state` says, and says its id; one that has not ended is not.
    /// With no `responses`, nothing that the server said but its status.
    pub fn keep(
        &self,
        trace: &Trace,
        state: &SendState,
        responses: bool,
    ) -> Result<Option<i64>, HistoryError> {
        self.keep_within(trace, state, responses, MOST_ENTRIES, MOST_BODIES)
    }

    pub(super) fn keep_within(
        &self,
        trace: &Trace,
        state: &SendState,
        responses: bool,
        entries: usize,
        bodies: usize,
    ) -> Result<Option<i64>, HistoryError> {
        let Some((end, KeptBody { text, kept })) = trace.end(state, responses) else {
            return Ok(None);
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
        let id = change.last_insert_rowid();
        change.execute(
            "delete from sends where id <= ?1",
            [id.saturating_sub(as_number(entries))],
        )?;
        make_room(&change, bodies)?;
        change.commit()?;
        Ok(Some(id))
    }

    /// Deletes what was sent before what `since` says, in milliseconds since 1970. It is asked
    /// at once and before each part, as the person can choose another time meanwhile: with `None`
    /// nothing more goes. Who asks while this is being done takes its place once its part ends, as
    /// it may be for another time, and goes on from there.
    ///
    /// If another time is chosen and then the one of before, both between two parts, and a send
    /// ends in the middle, both stop: that send took the place and its time is not chosen any
    /// more. What is too old goes with the next one who asks. To give the place back, those who
    /// wait would have to be woken at each part, which is more than such a chance is worth.
    pub fn delete_old(&self, since: impl Fn() -> Option<i64>) -> Result<OldSends, HistoryError> {
        let asked = || {
            self.asked_old
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let turn = {
            // Nobody else asks meanwhile. One whose time is not chosen any more has no turn: it
            // would stop the one who has the time that is, and delete nothing.
            let mut asked = asked();
            if since().is_none() {
                return Ok(OldSends::Stopped { any: false });
            }
            *asked += 1;
            *asked
        };
        let deleting = self.deleting_old.lock();
        let mut place = deleting.unwrap_or_else(PoisonError::into_inner);
        self.delete_in_parts(&mut place, i64::MAX, || {
            let is_last = *asked() == turn;
            is_last.then(&since).flatten()
        })
    }

    /// Whether there is one that was sent before `at`, in milliseconds since 1970.
    pub fn has_before(&self, at: i64) -> Result<bool, HistoryError> {
        let database = self.database();
        Ok(database.query_row(ANY_BEFORE, [at], |row| row.get(0))?)
    }

    /// Deletes, up to the one `last`, what was sent before what `since` says. It begins after the
    /// one at `place`, and at the end goes on with the ones up to it: `since` may say another time
    /// than when they were gone through. When it stops, `place` is where it was.
    ///
    /// Between two parts the file is let go for as long as it was held: another SpelaionAPI that
    /// waits for it only looks now and then, and would find it held again and again. One that is
    /// kept meanwhile stays.
    fn delete_in_parts(
        &self,
        place: &mut i64,
        mut last: i64,
        since: impl Fn() -> Option<i64>,
    ) -> Result<OldSends, HistoryError> {
        // After a failure, from the first one again.
        let mut after = std::mem::take(place);
        let mut before = (after > 0).then_some(after);
        let mut any = false;
        while let Some(at) = since() {
            let started = Instant::now();
            let (deleted, next) = self.delete_part(after, last, at)?;
            let held = started.elapsed();
            any |= deleted > 0;
            let next = next.or_else(|| {
                last = before.take()?;
                Some(0)
            });
            let Some(next) = next else {
                return Ok(if any {
                    OldSends::Deleted
                } else {
                    OldSends::None
                });
            };
            after = next;
            std::thread::sleep(held);
        }
        *place = after;
        Ok(OldSends::Stopped { any })
    }

    /// How many went, and the one after which there may be more.
    fn delete_part(
        &self,
        after: i64,
        last: i64,
        at: i64,
    ) -> Result<(usize, Option<i64>), HistoryError> {
        let database = self.database();
        let mut query = database.prepare(OLDEST_BODIES)?;
        let mut rows = query.query([after])?;
        let mut left = as_number(PART_BODIES);
        let mut end = last;
        while let Some(row) = rows.next()? {
            left -= row.get::<_, i64>(1)?;
            if left <= 0 {
                end = last.min(row.get(0)?);
                break;
            }
        }
        drop(rows);
        let mut query = database.prepare(DELETE_PART)?;
        let deleted =
            query.query_map(params![after, end, at, as_number(PART)], |row| row.get(0))?;
        let deleted: Vec<i64> = deleted.collect::<Result<_, _>>()?;
        let next = if deleted.len() == PART {
            deleted.iter().max().copied()
        } else {
            (end < last).then_some(end)
        };
        Ok((deleted.len(), next))
    }

    /// The last ones first, up to `count`, from the one before `before`.
    pub fn list(&self, before: Option<i64>, count: usize) -> Result<Vec<Listed>, HistoryError> {
        self.find(&Sought::default(), before, count)
    }

    /// The ones that are what is `sought`, as `list` gives them.
    pub fn find(
        &self,
        sought: &Sought,
        before: Option<i64>,
        count: usize,
    ) -> Result<Vec<Listed>, HistoryError> {
        let words = sought.words();
        let database = self.database();
        let mut query = database.prepare(FIND)?;
        let mut rows = query.query(params![before.unwrap_or(i64::MAX), sought.request])?;
        let mut found = Vec::new();
        while found.len() < count
            && let Some(row) = rows.next()?
        {
            let one = listed(row)?.ok_or(HistoryError::Unreadable)?;
            if one.has(&words) {
                found.push(one);
            }
        }
        Ok(found)
    }

    /// What the saved request `request` sent before and after `id`; with none, its last one is
    /// the one before.
    pub fn beside(&self, request: &str, id: Option<i64>) -> Result<Beside, HistoryError> {
        let database = self.database();
        let one = |query: &str, id: i64| {
            let found = database.query_row(query, params![id, request], |row| row.get(0));
            found.optional()
        };
        Ok(Beside {
            older: one(OLDER, id.unwrap_or(i64::MAX))?,
            newer: one(NEWER, id.unwrap_or(i64::MAX))?,
        })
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

    /// Deletes everything that there is when it is called.
    pub fn clear(&self) -> Result<(), HistoryError> {
        let last =
            self.database()
                .query_row("select coalesce(max(id), 0) from sends", [], |row| {
                    row.get(0)
                })?;
        self.delete_in_parts(&mut 0, last, || Some(i64::MAX))?;
        self.database().execute_batch("vacuum")?;
        Ok(())
    }
}

/// `file` is there, and nobody else reads it. What SQLite writes beside it is as it is.
pub(crate) fn make_private(file: &Path) -> io::Result<()> {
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
