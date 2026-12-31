//! What the environments have for each variable, beside each other: never a secret.

use super::*;

fn cells(column: &Column) -> Vec<(&str, &Cell)> {
    let cells = column.cells.iter();
    cells.map(|(name, cell)| (name.as_str(), cell)).collect()
}

#[test]
fn a_secret_is_kept_or_missing_and_never_seen() {
    let person = Person::with(
        r#"[variables]
        base = "https://a.test"
        empty = ""
        kept = { secret = "keychain" }
        missing = { secret = "keychain" }
        shared = { secret = "keychain:shared" }
        nobodys = { secret = "keychain:gone" }
        set = { secret = "env:SET" }
        unset = { secret = "env:UNSET" }
        asked = { secret = "prompt" }
        run = { secret = "cmd:pass show x" }
        password = "hunter2"
        signer = { secret_file = "../keys/signer.pem" }
        signer_gone = { secret_file = "gone.pem" }
        signer_unset = { secret_file = "${env:UNSET}" }
        site = "https://a.test/?token=hunter2"
        place = "${user.place}"
        "#,
    );
    person.environment("other", "[variables]\nkept = { secret = \"keychain\" }\n");
    person.keep("~/environment/e/kept/value");
    person.keep("shared");
    person.write("personal/keys/signer.pem", SECRET);
    person.environment("bad", "nonsense");
    let look = |id: &str| person.folder().column(id, &person.sources());
    for id in ["gone", "bad", "../e", ""] {
        assert_eq!(look(id), None, "{id}");
    }
    let (other, column) = (look("other").unwrap(), look("e").unwrap());
    assert_eq!(cells(&other), [("kept", &Cell::Missing)]);
    let reference = "cmd:pass show x".to_owned();
    let expected = [
        ("asked", Cell::Asked),
        ("base", Cell::Worth(Shown::Text("https://a.test".into()))),
        ("empty", Cell::Worth(Shown::Text(String::new()))),
        ("kept", Cell::Kept),
        ("missing", Cell::Missing),
        ("nobodys", Cell::Missing),
        ("password", Cell::Worth(Shown::Hidden)),
        (
            "place",
            Cell::Worth(Shown::Missing(vec!["${user.place}".into()])),
        ),
        ("run", Cell::Elsewhere { reference }),
        ("set", Cell::Kept),
        ("shared", Cell::Kept),
        ("signer", Cell::Kept),
        ("signer_gone", Cell::Missing),
        ("signer_unset", Cell::Missing),
        ("site", Cell::Worth(Shown::Hidden)),
        ("unset", Cell::Missing),
    ];
    let expected: Vec<_> = expected.iter().map(|(name, cell)| (*name, cell)).collect();
    assert_eq!(cells(&column), expected);
    assert!(!format!("{column:?}").contains(SECRET));
    // Looking at it starts no program.
    assert!(person.programs.0.lock().unwrap().is_empty());
}

#[test]
fn a_keychain_that_does_not_answer_is_not_a_secret_that_is_missing() {
    struct Locked;
    impl Keychain for Locked {
        fn available(&self) -> bool {
            true
        }
        fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
            Err(KeychainError::Failed {
                entry: entry.to_owned(),
                message: "locked".into(),
            })
        }
        fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
            unreachable!("nothing is written")
        }
        fn delete(&self, _: &str) -> Result<(), KeychainError> {
            unreachable!("nothing is deleted")
        }
    }
    let person = Person::with("[variables]\na = { secret = \"keychain\" }\nb = \"1\"\n");
    let mut sources = person.sources();
    sources.keychain = Arc::new(Locked);
    let column = person.folder().column("e", &sources).unwrap();
    let cells = cells(&column);
    assert!(matches!(cells[0].1, Cell::NotKnown(_)), "{cells:?}");
    assert_eq!(cells[1].1, &Cell::Worth(Shown::Text("1".into())));
}

/// A type that does not load keeps one from being sent in, and not from being looked at.
#[test]
fn one_of_a_team_has_the_entries_of_its_folder() {
    let person = Person::new();
    let folder = in_a_team(
        &person,
        "one",
        "[variables]\ntoken = { secret = \"keychain\" }\n",
    );
    person.write("personal/connection-types.toml", "nonsense");
    let look = || folder.column("e", &person.sources()).unwrap().cells["token"].clone();
    // The person's own are never the team's.
    person.keep("~/environment/e/token/value");
    assert_eq!(look(), Cell::Missing);
    let root = person.dir.path().join("one").canonicalize().unwrap();
    person.keep(&format!(
        "repo:{}//environment/e/token/value",
        root.display()
    ));
    assert_eq!(look(), Cell::Kept);
}
