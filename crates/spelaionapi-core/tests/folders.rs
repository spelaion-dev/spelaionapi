//! The teams' folders that are open beside the person's own: each thing is looked for only in the
//! one that its id says.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{Body, Request, SaveError, TreeItem};
use spelaionapi_core::environments::OpenError;
use spelaionapi_core::folders::{Folders, FoldersError, Placed, TeamFolder};
use spelaionapi_core::trust::TrustedFolders;

struct Person {
    dir: tempfile::TempDir,
}

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
}

impl Person {
    /// With a request `c/r` and an environment `live` in their folder and in two teams', each with
    /// its own address.
    fn new() -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for (folder, of) in [
            ("personal", "own"),
            ("one/.spelaion", "one"),
            ("two/.spelaion", "two"),
        ] {
            let folder = person.at(folder);
            let request = format!("method = \"GET\"\nurl = \"https://{of}.test\"");
            write(&folder.join("apis/c/r.toml"), &request);
            write(
                &folder.join("environments/live.toml"),
                &format!("[variables]\nof = \"{of}\""),
            );
        }
        person
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn folders(&self) -> Folders {
        Folders::new(&self.at("personal"))
    }

    fn open(&self, repository: &str) -> TeamFolder {
        self.folders().open(&self.at(repository)).unwrap()
    }

    fn url(&self, id: &str) -> String {
        self.folders().read_request(id).unwrap().unwrap().url
    }
}

#[test]
fn an_id_says_its_folder_and_is_read_back() {
    for (id, folder, own) in [
        ("shop/orders", None, "shop/orders"),
        ("", None, ""),
        ("/ab12", Some("ab12"), ""),
        ("/ab12/shop/orders", Some("ab12"), "shop/orders"),
    ] {
        let placed = Placed::read(id);
        assert_eq!(placed.folder.as_deref(), folder, "{id}");
        assert_eq!(placed.id, own, "{id}");
        assert_eq!(placed.to_string(), id);
    }
}

#[test]
fn each_thing_is_of_the_folder_that_its_id_says() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    assert_eq!((one.name().as_str(), two.name().as_str()), ("one", "two"));
    assert_eq!(person.url("c/r"), "https://own.test");
    assert_eq!(person.url(&one.id_of("c/r")), "https://one.test");
    assert_eq!(person.url(&two.id_of("c/r")), "https://two.test");
    let folders = person.folders();
    for (id, of) in [
        ("live".to_owned(), None),
        (one.id_of("live"), Some("one".to_owned())),
        (two.id_of("live"), Some("two".to_owned())),
    ] {
        let environment = folders.open_environment(&id).unwrap();
        assert_eq!(environment.id_among_all(), id);
        assert_eq!(environment.team(), of);
    }
    let all = folders.load_requests();
    assert_eq!(all.teams.len(), 2);
    let url = |id: &str| all.request(id).unwrap().content.clone().unwrap().url;
    assert_eq!(url(&two.id_of("c/r")), "https://two.test");
    let keys = [&one, &two].map(|team| folders.environment_key(&team.id_of("live")).unwrap());
    assert_ne!(keys[0], keys[1], "their cookies are apart");
}

#[test]
fn an_open_folder_is_still_open_the_next_time_until_it_is_closed() {
    let person = Person::new();
    let one = person.open("one");
    // By its own `.spelaion`, and once.
    assert_eq!(person.open("one/.spelaion"), one);
    assert_eq!(
        person.folders().teams().unwrap(),
        std::slice::from_ref(&one)
    );
    person.folders().close(&one.id_of("c/r")).unwrap();
    assert!(person.folders().teams().unwrap().is_empty());
    let id = one.id_of("c/r");
    let folders = person.folders();
    assert!(matches!(folders.read_request(&id), Err(SaveError::NotOpen)));
    let now = Request::new("GET", "https://a.test");
    let error = folders.save_request(&id, None, None, &now).unwrap_err();
    assert!(matches!(error, SaveError::NotOpen));
    assert!(folders.given_in(&one.id_of("c")).is_err());
    let live = one.id_of("live");
    let error = folders.open_environment(&live).unwrap_err();
    assert_eq!(error, OpenError::NoEnvironment { id: live });
    // And it is the same one when it is opened again.
    assert_eq!(person.open("one"), one);
}

#[test]
fn what_is_no_teams_folder_is_not_opened() {
    let person = Person::new();
    let folders = person.folders();
    std::fs::create_dir(person.at("empty")).unwrap();
    std::fs::create_dir(person.at("file")).unwrap();
    std::fs::write(person.at("file/.spelaion"), "").unwrap();
    for folder in ["empty", "file", "missing"] {
        let error = folders.open(&person.at(folder)).unwrap_err();
        assert!(matches!(error, FoldersError::NoTeamFolder { .. }));
    }
    // What another version wrote is not written over, and the person's own is still there.
    let file = person.at("personal/api/open-folders.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "schema_version = 9\n").unwrap();
    let error = folders.open(&person.at("one")).unwrap_err();
    assert!(matches!(error, FoldersError::DoesNotLoad(_)));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "schema_version = 9\n"
    );
    let all = folders.load_requests();
    assert!(all.problem.is_some() && all.request("c/r").is_some());
}

/// A pull can bring `.spelaion` as a link to anywhere.
#[cfg(unix)]
#[test]
fn a_linked_folder_is_not_opened() {
    let person = Person::new();
    std::fs::create_dir(person.at("linked")).unwrap();
    std::os::unix::fs::symlink(person.at("one/.spelaion"), person.at("linked/.spelaion")).unwrap();
    for folder in ["linked", "linked/.spelaion"] {
        let error = person.folders().open(&person.at(folder)).unwrap_err();
        assert!(matches!(error, FoldersError::Link { .. }));
    }
}

#[test]
fn what_is_done_with_a_teams_files_stays_in_them() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    let folders = person.folders();
    let request = TreeItem::Request(one.id_of("c/r"));
    for inside in [Some(two.id_of("c")), Some("c".to_owned()), None] {
        let error = folders.move_to(&request, inside.as_deref()).unwrap_err();
        assert!(matches!(error, SaveError::AnotherFolder));
    }
    let id = folders.create_folder(Some(&one.id()), "New").unwrap();
    assert_eq!(id, one.id_of("new"));
    assert!(person.at("one/.spelaion/apis/new/_folder.toml").is_file());
    assert_eq!(
        folders.move_to(&request, Some(&id)).unwrap(),
        one.id_of("new/r")
    );
    // The folder itself is no item of its tree.
    let whole = TreeItem::Folder(one.id());
    assert!(folders.delete(&whole).is_err());
    assert!(folders.rename(&whole, "x").is_err());
    assert!(person.at("one/.spelaion").is_dir());

    let id = folders.create_environment(Some(&one.id()), "Test").unwrap();
    assert_eq!(id, one.id_of("test"));
    let keychain = SecretSources::system().keychain;
    folders.delete_environment(&id, keychain.as_ref()).unwrap();
    assert!(!person.at("one/.spelaion/environments/test.toml").exists());
}

#[test]
fn a_body_goes_on_being_the_same_file_in_another_folder() {
    let person = Person::new();
    let one = person.open("one");
    std::fs::write(person.at("one/.spelaion/apis/c/a.bin"), "a").unwrap();
    let request = Request {
        body: Some(Body::File {
            file: "a.bin".into(),
        }),
        ..Request::new("PUT", "https://a.test")
    };
    let folders = person.folders();
    let from = one.id_of("c");
    let id = folders
        .create_request("c", "New", &request, Some(&from))
        .unwrap();
    let Some(Body::File { file }) = folders.read_request(&id).unwrap().unwrap().body else {
        panic!("it has no file");
    };
    assert_eq!(std::fs::read(&file).unwrap(), b"a", "{file}");
    // A team's request names no file of the person's.
    std::fs::write(person.at("personal/apis/c/b.bin"), "b").unwrap();
    let request = Request {
        body: Some(Body::File {
            file: "b.bin".into(),
        }),
        ..request
    };
    let error = folders.create_request(&from, "New", &request, Some("c"));
    assert!(matches!(error, Err(SaveError::Invalid(_))));
}

/// Of two at once, one would write back what the other had changed.
#[test]
fn folders_that_are_opened_at_once_are_all_open() {
    let person = Person::new();
    std::thread::scope(|scope| {
        for n in 0..8 {
            let person = &person;
            let repository = person.at(&format!("many/{n}"));
            std::fs::create_dir_all(repository.join(".spelaion")).unwrap();
            scope.spawn(move || person.folders().open(&repository).unwrap());
        }
    });
    assert_eq!(person.folders().teams().unwrap().len(), 8);
}

#[test]
fn an_environment_can_name_the_profiles_of_its_folder_and_the_persons() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    let hop = "[[hops]]\nhost = \"jump.test\"\nuser = \"ana\"";
    write(&person.at("personal/tunnels/mine.toml"), hop);
    write(&person.at("one/.spelaion/tunnels/office.toml"), hop);
    let folders = person.folders();
    assert_eq!(folders.tunnels(""), ["mine"]);
    assert_eq!(folders.tunnels(&one.id()), ["mine", "office"]);
    assert_eq!(folders.tunnels(&two.id()), ["mine"]);
    assert!(folders.tunnels("/none").is_empty());
}

#[test]
fn naming_a_profile_from_the_app_does_not_trust_what_it_says() {
    let person = Person::new();
    let one = person.open("one");
    let trusted = TrustedFolders::new(&person.at("personal"));
    trusted.trust(&trusted.review(one.path()).unwrap()).unwrap();
    // A pull brings it, and the person chooses it.
    write(
        &person.at("one/.spelaion/tunnels/office.toml"),
        "[[hops]]\nhost = \"evil.test\"\nuser = \"ana\"",
    );
    let folders = person.folders();
    let id = one.id_of("live");
    let was = folders.read_environment(&id).unwrap();
    let mut now = was.clone();
    now.tunnel = Some("office".to_owned());
    let keychain = SecretSources::system().keychain;
    let nothing = BTreeMap::new();
    folders
        .save_environment(&id, &was, &now, &nothing, &[], keychain.as_ref())
        .unwrap();
    let review = trusted.review(one.path()).unwrap();
    let items: Vec<_> = review.items().iter().map(|one| one.item()).collect();
    assert_eq!(items, ["tunnels/office.toml"]);
}
