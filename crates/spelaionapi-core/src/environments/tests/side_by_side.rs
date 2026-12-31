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
        site = "https://a.test/?token=hunter2"
        place = "${user.place}"
        "#,
    );
    person.environment("other", "[variables]\nkept = { secret = \"keychain\" }\n");
    person.keep("~/environment/e/kept/value");
    person.keep("shared");
    person.environment("bad", "nonsense");
    let look = |id: &str| column(&person.folder(), id, &person.sources());
    for id in ["gone", "bad", "../e", ""] {
        assert_eq!(look(id), None, "{id}");
    }
    let (other, all) = (look("other").unwrap(), look("e").unwrap());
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
        ("site", Cell::Worth(Shown::Hidden)),
        ("unset", Cell::Missing),
    ];
    let expected: Vec<_> = expected.iter().map(|(name, cell)| (*name, cell)).collect();
    assert_eq!(cells(&all), expected);
    assert!(!format!("{all:?}").contains(SECRET));
    // Looking at it starts no program.
    assert!(person.programs.0.lock().unwrap().is_empty());
}

#[test]
fn a_keychain_that_does_not_answer_is_not_a_secret_that_is_missing() {
    let own = "{ secret = \"keychain\" }";
    let person = Person::with(&format!(
        "[variables]\na = {own}\nb = \"1\"\nc = {own}\nd = {{ secret = \"env:SET\" }}\n"
    ));
    person.environment("other", &format!("[variables]\na = {own}\n"));
    let locked = Arc::new(Locked::default());
    let mut sources = person.sources();
    sources.keychain = locked.clone();
    let keychain = UntilItFails::new(locked.as_ref());
    let look = |id: &str| person.folder().column(id, &sources, &keychain).unwrap();
    let column = look("e");
    let not_known = |id: &str, name: &str| {
        let entry = format!("~/environment/{id}/{name}/value");
        Cell::NotKnown(Locked::told(&entry).to_string())
    };
    let expected = [
        ("a", &not_known("e", "a")),
        ("b", &Cell::Worth(Shown::Text("1".into()))),
        ("c", &not_known("e", "c")),
        ("d", &Cell::Kept),
    ];
    assert_eq!(cells(&column), expected);
    assert_eq!(cells(&look("other")), [("a", &not_known("other", "a"))]);
    // It can ask the person to unlock it each time: it was asked for the first one alone.
    assert_eq!(*locked.asked.lock().unwrap(), 1);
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
    let look = || column(&folder, "e", &person.sources()).unwrap().cells["token"].clone();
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
