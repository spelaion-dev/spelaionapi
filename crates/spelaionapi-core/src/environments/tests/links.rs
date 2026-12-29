//! A pull can bring a link in a team's folder, and on Windows one can go to another machine, which
//! is then offered the person's session. Nothing asks where one goes, before or after a yes.

use spelaion_files::FileOf;
use spelaion_files::profiles::{TUNNELS_DIR, find_profiles};

use super::super::tunnel::{find, profiles_in};
use super::*;
use crate::collections::ResolveError;
#[cfg(windows)]
use crate::collections::{Body, BodyFileProblem, Content, Part};
use crate::send::Client;

const HOP: &str = "[[hops]]\nhost = \"bastion.test\"\nuser = \"ada\"\n";

/// Links `link` to a file of another machine that is not there; on Unix, where a path names no
/// machine, to one of this one. Whether it could: on Windows not everybody may, and GitHub's
/// runners can.
fn link_elsewhere(link: &Path) -> bool {
    let _ = std::fs::remove_file(link);
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink("/nothing.invalid/s/x", link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(r"\\nothing.invalid\s\x", link);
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
