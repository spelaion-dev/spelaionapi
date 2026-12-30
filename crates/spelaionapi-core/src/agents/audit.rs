//! What agents asked for, in `api/audit.db` of the personal folder. A call is written before it is
//! looked at, and how it ended before its result is given: one that says nothing of its end was
//! cut. Nothing in it is ever changed or deleted by this program, and it holds no secret, no body
//! and nothing that a server said but its status.

use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, params};

use super::shortened;
use crate::history::make_private;

/// In the personal folder.
pub const AUDIT_FILE: &str = "api/audit.db";
/// Goes up with each change of the tables.
const VERSION: i64 = 1;
/// For another program that is writing in it.
const WAIT: Duration = Duration::from_secs(5);
/// The letters kept of each text that an agent says.
const MOST_SAID: usize = 300;
/// And of why something was not done.
const MOST_DETAIL: usize = 1000;

const TABLES: &str = "
    create table calls (
        id           integer primary key autoincrement,
        at_ms        integer not null,
        client       text not null,
        tool         text not null,
        request      text,
        environment  text
    );
    create table endings (
        call         integer primary key references calls (id),
        at_ms        integer not null,
        outcome      text not null
            check (outcome in ('listed', 'answered', 'failed', 'refused')),
        status       integer check ((status is null) = (outcome <> 'answered')),
        detail       text
    );
    create trigger calls_stay before delete on calls
        begin select raise(abort, 'the audit is only added to'); end;
    create trigger calls_do_not_change before update on calls
        begin select raise(abort, 'the audit is only added to'); end;
    create trigger endings_stay before delete on endings
        begin select raise(abort, 'the audit is only added to'); end;
    create trigger endings_do_not_change before update on endings
        begin select raise(abort, 'the audit is only added to'); end;";

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("the audit: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the audit: {0}")]
    Io(#[from] io::Error),
    #[error("a newer version of SpelaionAPI wrote the audit")]
    Newer,
    /// Written by something else.
    #[error("the audit cannot be read")]
    Unreadable,
}

/// What an agent asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// The program that it says it is. Nothing proves it.
    pub client: String,
    pub tool: String,
    pub request: Option<String>,
    pub environment: Option<String>,
}

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEnd {
    Listed,
    Answered {
        status: u16,
    },
    /// It was sent, or tried, and no answer came.
    Failed {
        detail: String,
    },
    /// Nothing was sent.
    Refused {
        detail: String,
    },
}

/// A call, as it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: i64,
    /// In milliseconds since 1970.
    pub at: i64,
    pub asked: Asked,
    /// `None`: it was cut, or it has not ended.
    pub end: Option<CallEnd>,
}

/// Every call waits for the disk.
pub struct Audit {
    database: Mutex<Connection>,
}

impl Audit {
    /// Of the folder `personal`. It is made if it is not there, for this person alone.
    pub fn open(personal: &Path) -> Result<Self, AuditError> {
        let file = personal.join(AUDIT_FILE);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        make_private(&file)?;
        let mut database = Connection::open(&file)?;
        // Another agent's server may be writing.
        database.busy_timeout(WAIT)?;
        let change =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match change.pragma_query_value(None, "user_version", |row| row.get(0))? {
            0 => {
                change.execute_batch(TABLES)?;
                change.pragma_update(None, "user_version", VERSION)?;
            }
            VERSION => {}
            newer if newer > VERSION => return Err(AuditError::Newer),
            _ => return Err(AuditError::Unreadable),
        }
        change.commit()?;
        Ok(Self {
            database: Mutex::new(database),
        })
    }

    fn database(&self) -> MutexGuard<'_, Connection> {
        self.database.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes that a call came, and says its id.
    pub(super) fn begin(&self, asked: &Asked) -> Result<i64, AuditError> {
        let said = |text: &String| shortened(text, MOST_SAID);
        let database = self.database();
        database.execute(
            "insert into calls (at_ms, client, tool, request, environment)
             values (?1, ?2, ?3, ?4, ?5)",
            params![
                now(),
                said(&asked.client),
                said(&asked.tool),
                asked.request.as_ref().map(said),
                asked.environment.as_ref().map(said),
            ],
        )?;
        Ok(database.last_insert_rowid())
    }

    /// Writes how the call `id` ended, once.
    pub(super) fn end(&self, id: i64, end: &CallEnd) -> Result<(), AuditError> {
        let (outcome, status, detail) = match end {
            CallEnd::Listed => ("listed", None, None),
            CallEnd::Answered { status } => ("answered", Some(*status), None),
            CallEnd::Failed { detail } => ("failed", None, Some(detail)),
            CallEnd::Refused { detail } => ("refused", None, Some(detail)),
        };
        let detail = detail.map(|detail| shortened(detail, MOST_DETAIL));
        self.database().execute(
            "insert into endings (call, at_ms, outcome, status, detail) values (?1, ?2, ?3, ?4, ?5)",
            params![id, now(), outcome, status, detail],
        )?;
        Ok(())
    }

    /// The last ones first, up to `count`, from the one before `before`.
    pub fn list(&self, before: Option<i64>, count: u32) -> Result<Vec<Call>, AuditError> {
        listed(&self.database(), before, count)
    }
}

fn listed(database: &Connection, before: Option<i64>, count: u32) -> Result<Vec<Call>, AuditError> {
    let mut query = database.prepare(
        "select id, calls.at_ms, client, tool, request, environment, outcome, status, detail
         from calls left join endings on call = id
         where id < ?1 order by id desc limit ?2",
    )?;
    let mut rows = query.query(params![before.unwrap_or(i64::MAX), count])?;
    let mut calls = Vec::new();
    while let Some(row) = rows.next()? {
        let outcome: Option<String> = row.get(6)?;
        let status: Option<u16> = row.get(7)?;
        let detail: Option<String> = row.get(8)?;
        let detail = detail.unwrap_or_default();
        let end = match (outcome.as_deref(), status) {
            (None, _) => None,
            (Some("listed"), None) => Some(CallEnd::Listed),
            (Some("answered"), Some(status)) => Some(CallEnd::Answered { status }),
            (Some("failed"), None) => Some(CallEnd::Failed { detail }),
            (Some("refused"), None) => Some(CallEnd::Refused { detail }),
            (Some(_), _) => return Err(AuditError::Unreadable),
        };
        calls.push(Call {
            id: row.get(0)?,
            at: row.get(1)?,
            asked: Asked {
                client: row.get(2)?,
                tool: row.get(3)?,
                request: row.get(4)?,
                environment: row.get(5)?,
            },
            end,
        });
    }
    Ok(calls)
}

/// What agents asked for in the folder `personal`, as [`Audit::list`] says it. It writes nothing: no
/// audit is made if no agent has asked for anything, and one that cannot be written is read.
pub fn calls(personal: &Path, before: Option<i64>, count: u32) -> Result<Vec<Call>, AuditError> {
    let file = personal.join(AUDIT_FILE);
    if !file.try_exists()? {
        return Ok(Vec::new());
    }
    match only_read(&file, before, count) {
        // An agent's server was cut while it wrote, and what it left has to be put right first.
        Err(AuditError::Database(error))
            if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ReadOnly) =>
        {
            Audit::open(personal)?.list(before, count)
        }
        read => read,
    }
}

fn only_read(file: &Path, before: Option<i64>, count: u32) -> Result<Vec<Call>, AuditError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(file, flags)?;
    // An agent's server may be writing.
    database.busy_timeout(WAIT)?;
    match database.pragma_query_value(None, "user_version", |row| row.get(0))? {
        // It is being made.
        0 => Ok(Vec::new()),
        VERSION => listed(&database, before, count),
        newer if newer > VERSION => Err(AuditError::Newer),
        _ => Err(AuditError::Unreadable),
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_stays_as_it_is() {
        let personal = tempfile::tempdir().unwrap();
        let audit = Audit::open(personal.path()).unwrap();
        let asked = Asked {
            client: "one\n\u{1b}[2J\u{202e}\u{200b}".into(),
            tool: "x".repeat(5000),
            ..Asked::default()
        };
        let id = audit.begin(&asked).unwrap();
        let detail = "no".to_owned();
        audit.end(id, &CallEnd::Refused { detail }).unwrap();
        for change in [
            "delete from calls",
            "delete from endings",
            "update calls set tool = 'other'",
            "update endings set detail = null",
        ] {
            let error = audit.database().execute(change, []).unwrap_err();
            assert!(error.to_string().contains("only added to"), "{change}");
        }
        // How it ended is said once.
        assert!(audit.end(id, &CallEnd::Listed).is_err());
        drop(audit);
        let kept = Audit::open(personal.path()).unwrap().list(None, 9).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].asked.client, "one  [2J");
        assert!(kept[0].asked.tool.chars().count() <= MOST_SAID + 1);
        let detail = "no".to_owned();
        assert_eq!(kept[0].end, Some(CallEnd::Refused { detail }));
    }

    #[test]
    fn what_is_not_seen_is_not_kept_of_what_an_agent_says() {
        let personal = tempfile::tempdir().unwrap();
        let audit = Audit::open(personal.path()).unwrap();
        for (said, kept) in [
            ("a\u{61c}b", "ab"),
            ("a\u{ad}b\u{2060}c", "abc"),
            ("a\u{2028}b\u{2029}c\nd", "a b c d"),
            ("a\u{e0001}\u{e0041}\u{e007f}b", "ab"),
            ("a\u{1bca0}\u{1bca3}\u{1d173}\u{1d17a}b", "ab"),
            ("a\u{200b}\u{202e}\u{feff}b", "ab"),
            ("a\u{3164}\u{fe0f}\u{2800}b", "ab"),
            ("ñ 漢 👍 é", "ñ 漢 👍 é"),
        ] {
            let text = || said.to_owned();
            let asked = Asked {
                client: text(),
                tool: text(),
                request: Some(text()),
                environment: Some(text()),
            };
            let id = audit.begin(&asked).unwrap();
            audit.end(id, &CallEnd::Refused { detail: text() }).unwrap();
            let call = audit.list(None, 1).unwrap().remove(0);
            let text = || kept.to_owned();
            assert_eq!(
                call.asked,
                Asked {
                    client: text(),
                    tool: text(),
                    request: Some(text()),
                    environment: Some(text()),
                }
            );
            assert_eq!(call.end, Some(CallEnd::Refused { detail: text() }));
        }
    }

    #[test]
    fn reading_what_was_asked_makes_no_audit() {
        let personal = tempfile::tempdir().unwrap();
        assert_eq!(calls(personal.path(), None, 9).unwrap(), []);
        assert_eq!(std::fs::read_dir(personal.path()).unwrap().count(), 0);
        let audit = Audit::open(personal.path()).unwrap();
        for tool in ["one", "two", "three"] {
            let tool = tool.to_owned();
            let asked = Asked {
                tool,
                ..Asked::default()
            };
            audit.begin(&asked).unwrap();
        }
        // While an agent's server has it open.
        let last = calls(personal.path(), None, 2).unwrap();
        assert_eq!(last[0].asked.tool, "three");
        assert_eq!(last[1].asked.tool, "two");
        let older = calls(personal.path(), Some(last[1].id), 2).unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].asked.tool, "one");

        // Nor is it written: one that can only be read is read.
        drop(audit);
        let file = personal.path().join(AUDIT_FILE);
        let usual = std::fs::metadata(&file).unwrap().permissions();
        let mut only_read = usual.clone();
        only_read.set_readonly(true);
        std::fs::set_permissions(&file, only_read).unwrap();
        let all = calls(personal.path(), None, 9);
        // Windows does not delete it as it is.
        std::fs::set_permissions(&file, usual).unwrap();
        assert_eq!(all.unwrap().len(), 3);
    }

    #[test]
    fn what_was_sent_is_never_said_to_be_refused() {
        use crate::agents::Refused;
        assert!(matches!(Refused::NotTold.end(), CallEnd::Failed { .. }));
        assert!(matches!(Refused::Broken.end(), CallEnd::Refused { .. }));
    }

    #[test]
    fn one_that_was_cut_while_it_was_written_is_put_right_and_read() {
        let personal = tempfile::tempdir().unwrap();
        let audit = Audit::open(personal.path()).unwrap();
        for _ in 0..200 {
            let asked = Asked {
                tool: "x".repeat(MOST_SAID),
                ..Asked::default()
            };
            audit.begin(&asked).unwrap();
        }
        // As the disk is in the middle of a change, with a part of it already in the file.
        let writing = audit.database();
        writing
            .execute_batch(
                "pragma cache_size = 1; begin;
                 insert into calls (at_ms, client, tool) select at_ms, client, tool from calls",
            )
            .unwrap();
        let cut = tempfile::tempdir().unwrap();
        std::fs::create_dir(cut.path().join("api")).unwrap();
        for file in [AUDIT_FILE, "api/audit.db-journal"] {
            std::fs::copy(personal.path().join(file), cut.path().join(file)).unwrap();
        }
        let file = cut.path().join(AUDIT_FILE);
        assert!(matches!(
            only_read(&file, None, 1),
            Err(AuditError::Database(_))
        ));
        let all = calls(cut.path(), None, 500).unwrap();
        assert_eq!(all.len(), 200);
    }

    #[test]
    fn the_audit_of_a_newer_version_is_not_written() {
        let personal = tempfile::tempdir().unwrap();
        let audit = Audit::open(personal.path()).unwrap();
        audit
            .database()
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(audit);
        assert!(matches!(
            Audit::open(personal.path()),
            Err(AuditError::Newer)
        ));
    }
}
