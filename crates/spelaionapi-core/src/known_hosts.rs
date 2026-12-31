//! The SSH servers whose keys the person has accepted, to be seen and taken out. The files are read
//! and written by `spelaion-transport`, as for SpelaionSSH: only the app's own is ever changed, and
//! only by taking a line out of it.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use spelaion_transport::{HostPatterns, KnownHosts, KnownHostsError};

use crate::send::Client;

pub use spelaion_transport::LineKind;

/// The files that a server is looked for in when nothing of a team is gone by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownServers {
    /// The app's own, which SpelaionDB and SpelaionSSH share.
    pub app: ServersFile,
    /// The person's `~/.ssh/known_hosts`, which is never written.
    pub persons: Option<ServersFile>,
}

/// One that is not there has no lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServersFile {
    pub file: PathBuf,
    pub lines: Vec<KnownServer>,
    /// Why it could not be read: what the system said.
    pub problem: Option<String>,
}

/// What a line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownServer {
    /// From 1, as the errors of a send name it.
    pub line: usize,
    /// As it is written.
    pub text: String,
    pub kind: LineKind,
    /// `None`: they are written so that nobody can read which ones they are.
    pub hosts: Option<String>,
    pub algorithm: Option<String>,
    pub fingerprint: Option<String>,
    pub problem: Option<LineProblem>,
}

/// Why a line is not used. A server that is looked for in a file with one may be refused by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineProblem {
    /// It starts with an `@` word that is none of the two that are known.
    UnknownMarker,
    /// It ends before its key.
    NoKey,
    /// Its key is not one, is not of the kind that it says, or is of one that is not read here.
    NotKey,
    /// Its server is written so that nobody can read it, and not as OpenSSH does.
    NotHashed,
    /// It is not text. It cannot be told from another by what is shown, so it is not taken out.
    NotText,
}

/// Why a line was not taken out. The file is as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotForgotten {
    #[error("the line is not there any more as it was shown")]
    Changed,
    #[error("{} is the person's own, which is never written", file.display())]
    Persons { file: PathBuf },
    #[error("{detail}")]
    NotWritten { detail: String },
}

/// The servers that are known to whoever has the folder `personal`.
pub fn known_servers(personal: &Path) -> KnownServers {
    let listing = KnownHosts::for_user(personal).listing();
    KnownServers {
        app: file(listing.app),
        persons: listing.user.map(file),
    }
}

/// Takes line `line` out of the app's own file, if it still says `text`. What `client` has open
/// through an SSH server is let go of: the next send asks about one that is not known any more.
pub fn forget_server(
    personal: &Path,
    line: usize,
    text: &str,
    client: &Client,
) -> Result<(), NotForgotten> {
    let forgotten = KnownHosts::for_user(personal).forget_line(line, text);
    forgotten.map_err(|error| match error {
        KnownHostsError::NotThere { .. } => NotForgotten::Changed,
        KnownHostsError::NotTheAppsFile { file } => NotForgotten::Persons { file },
        KnownHostsError::Io { .. }
        | KnownHostsError::InvalidHosts(_)
        | KnownHostsError::InvalidKey(_)
        | KnownHostsError::NotOffered => NotForgotten::NotWritten {
            detail: error.to_string(),
        },
    })?;
    client.let_go_of_ssh();
    Ok(())
}

fn file(theirs: spelaion_transport::HostsFile) -> ServersFile {
    ServersFile {
        file: theirs.file,
        lines: theirs.lines.into_iter().map(server).collect(),
        problem: theirs.problem,
    }
}

fn server(theirs: spelaion_transport::KnownHostLine) -> KnownServer {
    let problem = problem_of(&theirs);
    KnownServer {
        line: theirs.line,
        text: theirs.text,
        kind: theirs.kind,
        hosts: match theirs.hosts {
            HostPatterns::Written(hosts) => Some(hosts),
            HostPatterns::Hashed => None,
        },
        algorithm: theirs.algorithm,
        fingerprint: theirs.fingerprint,
        problem,
    }
}

/// What a send finds wrong in it too (`hostkeys.rs`, there): their list says nothing of a line that
/// is not text, nor of a server that is badly hidden, and each one refuses all that is looked for in
/// its file.
fn problem_of(line: &spelaion_transport::KnownHostLine) -> Option<LineProblem> {
    let is_marked = match line.kind {
        LineKind::Key => false,
        LineKind::Revoked | LineKind::CertAuthority | LineKind::Unknown => true,
    };
    let mut fields = line.text.split_ascii_whitespace();
    let read = fields.by_ref().take(if is_marked { 4 } else { 3 });
    let read: Vec<&str> = read.collect();
    // What is left of a byte that is no text.
    if read.iter().any(|field| field.contains('\u{fffd}')) {
        return Some(LineProblem::NotText);
    }
    if line.kind == LineKind::Unknown {
        return Some(LineProblem::UnknownMarker);
    }
    let hosts = read.get(usize::from(is_marked));
    if hosts.is_some_and(|hosts| hosts.starts_with("|1|") && !is_hashed(hosts)) {
        return Some(LineProblem::NotHashed);
    }
    line.problem.as_ref()?;
    let has_key = read.len() == if is_marked { 4 } else { 3 };
    Some(if has_key {
        LineProblem::NotKey
    } else {
        LineProblem::NoKey
    })
}

/// `|1|salt|digest`, of a SHA-1.
fn is_hashed(hosts: &str) -> bool {
    const DIGEST: usize = 20;
    let parts = hosts
        .strip_prefix("|1|")
        .and_then(|rest| rest.split_once('|'));
    parts.is_some_and(|(salt, digest)| {
        let bytes = |text: &str| BASE64_STANDARD.decode(text).unwrap_or_default();
        !bytes(salt).is_empty() && bytes(digest).len() == DIGEST
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";

    fn lines(bytes: &[u8]) -> Vec<KnownServer> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("known_hosts"), bytes).unwrap();
        known_servers(dir.path()).app.lines
    }

    #[test]
    fn each_line_says_what_it_is_and_what_is_wrong_with_it() {
        let hashed = "|1|F1E1KeoE/eEWhi10WpGv4OdiO6Y=|3988QV0VE8wmZL7suNrYQLITLCg=";
        for (written, kind, hosts, problem) in [
            (format!("a,b {KEY} me"), LineKind::Key, Some("a,b"), None),
            (format!("{hashed} {KEY}"), LineKind::Key, None, None),
            (
                format!("@revoked a {KEY}"),
                LineKind::Revoked,
                Some("a"),
                None,
            ),
            (
                format!("@cert-authority *.a {KEY}"),
                LineKind::CertAuthority,
                Some("*.a"),
                None,
            ),
            (
                format!("@new a {KEY}"),
                LineKind::Unknown,
                Some("a"),
                Some(LineProblem::UnknownMarker),
            ),
            (
                "a ssh-ed25519".into(),
                LineKind::Key,
                Some("a"),
                Some(LineProblem::NoKey),
            ),
            (
                "@revoked a ssh-ed25519".into(),
                LineKind::Revoked,
                Some("a"),
                Some(LineProblem::NoKey),
            ),
            (
                "a ssh-ed25519 AAAA".into(),
                LineKind::Key,
                Some("a"),
                Some(LineProblem::NotKey),
            ),
            (
                format!("a {}", KEY.replace("ssh-ed25519", "ssh-rsa")),
                LineKind::Key,
                Some("a"),
                Some(LineProblem::NotKey),
            ),
            (
                format!("|1|F1E1|3988 {KEY}"),
                LineKind::Key,
                None,
                Some(LineProblem::NotHashed),
            ),
            (
                format!("@revoked |1|F1E1 {KEY}"),
                LineKind::Revoked,
                None,
                Some(LineProblem::NotHashed),
            ),
        ] {
            let all = lines(format!("# Ours.\r\n\r\n{written}\r\n").as_bytes());
            let [line] = &all[..] else {
                panic!("{written}: {all:?}");
            };
            assert_eq!((line.line, &line.text), (3, &written));
            assert_eq!(
                (line.kind, line.hosts.as_deref()),
                (kind, hosts),
                "{written}"
            );
            assert_eq!(line.problem, problem, "{written}");
        }
    }

    #[test]
    fn one_that_is_not_text_is_told_and_a_comment_may_be_so() {
        let mut bytes = b"a\xff ".to_vec();
        bytes.extend(KEY.as_bytes());
        bytes.extend(b"\nb ");
        bytes.extend(KEY.as_bytes());
        bytes.extend(b" se\xf1or\n");
        let problems: Vec<_> = lines(&bytes).iter().map(|line| line.problem).collect();
        assert_eq!(problems, [Some(LineProblem::NotText), None]);
    }

    #[test]
    fn only_the_line_that_was_shown_is_taken_out() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("known_hosts");
        let client = Client::new();
        let forget = |line, text: &str| forget_server(dir.path(), line, text, &client);
        assert_eq!(forget(1, "a"), Err(NotForgotten::Changed));
        assert!(!file.exists());

        let (a, b) = (format!("a {KEY}"), format!("@new b {KEY}"));
        let whole = format!("# Ours.\n{a}\r\n{b}\n");
        std::fs::write(&file, &whole).unwrap();
        // Another line took its place, or it is a comment.
        for (line, text) in [(3, a.as_str()), (2, b.as_str()), (1, ""), (9, &a), (0, &a)] {
            assert_eq!(forget(line, text), Err(NotForgotten::Changed), "{line}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), whole);
        }
        forget(3, &b).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("# Ours.\n{a}\r\n")
        );
        forget(2, &a).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Ours.\n");
    }

    #[test]
    fn a_file_that_is_not_read_says_why() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(known_servers(dir.path()).app.problem, None);
        std::fs::create_dir(dir.path().join("known_hosts")).unwrap();
        let app = known_servers(dir.path()).app;
        assert!(app.problem.is_some() && app.lines.is_empty());
    }
}
