use super::*;
use crate::check::check_team_folder;

#[test]
fn a_file_that_is_there_is_not_written_over_without_being_told_to() {
    let person = Person::new(SHOP);
    let export = person.export(&["live"], Format::Postman);
    let folder = person.at("out");
    let is_no_folder = export.write(&folder, &[]);
    assert!(matches!(is_no_folder, Err(NotWritten::NoFolder { .. })));
    let is_not_whole = export.write(Path::new("out"), &[]);
    assert!(matches!(is_not_whole, Err(NotWritten::NotWhole)));

    std::fs::create_dir(&folder).unwrap();
    let own = folder.join("live.postman_environment.json");
    std::fs::write(&own, "mine").unwrap();
    match export.write(&folder, &[]) {
        Err(NotWritten::AlreadyThere { files }) => {
            assert_eq!(files, ["live.postman_environment.json"]);
        }
        other => panic!("{other:?}"),
    }
    let names = || {
        let entries = std::fs::read_dir(&folder).unwrap();
        let mut names: Vec<_> = entries.map(|one| one.unwrap().file_name()).collect();
        names.sort();
        names
    };
    // Nor the one that was not there.
    assert_eq!(names(), ["live.postman_environment.json"]);
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "mine");

    // One that came after the person was told is not one that they said yes to.
    let told = vec!["live.postman_environment.json".to_owned()];
    let other = folder.join("shop.postman_collection.json");
    std::fs::write(&other, "mine too").unwrap();
    match export.write(&folder, &told) {
        Err(NotWritten::AlreadyThere { mut files }) => {
            files.sort();
            assert_eq!(
                files,
                [
                    "live.postman_environment.json",
                    "shop.postman_collection.json"
                ]
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "mine");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine too");
    std::fs::remove_file(&other).unwrap();

    let written = export.write(&folder, &told).unwrap();
    assert_eq!(written.len(), 2);
    assert!(std::fs::read_to_string(&own).unwrap().contains("\"Live\""));
    assert_eq!(names().len(), 2);
}

#[test]
fn a_file_that_cannot_be_written_leaves_none() {
    let person = Person::new(SHOP);
    let export = person.export(&["live"], Format::Postman);
    let folder = person.at("out");
    // A folder has the name of the second one.
    std::fs::create_dir_all(folder.join("live.postman_environment.json/a")).unwrap();
    assert!(matches!(
        export.write(&folder, &[]),
        Err(NotWritten::AlreadyThere { .. })
    ));
    assert!(matches!(
        export.write(&folder, &export.files()),
        Err(NotWritten::Io { .. })
    ));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
}

/// Opens a zip where nothing is.
fn opened(export: &Export) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files_of(export) {
        let file = dir.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    dir
}

#[test]
fn a_zip_is_the_same_collection_where_it_is_opened() {
    let person = Person::new(SHOP);
    person.write(
        "apis/api/orders/create.toml",
        "# Why it is so\nmethod = \"POST\"\nurl = \"/v2/orders\" # and this\n[body]\ntype = \"file\"\nfile = \"../photo.png\"\n",
    );
    let export = person.export(&["live"], Format::Files);
    assert_eq!(export.files(), ["shop.zip"]);
    assert_eq!(export.left_out, []);
    let dir = opened(&export);
    let report = check_team_folder(dir.path()).unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    // Byte by byte: a comment too.
    for (name, bytes) in files_of(&export) {
        let own = std::fs::read(person.at("shop").join(&name)).unwrap();
        assert_eq!(
            String::from_utf8(own).unwrap(),
            String::from_utf8(bytes).unwrap(),
            "{name}"
        );
    }
    let count = files_of(&export).len();
    assert_eq!(count, SHOP.len());
    // The same each time.
    let again = person.export(&["live"], Format::Files);
    assert_eq!(again.files[0].bytes, export.files[0].bytes);
}

#[test]
fn what_is_of_one_person_is_in_no_zip() {
    let person = Person::new(SHOP);
    person.write(
        "personal/environments/mine.toml",
        r#"
env = "ours"
[tls]
authorities = ["ca.pem", "C:/Users/ana/ca.pem"]
client_certificate = "C:/Users/ana/me.pem"
client_key = "C:/Users/ana/me.key"
verify = false
[variables]
token = { secret = "op://Private/shop/token" }
password = { secret = "cmd:pass show ana/shop" }
api_key = { secret = "keychain:ana" }
"#,
    );
    person.write_bytes(
        "personal/environments/ca.pem",
        b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
    );
    let folders = person.folders();
    let id = person.id("api");
    let offered = folders.environments_to_export(&id).unwrap();
    let names: Vec<_> = offered
        .iter()
        .map(|one| (&*one.name, one.is_suggested))
        .collect();
    assert_eq!(names, [("Live", true), ("mine", false)]);
    let export = folders
        .export(&id, &["mine".into()], Format::Files)
        .unwrap();
    let text = text_of(&export, ".spelaion/environments/mine.toml");
    for own in ["ana", "op:", "cmd", "verify = false", "ours"] {
        assert!(!text.contains(own), "{own}: {text}");
    }
    assert!(whats(&export).contains(&&What::Tls));
    assert!(whats(&export).contains(&&What::EnvironmentType("ours".into())));
    let report = check_team_folder(opened(&export).path()).unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
}

#[test]
fn what_is_not_there_is_said() {
    let person = Person::new(SHOP);
    let folders = person.folders();
    let none = folders.export(&person.id("other"), &[], Format::Files);
    assert!(matches!(none, Err(NotExported::NoCollection { .. })));
    let id = person.id("api");
    let none = folders.export(&id, &["other".into()], Format::Files);
    assert!(matches!(none, Err(NotExported::NoEnvironment { .. })));
}
