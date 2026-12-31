//! A copy of an environment, and what tries to have a secret go with it unasked.

use std::collections::BTreeSet;

use super::links::link_folder;
use super::*;
use crate::collections::SaveError;
use crate::send::Client;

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
        self.folder()
            .duplicate("e", name, secrets, keychain, &Client::new())
    }

    fn secrets_to_copy(&self) -> SecretsToCopy {
        let keychain = self.keychain.as_ref();
        self.folder().secrets_to_copy("e", keychain).unwrap()
    }

    /// The text of a copy of `e` without its secrets.
    fn left(&self) -> String {
        self.text(&self.duplicate("Left", SecretsInCopy::Left).unwrap())
    }
}

fn to_copy(kept: &[&str], written: &[&str]) -> SecretsToCopy {
    let [kept, written] = [kept, written].map(|names| names.iter().map(|&n| n.into()).collect());
    SecretsToCopy { kept, written }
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
    assert_eq!(person.secrets_to_copy(), to_copy(&["token"], &[]));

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
    assert_eq!(
        person.secrets_to_copy(),
        to_copy(&[], &["password", "site"])
    );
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

/// What is for people can tell a secret, whole or the part of it that matters.
#[test]
fn no_comment_nor_description_takes_a_secret_that_is_left() {
    let site = "site = \"https://ana:hunter2@a.test\"";
    let own = format!("token = {OWN}");
    for text in [
        format!("[variables]\n# Ana's is hunter2\n{site}\n"),
        format!("description = \"Ana's is hunter2\"\n[variables]\n{site}\n"),
        // The one that is in the keychain.
        format!("[variables]\n{own} # hunter2 since May\n"),
        format!("description = \"It is hunter2 since May\"\n[variables]\n{own}\n"),
        // Another one, that nothing else has.
        "description = \"token: hunter2\"\n".to_owned(),
    ] {
        let person = Person::with(&text);
        person.keep("~/environment/e/token/value");
        assert!(person.text("e").contains(SECRET));
        let left = person.left();
        assert!(!left.contains(SECRET), "{text}\n{left}");
    }

    // What tells nothing goes, also with a secret that is in the keychain.
    let text = format!("description = \"The shop\"\n[variables]\n# Of May\n{own}\n");
    let person = Person::with(&text);
    person.keep("~/environment/e/token/value");
    let left = person.left();
    assert!(
        left.contains("The shop") && left.contains("# Of May"),
        "{left}"
    );
}

#[test]
fn a_secret_that_is_written_in_a_command_is_not_copied_unasked() {
    let run = "run = { secret = \"cmd:read --password=hunter2\" }";
    let other = "other = { secret = \"cmd:pass show shop\" }";
    let person = Person::with(&format!("[variables]\n{run}\n{other}\n"));
    assert_eq!(person.secrets_to_copy(), to_copy(&[], &["run"]));
    let left = person.left();
    assert!(!left.contains(SECRET), "{left}");
    assert!(
        left.contains(&format!("run = {OWN}")) && left.contains(other),
        "{left}"
    );
    let id = person.duplicate("Copied", SecretsInCopy::Copied).unwrap();
    assert!(person.text(&id).contains(run));
    assert!(person.programs.0.lock().unwrap().is_empty());
}

/// Two would take the same name, and the one that does not get it would forget the secrets of the
/// other.
#[test]
fn copies_made_at_once_have_each_its_secrets() {
    const AT_ONCE: usize = 4;
    for _ in 0..20 {
        let person = Person::with(&format!("[variables]\na = {OWN}\nb = {OWN}\n"));
        for name in ["a", "b"] {
            person.keep(&format!("~/environment/e/{name}/value"));
        }
        let start = std::sync::Barrier::new(AT_ONCE);
        let copy = || {
            start.wait();
            person.duplicate("Copy", SecretsInCopy::Copied).unwrap()
        };
        let made: BTreeSet<String> = std::thread::scope(|scope| {
            let copies: Vec<_> = (0..AT_ONCE).map(|_| scope.spawn(copy)).collect();
            copies.into_iter().map(|one| one.join().unwrap()).collect()
        });
        assert_eq!(made.len(), AT_ONCE);
        let kept = person.keychain.all();
        for id in made {
            for name in ["a", "b"] {
                let entry = format!("~/environment/{id}/{name}/value");
                assert!(kept.contains_key(&entry), "{entry}");
            }
        }
    }
}

/// Without its secrets too: whether something is kept already for one of its name is not known.
#[test]
fn one_with_secrets_is_not_copied_while_the_keychain_does_not_answer() {
    let mut person = Person::with(&format!("[variables]\ntoken = {OWN}\n"));
    person.environment("plain", "[variables]\nbase = \"https://a.test\"\n");
    let locked = Locked::default();
    let folder = person.folder();
    let told = folder.secrets_to_copy("e", &locked);
    assert!(matches!(told, Err(ChangeError::KeychainDidNotAnswer(_))));
    for secrets in [SecretsInCopy::Left, SecretsInCopy::Copied] {
        let told = folder.duplicate("e", "Copy", secrets, &locked, &Client::new());
        assert!(
            matches!(told, Err(ChangeError::KeychainDidNotAnswer(_))),
            "{told:?}"
        );
        assert!(!person.file("copy").exists());
    }
    // One that has none has nothing to do with it.
    let plain = folder.duplicate(
        "plain",
        "Plain two",
        SecretsInCopy::Left,
        &locked,
        &Client::new(),
    );
    assert_eq!(plain.unwrap(), "plain-two");
    // Nor does one that is there keep it from being tried again.
    person.keychain = Arc::default();
    person.duplicate("Copy", SecretsInCopy::Left).unwrap();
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
        folder.duplicate(
            "e",
            "Copy",
            SecretsInCopy::Copied,
            &keychain,
            &Client::new(),
        )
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
        let told = folder.duplicate(id, "Copy", SecretsInCopy::Copied, keychain, &Client::new());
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
    let secrets = || folder.secrets_to_copy("e", keychain).unwrap();
    assert_eq!(secrets(), to_copy(&[], &[]));
    let root = person.dir.path().join("one").canonicalize().unwrap();
    let entry = |id: &str| format!("repo:{}//environment/{id}/token/value", root.display());
    person.keep(&entry("e"));
    assert_eq!(secrets(), to_copy(&["token"], &[]));
    let id = folder
        .duplicate("e", "Copy", SecretsInCopy::Copied, keychain, &Client::new())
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
    let told = folder.duplicate("e", "Copy", SecretsInCopy::Copied, keychain, &Client::new());
    assert!(
        matches!(told, Err(ChangeError::File(SaveError::Link { .. }))),
        "{told:?}"
    );
    assert!(folder.secrets_to_copy("e", keychain).is_err());
    assert!(column(&folder, "e", &person.sources()).is_none());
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
    let told = folder.duplicate(
        "linked",
        "Copy",
        SecretsInCopy::Copied,
        keychain,
        &Client::new(),
    );
    assert!(
        matches!(told, Err(ChangeError::File(SaveError::Link { .. }))),
        "{told:?}"
    );
    assert!(column(&folder, "linked", &person.sources()).is_none());
    assert!(!place.join("copy.toml").exists());
}

/// What a command says of itself does not always have a `=`.
#[test]
fn a_secret_that_an_option_of_a_command_says_is_not_copied_unasked() {
    for (command, has_one) in [
        ("read --password hunter2", true),
        ("read --password 'hunter2'", true),
        ("read --password  hunter2", true),
        ("read -password hunter2", true),
        ("read --api-key hunter2", true),
        ("mysql -phunter2 -e x", true),
        ("sshpass -p hunter2 x", true),
        ("curl -u ana:hunter2 https://a.test", true),
        ("curl -u 'ana b:hunter2' https://a.test", true),
        ("curl -uana:hunter2 https://a.test", true),
        ("curl --user ana:hunter2 https://a.test", true),
        ("curl --user=ana:hunter2 https://a.test", true),
        ("read --password $PASSWORD", false),
        ("read --password %PASSWORD%", false),
        ("read --password-file C:/hunter2", false),
        ("read --password-stdin hunter2", false),
        ("read --password --quiet", false),
        ("mysql -p", false),
        ("mysql -p$PASSWORD", false),
        ("curl -u ana https://a.test", false),
        ("curl -u ana:$PASSWORD https://a.test", false),
        ("curl -u \"ana:$PASSWORD\" https://a.test", false),
        ("pass show shop", false),
    ] {
        let command = command.replace('"', "\\\"");
        let run = format!("run = {{ secret = \"cmd:{command}\" }}");
        let person = Person::with(&format!("[variables]\n{run}\n"));
        let written: &[&str] = if has_one { &["run"] } else { &[] };
        assert_eq!(person.secrets_to_copy(), to_copy(&[], written), "{command}");
        let left = person.left();
        assert_eq!(left.contains(&run), !has_one, "{command}: {left}");
    }
}

/// Another variable can say the same, with a name that tells nothing.
#[test]
fn a_secret_that_another_variable_says_is_not_copied_unasked() {
    let own = format!("token = {OWN}");
    for (secret, line) in [
        (own.as_str(), "note = \"hunter2\""),
        (&own, "note = \"Ana has hunter2 since May\""),
        (&own, "note = { secret = \"cmd:read hunter2\" }"),
        ("password = \"hunter2\"", "note = \"hunter2\""),
        (
            "site = \"https://ana:hunter2@a.test\"",
            "note = \"hunter2\"",
        ),
    ] {
        let person = Person::with(&format!("[variables]\n{secret}\n{line}\n"));
        person.keep("~/environment/e/token/value");
        assert!(person.secrets_to_copy().written.contains(&"note".into()));
        let left = person.left();
        assert!(!left.contains(SECRET), "{line}\n{left}");
        assert!(left.contains(&format!("note = {OWN}")), "{line}\n{left}");
    }
    // One of a few letters is in many texts, and says nothing of them.
    let person =
        Person::with("[variables]\npin = \"1\"\npassword = \"a\"\nbase = \"https://a.test\"\n");
    assert!(!person.secrets_to_copy().written.contains(&"base".into()));
}

#[test]
fn a_comment_in_several_lines_takes_no_secret_that_is_left() {
    for comment in [
        "# It is hun\n# ter2 since May",
        "# hunter\n# 2",
        "# The password:\n# x9y8z7",
    ] {
        let person = Person::with(&format!("[variables]\n{comment}\ntoken = {OWN}\n"));
        person.keep("~/environment/e/token/value");
        let left = person.left();
        assert!(!left.contains('#'), "{comment}\n{left}");
    }
}

/// A keychain that is asking the person.
struct Asking {
    asked: std::sync::Barrier,
    answered: std::sync::Barrier,
}

impl Keychain for Asking {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        self.asked.wait();
        self.answered.wait();
        Err(KeychainError::Unavailable)
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        Err(KeychainError::Unavailable)
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Err(KeychainError::Unavailable)
    }
}

#[test]
fn a_copy_with_no_secret_does_not_wait_for_the_keychain_of_another() {
    let person = Person::with(&format!("[variables]\ntoken = {OWN}\n"));
    person.environment("plain", "[variables]\nbase = \"https://a.test\"\n");
    let two = || std::sync::Barrier::new(2);
    let keychain = Asking {
        asked: two(),
        answered: two(),
    };
    let copy = |id: &str| {
        let secrets = SecretsInCopy::Left;
        person
            .folder()
            .duplicate(id, "Copy", secrets, &keychain, &Client::new())
    };
    std::thread::scope(|scope| {
        let stopped = scope.spawn(|| copy("e"));
        keychain.asked.wait();
        let (done, wait) = std::sync::mpsc::channel();
        scope.spawn(move || done.send(copy("plain")));
        let made = wait.recv_timeout(std::time::Duration::from_secs(20));
        keychain.answered.wait();
        assert!(stopped.join().unwrap().is_err());
        assert_eq!(made.expect("it waited").unwrap(), "copy");
    });
}
