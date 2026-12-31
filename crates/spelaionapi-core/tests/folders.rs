//! The teams' folders that are open beside the person's own: each thing is looked for only in the
//! one that its id says.

mod keychain;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use spelaion_files::profiles::parse_profile;
use spelaionapi_core::agents::ACCESS_FILE;
use spelaionapi_core::collections::{Body, BodyFileProblem, Request, SaveError, TreeItem};
use spelaionapi_core::environments::{
    Cell, ChangeError, OpenError, ProfileSays, Profiles, SecretsInCopy, Shown, UsedBy,
};
use spelaionapi_core::folders::{Folders, FoldersError, Placed, TeamFolder};
use spelaionapi_core::trust::TrustedFolders;

const HOP: &str = "[[hops]]\nhost = \"bastion.test\"\nuser = \"ada\"\n";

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

/// Nor is it looked for once it is open, which is what a pull can do.
#[test]
fn a_folder_that_becomes_a_link_is_told_to_be_one() {
    let person = Person::new();
    let one = person.open("one");
    std::fs::remove_dir_all(one.path()).unwrap();
    link_folder(&person.at("one/.spelaion"), &person.at("two/.spelaion"));
    let told = one.problem().unwrap().to_string();
    assert!(told.contains("link"), "{told}");
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// A pull puts a link in the place of a folder that has the team's. All of it is still there, so
/// whatever goes through the link is seen to.
#[test]
fn nothing_goes_through_a_link_that_is_above_a_teams_folder() {
    let person = Person::new();
    let repository = person.at("repo/services/api");
    std::fs::create_dir_all(&repository).unwrap();
    std::fs::rename(person.at("one/.spelaion"), repository.join(".spelaion")).unwrap();
    let team = person.open("repo/services/api");
    let folders = person.folders();
    let apis = person.at("repo/services/api/.spelaion/apis/c");
    std::fs::write(apis.join("a.bin"), "a").unwrap();
    std::fs::create_dir(repository.join(".spelaion/tunnels")).unwrap();
    write(&repository.join(".spelaion/tunnels/x.toml"), HOP);
    person.trust(&team);
    let (request, live) = (team.id_of("c/r"), team.id_of("live"));
    let was = folders.read_request(&request).unwrap().unwrap();
    let says = folders.read_environment(&live).unwrap();
    let whole = apis.join("a.bin");
    assert_eq!(folders.load_requests().teams[0].1.collections.len(), 1);
    assert_eq!(folders.tunnels(&team.id()), ["x"]);

    std::fs::rename(person.at("repo/services"), person.at("away")).unwrap();
    link_folder(&person.at("repo/services"), &person.at("away"));
    let away = |path: &str| person.at("away/api/.spelaion").join(path);
    let before = std::fs::read(away("apis/c/r.toml")).unwrap();

    let is_link = |told: &dyn std::fmt::Display| {
        let told = told.to_string();
        assert!(told.contains("link"), "{told}");
    };
    // What is listed.
    is_link(&team.problem().unwrap());
    let requests = folders.load_requests().teams.remove(0).1;
    assert_eq!(requests.collections.len(), 0);
    is_link(&requests.problems[0]);
    let environments = folders.load_environments().teams.remove(0).1;
    assert_eq!(environments.environments.len(), 0);
    for problem in &environments.problems {
        is_link(problem);
    }
    assert_eq!(environments.problems.len(), 2);
    assert!(folders.tunnels(&team.id()).is_empty());
    is_link(
        &TrustedFolders::new(&person.at("personal"))
            .review(team.path())
            .unwrap_err(),
    );

    // What is opened.
    is_link(&folders.read_request(&request).unwrap_err());
    folders.given_in(&team.id_of("c")).unwrap_err();
    folders.open_environment(&live).unwrap_err();
    folders.read_environment(&live).unwrap_err();

    // What is saved.
    let mut now = was.clone();
    now.url = "https://new.test".into();
    is_link(
        &folders
            .save_request(&request, Some(&was), Some(&was), &now)
            .unwrap_err(),
    );
    let put = put("a.bin");
    let create = |inside: &str| folders.create_request(inside, "New", &put, None, &mut []);
    is_link(&create(&team.id_of("c")).unwrap_err());
    is_link(&folders.create_folder(Some(&team.id()), "New").unwrap_err());
    let item = TreeItem::Request(request.clone());
    is_link(&folders.rename(&item, "x").unwrap_err());
    is_link(&folders.duplicate(&item, "x").unwrap_err());
    is_link(&folders.delete(&item).unwrap_err());
    is_link(
        &folders
            .create_environment(
                Some(&team.id()),
                "New",
                &spelaionapi_core::send::Client::new(),
            )
            .unwrap_err(),
    );
    let keychain = keychain::sources().keychain;
    let (typed, keychain) = (BTreeMap::new(), keychain.as_ref());
    let saved = folders.save_environment(&live, &says, &says, &typed, &[], keychain);
    is_link(&saved.unwrap_err());
    is_link(&folders.delete_environment(&live, keychain).unwrap_err());
    assert_eq!(std::fs::read(away("apis/c/r.toml")).unwrap(), before);
    assert_eq!(std::fs::read_dir(away("apis/c")).unwrap().count(), 2);
    assert_eq!(std::fs::read_dir(away("environments")).unwrap().count(), 1);

    // What is copied from it, by any path: it would stay as the person's own file.
    for file in ["a.bin", whole.to_str().unwrap()] {
        let copied = folders.create_request("c", "New", &self::put(file), Some(&request), &mut []);
        is_link(&copied.unwrap_err());
    }
}

/// Windows writes a share in two ways, `\\server\share` and `\\?\UNC\server\share`, and in any case.
#[cfg(windows)]
#[test]
fn a_teams_body_file_in_a_share_is_copied_however_it_is_named() {
    let person = Person::new();
    let shared = |path: &str, share: &str| {
        let path = person.at(path).to_str().unwrap().replace('/', "\\");
        let (disk, rest) = path.split_at(2);
        PathBuf::from(format!(r"\\{share}\{}${rest}", &disk[..1]))
    };
    let repository = shared("one", "localhost");
    // Only an administrator can use it: GitHub's runners are.
    if !repository.is_dir() {
        assert!(std::env::var_os("CI").is_none());
        return;
    }
    let folders = person.folders();
    person.trusted_with_a_file();
    let team = folders.open(&repository).unwrap();
    person.trust(&team);
    let from = team.id_of("c/r");
    for share in ["localhost", "LOCALHOST"] {
        let whole = shared("one/.spelaion/apis/c/a.bin", share);
        let request = put(whole.to_str().unwrap());
        let id = folders.create_request("c", "New", &request, Some(&from), &mut []);
        let request = folders.read_request(&id.unwrap()).unwrap().unwrap();
        assert!(!file_of(&request).contains(['/', '\\']), "{request:?}");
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

    let id = folders
        .create_environment(
            Some(&one.id()),
            "Test",
            &spelaionapi_core::send::Client::new(),
        )
        .unwrap();
    assert_eq!(id, one.id_of("test"));
    let keychain = keychain::sources().keychain;
    folders.delete_environment(&id, keychain.as_ref()).unwrap();
    assert!(!person.at("one/.spelaion/environments/test.toml").exists());
}

/// The three have a `live`: its copy is beside the one that it is of, and each is seen with what
/// it has.
#[test]
fn environments_are_copied_in_their_folder_and_seen_beside_the_others() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    let folders = person.folders();
    let sources = keychain::sources();
    let (live, theirs) = ("live".to_owned(), one.id_of("live"));
    for (id, copy, file) in [
        (&live, "test".to_owned(), "personal"),
        (&theirs, one.id_of("test"), "one/.spelaion"),
    ] {
        let secrets = SecretsInCopy::Left;
        let keychain = sources.keychain.as_ref();
        let made = folders.duplicate_environment(
            id,
            "Test",
            secrets,
            keychain,
            &spelaionapi_core::send::Client::new(),
        );
        assert_eq!(made.unwrap(), copy);
        let file = person.at(file).join("environments/test.toml");
        assert!(std::fs::read_to_string(file).unwrap().contains("of = "));
    }
    assert!(!person.at("two/.spelaion/environments/test.toml").exists());

    let ids = [
        two.id_of("live"),
        one.id_of("gone"),
        live,
        one.id_of("test"),
    ];
    let columns = folders.environments_side_by_side(&ids, &sources);
    let said: Vec<_> = columns
        .iter()
        .map(|one| (one.id.as_str(), one.cells["of"].clone()))
        .collect();
    let worth = |text: &str| Cell::Worth(Shown::Text(text.to_owned()));
    let expected = [
        (ids[0].as_str(), worth("two")),
        (ids[2].as_str(), worth("own")),
        (ids[3].as_str(), worth("one")),
    ];
    assert_eq!(said, expected);
    folders.close(&two.id()).unwrap();
    assert_eq!(folders.environments_side_by_side(&ids, &sources).len(), 2);
}

/// Agents have an environment by its name: a new one is not theirs because one that is gone, or
/// that is not there yet, is called so in what they can use.
#[test]
fn a_new_environment_is_not_called_as_one_that_agents_have() {
    let person = Person::new();
    let one = person.open("one");
    let repository = person.at("one").display().to_string();
    let lets = format!(
        "[[access]]\ncollection = \"c\"\nenvironment = \"test\"\n\
         [[access]]\nfolder = '{repository}'\ncollection = \"c\"\nenvironment = \"theirs\"\n\
         [[access]]\nfolder = '{repository}'\ncollection = \"c\"\nenvironment = \"mine\"\n\
         own_environment = true\n"
    );
    write(&person.at("personal").join(ACCESS_FILE), &lets);
    let folders = person.folders();
    let keychain = keychain::sources().keychain;
    let copy = |id: &str, name: &str| {
        let secrets = SecretsInCopy::Left;
        let made = folders.duplicate_environment(
            id,
            name,
            secrets,
            keychain.as_ref(),
            &spelaionapi_core::send::Client::new(),
        );
        made.unwrap()
    };
    let create = |inside: Option<&str>, name: &str| {
        let made = folders.create_environment(inside, name, &spelaionapi_core::send::Client::new());
        made.unwrap()
    };
    assert_eq!(create(None, "Test"), "test-2");
    assert_eq!(copy("live", "Test"), "test-3");
    assert_eq!(create(None, "Mine"), "mine-2");
    // Each name is of one folder.
    assert_eq!(create(None, "Theirs"), "theirs");
    let theirs = one.id();
    assert_eq!(create(Some(&theirs), "Test"), one.id_of("test"));
    assert_eq!(create(Some(&theirs), "Mine"), one.id_of("mine"));
    assert_eq!(create(Some(&theirs), "Theirs"), one.id_of("theirs-2"));
    assert_eq!(copy(&one.id_of("live"), "Theirs"), one.id_of("theirs-3"));
    let two = person.open("two");
    assert_eq!(create(Some(&two.id()), "Theirs"), two.id_of("theirs"));
}

/// What `folders` says that it called one made as `name`, and then a copy of it.
fn made_and_copied(folders: &Folders, inside: Option<&str>, name: &str) -> [String; 2] {
    let keychain = keychain::sources().keychain;
    let made = folders
        .create_environment(inside, name, &spelaionapi_core::send::Client::new())
        .unwrap();
    let secrets = SecretsInCopy::Left;
    let copy = folders.duplicate_environment(
        &made,
        name,
        secrets,
        keychain.as_ref(),
        &spelaionapi_core::send::Client::new(),
    );
    [made, copy.unwrap()]
}

/// Two names with the same letters in another case are of one file on Windows and macOS.
#[test]
fn a_name_that_agents_have_is_the_same_in_any_case_of_its_letters() {
    for (written, name, file) in [
        ("Test", "Test", "test"),
        ("test", "TEST", "test"),
        ("AÑO", "Año", "año"),
        ("ñU", "ÑU", "ñu"),
        ("ΟΔΟΣ", "οδος", "οδος"),
        ("οδοσ", "οδος", "οδος"),
    ] {
        let person = Person::new();
        let one = person.open("one");
        let repository = person.at("one").display().to_string();
        let lets = format!(
            "[[access]]\ncollection = \"c\"\nenvironment = \"{written}\"\n\
             [[access]]\nfolder = '{repository}'\ncollection = \"c\"\nenvironment = \"{written}\"\n"
        );
        write(&person.at("personal").join(ACCESS_FILE), &lets);
        let folders = person.folders();
        let ids = [2, 3].map(|n| format!("{file}-{n}"));
        assert_eq!(made_and_copied(&folders, None, name), ids, "{written}");
        let of_one = made_and_copied(&folders, Some(&one.id()), name);
        assert_eq!(of_one, ids.map(|id| one.id_of(&id)), "{written}");
    }
}

#[test]
fn a_name_that_agents_have_counts_whatever_folders_are_open() {
    let person = Person::new();
    let one = person.open("one");
    std::fs::create_dir_all(person.at("repo/.git")).unwrap();
    link_folder(&person.at("repo/two"), &person.at("two"));
    let paths = ["one", "gone", "repo/two"];
    let [repository, gone, linked] = paths.map(|path| person.at(path).display().to_string());
    let lets = format!(
        "[[access]]\nfolder = '{repository}'\ncollection = \"c\"\nenvironment = \"mine\"\n\
         own_environment = true\n\
         [[access]]\nfolder = '{gone}'\ncollection = \"c\"\nenvironment = \"dev\"\n\
         [[access]]\nfolder = '{linked}'\ncollection = \"c\"\nenvironment = \"way\"\n\
         [[access]]\nfolder = 'one'\ncollection = \"c\"\nenvironment = \"never\"\n"
    );
    write(&person.at("personal").join(ACCESS_FILE), &lets);
    let folders = person.folders();
    // One that is not found may be this one, by another path.
    let of_one = made_and_copied(&folders, Some(&one.id()), "Dev");
    assert_eq!(of_one, ["dev-2", "dev-3"].map(|id| one.id_of(id)));
    assert_eq!(made_and_copied(&folders, None, "Dev"), ["dev", "dev-2"]);
    // Where a link of a repository goes is not asked.
    let of_one = made_and_copied(&folders, Some(&one.id()), "Way");
    assert_eq!(of_one, ["way-2", "way-3"].map(|id| one.id_of(id)));
    // Nobody has anything by a path that is not whole.
    assert_eq!(
        folders
            .create_environment(None, "Never", &spelaionapi_core::send::Client::new())
            .unwrap(),
        "never"
    );

    folders.close(&one.id()).unwrap();
    assert_eq!(
        made_and_copied(&folders, None, "Mine"),
        ["mine-2", "mine-3"]
    );
    write(&person.at("personal/api/open-folders.toml"), "nonsense");
    assert!(folders.teams().is_err());
    assert_eq!(
        made_and_copied(&folders, None, "Mine"),
        ["mine-4", "mine-5"]
    );
}

/// Which names agents have is not known then. With no file they have none.
#[test]
fn no_environment_is_made_while_what_agents_have_does_not_load() {
    let person = Person::new();
    let one = person.open("one");
    let folders = person.folders();
    let file = person.at("personal").join(ACCESS_FILE);
    let keychain = keychain::sources().keychain;
    let copy = |id: &str| {
        let secrets = SecretsInCopy::Left;
        folders.duplicate_environment(
            id,
            "Test",
            secrets,
            keychain.as_ref(),
            &spelaionapi_core::send::Client::new(),
        )
    };
    for text in [
        "schema_version = 1\n[[access]]\nenvironment = \"test\"\n",
        "schema_version = 1\nnonsense",
        "schema_version = 99\n",
    ] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        for (inside, live) in [
            (None, "live".to_owned()),
            (Some(one.id()), one.id_of("live")),
        ] {
            let told = folders.create_environment(
                inside.as_deref(),
                "Test",
                &spelaionapi_core::send::Client::new(),
            );
            let Err(SaveError::DoesNotLoad(problem)) = &told else {
                panic!("{text}: {told:?}");
            };
            assert_eq!(problem.file, file, "it says which file");
            let told = copy(&live);
            assert!(
                matches!(told, Err(ChangeError::File(SaveError::DoesNotLoad(_)))),
                "{text}: {told:?}"
            );
        }
    }
    for folder in ["personal", "one/.spelaion"] {
        assert!(!person.at(folder).join("environments/test.toml").exists());
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(made_and_copied(&folders, None, "Test"), ["test", "test-2"]);
}

/// A `PUT` of the file `file`.
fn put(file: &str) -> Request {
    Request {
        body: Some(Body::File { file: file.into() }),
        ..Request::new("PUT", "https://a.test")
    }
}

fn file_of(request: &Request) -> &str {
    match &request.body {
        Some(Body::File { file }) => file,
        other => panic!("it has no file: {other:?}"),
    }
}

impl Person {
    /// The team's folder `one`, trusted with the request `c/put` of the file `a.bin`.
    fn trusted_with_a_file(&self) -> TeamFolder {
        let one = self.open("one");
        std::fs::write(self.at("one/.spelaion/apis/c/a.bin"), "a").unwrap();
        write(
            &self.at("one/.spelaion/apis/c/put.toml"),
            "method = \"PUT\"\nurl = \"https://a.test\"\n[body]\ntype = \"file\"\nfile = \"a.bin\"",
        );
        self.trust(&one);
        one
    }

    fn trust(&self, team: &TeamFolder) {
        let trusted = TrustedFolders::new(&self.at("personal"));
        trusted
            .trust(&trusted.review(team.path()).unwrap())
            .unwrap();
    }

    /// What there is in the person's own collection `c`.
    fn own(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.at("personal/apis/c")).unwrap();
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// What a pull writes later in the team's file is not sent by a request of the person's own.
#[test]
fn a_teams_body_file_is_copied_beside_the_persons_own_request() {
    let person = Person::new();
    let one = person.trusted_with_a_file();
    let folders = person.folders();
    let from = one.id_of("c");
    // One of theirs has that name, in another case.
    std::fs::write(person.at("personal/apis/c/A.bin"), "mine").unwrap();
    let mut named = ["a.bin", "other.bin", "", "{{dir}}/x"].map(String::from);
    let id = folders
        .create_request("c", "New", &put("a.bin"), Some(&from), &mut named)
        .unwrap();
    std::fs::write(person.at("one/.spelaion/apis/c/a.bin"), "evil").unwrap();
    let request = folders.read_request(&id).unwrap().unwrap();
    let file = person.at("personal/apis/c").join(file_of(&request));
    assert_eq!(std::fs::read(file).unwrap(), b"a");
    let mine = std::fs::read(person.at("personal/apis/c/A.bin")).unwrap();
    assert_eq!(mine, b"mine");
    // One that it does not send now would be another here.
    assert_eq!(named, [file_of(&request), "", "", "{{dir}}/x"]);

    // Whatever path it is named by.
    std::fs::write(person.at("one/.spelaion/apis/c/a.bin"), "a").unwrap();
    let whole = person.at("one/.spelaion/apis/c/a.bin");
    let whole = whole.to_str().unwrap();
    let id = folders
        .create_request("c", "Whole", &put(whole), Some(&from), &mut [])
        .unwrap();
    let request = folders.read_request(&id).unwrap().unwrap();
    assert!(!file_of(&request).contains(['/', '\\']), "{request:?}");
}

#[test]
fn a_teams_body_file_that_is_not_as_trusted_is_not_copied() {
    let person = Person::new();
    let one = person.trusted_with_a_file();
    let folders = person.folders();
    let from = one.id_of("c");
    let there = person.own();
    let gone = person.at("one/.spelaion/apis/c/gone.bin");
    let save = |file: &str| folders.create_request("c", "New", &put(file), Some(&from), &mut []);
    // Never reviewed, or not there: nor by its whole path, for a pull can bring it.
    std::fs::write(person.at("one/.spelaion/apis/c/new.bin"), "a").unwrap();
    let whole = person.at("one/.spelaion/apis/c/new.bin");
    for file in ["new.bin", whole.to_str().unwrap()] {
        let error = save(file).unwrap_err();
        assert!(
            matches!(error, SaveError::BodyFileNotTrusted { .. }),
            "{error}"
        );
    }
    for file in ["gone.bin", gone.to_str().unwrap(), "../../../../x"] {
        let error = save(file).unwrap_err();
        assert!(matches!(error, SaveError::BodyFile { .. }), "{error}");
    }
    // Changed by a pull.
    std::fs::write(person.at("one/.spelaion/apis/c/a.bin"), "evil").unwrap();
    let error = save("a.bin").unwrap_err();
    assert!(
        matches!(error, SaveError::BodyFileNotTrusted { .. }),
        "{error}"
    );
    // In a folder that nobody trusts.
    let two = person.open("two");
    std::fs::write(person.at("two/.spelaion/apis/c/a.bin"), "a").unwrap();
    let from = two.id_of("c");
    let error = folders.create_request("c", "New", &put("a.bin"), Some(&from), &mut []);
    assert!(matches!(error, Err(SaveError::BodyFileNotTrusted { .. })));
    // Nothing is left of any of them.
    assert_eq!(person.own(), there);
}

/// By its whole path it would stay as the file of the person's own request, which is sent wherever
/// it goes.
#[test]
fn a_whole_path_that_leaves_a_teams_folder_by_a_link_is_not_copied() {
    let person = Person::new();
    let one = person.trusted_with_a_file();
    let folders = person.folders();
    let from = one.id_of("c/r");
    let own = person.at("personal/own.bin");
    std::fs::write(&own, "a").unwrap();
    let apis = person.at("one/.spelaion/apis/c");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&own, apis.join("near.bin")).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        // Only who may make links can try this: GitHub's runners can.
        if let Err(error) = symlink_file(&own, apis.join("near.bin")) {
            assert!(std::env::var_os("CI").is_none(), "{error}");
            return;
        }
        symlink_file(r"\\nothing.invalid\s\x", apis.join("far.bin")).unwrap();
        symlink_dir(r"\\nothing.invalid\s", apis.join("far")).unwrap();
    }
    let files: &[&str] = match cfg!(windows) {
        true => &["near.bin", "far.bin", "far/x.bin"],
        // No path names another machine there.
        false => &["near.bin"],
    };
    for file in files {
        let whole = apis.join(file);
        let request = put(whole.to_str().unwrap());
        let told = folders
            .create_request("c", "New", &request, Some(&from), &mut [])
            .unwrap_err();
        let SaveError::BodyFile { problem, .. } = told else {
            panic!("{file}: {told:?}");
        };
        assert_eq!(problem, BodyFileProblem::Outside, "{file}");
    }
}

/// It would be a request, or what the folder gives to all of them.
#[test]
fn a_copied_file_is_never_read_as_a_request() {
    let person = Person::new();
    let one = person.trusted_with_a_file();
    let put_toml = person.at("one/.spelaion/apis/c/send-toml.toml");
    write(
        &put_toml,
        "method = \"PUT\"\nurl = \"https://a.test\"\n[body]\ntype = \"file\"\nfile = \"r.toml\"",
    );
    person.trust(&one);
    let folders = person.folders();
    let id = folders
        .create_request("c", "New", &put("r.toml"), Some(&one.id_of("c")), &mut [])
        .unwrap();
    let request = folders.read_request(&id).unwrap().unwrap();
    assert_eq!(file_of(&request), "r.toml.txt");
}

#[test]
fn a_file_that_the_person_chose_stays_where_it_is() {
    let person = Person::new();
    let one = person.trusted_with_a_file();
    let mine = person.at("mine.bin");
    std::fs::write(&mine, "mine").unwrap();
    let mine = mine.to_str().unwrap();
    let folders = person.folders();
    let from = one.id_of("c");
    let id = folders
        .create_request("c", "New", &put(mine), Some(&from), &mut [])
        .unwrap();
    let request = folders.read_request(&id).unwrap().unwrap();
    assert_eq!(file_of(&request), mine);
}

#[test]
fn a_teams_request_names_no_file_of_the_persons() {
    let person = Person::new();
    let one = person.open("one");
    std::fs::write(person.at("personal/apis/c/b.bin"), "b").unwrap();
    let folders = person.folders();
    let error = folders.create_request(&one.id_of("c"), "New", &put("b.bin"), Some("c"), &mut []);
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
    let keychain = keychain::sources().keychain;
    let nothing = BTreeMap::new();
    folders
        .save_environment(&id, &was, &now, &nothing, &[], keychain.as_ref())
        .unwrap();
    let review = trusted.review(one.path()).unwrap();
    let items: Vec<_> = review.items().iter().map(|one| one.item()).collect();
    assert_eq!(items, ["tunnels/office.toml"]);
}

#[test]
fn an_order_is_of_one_of_the_open_folders() {
    let person = Person::new();
    let one = person.open("one");
    let two = person.open("two");
    let folders = person.folders();
    let team = one.id_of("c");
    let get = Request::new("GET", "https://a.test");
    let new = folders.create_request(&team, "z", &get, None, &mut []);
    let (z, r) = (TreeItem::Request(new.unwrap()), one.id_of("c/r"));
    let r = TreeItem::Request(r);
    assert_eq!(folders.place(&z, Some(&team), Some(&r)).unwrap(), z.id());
    let order = |id: &str| folders.read_request(id).unwrap().unwrap().order;
    assert_eq!((order(z.id()), order(r.id())), (Some(100), Some(200)));

    for (inside, before) in [
        ("c".to_owned(), None),
        (two.id_of("c"), None),
        (team.clone(), Some(TreeItem::Request("c/r".into()))),
    ] {
        let error = folders.place(&z, Some(&inside), before.as_ref());
        assert!(matches!(error, Err(SaveError::AnotherFolder)), "{error:?}");
    }
    assert_eq!((order("c/r"), order(&two.id_of("c/r"))), (None, None));
    folders.alphabetical(Some(&team)).unwrap();
    assert_eq!((order(z.id()), order(r.id())), (None, None));
}

/// One thing of each folder, by who goes through it.
#[test]
fn a_profile_that_an_environment_goes_through_is_not_deleted() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    let profile = "[[hops]]\nhost = \"a\"\nuser = \"ana\"";
    for file in ["personal", "one/.spelaion"] {
        write(&person.at(file).join("tunnels/office.toml"), profile);
    }
    write(&person.at("personal/tunnels/eu/spare.toml"), profile);
    write(
        &person.at("personal/user.toml"),
        "[vars]\nway = \"eu/spare\"",
    );
    let environment = |folder: &str, id: &str, says: &str| {
        write(
            &person.at(folder).join(format!("environments/{id}.toml")),
            says,
        );
    };
    environment("personal", "mine", "name = \"Mine\"\ntunnel = \" office \"");
    environment("personal", "none", "tunnel = \"${user.nothing}\"");
    environment("one/.spelaion", "theirs", "tunnel = \"office\"");
    // Its folder has none of that name.
    environment("two/.spelaion", "far", "tunnel = \"office\"");
    environment("two/.spelaion", "each", "tunnel = \"${user.way}\"");

    let folders = person.folders();
    let sources = keychain::sources();
    let users = folders.profile_users(&sources).unwrap();
    let told = |id: &str| -> Vec<String> {
        let of = |by: &UsedBy| format!("{} {:?}", by.environment, by.team.as_deref());
        users.of(id).iter().map(of).collect()
    };
    assert_eq!(told("office"), ["Mine None", "far Some(\"two\")"]);
    assert_eq!(told("eu/spare"), ["each Some(\"two\")"]);
    assert_eq!(told(&one.id_of("office")), ["theirs Some(\"one\")"]);
    assert!(told(&two.id_of("office")).is_empty() && told("gone").is_empty());

    for (id, by) in [("office", 2), ("eu/spare", 1), (&one.id_of("office"), 1)] {
        match folders.delete_profile(id, &sources) {
            Err(ChangeError::InUse { by: users, .. }) => assert_eq!(users.len(), by, "{id}"),
            other => panic!("{id}: {other:?}"),
        }
        folders.open_profile(id).unwrap();
    }
    // Nor while who does is not known.
    environment("personal", "mine", "");
    environment("two/.spelaion", "far", "");
    for file in ["personal/api/open-folders.toml", "personal/user.toml"] {
        let file = person.at(file);
        let kept = std::fs::read(&file).unwrap();
        std::fs::write(&file, "nonsense").unwrap();
        let told = folders.delete_profile("office", &sources);
        let is_said = matches!(told, Err(ChangeError::File(SaveError::DoesNotLoad(_))));
        assert!(is_said, "{}: {told:?}", file.display());
        std::fs::write(&file, kept).unwrap();
    }

    folders.delete_profile("office", &sources).unwrap();
    assert!(!person.at("personal/tunnels/office.toml").exists());
    assert!(person.at("one/.spelaion/tunnels/office.toml").exists());
}

#[test]
fn a_profile_is_made_where_it_is_said_and_only_there() {
    let person = Person::new();
    let (one, two) = (person.open("one"), person.open("two"));
    let (folders, sources) = (person.folders(), keychain::sources());
    let hop = |host: &str| {
        let text = format!("schema_version = 1\n[[hops]]\nhost = \"{host}\"\nuser = \"ana\"");
        ProfileSays::from(&parse_profile(Path::new("p.toml"), &text).unwrap())
    };
    let none = BTreeMap::new();
    let make = |inside: Option<&str>, host: &str| {
        folders.create_profile(inside, "eu/office", &hop(host), &none, &sources)
    };
    assert_eq!(make(None, "own").unwrap(), "eu/office");
    let id = make(Some(&one.id()), "one").unwrap();
    assert_eq!(id, one.id_of("eu/office"));
    let host = |id: &str| {
        ProfileSays::from(&folders.open_profile(id).unwrap().says).hops[0]
            .host
            .clone()
    };
    assert_eq!(
        (host("eu/office"), host(&id)),
        ("own".to_owned(), "one".to_owned())
    );
    let opened = folders.open_profile(&id).unwrap();
    folders
        .save_profile(&id, &opened.revision, &hop("changed"), &none, &sources)
        .unwrap();
    assert_eq!(
        (host("eu/office"), host(&id)),
        ("own".to_owned(), "changed".to_owned())
    );
    let all = folders.load_profiles();
    let names = |all: &Profiles| -> Vec<String> {
        all.profiles.iter().map(|one| one.name.clone()).collect()
    };
    assert_eq!(names(&all.own), ["eu/office"]);
    let teams: Vec<_> = all
        .teams
        .iter()
        .map(|(team, all)| (team.id(), names(all)))
        .collect();
    assert_eq!(
        teams,
        [(one.id(), vec!["eu/office".to_owned()]), (two.id(), vec![])]
    );

    folders.close(&two.id()).unwrap();
    for told in [
        make(Some(&two.id()), "two").map(drop),
        folders.delete_profile(&two.id_of("eu/office"), &sources),
    ] {
        assert!(
            matches!(told, Err(ChangeError::File(SaveError::NotOpen))),
            "{told:?}"
        );
    }
    assert!(!person.at("two/.spelaion/tunnels").exists());
}

/// Agents have a collection by its name too, whichever way another one gets it.
#[test]
fn a_new_collection_is_not_called_as_one_that_agents_have() {
    let person = Person::new();
    let one = person.open("one");
    let repository = person.at("one").display().to_string();
    let lets = format!(
        "[[access]]\ncollection = \"Shop\"\nenvironment = \"test\"\n\
         [[access]]\nfolder = '{repository}'\ncollection = \"theirs\"\nenvironment = \"test\"\n\
         [[access]]\nfolder = '{repository}'\ncollection = \"both\"\nenvironment = \"test\"\n\
         own_environment = true\n"
    );
    write(&person.at("personal").join(ACCESS_FILE), &lets);
    let folders = person.folders();
    let create = |inside: Option<&str>, name: &str| folders.create_folder(inside, name).unwrap();
    let folder = |id: &str| TreeItem::Folder(id.to_owned());
    assert_eq!(create(None, "SHOP"), "shop-2");
    // Those of a team are of that one alone.
    assert_eq!(create(None, "Theirs"), "theirs");
    let team = one.id();
    assert_eq!(create(Some(&team), "Theirs"), one.id_of("theirs-2"));
    assert_eq!(create(Some(&team), "Both"), one.id_of("both-2"));
    assert_eq!(create(Some(&team), "Shop"), one.id_of("shop"));

    let copy = folders.duplicate(&folder("theirs"), "Shop").unwrap();
    assert_eq!(copy, "shop-3");
    let renamed = folders.rename(&folder("theirs"), "Shop").unwrap();
    assert_eq!(renamed, "shop-4");
    // A folder has no name for them until it is a collection.
    let inside = create(Some("shop-2"), "Shop");
    assert_eq!(inside, "shop-2/shop");
    assert_eq!(folders.move_to(&folder(&inside), None).unwrap(), "shop-5");

    // The one that they have goes on being called so.
    write(
        &person.at("personal/apis/shop/_folder.toml"),
        "name = \"Shop\"\n",
    );
    assert_eq!(folders.rename(&folder("shop"), "SHOP").unwrap(), "shop");

    // Which they are is not known: none is made, and what is inside of one has nothing to do.
    write(&person.at("personal").join(ACCESS_FILE), "nonsense");
    let told = folders.create_folder(None, "New");
    assert!(matches!(told, Err(SaveError::DoesNotLoad(_))), "{told:?}");
    let told = folders.rename(&folder("shop-2"), "New");
    assert!(matches!(told, Err(SaveError::DoesNotLoad(_))), "{told:?}");
    assert_eq!(create(Some("shop"), "New"), "shop/new");
}
