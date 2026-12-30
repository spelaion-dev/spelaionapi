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
//!   One that was given with nothing in it wants no proxy, and the desktop is not taken either.
//! - **It is only asked of the bus of who the program runs as**, and nothing is for root: with
//!   `sudo`, the session is of somebody else.
//! - **It never keeps the program from starting.** With neither a desktop nor a proxy in the session
//!   it goes on as it was started, and so it does with no answer in [`LIMIT`]. But then it is told, if
//!   there may be a proxy that nobody knows of ([`leaves_a_doubt`]).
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
use std::fmt::Write as _;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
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

/// The ones of the proxy that say one, for some servers or for all.
const SAYS_ONE: [&str; 6] = [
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
    let problem = match to_take(&given) {
        Ok(lacks) if lacks.is_empty() => return Ok(()),
        Ok(lacks) => NotJoined::NotStarted(start_again(lacks)),
        Err(problem) => problem,
    };
    if leaves_a_doubt(&given, &problem) {
        Err(problem)
    } else {
        Ok(())
    }
}

/// What to take of the person's session, for a program that was `given` some.
fn to_take(
    given: &dyn Fn(&str) -> Option<OsString>,
) -> Result<BTreeMap<&'static str, OsString>, NotJoined> {
    if wanted(given).is_empty() {
        return Ok(BTreeMap::new());
    }
    let Some(bus) = own_bus()? else {
        return Ok(BTreeMap::new());
    };
    let session = asked(bus.socket.clone())?;
    Ok(session.map_or_else(BTreeMap::new, |session| lacking(given, &session, &bus)))
}

/// Whether, with this `problem`, a program that was `given` some may go directly where the session has
/// a proxy, and nobody would know.
fn leaves_a_doubt(given: &dyn Fn(&str) -> Option<OsString>, problem: &NotJoined) -> bool {
    let wants = wanted(given);
    let may_have_one = wants
        .iter()
        .any(|name| *name == DESKTOP || PROXY.contains(name));
    // Who gives both is inside of the session, as a terminal is, and gives the proxy that it has. That
    // systemd is slow is no reason to stop what they have always sent.
    let is_from_inside = !wants.contains(&DESKTOP) && !wants.contains(&BUS);
    match problem {
        NotJoined::TooLong | NotJoined::NotSaid(_) => may_have_one && !is_from_inside,
        NotJoined::NotOwn | NotJoined::NotStarted(_) => may_have_one,
    }
}

/// What a program that was `given` some may have to take.
fn wanted(given: &dyn Fn(&str) -> Option<OsString>) -> Vec<&'static str> {
    // An empty one is as none.
    let says = |name: &str| given(name).is_some_and(|value| !value.is_empty());
    // Of these an empty one was given too: who says `https_proxy=` wants none. The desktop's would be
    // one, so it is not looked for. An empty `no_proxy` says nothing of that.
    let is_blank = |value: OsString| value.to_string_lossy().trim().is_empty();
    let wants_none = SAYS_ONE
        .iter()
        .any(|name| given(name).is_some_and(is_blank));
    let has_a_proxy = PROXY.iter().any(|name| given(name).is_some());
    let proxy = PROXY.into_iter().filter(|_| !has_a_proxy);
    let others = [DESKTOP, BUS, PLACE].into_iter();
    others
        .filter(|name| !says(name) && !(*name == DESKTOP && wants_none))
        .chain(proxy)
        .collect()
}

/// What to take of `session`, whose lines are `NAME=value` and which has `bus`, for a program that was
/// `given` some. All of it is something that was not given, and says something.
fn lacking(
    given: &dyn Fn(&str) -> Option<OsString>,
    session: &[String],
    bus: &Bus,
) -> BTreeMap<&'static str, OsString> {
    let lines = session.iter().filter_map(|line| line.split_once('='));
    let mut said: BTreeMap<&str, &str> = lines.collect();
    said.retain(|_, value| !value.is_empty());
    // With neither, nobody is in a desktop and there is nothing to go by. A server of a company's may
    // have the proxy alone, for whoever comes in.
    if !said.contains_key(DESKTOP) && !PROXY.iter().any(|name| said.contains_key(name)) {
        return BTreeMap::new();
    }
    let taken = wanted(given).into_iter().filter_map(|name| {
        let value: OsString = match name {
            PLACE => bus.place.clone().into(),
            BUS => address(said.get(name).copied(), &bus.socket).into(),
            _ => said.get(name)?.into(),
        };
        Some((name, value))
    });
    taken.collect()
}

/// Of the bus that the session `said`, if it is a socket: the others of D-Bus may start a program
/// (`unixexec:`). If not, of the one that answered.
fn address(said: Option<&str>, socket: &Path) -> String {
    let are_sockets = |said: &&str| said.split(';').all(|one| one.starts_with("unix:"));
    said.filter(are_sockets)
        .map_or_else(|| address_of(socket), Into::into)
}

/// As D-Bus writes it: what could be taken for something else is written with its number.
fn address_of(socket: &Path) -> String {
    let mut address = String::from("unix:path=");
    for &byte in socket.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.".contains(&byte) {
            address.push(char::from(byte));
        } else {
            // A text takes all that is written to it.
            let _ = write!(address, "%{byte:02x}");
        }
    }
    address
}

/// In the same process, so its client still has it. It only returns if it could not.
fn start_again(lacks: BTreeMap<&'static str, OsString>) -> io::Error {
    let mut arguments = std::env::args_os();
    // The program itself and not its name, which is of another one, or of none, if it was updated or
    // deleted since it started.
    let mut again = Command::new("/proc/self/exe");
    if let Some(called) = arguments.next() {
        again.arg0(called);
    }
    again.args(arguments).envs(lacks).exec()
}

/// The bus of a session.
#[derive(Debug, PartialEq, Eq)]
struct Bus {
    /// Where the session is.
    place: PathBuf,
    /// It is not there if what is there is a link.
    socket: PathBuf,
}

/// The bus of the person that this program runs as, which root has none of.
fn own_bus() -> Result<Option<Bus>, NotJoined> {
    // Its owner is who the program runs as. It is root's in one that runs as another than who
    // started it.
    match std::fs::metadata("/proc/self") {
        Ok(this) if this.uid() != 0 => bus_of(this.uid(), Path::new("/run/user")),
        Ok(_) | Err(_) => Ok(None),
    }
}

/// The bus of `user` in `sessions`, if there is one. It is an error if somebody else can have put it.
fn bus_of(user: u32, sessions: &Path) -> Result<Option<Bus>, NotJoined> {
    let place = sessions.join(user.to_string());
    // Where a link goes is not looked at for the folder: it is none. It is for the bus, because in a
    // folder like this one only they can have put it: inside of Flatpak it is a link. What is asked
    // then is what was looked at, and not what the link says by then.
    let Ok(socket) = std::fs::canonicalize(place.join("bus")) else {
        return Ok(None);
    };
    let (Ok(around), Ok(about)) = (
        std::fs::symlink_metadata(&place),
        std::fs::symlink_metadata(&socket),
    ) else {
        return Ok(None);
    };
    // Root's is as good: it can do anything anyway, and it makes the one of a container.
    let is_theirs = around.is_dir()
        && [user, 0].contains(&around.uid())
        && around.mode() & 0o022 == 0
        && about.file_type().is_socket()
        && about.uid() == user;
    if is_theirs {
        Ok(Some(Bus { place, socket }))
    } else {
        Err(NotJoined::NotOwn)
    }
}

/// What the session of the bus of `socket` has, as `NAME=value`. `None`: there is no systemd to ask.
fn asked(socket: PathBuf) -> Result<Option<Vec<String>>, NotJoined> {
    let (tells, hears) = mpsc::channel();
    // The library has no limit for a bus that takes the connection and says nothing.
    let asks = std::thread::Builder::new().spawn(move || {
        // Nobody waits for it any more if it fails.
        let _ = tells.send(ask(&socket));
    });
    asks.map_err(|error| NotJoined::NotSaid(error.to_string()))?;
    match hears.recv_timeout(LIMIT) {
        Ok(said) => said.map_err(NotJoined::NotSaid),
        Err(_) => Err(NotJoined::TooLong),
    }
}

fn ask(socket: &Path) -> Result<Option<Vec<String>>, String> {
    let why = |error: dbus::Error| error.message().unwrap_or("no reason").to_owned();
    let is_nobody = |error: &dbus::Error| error.name().is_some_and(|name| NOBODY.contains(&name));
    let mut channel = match Channel::open_private(&address_of(socket)) {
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
    use std::io::{Read as _, Write as _};
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    use dbus::strings::ErrorName;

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

    type Variables<'a> = &'a [(&'a str, &'a str)];

    fn of(given: Variables) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            let one = given.iter().find(|(one, _)| *one == name)?;
            Some(OsString::from(one.1))
        }
    }

    /// What a program that was `given` some takes of a session that has `session`.
    fn takes(given: &[(&str, &str)], session: &[&str]) -> Vec<(&'static str, OsString)> {
        let session: Vec<_> = session.iter().map(|&line| line.to_owned()).collect();
        let bus = Bus {
            place: "/run/user/1000".into(),
            socket: "/run/user/1000/bus".into(),
        };
        let taken = lacking(&of(given), &session, &bus);
        taken.into_iter().collect()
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
            let given = [(name, "http://given.test:1")];
            assert_eq!(names(&takes(&given, &SESSION)), [BUS, DESKTOP, PLACE]);
        }
    }

    /// The desktop's would be one.
    #[test]
    fn who_gives_an_empty_proxy_wants_none() {
        for name in PROXY {
            for value in ["", " "] {
                let taken = names(&takes(&[(name, value)], &SESSION));
                if ["no_proxy", "NO_PROXY"].contains(&name) {
                    assert_eq!(taken, [BUS, DESKTOP, PLACE], "{name}={value}");
                } else {
                    assert_eq!(taken, [BUS, PLACE], "{name}={value}");
                }
            }
        }
    }

    #[test]
    fn with_neither_a_desktop_nor_a_proxy_nothing_is_taken() {
        assert!(takes(&[], &[]).is_empty());
        let others = ["DBUS_SESSION_BUS_ADDRESS=unix:path=/a", "LANG=C"];
        assert!(takes(&[], &others).is_empty());
        let empty = ["https_proxy=", "XDG_CURRENT_DESKTOP="];
        assert!(takes(&[], &empty).is_empty());
        let twice = ["XDG_CURRENT_DESKTOP=KDE", "XDG_CURRENT_DESKTOP="];
        assert!(takes(&[], &twice).is_empty());

        // One of them is enough: a server has the proxy for whoever comes in.
        assert_eq!(
            names(&takes(&[], &SESSION[1..])),
            [BUS, "NO_PROXY", PLACE, "https_proxy"]
        );
        assert_eq!(names(&takes(&[], &SESSION[..1])), [BUS, DESKTOP, PLACE]);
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
        let given: [Variables; 3] = [
            &[],
            &[("XDG_CURRENT_DESKTOP", "KDE"), ("NO_PROXY", "")],
            &[("https_proxy", "")],
        ];
        for session in [&SESSION[..], &SESSION[..1], &SESSION[1..], &with_empty_ones] {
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

    /// What may go directly where there is a proxy is not sent, and what is known goes on.
    #[test]
    fn there_is_a_doubt_when_there_may_be_a_proxy_that_nobody_said() {
        let desktop = (DESKTOP, "KDE");
        let bus = (BUS, "unix:path=/a");
        let proxy = ("http_proxy", "http://a.test:1");
        // What was given, whether there is with a session that does not answer, and with one that
        // cannot be asked or taken.
        let all: [(Variables, bool, bool); 9] = [
            (&[], true, true),
            (&[desktop], true, true),
            (&[bus], true, true),
            // From inside of the session.
            (&[desktop, bus], false, true),
            // The desktop may have one for `https`.
            (&[proxy], true, true),
            (&[proxy, desktop], false, false),
            // None is wanted.
            (&[("http_proxy", "")], false, false),
            (&[("NO_PROXY", "")], true, true),
            (&[("NO_PROXY", ""), desktop], false, false),
        ];
        for (given, unanswered, others) in all {
            let doubts = |problem| leaves_a_doubt(&of(given), &problem);
            assert_eq!(doubts(NotJoined::TooLong), unanswered, "{given:?}");
            let not_said = NotJoined::NotSaid(String::new());
            assert_eq!(doubts(not_said), unanswered, "{given:?}");
            assert_eq!(doubts(NotJoined::NotOwn), others, "{given:?}");
            let not_started = NotJoined::NotStarted(io::ErrorKind::NotFound.into());
            assert_eq!(doubts(not_started), others, "{given:?}");
        }
    }

    #[test]
    fn the_address_of_a_socket_says_nothing_else() {
        let is = |path: &[u8]| address_of(Path::new(std::ffi::OsStr::from_bytes(path)));
        assert_eq!(is(b"/run/user/1000/bus"), "unix:path=/run/user/1000/bus");
        assert_eq!(
            is(b"/a b;unixexec:path=/x,y=%2f\xff"),
            "unix:path=/a%20b%3bunixexec%3apath%3d/x%2cy%3d%252f%ff"
        );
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
        let is_theirs_at = |socket: &Path| {
            let expected = Bus {
                place: folder.to_owned(),
                socket: socket.to_owned(),
            };
            matches!(found(user), Ok(Some(found)) if found == expected)
        };
        let is_theirs = || is_theirs_at(&bus);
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

        // A link in that folder is theirs too. What it goes to has to be a bus, which is the one that
        // is asked.
        let kept = folder.join("kept");
        std::fs::rename(&bus, &kept).unwrap();
        std::os::unix::fs::symlink(&kept, &bus).unwrap();
        assert!(is_theirs_at(&kept));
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

    /// A bus that takes one who comes, and answers what they ask with `answer`.
    fn attend(listener: &UnixListener, answer: impl Fn(&Message) -> Message) {
        let (mut stream, _) = listener.accept().unwrap();
        // First they say who they are, in lines.
        loop {
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                line.extend(byte);
            }
            if line == b"BEGIN\r\n" {
                break;
            }
            // The first line begins with a zero.
            let says = if line.starts_with(b"\0AUTH EXTERNAL") {
                "OK 0123456789abcdef0123456789abcdef\r\n"
            } else {
                "ERROR\r\n"
            };
            stream.write_all(says.as_bytes()).unwrap();
        }
        for serial in 1..=2 {
            let mut call = vec![0; 16];
            stream.read_exact(&mut call).unwrap();
            call.resize(Message::demarshal_bytes_needed(&call).unwrap(), 0);
            stream.read_exact(&mut call[16..]).unwrap();
            let call = Message::demarshal(&call).unwrap();
            let mut says = if call.member().as_deref() == Some("Hello") {
                call.method_return().append1(":1.1")
            } else {
                answer(&call)
            };
            says.set_serial(serial);
            says.marshal(|bytes| stream.write_all(bytes)).unwrap();
        }
    }

    /// What is heard from a bus that answers so.
    fn heard(
        answer: impl Fn(&Message) -> Message + Send + 'static,
    ) -> Result<Option<Vec<String>>, NotJoined> {
        let (_place, _, bus, listener) = sessions();
        let attends = std::thread::spawn(move || attend(&listener, answer));
        let said = asked(bus);
        attends.join().unwrap();
        said
    }

    /// One after the other: the library says who it is to one bus at a time in the whole program, so
    /// the one that says nothing keeps the others waiting.
    #[test]
    fn what_a_bus_answers_is_told_apart_and_none_is_waited_for() {
        let said = heard(|call| {
            let session = vec!["LANG=C".to_owned()];
            call.method_return().append1(Variant(session))
        });
        assert!(
            matches!(&said, Ok(Some(session)) if session == &["LANG=C"]),
            "{said:?}"
        );

        // Where there is no systemd, as with OpenRC, it is not an error: if it were, nothing would be
        // sent there. It would be one if the bus tried to start it.
        for name in ["NameHasNoOwner", "ServiceUnknown"] {
            let said = heard(move |call| {
                assert!(!call.get_auto_start());
                let name = format!("org.freedesktop.DBus.Error.{name}");
                call.error(&ErrorName::new(name).unwrap(), c"it is not here")
            });
            assert!(matches!(said, Ok(None)), "{name}: {said:?}");
        }
        let said = heard(|call| {
            let name = ErrorName::new("org.freedesktop.DBus.Error.AccessDenied").unwrap();
            call.error(&name, c"no")
        });
        assert!(matches!(said, Err(NotJoined::NotSaid(_))), "{said:?}");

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
