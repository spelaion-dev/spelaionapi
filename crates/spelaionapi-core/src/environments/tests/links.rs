//! A pull can bring a link in a team's folder, and on Windows one can go to another machine, which
//! is then offered the person's session. Nothing asks where one goes, before or after a yes.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use spelaion_files::FileOf;
use spelaion_files::profiles::{TUNNELS_DIR, find_profiles};

use super::super::secret_values::references_in;
use super::super::send_guard::can_use;
use super::super::tls_files::{authority_files, check_authorities, persons_file};
use super::super::tunnel::{find, profiles_in, read_profiles, team_known_hosts};
use super::super::types::Types;
use super::*;
#[cfg(windows)]
use crate::collections::{Body, Content, Part};
use crate::collections::{BodyFileProblem, ResolveError, SaveError, is_link};
use crate::send::Client;

const HOP: &str = "[[hops]]\nhost = \"bastion.test\"\nuser = \"ada\"\n";

/// Links `link` to a file of another machine that is not there; on Unix, where a path names no
/// machine, to one of this one. Whether it could, as `link_file`.
fn link_elsewhere(link: &Path) -> bool {
    link_file(
        link,
        Path::new(match cfg!(windows) {
            true => r"\\nothing.invalid\s\x",
            false => "/nothing.invalid/s/x",
        }),
    )
}

/// Links `link` to the file `to`, in the place of what is there. Whether it could: on Windows not
/// everybody may, and GitHub's runners can.
fn link_file(link: &Path, to: &Path) -> bool {
    let _ = std::fs::remove_file(link);
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(to, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(to, link);
    if let Err(error) = &made {
        assert!(std::env::var_os("CI").is_none(), "{error}");
    }
    made.is_ok()
}

/// What seeing a request in the environment `e` tells, and what sending it does.
fn seen_and_sent(folder: &EnvironmentsFolder, person: &Person) -> [Result<(), NotSent>; 2] {
    seen_and_sent_in(folder.open("e").unwrap(), person)
}

fn seen_and_sent_in(environment: OpenEnvironment, person: &Person) -> [Result<(), NotSent>; 2] {
    let unsent = Unsent {
        draft: Draft {
            method: "GET".into(),
            address: "https://a.test/".into(),
            ..Draft::default()
        },
        given: None,
        environment: Some(environment),
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: Some(TrustedFolders::new(&person.personal())),
    };
    let seen = unsent.clone().preview(&Client::new(), &person.sources());
    let sent = unsent.prepare(&person.sources());
    [seen.map(|_| ()), sent.map(|_| ())]
}

/// Had it been asked for, it would not be there.
#[cfg(windows)]
#[test]
fn an_authority_that_is_a_link_to_another_machine_is_not_asked_for() {
    let person = Person::new();
    let link = person.dir.path().join("one/.spelaion/environments/ca.pem");
    if !link_elsewhere(&link) {
        return;
    }
    let folder = in_a_team(&person, "one", "[tls]\nauthorities = [\"ca.pem\"]");
    // Both compare it with what is trusted, by the same way; only a send uses it.
    let [seen, sent] = seen_and_sent(&folder, &person);
    seen.unwrap();
    let Err(NotSent::TlsFile { problem, .. }) = sent else {
        panic!("{sent:?}");
    };
    assert_eq!(problem, TlsFileProblem::Outside);
}

const KINDS: [&str; 2] = ["me.pem", "me.pfx"];

/// A team's environment that shows the certificate that each person says.
struct Shown {
    person: Person,
    folder: EnvironmentsFolder,
}

impl Shown {
    /// With one of each kind in every one of `places`.
    fn new(team: &str, places: &[&str]) -> Self {
        let person = Person::new();
        let says = "[tls]\nclient_certificate = \"${user.me}\"\nclient_key = \"${user.me}\"";
        let folder = in_a_team(&person, team, says);
        let shown = Self { person, folder };
        let key = rcgen::KeyPair::generate().unwrap();
        let certificate = rcgen::CertificateParams::default().self_signed(&key);
        let block = |what: &str, bytes: &[u8]| {
            let bytes = STANDARD.encode(bytes);
            format!("-----BEGIN {what}-----\n{bytes}\n-----END {what}-----\n")
        };
        let pem = block("PRIVATE KEY", &key.serialize_der())
            + &block("CERTIFICATE", certificate.unwrap().der());
        let pfx = include_bytes!("../../../tests/fixtures/client-certificates/no-password.pfx");
        for place in places {
            std::fs::create_dir_all(shown.at(place)).unwrap();
            std::fs::write(shown.at(place).join("me.pem"), &pem).unwrap();
            std::fs::write(shown.at(place).join("me.pfx"), pfx).unwrap();
        }
        shown
    }

    fn at(&self, path: &str) -> PathBuf {
        self.person.dir.path().join(path)
    }

    /// What sending with the certificate `path` tells.
    fn sent(&self, path: &Path) -> Result<(), TlsFileProblem> {
        let vars = format!("[vars]\nme = '{}'", path.display());
        self.person.write("personal/user.toml", &vars);
        match seen_and_sent(&self.folder, &self.person) {
            [Ok(()), Ok(())] => Ok(()),
            [Ok(()), Err(NotSent::TlsFile { problem, .. })] => Err(problem),
            told => panic!("{told:?}"),
        }
    }

    /// The same, with each kind of the ones in `place`.
    fn sent_from(&self, place: &str) -> Result<(), TlsFileProblem> {
        let [pem, pfx] = KINDS.map(|name| self.sent(&self.at(place).join(name)));
        assert_eq!(pem, pfx, "{place}");
        pem
    }

    /// Puts at `path`, in the team's folder, a link to another file; and on Windows, one to
    /// another machine and one to a pipe. None is followed by any of `ways`.
    fn nothing_is_opened(&self, path: &Path, ways: &[&Path]) {
        let is_refused = |what: &str| {
            for way in ways {
                let told = self.sent(way);
                assert_eq!(told, Err(TlsFileProblem::Outside), "{way:?} {what}");
            }
        };
        if !link_file(path, &self.at("away").join(path.file_name().unwrap())) {
            return;
        }
        is_refused("to another file");
        #[cfg(windows)]
        {
            // Had it been asked for, it would not be there.
            assert!(link_elsewhere(path));
            is_refused("to another machine");
            let pipe = Pipe::behind(path);
            is_refused("to a pipe");
            assert!(!pipe.was_opened(), "{path:?}");
        }
    }
}

/// It tells whether anybody opened it, also only to know what it is.
#[cfg(windows)]
struct Pipe {
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    runtime: tokio::runtime::Runtime,
}

#[cfg(windows)]
impl Pipe {
    fn behind(link: &Path) -> Self {
        let own = link.display().to_string();
        let pipe = format!(r"\\.\pipe\{}", own.replace(['\\', '/', ':', '?'], "-"));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let server = {
            let _here = runtime.enter();
            tokio::net::windows::named_pipe::ServerOptions::new().create(&pipe)
        };
        assert!(link_file(link, Path::new(&pipe)));
        Self {
            server: server.unwrap(),
            runtime,
        }
    }

    fn was_opened(&self) -> bool {
        let soon = std::time::Duration::from_millis(50);
        let opened = async { tokio::time::timeout(soon, self.server.connect()).await };
        self.runtime.block_on(opened).is_ok()
    }
}

/// Each person names their own certificate, which can be in the folder that has the team's: a pull
/// can put a link there too, in the place of what git ignores.
#[test]
fn a_persons_certificate_in_a_teams_folder_is_not_taken_out_of_it() {
    let shown = Shown::new("one", &["one/mine", "one/kept", "away"]);
    let at = |path: &str| shown.at(path);
    link_folder(&at("persons"), &at("away"));
    link_folder(&at("away/team"), &at("one"));
    link_folder(&at("one/within"), &at("one/kept"));
    // A link that the person made in a place of their own is followed.
    for place in [
        "one/mine",
        "one/within",
        "away",
        "persons",
        "persons/team/mine",
    ] {
        assert_eq!(shown.sent_from(place), Ok(()), "{place}");
    }
    let not_there = shown.sent(&at("one/mine/nothing.pem"));
    assert_eq!(not_there, Err(TlsFileProblem::NotThere));
    // What is opened is where the links end: one could be put there after they were looked at.
    let open = shown.folder.open("e").unwrap();
    let read = persons_file(&open, at("one/within/me.pem").to_str().unwrap());
    assert_eq!(read, Ok(at("one/kept/me.pem").canonicalize().unwrap()));

    std::fs::remove_dir_all(at("one/mine")).unwrap();
    link_folder(&at("one/mine"), &at("away"));
    // By a link of the person's to the team's folder, too.
    for place in ["one/mine", "persons/team/mine"] {
        assert_eq!(
            shown.sent_from(place),
            Err(TlsFileProblem::Outside),
            "{place}"
        );
    }
    for name in KINDS {
        let kept = at("one/kept").join(name);
        shown.nothing_is_opened(&kept, &[&kept, &at("persons/team/kept").join(name)]);
    }
}

/// The team's folder can be further down in the repository, and a pull brings links to all of it.
#[test]
fn a_persons_certificate_in_another_folder_of_the_repository_is_not_taken_out_of_it() {
    let places = ["repo/certs", "repo/kept", "repo/services/api", "away"];
    let shown = Shown::new("repo/services/api", &places);
    let at = |path: &str| shown.at(path);
    std::fs::create_dir_all(at("repo/.git")).unwrap();
    link_folder(&at("repo/within"), &at("repo/kept"));
    link_folder(&at("repo/services/api/up"), &at("repo/kept"));
    link_folder(&at("persons"), &at("repo"));
    for place in [
        "repo/certs",
        "repo/within",
        "repo/services/api",
        "repo/services/api/up",
        "persons/certs",
    ] {
        assert_eq!(shown.sent_from(place), Ok(()), "{place}");
    }

    std::fs::remove_dir_all(at("repo/certs")).unwrap();
    link_folder(&at("repo/certs"), &at("away"));
    for place in ["repo/certs", "persons/certs"] {
        assert_eq!(
            shown.sent_from(place),
            Err(TlsFileProblem::Outside),
            "{place}"
        );
    }
    for name in KINDS {
        let kept = at("repo/kept").join(name);
        shown.nothing_is_opened(&kept, &[&kept, &at("persons/kept").join(name)]);
    }
}

/// In a working copy of a repository, and in a submodule, `.git` is a file.
#[test]
fn a_repository_whose_git_is_a_file_is_one_too() {
    let shown = Shown::new("copy/services/api", &["away"]);
    std::fs::write(shown.at("copy/.git"), "gitdir: elsewhere").unwrap();
    link_folder(&shown.at("copy/certs"), &shown.at("away"));
    let told = shown.sent_from("copy/certs");
    assert_eq!(told, Err(TlsFileProblem::Outside));
}

/// A junction of a share says a path of its machine, here `\\localhost`: it is not one of this one.
#[cfg(windows)]
#[test]
fn a_persons_certificate_by_a_junction_of_a_share_is_the_one_of_that_machine() {
    let shown = Shown::new("one", &["away"]);
    let at = |path: &str| shown.at(path);
    link_folder(&at("shared"), &at("away"));
    let whole = at("shared").display().to_string().replace('/', "\\");
    let share = format!(r"\\localhost\{}$", &whole[..1]);
    let path = PathBuf::from(format!("{share}{}", &whole[2..])).join("me.pem");
    // Only an administrator can use it: GitHub's runners are.
    if !path.is_file() {
        assert!(std::env::var_os("CI").is_none(), "{path:?}");
        return println!("NOT TESTED: this machine's own share cannot be used here");
    }
    assert_eq!(shown.sent(&path), Ok(()));
    let open = shown.folder.open("e").unwrap();
    let read = persons_file(&open, path.to_str().unwrap()).unwrap();
    // One of this machine would be `C:\…`.
    let read = read.display().to_string().replace(r"\\?\UNC\", r"\\");
    assert!(read.starts_with(&share), "{read}");
}

/// A link of the person's own can go to a folder of the team's, or to a file, and not by the folder
/// that has all of it.
#[test]
fn a_link_of_the_persons_to_a_part_of_a_teams_folder_does_not_hide_what_is_there() {
    let shown = Shown::new("one", &["one/kept", "away"]);
    let at = |path: &str| shown.at(path);
    link_folder(&at("mine"), &at("one/kept"));
    assert_eq!(shown.sent_from("mine"), Ok(()));
    link_folder(&at("one/kept/deeper"), &at("away"));
    assert_eq!(shown.sent_from("mine/deeper"), Err(TlsFileProblem::Outside));
    for name in KINDS {
        let (kept, own) = (at("one/kept").join(name), at(&format!("own-{name}")));
        if link_file(&own, &kept) {
            assert_eq!(shown.sent(&own), Ok(()), "{name}");
            shown.nothing_is_opened(&kept, &[&own, &at("mine").join(name)]);
        }
    }
}

/// It would be told that a link takes it out, with none.
#[test]
fn a_way_that_goes_into_a_teams_folder_and_out_of_it_is_not_in_it() {
    let shown = Shown::new("one", &["away"]);
    assert_eq!(shown.sent_from("one/../away"), Ok(()));
    // On Windows a `..` goes up before any link is followed, and this way does not go by it.
    link_folder(&shown.at("one/out"), &shown.at("away"));
    let told = shown.sent_from("one/out/../../away");
    assert_eq!(told.is_ok(), cfg!(windows), "{told:?}");
}

#[test]
fn links_of_the_persons_that_go_round_are_not_followed_for_ever() {
    let shown = Shown::new("one", &[]);
    link_folder(&shown.at("round"), &shown.at("again"));
    link_folder(&shown.at("again"), &shown.at("round"));
    let detail = "it goes through too many links".into();
    let told = shown.sent_from("round");
    assert_eq!(told, Err(TlsFileProblem::Unreadable { detail }));
}

/// A send compares them with what is trusted before anybody says yes: it would have connected there
/// and told, after it, that the file was not found.
#[cfg(windows)]
#[test]
fn a_body_s_file_that_is_a_link_to_another_machine_is_not_asked_for() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", "");
    let team = person.dir.path().join("one/.spelaion");
    if !link_elsewhere(&team.join("apis/c/linked.bin")) {
        return;
    }
    std::os::windows::fs::symlink_dir(r"\\nothing.invalid\s", team.join("apis/c/far")).unwrap();
    let requests = CollectionsFolder::new(&team, FileOf::Team);
    for file in ["linked.bin", "far/x.bin"] {
        let part = Part {
            name: "a".into(),
            file: Some(file.into()),
            value: None,
            content_type: None,
            enabled: true,
            description: None,
        };
        let bodies = [
            Body::File { file: file.into() },
            Body::Json(Content::File { file: file.into() }),
            Body::Multipart { parts: vec![part] },
        ];
        for body in bodies {
            let unsent = Unsent {
                draft: Draft {
                    method: "POST".into(),
                    address: "https://a.test/".into(),
                    body: Some(body.clone()),
                    ..Draft::default()
                },
                given: Some(requests.given_in("c").unwrap()),
                environment: Some(folder.open("e").unwrap()),
                request: RequestOf::New,
                proxy: PersonsProxy::directly(),
                trusted: Some(TrustedFolders::new(&person.personal())),
            };
            let seen = unsent.clone().preview(&Client::new(), &person.sources());
            let sent = unsent.prepare(&person.sources());
            for told in [seen.map(|_| ()), sent.map(|_| ())] {
                let Err(NotSent::Draft(DraftProblem::BodyFile { problem, .. })) = told else {
                    panic!("{body:?}: {told:?}");
                };
                assert_eq!(problem, BodyFileProblem::Outside, "{body:?}");
            }
        }
    }
}

#[test]
fn a_network_profile_that_is_a_link_is_not_read() {
    let person = Person::new();
    let link = person.dir.path().join("one/.spelaion/tunnels/x.toml");
    if !link_elsewhere(&link) {
        return;
    }
    let folder = in_a_team(&person, "one", "tunnel = \"x\"");
    let team = person.dir.path().join("one/.spelaion");
    let is_not_read = || {
        let found = profiles_in(&team, FileOf::Team);
        let [one] = found.as_slice() else {
            panic!("{found:?}");
        };
        let told = one.state.as_ref().unwrap_err().to_string();
        assert!(told.contains("it is a link"), "{told}");
        assert_eq!(folder.tunnels(), ["x"]);
        assert_eq!(team_profiles(&team), BTreeMap::new());
        let told = find(&folder.open("e").unwrap(), "x").map(|_| ());
        assert_eq!(told, Err(TunnelProblem::Link(link.clone())));
        for told in seen_and_sent(&folder, &person) {
            assert!(matches!(told, Err(NotSent::Tunnel { .. })), "{told:?}");
        }
    };
    is_not_read();

    // Nor when what is there could be read.
    std::fs::remove_file(&link).unwrap();
    person.write("personal/good.toml", HOP);
    let good = person.personal().join("good.toml");
    #[cfg(unix)]
    std::os::unix::fs::symlink(good, &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(good, &link).unwrap();
    is_not_read();
}

/// They are found here as the shared crate finds them, which reads through links.
#[test]
fn the_profiles_of_a_team_are_the_ones_that_the_shared_crate_finds() {
    let person = Person::new();
    for name in ["b", "a", "z/deep/c", "z/b", ".git/no", "z/.no/x"] {
        person.write(&format!("one/tunnels/{name}.toml"), HOP);
    }
    person.write("one/tunnels/wrong.toml", "unknown = 1");
    person.write("one/tunnels/other.txt", "");
    let team = person.dir.path().join("one");
    let found = profiles_in(&team, FileOf::Team);
    assert_eq!(found.len(), 5);
    assert_eq!(found, find_profiles(&team.join(TUNNELS_DIR)).0);

    // Nor is anything lost of what is wrong: here, a name that is no text.
    #[cfg(unix)]
    let no_text: std::ffi::OsString =
        std::os::unix::ffi::OsStringExt::from_vec(b"z/\xff.toml".to_vec());
    #[cfg(windows)]
    let no_text: std::ffi::OsString =
        std::os::windows::ffi::OsStringExt::from_wide(&[0x7a, 0x5c, 0xd800]);
    let is_made = std::fs::write(team.join(TUNNELS_DIR).join(no_text), "").is_ok();
    assert_eq!(
        is_made,
        cfg!(not(target_os = "macos")),
        "macOS takes no such name"
    );
    if is_made {
        let found = read_profiles(&team, FileOf::Team);
        assert_eq!(found.1.len(), 1);
        assert_eq!(found, find_profiles(&team.join(TUNNELS_DIR)));
    }
    person.write("two/tunnels", "");
    let team = person.dir.path().join("two");
    let found = read_profiles(&team, FileOf::Team);
    assert_eq!(found.1.len(), 1);
    assert_eq!(found, find_profiles(&team.join(TUNNELS_DIR)));
    // Having none is no problem.
    let none = read_profiles(&person.dir.path().join("three"), FileOf::Team);
    assert_eq!(none, (Vec::new(), Vec::new()));
}

/// One that goes nowhere is told as any other link: it was not looked for.
#[test]
fn the_other_files_of_a_team_that_are_links_are_not_looked_for() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", "");
    let team = person.dir.path().join("one/.spelaion");
    if !link_elsewhere(&team.join("environments/linked.toml")) {
        return;
    }
    let told = folder.open("linked").unwrap_err();
    assert!(matches!(told, OpenError::DoesNotLoad(_)), "{told:?}");

    link_elsewhere(&team.join("apis/c/_folder.toml"));
    let requests = CollectionsFolder::new(&team, FileOf::Team);
    let told = requests.given_in("c").unwrap_err();
    assert!(matches!(told, ResolveError::Folder(_)), "{told:?}");

    assert_eq!(folder.load().problems, []);
    link_elsewhere(&team.join("connection-types.toml"));
    let told = folder.load().problems;
    assert!(told[0].to_string().contains("link"), "{told:?}");
}

/// Of a folder that is a link, Windows says that it is one without going there.
#[cfg(windows)]
#[test]
fn a_folder_that_is_a_link_to_another_machine_is_told_without_going_there() {
    let person = Person::new();
    in_a_team(&person, "one", "");
    let team = person.dir.path().join("one/.spelaion");
    let link = team.join("apis/linked");
    if let Err(error) = std::os::windows::fs::symlink_dir(r"\\nothing.invalid\s", &link) {
        assert!(std::env::var_os("CI").is_none(), "{error}");
        return;
    }
    let requests = CollectionsFolder::new(&team, FileOf::Team).load();
    assert_eq!(requests.collections.len(), 1);
    let told: Vec<_> = requests.problems.iter().map(ToString::to_string).collect();
    assert!(told.len() == 1 && told[0].contains("link"), "{told:?}");
}

/// What was trusted and is a link to another machine now is not taken for a file that is gone:
/// that would be to have looked for it.
#[cfg(windows)]
#[test]
fn what_was_trusted_is_not_looked_for_in_another_machine() {
    let person = Person::new();
    person.write("one/.spelaion/tunnels/x.toml", HOP);
    in_a_team(&person, "one", "");
    let team = person.dir.path().join("one/.spelaion");
    let trusted = TrustedFolders::new(&person.personal());
    assert!(trusted.review(&team).unwrap().is_as_trusted());
    if link_elsewhere(&team.join("tunnels/x.toml")) {
        assert!(trusted.review(&team).unwrap().is_as_trusted());
    }
}

/// `.spelaion` was none when it was opened and trusted, and a pull puts one there.
#[test]
fn a_teams_folder_that_becomes_a_link_is_not_looked_for() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", "");
    let team = person.dir.path().join("one/.spelaion");
    let open = folder.open("e").unwrap();
    std::fs::remove_dir_all(&team).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/nothing.invalid/s", &team).unwrap();
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_dir(r"\\nothing.invalid\s", &team) {
        assert!(std::env::var_os("CI").is_none(), "{error}");
        return;
    }
    let trusted = TrustedFolders::new(&person.personal());
    let told = trusted.review(&team).unwrap_err().to_string();
    assert!(told.contains("it is a link"), "{told}");
    // Nor by what was open before.
    for told in seen_and_sent_in(open, &person) {
        let told = told.unwrap_err().to_string();
        assert!(told.contains("it is a link"), "{told}");
    }
}

/// A pull puts a link in the place of a folder that has the team's, `.spelaion` and all.
/// Everything is still there: whatever goes through the link finds it.
#[test]
fn a_link_that_is_above_a_teams_folder_is_not_followed() {
    let person = Person::new();
    person.write("repo/services/api/.spelaion/tunnels/x.toml", HOP);
    person.write("repo/services/api/.spelaion/connection-types.toml", "");
    let ca = "repo/services/api/.spelaion/environments/ca.pem";
    let hosts = "repo/services/api/.spelaion/known_hosts";
    let team = "repo/services/api";
    let folder = in_a_team(&person, team, "[tls]\nauthorities = [\"ca.pem\"]");
    let at = |path: &str| person.dir.path().join(path);
    std::fs::write(at(ca), "a").unwrap();
    std::fs::write(at(hosts), "a.test ssh-ed25519 AAAA\n").unwrap();
    let team = at(team).join(".spelaion");
    let trusted = TrustedFolders::new(&person.personal());
    trusted.trust(&trusted.review(&team).unwrap()).unwrap();
    let requests = CollectionsFolder::new(&team, FileOf::Team);
    let given = requests.given_in("c").unwrap();
    let open = folder.open("e").unwrap();
    assert!(folder.is_taken("e").unwrap());
    assert!(team_known_hosts(&team).unwrap().is_some());
    assert_eq!(profiles_in(&team, FileOf::Team).len(), 1);
    assert_eq!(authority_files(&open).len(), 1);
    persons_file(&open, at(ca).to_str().unwrap()).unwrap();
    find(&open, "x").unwrap();
    references_in(&team, FileOf::Team).unwrap();
    Types::of_the_team(&team).unwrap();

    std::fs::rename(at("repo/services"), at("away")).unwrap();
    link_folder(&at("repo/services"), &at("away"));
    let link = at("repo/services");
    assert_eq!(
        team_known_hosts(&team),
        Err(TunnelProblem::Link(link.clone()))
    );
    assert_eq!(profiles_in(&team, FileOf::Team), []);
    assert_eq!(authority_files(&open), []);
    let told = check_authorities(&team, &team.join("environments"), open.says.tls.as_ref());
    assert_eq!(told, [("ca.pem".to_owned(), TlsFileProblem::Outside)]);
    let told = persons_file(&open, at(ca).to_str().unwrap());
    assert_eq!(told, Err(TlsFileProblem::Outside));
    let told = folder.is_taken("e");
    assert!(matches!(told, Err(SaveError::Link { .. })), "{told:?}");
    // As it looks for them before its profiles, `known_hosts` is what it tells.
    let told = find(&open, "x").map(|_| ());
    assert_eq!(told, Err(TunnelProblem::Link(link)));
    let told = references_in(&team, FileOf::Team).unwrap_err().to_string();
    assert!(told.contains("link"), "{told}");
    let told = Types::of_the_team(&team).unwrap_err().to_string();
    assert!(told.contains("link"), "{told}");
    assert!(trusted.review(&team).is_err());
    let opened = requests.body_file("c", "_folder.toml");
    assert_eq!(opened.map(|_| ()), Err(BodyFileProblem::Outside));

    // A request that was open, with what its folders gave.
    let unsent = Unsent {
        draft: get("https://a.test"),
        given: Some(given),
        environment: Some(open),
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: Some(trusted),
    };
    let seen = unsent.clone().preview(&Client::new(), &person.sources());
    let sent = unsent.prepare(&person.sources());
    for told in [seen.map(|_| ()), sent.map(|_| ())] {
        let told = told.unwrap_err().to_string();
        assert!(told.contains("it is a link"), "{told}");
    }
}

/// A pull puts one where a new environment would be: it is a name that is taken, wherever it goes.
#[test]
fn a_new_environment_is_not_made_where_a_link_is() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", "");
    let link = person
        .dir
        .path()
        .join("one/.spelaion/environments/copy.toml");
    if !link_elsewhere(&link) {
        return;
    }
    assert_eq!(
        folder.create("Copy", &crate::send::Client::new()).unwrap(),
        "copy-2"
    );
    let keychain = person.keychain.as_ref();
    let copy = folder.duplicate(
        "e",
        "Copy",
        SecretsInCopy::Left,
        keychain,
        &crate::send::Client::new(),
    );
    assert_eq!(copy.unwrap(), "copy-3");
    assert!(is_link(&link));
}

/// Nor is the person's own profile of that name taken instead, which goes another way.
#[test]
fn a_teams_profiles_that_are_a_link_are_not_taken_for_none() {
    let person = Person::new();
    person.write("personal/tunnels/x.toml", HOP);
    let folder = in_a_team(&person, "one", "tunnel = \"x\"");
    let open = folder.open("e").unwrap();
    find(&open, "x").unwrap();
    let link = person.dir.path().join("one/.spelaion/tunnels");
    link_folder(&link, &person.personal().join("tunnels"));
    let told = find(&open, "x").map(|_| ());
    assert_eq!(told, Err(TunnelProblem::Link(link)));
}

/// Links a folder: on Windows with a junction, which needs no permission.
pub(super) fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut made = std::process::Command::new("cmd");
        let made = made.args(["/C", "mklink", "/J"]);
        let made = made.args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")));
        assert!(made.output().unwrap().status.success());
    }
}

/// Whether both are of the same team is told by where they are, which is asked to nobody.
#[test]
fn two_of_the_same_team_are_told_without_looking_for_it() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", "");
    let open = folder.open("e").unwrap();
    let beside = |team: &str| {
        let team = person.dir.path().join(team).join(".spelaion");
        CollectionsFolder::new(&team, FileOf::Team).beside("c")
    };
    let (one, two) = (beside("one"), beside("two"));
    std::fs::remove_dir_all(person.dir.path().join("one")).unwrap();
    assert!(can_use(Some(&one), &open));
    assert!(!can_use(Some(&two), &open));
}
