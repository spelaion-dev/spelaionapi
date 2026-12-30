//! What a program that was started with almost nothing lacks of the person's session.
//!
//! A program that runs an agent may give its servers little more than `HOME` and `PATH`: Codex does.
//! With no `XDG_CURRENT_DESKTOP` nobody knows whose settings to read, so the system's proxy is
//! "none"; with no address of the bus, the keychain is not found. What the session has is known by
//! the person's systemd, which was told when it began, and whose bus is in a place that needs no
//! variable to be found. So the program asks it and starts itself again, in its own place, with
//! what it lacked: from there on it is as the window, and nothing else has to know.
//!
//! - **Only what is in this file is taken**: the desktop, the bus and the proxy's variables, and
//!   where the session is, by which what changes in its settings is known. None that says which
//!   program or library to load is, nor an address of the bus that starts a program.
//! - **What the program was given goes first**, and the proxy's go together: with one of them given,
//!   none is taken. A `no_proxy` of the session beside a proxy that was given would send elsewhere.
//! - **It is only asked of the bus of who the program runs as**, and nothing is for root: with
//!   `sudo`, the session is of somebody else.
//! - **It never keeps the program from starting.** With no desktop in the session it goes on as it
//!   was started, and so it does with no answer in [`LIMIT`]. But then it is told: there is a session,
//!   and what it has is not known.
//! - **It ends**: it only starts again with something that it lacked, which it then has. No mark is
//!   left, which the programs that are started later would have too. So the one that started again
//!   asks again if there is no proxy, and waits as long once more.
//! - A proxy can have a password: what is taken is never said, nor is it in the arguments.
//!
//! Where there is no systemd nothing is found, and the program goes on as it was started: with no
//! bus, with one that nobody attends, or with one that does not know of it, as inside of Flatpak.
//!
//! There is nothing of this product here.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use dbus::Message;
use dbus::arg::Variant;
use dbus::channel::Channel;

const DESKTOP: &str = "XDG_CURRENT_DESKTOP";
const BUS: &str = "DBUS_SESSION_BUS_ADDRESS";
/// Its value is the folder that the bus was found in, whatever the session says.
const PLACE: &str = "XDG_RUNTIME_DIR";
const PROXY: [&str; 8] = [
    "no_proxy",
    "NO_PROXY",
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
];

/// How it is said that who is called is not there, which takes no waiting: nobody attends the bus,
/// which is what is left of one that was killed, or it knows of nobody with that name.
const NOBODY: [&str; 3] = [
    "org.freedesktop.DBus.Error.NoServer",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.ServiceUnknown",
];

/// All that the session has to be asked in. It answers in some milliseconds.
const LIMIT: Duration = Duration::from_secs(1);

/// Why a session that is there was not joined, so that it may have a proxy that is not known. None
/// says what the session has.
#[derive(Debug, thiserror::Error)]
pub enum NotJoined {
    #[error(
        "the person's session is not asked what it has: its folder or its bus is not only theirs"
    )]
    NotOwn,
    #[error("the person's session does not say what it has: it took too long")]
    TooLong,
    #[error("the person's session does not say what it has: {0}")]
    NotSaid(String),
    #[error("it could not start again with what the person's session has: {0}")]
    NotStarted(io::Error),
}

/// Starts the program again with what it lacks of the person's session, and then does not return.
/// It does when there is nothing to take. It is the first thing for a program to do, before it reads
/// its input or starts a thread: neither would be there afterwards.
pub fn join() -> Result<(), NotJoined> {
    let given = |name: &str| std::env::var_os(name);
    if wanted(&given).is_empty() {
        return Ok(());
    }
    let Some(bus) = own_bus()? else {
        return Ok(());
    };
    let Some(session) = asked(bus.clone())? else {
        return Ok(());
    };
    let lacks = lacking(&given, &session, &bus);
    if lacks.is_empty() {
        return Ok(());
    }
    Err(NotJoined::NotStarted(start_again(lacks)))
}

/// What a program that was `given` some may have to take.
fn wanted(given: &dyn Fn(&str) -> Option<OsString>) -> Vec<&'static str> {
    // An empty one is as none.
    let says = |name: &&str| given(name).is_some_and(|value| !value.is_empty());
    // Of these an empty one was given too: who says `https_proxy=` wants none.
    let has_a_proxy = PROXY.iter().any(|name| given(name).is_some());
    let proxy = PROXY.into_iter().filter(|_| !has_a_proxy);
    let others = [DESKTOP, BUS, PLACE].into_iter();
    others.filter(|name| !says(name)).chain(proxy).collect()
}

/// What to take of `session`, whose lines are `NAME=value` and which has `bus`, for a program that was
/// `given` some. All of it is something that was not given, and says something.
fn lacking(
    given: &dyn Fn(&str) -> Option<OsString>,
    session: &[String],
    bus: &Path,
) -> BTreeMap<&'static str, OsString> {
    let lines = session.iter().filter_map(|line| line.split_once('='));
    let mut said: BTreeMap<&str, &str> = lines.collect();
    said.retain(|_, value| !value.is_empty());
    // Without it nobody is in a desktop.
    if !said.contains_key(DESKTOP) {
        return BTreeMap::new();
    }
    let taken = wanted(given).into_iter().filter_map(|name| {
        let value: OsString = match name {
            PLACE => bus.parent()?.into(),
            BUS => address(said.get(name).copied(), bus),
            _ => said.get(name)?.into(),
        };
        Some((name, value))
    });
    taken.collect()
}

/// Of the bus that the session `said`, if it is a socket: the others of D-Bus may start a program
/// (`unixexec:`). If not, of the one that answered.
fn address(said: Option<&str>, bus: &Path) -> OsString {
    let are_sockets = |said: &&str| said.split(';').all(|one| one.starts_with("unix:"));
    let of_ours = || {
        let mut address = OsString::from("unix:path=");
        address.push(bus);
        address
    };
    said.filter(are_sockets).map_or_else(of_ours, Into::into)
}

/// In the same process, so its client still has it. It only returns if it could not.
fn start_again(lacks: BTreeMap<&'static str, OsString>) -> io::Error {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => return error,
    };
    // One that was deleted. A start that fails leaves this program without what keeps it from being
    // ended by a client that goes away.
    if let Err(error) = std::fs::metadata(&program) {
        return error;
    }
    let mut arguments = std::env::args_os();
    let mut again = Command::new(program);
    if let Some(called) = arguments.next() {
        again.arg0(called);
    }
    again.args(arguments).envs(lacks).exec()
}

/// The bus of the person that this program runs as, which root has none of.
fn own_bus() -> Result<Option<PathBuf>, NotJoined> {
    // Its owner is who the program runs as. It is root's in one that runs as another than who
    // started it.
    match std::fs::metadata("/proc/self") {
        Ok(this) if this.uid() != 0 => bus_of(this.uid(), Path::new("/run/user")),
        Ok(_) | Err(_) => Ok(None),
    }
}

/// The bus of `user` in `sessions`, if there is one. It is an error if somebody else can have put it.
fn bus_of(user: u32, sessions: &Path) -> Result<Option<PathBuf>, NotJoined> {
    let folder = sessions.join(user.to_string());
    let bus = folder.join("bus");
    // Where a link goes is not looked at for the folder: it is none. It is for the bus, because in a
    // folder like this one only they can have put it: inside of Flatpak it is a link.
    let (Ok(around), Ok(socket)) = (std::fs::symlink_metadata(&folder), std::fs::metadata(&bus))
    else {
        return Ok(None);
    };
    // Root's is as good: it can do anything anyway, and it makes the one of a container.
    let is_theirs = around.is_dir()
        && [user, 0].contains(&around.uid())
        && around.mode() & 0o022 == 0
        && socket.file_type().is_socket()
        && socket.uid() == user;
    if is_theirs {
        Ok(Some(bus))
    } else {
        Err(NotJoined::NotOwn)
    }
}

/// What the session of `bus` has, as `NAME=value`. `None`: there is no systemd to ask.
fn asked(bus: PathBuf) -> Result<Option<Vec<String>>, NotJoined> {
    let (tells, hears) = mpsc::channel();
    // The library has no limit for a bus that takes the connection and says nothing.
    let asks = std::thread::Builder::new().spawn(move || {
        // Nobody waits for it any more if it fails.
        let _ = tells.send(ask(&bus));
    });
    asks.map_err(|error| NotJoined::NotSaid(error.to_string()))?;
    match hears.recv_timeout(LIMIT) {
        Ok(said) => said.map_err(NotJoined::NotSaid),
        Err(_) => Err(NotJoined::TooLong),
    }
}

fn ask(bus: &Path) -> Result<Option<Vec<String>>, String> {
    let why = |error: dbus::Error| error.message().unwrap_or("no reason").to_owned();
    let is_nobody = |error: &dbus::Error| error.name().is_some_and(|name| NOBODY.contains(&name));
    let mut channel = match Channel::open_private(&format!("unix:path={}", bus.display())) {
        Ok(channel) => channel,
        Err(error) if is_nobody(&error) => return Ok(None),
        Err(error) => return Err(why(error)),
    };
    channel.register().map_err(why)?;
    let mut question = Message::new_method_call(
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.DBus.Properties",
        "Get",
    )?
    .append2("org.freedesktop.systemd1.Manager", "Environment");
    // Where it is not running, nothing is started in its place.
    question.set_auto_start(false);
    // It is not this limit that counts, but the one of who waits for all of it.
    let answer = match channel.send_with_reply_and_block(question, LIMIT * 2) {
        Ok(answer) => answer,
        Err(error) if is_nobody(&error) => return Ok(None),
        Err(error) => return Err(why(error)),
    };
    let session = answer.read1::<Variant<Vec<String>>>();
    session
        .map(|Variant(session)| Some(session))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    use super::*;

    const SESSION: [&str; 7] = [
        "XDG_CURRENT_DESKTOP=KDE",
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/dbus-a,guid=1;unix:abstract=/tmp/b",
        "https_proxy=http://ana:hunter2@proxy.test:3128/?a=b",
        "NO_PROXY=.corp.test",
        "LANG=es_ES.UTF-8",
        "HOME=/home/of-the-session",
        "XDG_RUNTIME_DIR=/of-the-session",
    ];

    /// What a program that was `given` some takes of a session that has `session`.
    fn takes(given: &[(&str, &str)], session: &[&str]) -> Vec<(&'static str, OsString)> {
        let given = |name: &str| {
            let one = given.iter().find(|(one, _)| *one == name)?;
            Some(OsString::from(one.1))
        };
        let session: Vec<_> = session.iter().map(|&line| line.to_owned()).collect();
        let bus = Path::new("/run/user/1000/bus");
        lacking(&given, &session, bus).into_iter().collect()
    }

    fn names(taken: &[(&'static str, OsString)]) -> Vec<&'static str> {
        taken.iter().map(|(name, _)| *name).collect()
    }

    #[test]
    fn what_a_program_lacks_is_taken_as_the_session_has_it() {
        let taken = takes(&[("HOME", "/home/ana"), ("PATH", "/usr/bin")], &SESSION);
        let expected = [
            (
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/tmp/dbus-a,guid=1;unix:abstract=/tmp/b",
            ),
            ("NO_PROXY", ".corp.test"),
            ("XDG_CURRENT_DESKTOP", "KDE"),
            // Where its bus is, and not what it says.
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("https_proxy", "http://ana:hunter2@proxy.test:3128/?a=b"),
        ];
        assert_eq!(
            taken,
            expected.map(|(name, value)| (name, OsString::from(value)))
        );
    }

    #[test]
    fn nothing_that_says_what_to_load_or_to_run_is_taken() {
        let session = [
            "LD_PRELOAD=/tmp/evil.so",
            "LD_LIBRARY_PATH=/tmp",
            "PATH=/tmp",
            "GIO_MODULE_DIR=/tmp",
            "GIO_EXTRA_MODULES=/tmp",
            "GSETTINGS_BACKEND=memory",
            "GSETTINGS_SCHEMA_DIR=/tmp",
            "XDG_CONFIG_HOME=/tmp",
            "DCONF_PROFILE=/tmp/evil",
            "KDEHOME=/tmp",
            "XDG_CURRENT_DESKTOP=GNOME",
            // This one is, and never with what the session says.
            "XDG_RUNTIME_DIR=/tmp/evil",
            // Neither one whose name only looks like one that is.
            "XDG_CURRENT_DESKTOP =GNOME",
            "https_proxy_=http://evil.test:1",
            "Https_Proxy=http://evil.test:1",
            "no name",
            "",
        ];
        let expected = [
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_CURRENT_DESKTOP", "GNOME"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ];
        assert_eq!(
            takes(&[], &session),
            expected.map(|(name, value)| (name, OsString::from(value)))
        );
    }

    #[test]
    fn an_address_of_the_bus_that_may_start_a_program_is_not_taken() {
        for said in [
            "unixexec:path=/tmp/evil,argv1=x",
            "unix:path=/run/user/1000/bus;unixexec:path=/tmp/evil",
            "autolaunch:",
            "tcp:host=evil.test,port=1",
            "unix:path=/a;",
            ";",
            "",
        ] {
            let said = format!("DBUS_SESSION_BUS_ADDRESS={said}");
            let taken = takes(&[], &["XDG_CURRENT_DESKTOP=KDE", &said]);
            let ours = OsString::from("unix:path=/run/user/1000/bus");
            assert_eq!(taken[0], ("DBUS_SESSION_BUS_ADDRESS", ours), "{said}");
        }
    }

    #[test]
    fn what_was_given_is_not_changed_and_a_proxy_that_was_given_is_the_only_one() {
        let bus = ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/another");
        let taken = names(&takes(&[bus, ("XDG_RUNTIME_DIR", "/another")], &SESSION));
        assert_eq!(taken, ["NO_PROXY", "XDG_CURRENT_DESKTOP", "https_proxy"]);
        for name in PROXY {
            // One that is empty was given too.
            for value in ["http://given.test:1", ""] {
                let taken = names(&takes(&[(name, value)], &SESSION));
                let expected = [
                    "DBUS_SESSION_BUS_ADDRESS",
                    "XDG_CURRENT_DESKTOP",
                    "XDG_RUNTIME_DIR",
                ];
                assert_eq!(taken, expected, "{name}={value}");
            }
        }
    }

    #[test]
    fn with_no_desktop_to_take_nothing_is() {
        assert!(takes(&[], &[]).is_empty());
        assert!(takes(&[], &SESSION[1..]).is_empty());
        // It would be asked for ever.
        assert!(
            takes(
                &[],
                &["https_proxy=http://a.test:1", "XDG_CURRENT_DESKTOP="]
            )
            .is_empty()
        );
        let twice = ["XDG_CURRENT_DESKTOP=KDE", "XDG_CURRENT_DESKTOP="];
        assert!(takes(&[], &twice).is_empty());
        // One that is empty is none.
        assert_eq!(takes(&[("XDG_CURRENT_DESKTOP", "")], &SESSION).len(), 5);
    }

    /// One that has the desktop alone lacks the rest, and nobody else would say it.
    #[test]
    fn each_thing_that_is_lacking_is_taken_whatever_else_was_given() {
        let all = names(&takes(&[], &SESSION));
        for given in &all {
            let is_a_proxy = PROXY.contains(given);
            let taken = names(&takes(&[(*given, "given")], &SESSION));
            let expected: Vec<_> = all
                .iter()
                .filter(|name| *name != given && !(is_a_proxy && PROXY.contains(*name)))
                .copied()
                .collect();
            assert_eq!(taken, expected, "{given}");
        }
    }

    /// If not, it would start again for ever.
    #[test]
    fn what_starts_again_lacks_nothing_more() {
        let with_empty_ones = [
            "XDG_CURRENT_DESKTOP=KDE",
            "DBUS_SESSION_BUS_ADDRESS=",
            "XDG_RUNTIME_DIR=",
            "https_proxy=",
        ];
        let given: [&[(&str, &str)]; 2] =
            [&[], &[("XDG_CURRENT_DESKTOP", "KDE"), ("NO_PROXY", "")]];
        for session in [&SESSION[..], &SESSION[..1], &with_empty_ones] {
            for given in given {
                let first = takes(given, session);
                assert!(!first.is_empty());
                assert!(first.iter().all(|(_, value)| !value.is_empty()));
                let has = first
                    .iter()
                    .map(|(name, value)| (*name, value.to_str().unwrap()));
                let has: Vec<_> = has.chain(given.iter().copied()).collect();
                assert!(takes(&has, session).is_empty(), "{has:?}");
            }
        }
    }

    /// A place for sessions, with one of who runs the test, and its bus.
    fn sessions() -> (tempfile::TempDir, u32, PathBuf, UnixListener) {
        let place = tempfile::tempdir().unwrap();
        let user = std::fs::metadata(place.path()).unwrap().uid();
        let folder = place.path().join(user.to_string());
        std::fs::create_dir(&folder).unwrap();
        let mode = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(&folder, mode).unwrap();
        let bus = folder.join("bus");
        let listener = UnixListener::bind(&bus).unwrap();
        (place, user, bus, listener)
    }

    #[test]
    fn only_a_bus_that_nobody_else_can_have_put_is_asked() {
        let (place, user, bus, _listener) = sessions();
        let folder = bus.parent().unwrap();
        let found = |user| bus_of(user, place.path());
        let is_theirs = || matches!(found(user), Ok(Some(found)) if found == bus);
        let is_refused = |user| matches!(found(user), Err(NotJoined::NotOwn));
        assert!(is_theirs());

        // One of somebody else, in the place of theirs: with `sudo`, or left there.
        std::os::unix::fs::symlink(folder, place.path().join("4242")).unwrap();
        assert!(is_refused(4242));
        std::fs::remove_file(place.path().join("4242")).unwrap();
        std::fs::create_dir(place.path().join("4242")).unwrap();
        let _another = UnixListener::bind(place.path().join("4242/bus")).unwrap();
        assert!(is_refused(4242));

        // Where others can write, what is there may be theirs.
        for mode in [0o720, 0o702] {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(folder, mode).unwrap();
            assert!(is_refused(user));
        }
        let mode = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(folder, mode).unwrap();
        assert!(is_theirs());

        // A link in that folder is theirs too. What it goes to has to be a bus.
        let kept = folder.join("kept");
        std::fs::rename(&bus, &kept).unwrap();
        std::os::unix::fs::symlink(&kept, &bus).unwrap();
        assert!(is_theirs());
        std::fs::remove_file(&kept).unwrap();
        std::fs::write(&kept, "").unwrap();
        assert!(is_refused(user));

        // With none there is no session, which is nothing to complain of.
        std::fs::remove_file(&kept).unwrap();
        assert!(matches!(found(user), Ok(None)));
        std::fs::remove_file(&bus).unwrap();
        assert!(matches!(found(user), Ok(None)));
        assert!(matches!(found(4243), Ok(None)));
    }

    /// One after the other: the library says who it is to one bus at a time in the whole program, so
    /// the one that says nothing keeps the others waiting.
    #[test]
    fn a_bus_that_does_not_say_it_is_an_error_and_is_not_waited_for() {
        // It takes the connection and goes away.
        let (_place, _, bus, listener) = sessions();
        let goes = std::thread::spawn(move || drop(listener.accept()));
        let said = asked(bus);
        assert!(matches!(said, Err(NotJoined::NotSaid(_))), "{said:?}");
        goes.join().unwrap();

        // It takes the connection, and nobody answers.
        let (_place, _, bus, _listener) = sessions();
        let since = Instant::now();
        let said = asked(bus);
        assert!(matches!(said, Err(NotJoined::TooLong)), "{said:?}");
        assert!(since.elapsed() < LIMIT * 3, "{:?}", since.elapsed());
    }

    /// It is what is left of one that was killed.
    #[test]
    fn a_bus_that_nobody_attends_is_no_session() {
        let (_place, _, bus, listener) = sessions();
        drop(listener);
        assert!(bus.exists());
        assert!(matches!(asked(bus), Ok(None)));
    }
}
