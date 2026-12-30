//! A copy of an environment, and what tries to have a secret go with it unasked.

use super::links::link_folder;
use super::*;
use crate::collections::SaveError;

const OWN: &str = "{ secret = \"keychain\" }";

impl Person {
    fn file(&self, id: &str) -> PathBuf {
        self.personal().join(format!("environments/{id}.toml"))
    }

    fn text(&self, id: &str) -> String {
        std::fs::read_to_string(self.file(id)).unwrap()
    }

    fn duplicate(&self, name: &str, secrets: SecretsInCopy) -> Result<String, ChangeError> {
        let keychain = self.keychain.as_ref();
        self.folder().duplicate("e", name, secrets, keychain)
    }

    fn secrets_to_copy(&self) -> Vec<String> {
        let keychain = self.keychain.as_ref();
        self.folder().secrets_to_copy("e", keychain).unwrap()
    }
}

#[test]
fn a_copy_says_the_same_with_another_name_and_its_comments() {
    let text = "# Ours\nname = \"Shop\" # its name\nenv = \"prod\"\nhosts = [\"a.test\"]\n\n\
         [variables]\n# Where\nbase = \"https://a.test\"\n";
    let person = Person::with(text);
    let before = person.text("e");
    assert_eq!(
        person.duplicate(" Shop two ", SecretsInCopy::Left).unwrap(),
        "shop-two"
    );
    assert_eq!(person.text("e"), before);
    assert_eq!(
        person.text("shop-two"),
        before.replace("\"Shop\"", "\"Shop two\"")
    );
    // Another one does not write over it, nor one with a name that no system could have.
    let second = person.duplicate("shop two", SecretsInCopy::Left).unwrap();
    assert_eq!(second, "shop-two-2");
    assert_eq!(
        person.duplicate("CON", SecretsInCopy::Left).unwrap(),
        "con-2"
    );
    assert_eq!(
        person.duplicate("Agents", SecretsInCopy::Left).unwrap(),
        "agents-2"
    );
    let none = person.duplicate("  ", SecretsInCopy::Left);
    assert!(matches!(none, Err(ChangeError::File(SaveError::NoName))));
}

/// What asks before a send, and where its secrets may go, are of the copy too.
#[test]
fn a_copy_of_a_guarded_one_is_guarded() {
    for (text, types) in [
        ("env = \"prod\"\n", ""),
        (
            "env = \"live\"\n",
            "[types.live]\nconfirm_data_changes = true\n",
        ),
    ] {
        let person = Person::with(&format!("{text}hosts = [\"a.test\"]\n"));
        person.write("personal/connection-types.toml", types);
        let id = person.duplicate("Copy", SecretsInCopy::Left).unwrap();
        let (was, copy) = (
            person.folder().open("e").unwrap(),
            person.folder().open(&id).unwrap(),
        );
        assert!(copy.kind.as_ref().is_some_and(|k| k.asks.before_changes));
        assert_eq!((copy.kind, copy.says.hosts), (was.kind, was.says.hosts));
    }
}

#[test]
fn its_secrets_stay_unless_the_person_says_so() {
    let text = format!(
        "[variables]\nbase = \"https://a.test\"\ntoken = {OWN}\nnever = {OWN}\n\
         shared = {{ secret = \"keychain:shared\" }}\notp = {{ secret = \"prompt\" }}\n"
    );
    let person = Person::with(&text);
    person.keep("~/environment/e/token/value");
    person.keep("shared");
    // `never` has none to copy, and the rest are not its own.
    assert_eq!(person.secrets_to_copy(), ["token"]);

    let before = person.keychain.all();
    let left = person.duplicate("Left", SecretsInCopy::Left).unwrap();
    assert_eq!(person.keychain.all(), before);
    let copied = person.duplicate("Copied", SecretsInCopy::Copied).unwrap();
    let mut with_one = before.clone();
    with_one.insert("~/environment/copied/token/value".into(), SECRET.into());
    assert_eq!(person.keychain.all(), with_one);
    for id in [&left, &copied] {
        let text = person.text(id);
        assert!(!text.contains(SECRET) && text.contains(&format!("token = {OWN}")));
        assert!(text.contains("keychain:shared") && text.contains("prompt"));
    }

    // The one that was left is asked for, and the other's is not read in its place.
    let send = |id: &str| {
        let mut unsent = person.unsent(with_header("https://a.test", "X-A", "{{token}}"));
        unsent.environment = Some(person.folder().open(id).unwrap());
        unsent.prepare(&person.sources()).unwrap()
    };
    assert!(matches!(send(&left), Step::AskSecrets(asked) if asked.asked()[0].name == "token"));
    assert_eq!(header(&ready(send(&copied)), "x-a").unwrap(), SECRET);
    // Deleting the copy leaves the one that it came from as it was.
    let keychain = person.keychain.as_ref();
    person.folder().delete(&copied, keychain).unwrap();
    assert_eq!(person.keychain.all(), before);
}

/// A file can have one written as a text, in a comment too.
#[test]
fn a_secret_that_is_written_in_the_file_is_not_copied_unasked_either() {
    let text = "name = \"Shop\"\n[variables]\n# It was hunter2 before\npassword = \"hunter2\"\n\
         base = \"https://a.test\"\nsite = \"https://ana:hunter2@a.test\"\n\
         mine = \"Bearer ${user.api_token}\"\ntoken = \"${env:TOKEN}\"\n\
         db = \"https://${user.name}:${env:DB}@a.test\"\n";
    let person = Person::with(text);
    assert_eq!(person.secrets_to_copy(), ["password", "site"]);
    let id = person.duplicate("Left", SecretsInCopy::Left).unwrap();
    let left = person.text(&id);
    assert!(!left.contains(SECRET), "{left}");
    for line in [
        "password = { secret = \"keychain\" }",
        "site = { secret = \"keychain\" }",
        "base = \"https://a.test\"",
        "mine = \"Bearer ${user.api_token}\"",
        "token = \"${env:TOKEN}\"",
        "db = \"https://${user.name}:${env:DB}@a.test\"",
    ] {
        assert!(left.contains(line), "{line}\n{left}");
    }
    let id = person.duplicate("Copied", SecretsInCopy::Copied).unwrap();
    let copied = person.text("e").replace("\"Shop\"", "\"Copied\"");
    assert_eq!(person.text(&id), copied);
    // Nor one that only a comment has.
    let person = Person::with("[variables]\n# token = \"hunter2\"\nbase = \"1\" # password: x9\n");
    let id = person.duplicate("Left", SecretsInCopy::Left).unwrap();
    let left = person.text(&id);
    assert!(!left.contains(SECRET) && !left.contains("x9"), "{left}");
}

/// An entry that is there already may be of an environment of another branch, or of one that was
/// deleted by hand: its secret would go to the servers of the copy.
#[test]
fn a_copy_never_finds_the_secret_of_another() {
    for ignores_case in [false, true] {
        let mut person = Person::with(&format!("[variables]\nToken = {OWN}\n"));
        person.keychain = Arc::new(Memory {
            ignores_case,
            ..Memory::default()
        });
        person.keep("~/environment/test/Token/value");
        person.keep("~/environment/test-2/Token/value");
        let before = person.keychain.all();
        let id = person.duplicate("Test", SecretsInCopy::Left).unwrap();
        assert_eq!(id, "test-3");
        assert_eq!(person.keychain.all(), before);
    }
}

/// A keychain where something happens before each secret is written.
struct Meanwhile<'a> {
    memory: &'a Memory,
    before: &'a (dyn Fn(&str) -> Result<(), KeychainError> + Sync),
}

impl Keychain for Meanwhile<'_> {
    fn available(&self) -> bool {
        self.memory.available()
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        self.memory.get(entry)
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        (self.before)(entry)?;
        self.memory.set(entry, secret)
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.memory.delete(entry)
    }
}

#[test]
fn a_copy_is_made_with_all_its_secrets_or_not_at_all() {
    let person = Person::with(&format!("[variables]\na = {OWN}\nb = {OWN}\n"));
    for name in ["a", "b"] {
        person.keep(&format!("~/environment/e/{name}/value"));
    }
    let before = person.keychain.all();
    let duplicate = |before: &(dyn Fn(&str) -> Result<(), KeychainError> + Sync)| {
        let memory = person.keychain.as_ref();
        let keychain = Meanwhile { memory, before };
        let folder = person.folder();
        folder.duplicate("e", "Copy", SecretsInCopy::Copied, &keychain)
    };
    let told = duplicate(&|entry| {
        if entry.contains("/b/") {
            return Err(KeychainError::Unavailable);
        }
        Ok(())
    });
    assert!(matches!(told, Err(ChangeError::SecretsNotKept(_))));
    assert!(!person.file("copy").exists());
    assert_eq!(person.keychain.all(), before);

    // Somebody else makes one of its name before it is written.
    let told = duplicate(&|_| {
        std::fs::write(person.file("copy"), "theirs").unwrap();
        Ok(())
    });
    assert!(matches!(
        told,
        Err(ChangeError::File(SaveError::Exists { .. }))
    ));
    assert_eq!(person.text("copy"), "theirs");
    assert_eq!(person.keychain.all(), before);

    // The same can then be asked for again.
    std::fs::remove_file(person.file("copy")).unwrap();
    duplicate(&|_| Ok(())).unwrap();
    assert_eq!(person.keychain.names().len(), 4);
}

#[test]
fn what_does_not_load_or_is_not_there_is_not_copied() {
    let person = Person::with("nonsense");
    let keychain = person.keychain.as_ref();
    let told = person.duplicate("Copy", SecretsInCopy::Left);
    assert!(matches!(
        told,
        Err(ChangeError::File(SaveError::DoesNotLoad(_)))
    ));
    for id in ["gone", "../e", "", "/one/e"] {
        let folder = person.folder();
        assert!(folder.secrets_to_copy(id, keychain).is_err(), "{id}");
        let told = folder.duplicate(id, "Copy", SecretsInCopy::Copied, keychain);
        assert!(told.is_err(), "{id}");
    }
    assert!(!person.file("copy").exists());
}

#[test]
fn a_teams_is_copied_in_its_folder_with_entries_of_its_own() {
    let person = Person::new();
    let folder = in_a_team(&person, "one", &format!("[variables]\ntoken = {OWN}\n"));
    // The person's own are never the team's.
    person.keep("~/environment/e/token/value");
    let keychain = person.keychain.as_ref();
    assert!(folder.secrets_to_copy("e", keychain).unwrap().is_empty());
    let root = person.dir.path().join("one").canonicalize().unwrap();
    let entry = |id: &str| format!("repo:{}//environment/{id}/token/value", root.display());
    person.keep(&entry("e"));
    assert_eq!(folder.secrets_to_copy("e", keychain).unwrap(), ["token"]);
    let id = folder
        .duplicate("e", "Copy", SecretsInCopy::Copied, keychain)
        .unwrap();
    assert!(root.join(".spelaion/environments/copy.toml").is_file());
    assert!(!person.file("copy").exists());
    assert!(person.keychain.names().contains(&entry(&id)));
}

/// A pull can bring its environments as a link to the person's own: a copy would take them to
/// the repository, or write in theirs.
#[test]
fn a_teams_is_neither_copied_nor_looked_at_through_a_link() {
    let person = Person::with("[variables]\nbase = \"https://mine.test\"\n");
    let folder = in_a_team(&person, "one", "");
    let place = person.dir.path().join("one/.spelaion/environments");
    std::fs::remove_dir_all(&place).unwrap();
    link_folder(&place, &person.personal().join("environments"));
    let keychain = person.keychain.as_ref();
    let told = folder.duplicate("e", "Copy", SecretsInCopy::Copied, keychain);
    assert!(
        matches!(told, Err(ChangeError::File(SaveError::Link { .. }))),
        "{told:?}"
    );
    assert!(folder.secrets_to_copy("e", keychain).is_err());
    assert!(folder.column("e", &person.sources()).is_none());
    assert!(!person.file("copy").exists());
}

/// The same with a link that is one of its files.
#[cfg(unix)]
#[test]
fn a_teams_file_that_is_a_link_is_not_copied() {
    let person = Person::with("[variables]\nbase = \"https://mine.test\"\n");
    let folder = in_a_team(&person, "one", "");
    let place = person.dir.path().join("one/.spelaion/environments");
    std::os::unix::fs::symlink(person.file("e"), place.join("linked.toml")).unwrap();
    let keychain = person.keychain.as_ref();
    let told = folder.duplicate("linked", "Copy", SecretsInCopy::Copied, keychain);
    assert!(
        matches!(told, Err(ChangeError::File(SaveError::Link { .. }))),
        "{told:?}"
    );
    assert!(folder.column("linked", &person.sources()).is_none());
    assert!(!place.join("copy.toml").exists());
}
