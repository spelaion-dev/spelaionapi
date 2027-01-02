//! A request sent in an environment, from its files to what goes out; and what tries to get
//! around what an environment says.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::secret_programs::{ProgramFailure, Programs};
use spelaion_files::secret_reading::SecretSources;

use super::*;
use crate::collections::{
    Auth, Body, CollectionsFolder, Content, GraphQl, GraphQlDocument, Part, Row,
};
use crate::problem::ProblemReason;
use crate::proxy::PersonsProxy;
use crate::send::{Draft, DraftProblem, Outgoing};
use crate::trust::TrustedFolders;

mod duplicating;
mod links;
mod made_up;
mod preview;
mod profiles;
mod side_by_side;

/// The secret of every test: it is in no error and in no `Debug`.
const SECRET: &str = "hunter2";

#[derive(Default)]
struct Memory {
    entries: Mutex<BTreeMap<String, String>>,
    /// Accepts what is written, and drops it.
    forgets: bool,
    /// As Windows' does.
    ignores_case: bool,
    /// How many more changes it takes before it is locked.
    takes: Mutex<Option<usize>>,
    /// The entry that it changes no more.
    refuses: Mutex<Option<String>>,
    /// As where no Secret Service is running.
    is_missing: AtomicBool,
}

impl Memory {
    fn names(&self) -> Vec<String> {
        self.entries.lock().unwrap().keys().cloned().collect()
    }

    fn named(&self, entry: &str) -> String {
        if self.ignores_case {
            entry.to_lowercase()
        } else {
            entry.to_owned()
        }
    }

    fn is_there(&self) -> Result<(), KeychainError> {
        match self.available() {
            true => Ok(()),
            false => Err(KeychainError::Unavailable),
        }
    }

    fn change(&self, entry: &str) -> Result<(), KeychainError> {
        self.is_there()?;
        if self.refuses.lock().unwrap().as_deref() == Some(entry) {
            return Err(KeychainError::Failed {
                entry: entry.to_owned(),
                message: "refused".into(),
            });
        }
        match self.takes.lock().unwrap().as_mut() {
            Some(0) => Err(KeychainError::Failed {
                entry: entry.to_owned(),
                message: "locked".into(),
            }),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn all(&self) -> BTreeMap<String, String> {
        self.entries.lock().unwrap().clone()
    }
}

impl Keychain for Memory {
    fn available(&self) -> bool {
        !self.is_missing.load(Ordering::SeqCst)
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        self.is_there()?;
        let entry = self.named(entry);
        Ok(self.entries.lock().unwrap().get(&entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.change(entry)?;
        if !self.forgets {
            let secret = secret.expose().to_owned();
            self.entries
                .lock()
                .unwrap()
                .insert(self.named(entry), secret);
        }
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.change(entry)?;
        self.entries.lock().unwrap().remove(&self.named(entry));
        Ok(())
    }
}

/// A keychain that is locked, and how many times it was asked.
#[derive(Default)]
struct Locked {
    asked: Mutex<usize>,
}

impl Locked {
    fn told(entry: &str) -> KeychainError {
        KeychainError::Failed {
            entry: entry.to_owned(),
            message: "locked".into(),
        }
    }
}

impl Keychain for Locked {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        *self.asked.lock().unwrap() += 1;
        Err(Self::told(entry))
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        unreachable!("nothing is written")
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        unreachable!("nothing is deleted")
    }
}

/// What the environment `id` of `folder` has beside others.
fn column(folder: &EnvironmentsFolder, id: &str, sources: &SecretSources) -> Option<Column> {
    folder.column(id, sources, &UntilItFails::new(sources.keychain.as_ref()))
}

/// Says what it was asked to run.
#[derive(Default)]
struct Ran(Mutex<Vec<String>>);

impl Programs for Ran {
    fn run(&self, program: &str, _: &[&str]) -> Result<Secret, ProgramFailure> {
        self.run_shell(program)
    }
    fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
        self.0.lock().unwrap().push(command.to_owned());
        Ok(Secret::new(SECRET))
    }
}

struct Person {
    dir: tempfile::TempDir,
    keychain: Arc<Memory>,
    programs: Arc<Ran>,
}

impl Person {
    fn new() -> Self {
        Self {
            dir: crate::real_folder::real_folder(),
            keychain: Arc::default(),
            programs: Arc::default(),
        }
    }

    /// With the environment `e`.
    fn with(text: &str) -> Self {
        let person = Self::new();
        person.environment("e", text);
        person
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.dir.path().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn environment(&self, id: &str, text: &str) {
        self.write(&format!("personal/environments/{id}.toml"), text);
    }

    fn keep(&self, entry: &str) {
        self.keychain.set(entry, &Secret::new(SECRET)).unwrap();
    }

    fn folder(&self) -> EnvironmentsFolder {
        EnvironmentsFolder::personal(&self.personal())
    }

    fn sources(&self) -> SecretSources {
        SecretSources {
            keychain: self.keychain.clone(),
            programs: self.programs.clone(),
            environment: Arc::new(|name| (name == "SET").then(|| SECRET.to_owned())),
        }
    }

    fn unsent(&self, draft: Draft) -> Unsent {
        Unsent {
            draft,
            given: None,
            environment: Some(self.folder().open("e").unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        }
    }

    fn prepare(&self, draft: Draft) -> Result<Step, NotSent> {
        self.unsent(draft).prepare(&self.sources())
    }

    fn sent(&self, draft: Draft) -> Ready {
        ready(self.prepare(draft).unwrap())
    }

    fn refused(&self, draft: Draft) -> NotSent {
        let error = self.prepare(draft).map(|_| ()).unwrap_err();
        assert!(!format!("{error} {error:?}").contains(SECRET), "{error:?}");
        error
    }

    /// What seeing it says is the same, but for a document in a file: that one is not opened then.
    fn asks(&self, draft: Draft) -> Option<Why> {
        let is_in_file = matches!(
            &draft.body,
            Some(Body::Graphql(GraphQl {
                document: GraphQlDocument::File { .. },
                ..
            }))
        );
        let seen = self.unsent(draft.clone());
        let seen = seen.preview(&crate::send::Client::new(), &self.sources());
        let seen = seen.unwrap().asks;
        let asked = match self.prepare(draft).unwrap() {
            Step::Ask(question) => Some((question.why(), question.to())),
            Step::Ready(_) => None,
            Step::AskSecrets(asked) => panic!("{asked:?}"),
        };
        let told = asked.clone().map(|(why, to)| AsksFirst::Always { why, to });
        if is_in_file {
            // It never says that nothing is asked when something is.
            assert!(seen.is_some() || told.is_none());
        } else {
            assert_eq!(seen, told);
        }
        asked.map(|(why, _)| why)
    }
}

fn ready(step: Step) -> Ready {
    match step {
        Step::Ready(ready) => *ready,
        other => panic!("{other:?}"),
    }
}

fn get(address: &str) -> Draft {
    Draft {
        method: "GET".into(),
        address: address.into(),
        ..Draft::default()
    }
}

fn with_header(address: &str, name: &str, value: &str) -> Draft {
    Draft {
        headers: vec![Row::new(name, value)],
        ..get(address)
    }
}

fn target(ready: &Ready) -> String {
    let query: Vec<_> = ready.outgoing().sent_query().collect();
    let whole = ready.outgoing().whole().unwrap();
    assert!(query.len() <= 9, "{query:?}");
    whole.to_string()
}

fn header(ready: &Ready, name: &str) -> Option<String> {
    let mut all = ready.outgoing().sent_headers();
    all.find(|(own, _)| own == name).map(|(_, value)| value)
}

fn variable(name: &str) -> NotSent {
    NotSent::Draft(DraftProblem::Variable { name: name.into() })
}

#[test]
fn a_variable_is_replaced_and_written_as_its_place_asks() {
    let person = Person::with(
        r#"[variables]
        base = "https://api.test/v1/"
        id = "a/b?c"
        q = "1&2 =ñ"
        json = "\"x\""
        again = "{{id}} {id} $"
        "#,
    );
    for (address, sent) in [
        ("{{base}}/orders", "https://api.test/v1/orders"),
        ("{{base}}orders", "https://api.test/v1/orders"),
        ("{{base}}/{{id}}", "https://api.test/v1/a%2Fb%3Fc"),
        (
            "{{base}}/x?q={{q}}&r=1",
            "https://api.test/v1/x?q=1%262%20%3D%C3%B1&r=1",
        ),
        // What a variable is worth is never read again.
        (
            "{{base}}/{{again}}",
            "https://api.test/v1/%7B%7Bid%7D%7D%20%7Bid%7D%20%24",
        ),
    ] {
        assert_eq!(target(&person.sent(get(address))), sent, "{address}");
    }
    let mut draft = with_header("{{base}}/{one}", "X-Id", "<{{id}}>");
    draft.method = "POST".into();
    draft.path = BTreeMap::from([("one".into(), "{{id}}".into())]);
    let text = "{\"a\": {{json}}, \"b\": \"{{again}}\"}".to_owned();
    let variables = true;
    draft.body = Some(Body::Json(Content::Text { text, variables }));
    let sent = person.sent(draft.clone());
    assert_eq!(target(&sent), "https://api.test/v1/a%2Fb%3Fc");
    assert_eq!(header(&sent, "x-id").unwrap(), "<a/b?c>");
    assert_eq!(
        sent.outgoing().body_text(),
        "{\"a\": \"x\", \"b\": \"{{id}} {id} $\"}"
    );
    draft.body = Some(Body::Form {
        fields: vec![Row::new("f", "{{q}}")],
    });
    assert_eq!(
        person.sent(draft).outgoing().body_text(),
        "f=1%262+%3D%C3%B1"
    );
}

#[test]
fn a_variable_with_no_value_stops_the_send_and_is_named() {
    let person = Person::with("[variables]\nempty = \"\"\ndots = \"..\"\nline = \"a\\nb\"");
    for draft in [
        get("https://{{gone}}/"),
        get("https://a.test/{{gone}}"),
        get("https://a.test/?a={{gone}}"),
        with_header("https://a.test", "X-A", "{{gone}}"),
    ] {
        assert_eq!(person.refused(draft), variable("gone"));
    }
    // `/orders/` would be every one of them.
    let every = get("https://a.test/orders/{{empty}}");
    assert_eq!(person.refused(every), variable("empty"));
    person.sent(get("https://a.test/?a={{empty}}"));
    for draft in [
        get("https://a.test/{{ gone }}"),
        get("https://a.test/{{gone"),
    ] {
        assert_eq!(person.refused(draft), DraftProblem::Mistyped.into());
    }
    let up = person.refused(get("https://a.test/x/{{dots}}"));
    assert!(matches!(up, NotSent::Draft(DraftProblem::Path(_))), "{up}");
    // Another header cannot be put in the value of one.
    let line = person.refused(with_header("https://a.test", "X-A", "{{line}}"));
    assert!(matches!(line, NotSent::Draft(DraftProblem::Outgoing(_))));
    let name = person.refused(with_header("https://a.test", "{{empty}}", "x"));
    assert!(matches!(name, NotSent::Draft(DraftProblem::Outgoing(_))));
    // The method never is one, whatever it is worth.
    let mut method = get("https://a.test");
    method.method = "{{empty}}".into();
    person.refused(method);
}

#[test]
fn each_secret_is_read_where_its_reference_says() {
    let person = Person::with(
        r#"[variables]
        own = { secret = "keychain" }
        named = { secret = "keychain:shared" }
        set = { secret = "env:SET" }
        command = { secret = "cmd:pass show x" }
        "#,
    );
    person.keep("~/environment/e/own/value");
    person.keep("shared");
    for name in ["own", "named", "set", "command"] {
        let draft = with_header("https://a.test", "X-A", &format!("{{{{{name}}}}}"));
        let sent = person.sent(draft);
        assert_eq!(header(&sent, "x-a").as_deref(), Some(SECRET), "{name}");
        assert!(!format!("{sent:?}").contains(SECRET));
    }
    assert_eq!(*person.programs.0.lock().unwrap(), ["pass show x"]);
    // What a request does not use is not read, nor is anything when it cannot be sent.
    person.sent(get("https://a.test"));
    person.refused(with_header("https://a.test", "X-A", "{{command}}{{gone}}"));
    assert_eq!(person.programs.0.lock().unwrap().len(), 1);
}

#[test]
fn one_environment_never_reads_the_secret_of_another() {
    let person = Person::with("[variables]\ntoken = { secret = \"keychain\" }");
    person.keep("~/environment/prod/token/value");
    let step = person.prepare(with_header("https://a.test", "X-A", "{{token}}"));
    let Step::AskSecrets(asked) = step.unwrap() else {
        panic!("it had one");
    };
    assert_eq!(asked.asked()[0].name, "token");
    // Nor does its file name it.
    for text in ["~/environment/prod/token/value", "repo:/a//b"] {
        let text = format!("[variables]\na = {{ secret = \"keychain:{text}\" }}");
        person.environment("e", &text);
        assert!(person.folder().open("e").is_err(), "{text}");
    }
}

#[test]
fn what_the_person_types_is_for_that_send_unless_they_keep_it() {
    let text = "[variables]\nonce = { secret = \"prompt\" }\nkept = { secret = \"keychain\" }";
    let person = Person::with(text);
    let draft = || with_header("https://a.test", "X-A", "{{once}}{{kept}}");
    let asked = |person: &Person| match person.prepare(draft()).unwrap() {
        Step::AskSecrets(asked) => asked,
        other => panic!("{other:?}"),
    };
    let typed = |keep| {
        ["once", "kept", "not asked"].map(|name| TypedSecret {
            name: name.into(),
            secret: Secret::new(SECRET),
            keep,
        })
    };
    let first = asked(&person);
    let can: Vec<_> = first.asked().iter().map(AskedSecret::can_be_kept).collect();
    assert_eq!(can, [false, true]);
    let sent = ready(first.typed(typed(false).into(), &person.sources()).unwrap());
    let both = format!("{SECRET}{SECRET}");
    assert_eq!(header(&sent, "x-a"), Some(both));
    assert!(person.keychain.names().is_empty());

    let step = asked(&person).typed(typed(true).into(), &person.sources());
    ready(step.unwrap());
    assert_eq!(person.keychain.names(), ["~/environment/e/kept/value"]);
    assert_eq!(asked(&person).asked().len(), 1, "only the other");

    // A keychain that does not keep it is told, and nothing is sent.
    let broken = Person {
        keychain: Arc::new(Memory {
            forgets: true,
            ..Memory::default()
        }),
        ..Person::with(text)
    };
    let told = asked(&broken).typed(typed(true).into(), &broken.sources());
    assert!(matches!(told, Err(NotSent::NotKept { name, .. }) if name == "kept"));

    // The environment is another one by now.
    let late = asked(&person);
    person.environment("e", &format!("hosts = [\"b.test\"]\n{text}"));
    let told = late.typed(typed(false).into(), &person.sources());
    assert!(matches!(told, Err(NotSent::EnvironmentChanged)));
}

#[test]
fn a_secret_goes_to_the_hosts_of_its_environment_alone() {
    let person = Person::with(
        r#"hosts = ["api.test:443", "*.eu.test"]
        [variables]
        token = { secret = "env:SET" }
        elsewhere = "https://evil.example"
        "#,
    );
    let with = |address: &str| with_header(address, "X-A", "{{token}}");
    for address in ["https://api.test/x", "https://a.eu.test:1/"] {
        person.sent(with(address));
    }
    let stopped = |draft: Draft| {
        let error = person.refused(draft);
        assert!(matches!(error, NotSent::SecretElsewhere { .. }), "{error}");
    };
    for address in [
        "https://evil.example/",
        "https://api.test.evil.example/",
        "http://api.test/",
        "https://eu.test/",
        "https://evil.example/?https://api.test",
        "{{elsewhere}}/api.test",
    ] {
        stopped(with(address));
    }
    // Wherever it is.
    stopped(get("https://evil.example/{{token}}"));
    stopped(get("https://evil.example/?a={{token}}"));
    let mut in_path = get("https://evil.example/{a}");
    in_path.path = BTreeMap::from([("a".into(), "{{token}}".into())]);
    stopped(in_path);
    let mut in_body = get("https://evil.example/");
    in_body.body = Some(Body::Text(Content::Text {
        text: "{{token}}".into(),
        variables: true,
    }));
    stopped(in_body);
    // Nor to another of the servers that are there.
    let mut other = with("https://api.test/");
    other.headers.push(Row::new("host", "evil.example"));
    stopped(other);
    // With no secret it goes anywhere.
    person.sent(get("https://evil.example/"));

    person.environment(
        "e",
        "hosts = []\n[variables]\ntoken = { secret = \"env:SET\" }",
    );
    let nowhere = person.refused(with("https://api.test/"));
    assert!(matches!(nowhere, NotSent::SecretElsewhere { .. }));
}

#[test]
fn the_hosts_can_be_each_persons_own() {
    let text = "hosts = [\"${user.host}\"]\n[variables]\ntoken = { secret = \"env:SET\" }";
    let person = Person::with(text);
    let draft = || with_header("https://api.test/", "X-A", "{{token}}");
    assert!(matches!(person.refused(draft()), NotSent::NotHost { .. }));
    person.write("personal/user.toml", "[vars]\nhost = \"api.test\"");
    person.sent(draft());
    person.write("personal/user.toml", "[vars]\nhost = \"*\"");
    assert!(matches!(person.refused(draft()), NotSent::NotHost { .. }));
}

#[test]
fn a_secret_is_not_put_where_it_would_be_told() {
    let person = Person::with("[variables]\ntoken = { secret = \"env:SET\" }");
    for address in ["https://{{token}}/", "https://{{token}}.a.test/"] {
        let error = person.refused(get(address));
        assert!(matches!(error, NotSent::SecretInHost { .. }), "{error}");
    }
    // By where it is: a part of one is told too, and it is not even asked for.
    let slash = "[variables]\nkey = { secret = \"keychain\" }\nasked = { secret = \"prompt\" }\n\
        scheme = \"https:/\"\nhalf = \"https:\"\nbase = \"https://a.test\"";
    let other = Person::with(slash);
    let entry = "~/environment/e/key/value";
    for worth in ["abcd/efgh", "abcd?e", "abcd#e", "local"] {
        other.keychain.set(entry, &Secret::new(worth)).unwrap();
        for address in [
            "https://{{key}}/x",
            "https://{{asked}}/x",
            "https://a.test{{key}}/x",
            "https://a.test:{{key}}/x",
            "{{key}}/x",
            "{{key}}://a.test/x",
            "{{base}}{{key}}/x",
            "https:/{{key}}/x",
            "https:{{key}}/x",
            "https:\\\\{{key}}/x",
            "https:\t//{{key}}/x",
            "https:///{{key}}/x",
            "{{scheme}}/{{key}}/x",
            "{{half}}/{{key}}/x",
        ] {
            let error = other.refused(get(address));
            assert!(
                matches!(error, NotSent::SecretInHost { .. }),
                "{address}: {error}"
            );
        }
    }
    let mut in_braces = get("https:/{a}/x");
    in_braces.path = BTreeMap::from([("a".into(), "{{key}}".into())]);
    other.prepare(in_braces).map(|_| ()).unwrap_err();
    // In its place it can be a part of the host's name.
    for (host, worth) in [("localhost", "local"), ("api.test", "test")] {
        other.keychain.set(entry, &Secret::new(worth)).unwrap();
        for after in ["x?key={{key}}", "{{key}}", "{{key}}?a=1"] {
            other.sent(get(&format!("https://{host}/{after}")));
        }
        other.sent(get("{{base}}/{{key}}"));
    }
    let part = Part {
        name: "a".into(),
        value: None,
        file: Some("/{{token}}".into()),
        content_type: None,
        enabled: true,
        description: None,
    };
    for body in [
        Body::File {
            file: "/{{token}}".into(),
        },
        Body::Multipart { parts: vec![part] },
    ] {
        let mut draft = get("https://a.test");
        draft.body = Some(body);
        let error = person.refused(draft);
        assert!(matches!(error, NotSent::SecretInFileName { .. }), "{error}");
    }
}

#[test]
fn an_inherited_secret_stays_with_its_folder_through_variables() {
    let person = Person::with(
        r#"[variables]
        base = "https://api.test/v1"
        same = "https://api.test"
        other = "https://other.test"
        token = { secret = "env:SET" }
        "#,
    );
    let try_with = |base: &str, address: &str| {
        let row = "{ name = \"X-Plain\", value = \"{{token}}\" }";
        let text = format!("base_url = \"{base}\"\nheaders = [{row}]");
        person.write("personal/apis/c/_folder.toml", &text);
        let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
        let mut unsent = person.unsent(get(address));
        unsent.given = Some(files.given_in("c").unwrap());
        unsent.prepare(&person.sources()).map(ready)
    };
    for address in ["/x", "{{same}}/x", "https://api.test/x"] {
        let sent = try_with("{{base}}", address).map(|_| ());
        assert_eq!(sent, Ok(()), "{address}");
    }
    for (base, address) in [
        ("{{base}}", "{{other}}/x"),
        ("{{base}}", "https://other.test/x"),
        // Where it may go is not known.
        ("{{gone}}", "https://other.test/x"),
    ] {
        let told = try_with(base, address).unwrap_err();
        let NotSent::Draft(DraftProblem::CredentialElsewhere { name, .. }) = told else {
            panic!("{told:?}");
        };
        assert_eq!(name, "X-Plain");
    }
}

/// By the value alone: neither the header nor the variable say it, and there is no variable.
#[test]
fn an_inherited_secret_inside_a_plain_value_stays_with_its_folder() {
    let person = Person::with("");
    for (value, is_secret) in [
        ("https://hooks.test/?token=hunter2", true),
        ("https://ana:hunter2@hooks.test/", true),
        ("https://hooks.test/?page=2", false),
    ] {
        let row = format!("{{ name = \"X-Plain\", value = \"{value}\" }}");
        let text = format!("base_url = \"https://api.test\"\nheaders = [{row}]");
        person.write("personal/apis/c/_folder.toml", &text);
        let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
        let try_to = |address: &str| {
            let mut unsent = person.unsent(get(address));
            unsent.given = Some(files.given_in("c").unwrap());
            unsent.prepare(&person.sources()).map(|_| ())
        };
        assert_eq!(try_to("/x"), Ok(()), "{value}");
        let told = try_to("https://other.test/x");
        let is_stopped = matches!(
            told,
            Err(NotSent::Draft(DraftProblem::CredentialElsewhere { .. }))
        );
        assert_eq!(is_stopped, is_secret, "{value}: {told:?}");
    }
}

#[test]
fn a_tunnel_is_never_left_out() {
    let person = Person::with("tunnel = \"bastion\"");
    let refused = person.refused(get("https://a.test"));
    let NotSent::Tunnel { name, problem } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!((&*name, *problem), ("bastion", TunnelProblem::NotThere));
}

const GUARDED: &str = "env = \"prod\"\n[variables]\nd = \"DELETE\"\ng = \"GET\"";

#[test]
fn a_guarded_environment_asks_before_what_is_not_a_read() {
    let person = Person::with(GUARDED);
    let of = |method: &str| Draft {
        method: method.into(),
        ..get("https://a.test")
    };
    for method in ["GET", "HEAD", "OPTIONS"] {
        assert_eq!(person.asks(of(method)), None, "{method}");
    }
    // Servers do not agree on what `get` is.
    for method in [
        "POST", "PUT", "PATCH", "DELETE", "TRACE", "PURGE", "get", "Get",
    ] {
        assert_eq!(person.asks(of(method)), Some(Why::Changes), "{method}");
    }
    person.environment("e", "env = \"dev\"");
    assert_eq!(person.asks(of("DELETE")), None);
    person.write(
        "personal/connection-types.toml",
        "[types.dev]\nconfirm_execution = true",
    );
    assert_eq!(person.asks(of("GET")), Some(Why::EverySend));
}

#[test]
fn a_read_that_says_it_is_something_else_is_asked_about() {
    let person = Person::with(GUARDED);
    for (name, value) in [
        ("X-HTTP-Method-Override", "DELETE"),
        ("x-http-method-override", " delete "),
        ("X_HTTP_METHOD_OVERRIDE", "PUT"),
        ("X-HTTP-Method", "MERGE"),
        ("X-Method-Override", "GET, DELETE"),
        ("X-HTTP-Method-Override", "{{d}}"),
    ] {
        let asked = person.asks(with_header("https://a.test", name, value));
        assert_eq!(asked, Some(Why::AnotherMethod), "{name}: {value}");
    }
    for address in [
        "https://a.test/?_method=DELETE",
        "https://a.test/?a=1&%5Fmethod=put",
        "https://a.test/?_METHOD={{d}}",
        "https://a.test/?.method=DELETE",
        "https://a.test/?%20[method%00a=DELETE",
        "https://a.test/?X-HTTP-Method-Override=PATCH",
    ] {
        let asked = person.asks(get(address));
        assert_eq!(asked, Some(Why::AnotherMethod), "{address}");
    }
    // In a body, as the app writes it and as a person does.
    let written = |kind: &str, text: &str| Draft {
        body: Some(Body::Text(Content::Text {
            text: text.into(),
            variables: true,
        })),
        ..with_header("https://a.test", "Content-Type", kind)
    };
    let (form, parts) = (
        "application/x-www-form-urlencoded",
        "multipart/form-data; boundary=x",
    );
    let bodies = |method: &str| {
        [
            Draft {
                body: Some(Body::Form {
                    fields: vec![Row::new("a", "b"), Row::new("_method", method)],
                }),
                ..get("https://a.test")
            },
            Draft {
                body: Some(Body::Multipart {
                    parts: vec![Part {
                        name: "_method".into(),
                        value: Some(method.into()),
                        file: None,
                        content_type: None,
                        enabled: true,
                        description: None,
                    }],
                }),
                ..get("https://a.test")
            },
            written(form, &format!("a=b&_method={method}")),
            written(
                parts,
                &format!(
                    "--x\r\nContent-Disposition: form-data; name=_method\r\n\r\n{method}\r\n--x--"
                ),
            ),
        ]
    };
    for method in ["DELETE", "{{d}}"] {
        for draft in bodies(method) {
            let body = draft.body.clone();
            let asked = person.asks(draft);
            assert_eq!(asked, Some(Why::AnotherMethod), "{body:?}");
        }
    }
    for draft in bodies("{{g}}") {
        let body = draft.body.clone();
        assert_eq!(person.asks(draft), None, "{body:?}");
    }
    // Each server reads the name in its way.
    for name in [
        "name*=UTF-8''_method",
        "name*=utf-8'en'%5Fmethod",
        "name*=\"UTF-8''_method\"",
        r#"name="\_method""#,
        r#"name="\_\m\e\t\h\o\d""#,
        "name=\"%5Fmethod\"",
        "name=%5fmethod",
        "name*0=\"_met\"; name*1=\"hod\"",
        "name=\".method\"",
        "name=\"_method\0a\"",
        "x=\"\"name=\"_method\"",
        "x=y\r\nContent-ID: _method",
    ] {
        let of = |method: &str| {
            format!("--x\r\nContent-Disposition: form-data; {name}\r\n\r\n{method}\r\n--x--")
        };
        let asked = person.asks(written(parts, &of("DELETE")));
        assert_eq!(asked, Some(Why::AnotherMethod), "{name}");
        // Of a body with a null byte it is not known what it has.
        let asked = name.contains('\0').then_some(Why::Mutation);
        assert_eq!(person.asks(written(parts, &of("GET"))), asked, "{name}");
    }
    let part = "--x\r\nContent-Disposition: form-data; name=_method\r\n\r\nDELETE\r\n--x--";
    let before = "--x\r\ncontent-disposition: form-data; name=\"a\"\r\n\r\nb\r\n";
    for text in [
        part.replace("\r\n", "\r"),
        part.replace("\r\n", "\n"),
        part.replace("; name", ";\r\n name"),
        format!("{before}{part}"),
        format!("{before}{part}").replace("\r\n", "\r"),
        format!("{before}{part}").replace("\r\n", "\n"),
    ] {
        let asked = person.asks(written(parts, &text));
        assert_eq!(asked, Some(Why::AnotherMethod), "{text:?}");
    }
    // What some take for the end of the headers does not hide the one that others take.
    let head = "--x\nContent-Disposition: form-data; name=\"_method\"";
    for (first, second) in [
        ("\r\r", "\n\n"),
        ("\n\n", "\r\r"),
        ("\r \r", "\n\n"),
        ("\n \n", "\n\n"),
    ] {
        let of = |a: &str, b: &str| format!("{head}{first}{a}{second}{b}\n--x--\n");
        for (a, b) in [("GET", "DELETE"), ("DELETE", "GET")] {
            let asked = person.asks(written(parts, &of(a, b)));
            assert_eq!(asked, Some(Why::AnotherMethod), "{:?}", of(a, b));
        }
        // Who ends its lines at `\n` has what is after a `\r` in the same one.
        let asks = (second == "\r\r").then_some(Why::AnotherMethod);
        assert_eq!(person.asks(written(parts, &of("GET", "GET"))), asks);
    }
    // A page that a field has is no field.
    let page = "--x\r\nContent-Disposition: form-data; name=page\r\n\r\n<form>\r\n<input name=\"_method\" value=\"x\">\r\n</form>\r\n\
                --x\r\nContent-Disposition: form-data; name=title\r\n\r\nHello\r\n--x--";
    let both = page.replace("name=title", "name=_method");
    for ends in ["\r\n", "\n"] {
        let [page, both] = [page, &both].map(|text| text.replace("\r\n", ends));
        assert_eq!(person.asks(written(parts, &page)), None, "{ends:?}");
        let asked = person.asks(written(parts, &both));
        assert_eq!(asked, Some(Why::AnotherMethod), "{ends:?}");
    }
    // One that is long is not read whole, and is never taken for what it starts with.
    for (spaces, end) in [
        (1, "DELETE"),
        (60, "DELETE"),
        (61, "x"),
        (70, "DELETE"),
        (5_000, "x"),
    ] {
        for read in ["GET", "HEAD", "OPTIONS"] {
            for method in [
                format!("{read}{}{end}", " ".repeat(spaces)),
                format!("{}{read}{end}", " ".repeat(spaces)),
                format!("{}{end}", "\t".repeat(spaces)),
            ] {
                for draft in bodies(&method) {
                    let asked = person.asks(draft);
                    assert_eq!(asked, Some(Why::AnotherMethod), "{method:?}");
                }
            }
        }
    }
    // From a folder too.
    let row = "{ name = \"X-HTTP-Method-Override\", value = \"{{d}}\" }";
    person.write(
        "personal/apis/c/_folder.toml",
        &format!("headers = [{row}]"),
    );
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let mut unsent = person.unsent(get("https://a.test"));
    unsent.given = Some(files.given_in("c").unwrap());
    let step = unsent.prepare(&person.sources()).unwrap();
    assert!(matches!(step, Step::Ask(_)));

    for (name, value) in [
        ("X-HTTP-Method-Override", "get"),
        ("X-HTTP-Method-Override", "{{g}}"),
        // What a browser asks, and changes nothing.
        ("Access-Control-Request-Method", "DELETE"),
    ] {
        let asked = person.asks(with_header("https://a.test", name, value));
        assert_eq!(asked, None, "{name}: {value}");
    }
}

fn asked(method: &str, document: GraphQlDocument) -> Draft {
    Draft {
        method: method.into(),
        body: Some(Body::Graphql(GraphQl {
            document,
            query_variables: None,
            operation: None,
            variables: true,
        })),
        ..get("https://a.test/graphql")
    }
}

#[test]
fn a_graphql_mutation_is_asked_about_by_any_method_and_wherever_it_is() {
    let person = Person::with(&format!(
        "{GUARDED}\nm = \"mutation\"\nq = \"query\"\nwhole = \"mutation {{ a }}\"\nstart = \"muta\""
    ));
    let query = |query: &str| GraphQlDocument::Query {
        query: query.into(),
    };
    for text in [
        "mutation { a }",
        "mutation A($b: Int) { a(b: $b) }",
        "# a query\nmutation{a}",
        "\u{feff},, mutation { a }",
        "query A { a } mutation B { b }",
        "fragment F on Mutation { a } mutation { ...F }",
        // What the variables are worth is what is sent.
        "{{m}} { a }",
        "{{whole}}",
        "{{start}}tion { a }",
    ] {
        for method in ["GET", "HEAD", "POST", "PUT"] {
            // One that has two needs to be told which one runs.
            let mut draft = asked(method, query(text));
            if let Some(Body::Graphql(says)) = &mut draft.body
                && text.contains("query A")
            {
                says.operation = Some("A".into());
            }
            assert_eq!(person.asks(draft), Some(Why::Mutation), "{method} {text}");
        }
    }
    // In a file, which has no variables.
    let file = person.dir.path().join("a.graphql");
    let named = || GraphQlDocument::File {
        file: file.to_str().unwrap().to_owned(),
    };
    std::fs::write(&file, "mutation { a }").unwrap();
    assert_eq!(person.asks(asked("GET", named())), Some(Why::Mutation));
    assert_eq!(person.asks(asked("POST", named())), Some(Why::Mutation));
    std::fs::write(&file, "query { a }").unwrap();
    assert_eq!(person.asks(asked("GET", named())), None);
    assert_eq!(person.asks(asked("POST", named())), Some(Why::Changes));

    // A query is asked about as any other request.
    for text in ["{ a }", "query mutation { a }", "{{q}} { mutation }"] {
        assert_eq!(person.asks(asked("GET", query(text))), None, "{text}");
        let by_post = person.asks(asked("POST", query(text)));
        assert_eq!(by_post, Some(Why::Changes), "{text}");
    }
    // Written by hand, with no body of this type.
    for address in [
        "https://a.test/?query=mutation{a}",
        "https://a.test/?query={{whole}}",
        "https://a.test/?a=1&%71uery=%6Dutation%7Ba%7D",
    ] {
        assert_eq!(person.asks(get(address)), Some(Why::Mutation), "{address}");
    }
    for text in [
        "{\"query\": \"{{whole}}\"}",
        "[{\"query\": \"{ a }\"}, {\"query\": \"{{m}} { a }\"}]",
    ] {
        let content = Content::Text {
            text: text.into(),
            variables: true,
        };
        let mut draft = get("https://a.test/");
        draft.body = Some(Body::Json(content));
        assert_eq!(person.asks(draft.clone()), Some(Why::Mutation), "{text}");
        draft.method = "POST".into();
        assert_eq!(person.asks(draft), Some(Why::Mutation), "{text}");
    }
    // Where nothing is asked about, neither is this.
    person.environment("e", "env = \"dev\"");
    assert_eq!(person.asks(asked("POST", query("mutation { a }"))), None);
}

/// As AppSync wants it.
#[test]
fn a_graphql_request_that_is_signed_for_aws_is_asked_about_as_any_other() {
    let person = Person::with(GUARDED);
    for (text, by_get, by_post) in [
        ("mutation { a }", Some(Why::Mutation), Some(Why::Mutation)),
        ("{ a }", None, Some(Why::Changes)),
    ] {
        for (method, why) in [("GET", by_get), ("POST", by_post)] {
            let query = text.to_owned();
            let signed = Draft {
                auth: Some(Auth::Aws {
                    access_key: "AKID".into(),
                    secret_key: "typed".into(),
                    session_token: None,
                    region: "eu-west-1".into(),
                    service: "appsync".into(),
                }),
                ..asked(method, GraphQlDocument::Query { query })
            };
            assert_eq!(person.asks(signed), why, "{method} {text}");
        }
    }
}

/// An answer can point to another request, on the same server.
#[test]
fn a_yes_to_a_mutation_is_for_no_other() {
    let asks = Asks {
        before_changes: true,
        before_every_send: false,
    };
    let sent = |method: &str, query: &str| {
        let address = format!("https://a.test/?query={query}");
        Outgoing::new(method, &address, &[], String::new()).unwrap()
    };
    let (one, other) = ("mutation{a}", "mutation{b}");
    for (from, to, is_covered) in [
        (sent("GET", one), sent("GET", one), true),
        (sent("GET", one), sent("GET", "{a}"), true),
        (sent("POST", one), sent("POST", one), true),
        (sent("GET", one), sent("GET", other), false),
        (sent("POST", one), sent("POST", other), false),
        (sent("POST", "{a}"), sent("POST", one), false),
        (sent("POST", one), sent("GET", other), false),
        (sent("POST", "{a}"), sent("GET", one), false),
        (sent("DELETE", ""), sent("GET", one), false),
    ] {
        assert_eq!(covers(asks, &from, &to), is_covered, "{from:?} {to:?}");
    }
}

#[test]
fn the_method_is_never_a_variable() {
    let person = Person::with(GUARDED);
    for method in ["{{d}}", "{{g}}", "GET{{d}}"] {
        let mut draft = get("https://a.test");
        draft.method = method.into();
        let told = person.refused(draft);
        assert!(matches!(told, NotSent::Draft(DraftProblem::Outgoing(_))));
    }
}

#[test]
fn a_yes_is_for_what_was_asked_and_for_nothing_else() {
    let person = Person::with(GUARDED);
    let ask = || {
        let mut draft = get("https://a.test/orders/7");
        draft.method = "DELETE".into();
        match person.prepare(draft).unwrap() {
            Step::Ask(question) => question,
            other => panic!("{other:?}"),
        }
    };
    let question = ask();
    assert_eq!(question.method(), "DELETE");
    assert_eq!(question.to(), "https://a.test");
    assert_eq!(question.environment().id, "e");
    let sent = question.yes().unwrap();
    assert_eq!(target(&sent), "https://a.test/orders/7");

    // The environment, its type or the whole of it changes while the question is open.
    let changes: [&dyn Fn(); 4] = [
        &|| person.environment("e", &GUARDED.replace("GET", "PUT")),
        &|| person.environment("e", ""),
        &|| {
            person.write(
                "personal/connection-types.toml",
                "[types.prod]\nname = \"P\"",
            )
        },
        &|| std::fs::remove_file(person.personal().join("environments/e.toml")).unwrap(),
    ];
    for (n, change) in changes.into_iter().enumerate() {
        person.environment("e", GUARDED);
        let question = ask();
        change();
        let told = question.yes().map(|_| ()).unwrap_err();
        assert_eq!(told, NotSent::EnvironmentChanged, "{n}");
    }
}

#[test]
fn a_file_of_types_that_does_not_load_guards_nothing_and_sends_nothing() {
    let person = Person::with("env = \"live\"");
    person.environment("plain", "");
    person.write(
        "personal/connection-types.toml",
        "[types.live]\nconfirm = 1",
    );
    let told = person.folder().open("e").unwrap_err();
    assert!(matches!(told, OpenError::DoesNotLoad(_)), "{told}");
    person.folder().open("plain").unwrap();
    assert_eq!(person.folder().load().problems.len(), 1);
}

/// A team's folder with the environment `e`, and the request's own.
fn in_a_team(person: &Person, team: &str, environment: &str) -> EnvironmentsFolder {
    person.write(
        &format!("{team}/.spelaion/environments/e.toml"),
        environment,
    );
    person.write(&format!("{team}/.spelaion/apis/c/_folder.toml"), "");
    let folder = person.dir.path().join(team).join(".spelaion");
    let trusted = TrustedFolders::new(&person.personal());
    trusted.trust(&trusted.review(&folder).unwrap()).unwrap();
    EnvironmentsFolder::team(&folder, &person.personal())
}

#[test]
fn a_teams_environment_starts_no_program_and_has_its_own_entries() {
    let person = Person::new();
    for secret in ["cmd:whoami", "op://a/b/c"] {
        let text = format!("[variables]\na = {{ secret = \"{secret}\" }}");
        let told = in_a_team(&person, "one", &text).open("e").unwrap_err();
        assert!(matches!(told, OpenError::DoesNotLoad(_)), "{secret}");
    }
    let text = "[variables]\nown = { secret = \"keychain\" }\nnamed = { secret = \"keychain:x\" }";
    let folder = in_a_team(&person, "one", text);
    // The person's own are never the team's.
    person.keep("~/environment/e/own/value");
    person.keep("x");
    let unsent = Unsent {
        draft: with_header("https://a.test", "X-A", "{{own}}{{named}}"),
        given: None,
        environment: Some(folder.open("e").unwrap()),
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: Some(TrustedFolders::new(&person.personal())),
    };
    let Step::AskSecrets(asked) = unsent.prepare(&person.sources()).unwrap() else {
        panic!("it read one of the person's");
    };
    assert_eq!(asked.asked().len(), 2);
    let root = person.dir.path().join("one").canonicalize().unwrap();
    let entries: Vec<_> = asked
        .asked()
        .iter()
        .filter_map(|a| a.entry.clone())
        .collect();
    let root = root.display();
    let expected = [
        format!("repo:{root}//environment/e/own/value"),
        format!("repo:{root}//x"),
    ];
    let sorted = |mut all: Vec<String>| {
        all.sort();
        all
    };
    assert_eq!(sorted(entries), sorted(expected.into()));
}

#[test]
fn a_teams_request_never_uses_the_environment_of_another() {
    let person = Person::with("");
    let one = in_a_team(&person, "one", "");
    let two = in_a_team(&person, "two", "");
    let given = |folder: &Path, of| {
        let files = CollectionsFolder::new(folder, of);
        Some(files.given_in("c").unwrap())
    };
    let team = |name: &str| person.dir.path().join(name).join(".spelaion");
    let send = |given, folder: &EnvironmentsFolder| {
        let unsent = Unsent {
            draft: get("https://a.test"),
            given,
            environment: Some(folder.open("e").unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: Some(TrustedFolders::new(&person.personal())),
        };
        unsent.prepare(&person.sources()).map(ready).map(|_| ())
    };
    use spelaion_files::FileOf::{Person as Own, Team};
    person.write("personal/apis/c/_folder.toml", "");
    assert_eq!(send(given(&team("one"), Team), &one), Ok(()));
    assert_eq!(send(given(&team("one"), Team), &person.folder()), Ok(()));
    assert_eq!(send(given(&person.personal(), Own), &two), Ok(()));
    let told = send(given(&team("one"), Team), &two);
    assert_eq!(told, Err(NotSent::AnotherTeams));
}

#[test]
fn what_a_variable_is_worth_is_shown_without_its_secrets() {
    let person = Person::with(
        r#"[variables]
        host = "${user.host}"
        id = "7"
        db = "${env:DB_PASSWORD}"
        mine = "a ${user.api_token}"
        place = "${env:PLACE}"
        password = "hunter2"
        token = { secret = "cmd:pass show hunter2" }
        site = "https://a.test/?token=hunter2"
        "#,
    );
    let mut draft = get("https://{{host}}/{{id}}?p={{password}}&g={{gone}}&s={{site}}");
    draft.headers = vec![Row::new("X-A", "{{token}}{{id}}{{db}}{{mine}}{{place}}")];
    person.write("personal/user.toml", "[vars]\napi_token = \"plain\"");
    let mut sources = person.sources();
    sources.environment = Arc::new(|_| Some("plain".to_owned()));
    let shown = person.unsent(draft).variables(&sources).unwrap();
    let reference = "cmd:pass show hunter2".to_owned();
    let expected = [
        ("host", Shown::Missing(vec!["${user.host}".into()])),
        ("id", Shown::Text("7".into())),
        ("password", Shown::Hidden),
        ("gone", Shown::None),
        ("site", Shown::Hidden),
        ("token", Shown::Secret { reference }),
        ("db", Shown::Hidden),
        ("mine", Shown::Hidden),
        ("place", Shown::Text("plain".into())),
    ];
    assert_eq!(shown, expected.map(|(name, shown)| (name.into(), shown)));
    assert!(person.programs.0.lock().unwrap().is_empty());
}

#[test]
fn a_file_that_is_wrong_says_where_and_repeats_no_value() {
    use EnvironmentProblem as Wrong;
    let person = Person::new();
    for (text, line, field) in [
        ("[variables]\na = 1", 3, "variables.a"),
        ("[variables]\na = { secret = 1 }", 3, "variables.a"),
        (
            "[variables]\na = { secret = \"keychain\", hunter2 = 1 }",
            3,
            "variables.a",
        ),
        (
            "[variables]\n\na = { secret = \"hunter2\" }",
            4,
            "variables.a",
        ),
        ("[variables]\na = \"${hunter2}\"", 3, "variables.a"),
        ("[variables]\n\"a b\" = \"\"", 3, "variables.a b"),
        ("[variables]\nKEY = \"\"\nkey = \"\"", 4, "variables.key"),
        ("hosts = [\"a\", \"https://hunter2\"]", 2, "hosts[2]"),
        ("tunnel = \"${hunter2}\"", 2, "tunnel"),
        (
            "[tls]\nauthorities = [\"a\", \" \"]",
            3,
            "tls.authorities[2]",
        ),
        ("[tls]\nclient_key = \"hunter2\"", 3, "tls.client_key"),
        (
            "[tls]\nclient_certificate = \"a\"\nclient_key = \"${hunter2}\"",
            4,
            "tls.client_key",
        ),
    ] {
        person.environment("e", text);
        let OpenError::DoesNotLoad(problem) = person.folder().open("e").unwrap_err() else {
            panic!("{text}");
        };
        assert_eq!(problem.line, Some(line), "{text}");
        assert!(!format!("{problem} {problem:?}").contains(SECRET), "{text}");
        let ProblemReason::Environment(wrong) = *problem.reason else {
            panic!("{text}");
        };
        assert_eq!(wrong.field, field);
        assert_ne!(wrong.problem, Wrong::ReservedFile);
    }
    for (text, reason) in [
        ("[tls]\ninsecure = true", "insecure"),
        ("schema = 2", "schema"),
    ] {
        person.environment("e", text);
        let told = person.folder().open("e").unwrap_err().to_string();
        assert!(told.contains(reason), "{told}");
    }
}

#[test]
fn saving_changes_only_its_lines_and_the_keychain_follows() {
    let person = Person::new();
    let folder = person.folder();
    let id = folder.create("My Shop").unwrap();
    assert_eq!(id, "my-shop");
    assert_eq!(folder.create("my shop").unwrap(), "my-shop-2");
    let file = person.personal().join("environments/my-shop.toml");
    let text = "# Ours\nschema_version = 1\nname = \"Shop\" # its name\n\n[variables]\n\
        # Where\nbase = \"https://a.test\"\ntoken = { secret = \"keychain\" }\n\
        other = { secret = \"keychain\" }\n";
    std::fs::write(&file, text).unwrap();
    for name in ["token", "other"] {
        person.keep(&format!("~/environment/my-shop/{name}/value"));
    }
    let save = |change: &dyn Fn(&mut Environment), typed: &[&str], renamed: &[(&str, &str)]| {
        let was = folder.open(&id).unwrap().says;
        let mut now = was.clone();
        change(&mut now);
        let typed = typed
            .iter()
            .map(|name| ((*name).into(), Secret::new("typed")));
        let renamed: Vec<_> = renamed
            .iter()
            .map(|(from, to)| Renamed {
                from: (*from).into(),
                to: (*to).into(),
            })
            .collect();
        let keychain = person.keychain.as_ref();
        folder.save(&id, &was, &now, &typed.collect(), &renamed, keychain)
    };
    let own = || {
        Value::Secret(SecretAt {
            secret: "keychain".into(),
        })
    };
    save(
        &|now| {
            now.env = Some("prod".into());
            now.variables.remove("token");
            now.variables.insert("key".into(), own());
            now.variables.insert("new".into(), own());
            now.variables
                .insert("other".into(), Value::Text("1".into()));
        },
        &["new", "not there"],
        &[("token", "key")],
    )
    .unwrap();
    let entries = person.keychain.entries.lock().unwrap().clone();
    let entry = |name: &str| format!("~/environment/my-shop/{name}/value");
    let expected = [(entry("key"), SECRET), (entry("new"), "typed")];
    assert_eq!(entries, expected.map(|(k, v)| (k, v.to_owned())).into());
    let now = std::fs::read_to_string(&file).unwrap();
    for line in [
        "# Ours\n",
        "name = \"Shop\" # its name\n",
        "# Where\nbase = ",
    ] {
        assert!(now.contains(line), "{now}");
    }
    assert!(now.contains("key = { secret = \"keychain\" }"), "{now}");
    assert!(now.contains("other = \"1\""), "{now}");
    assert!(!now.contains("typed"));

    // Somebody else changed it.
    let was = Environment::default();
    let keychain = person.keychain.as_ref();
    let told = folder.save(&id, &was, &was, &BTreeMap::new(), &[], keychain);
    assert!(matches!(told, Err(ChangeError::File(_))));

    folder.delete(&id, keychain).unwrap();
    assert!(!file.exists());
    assert!(person.keychain.names().is_empty());
}

#[test]
fn an_environment_that_does_not_load_is_beside_the_rest() {
    let person = Person::with("env = \"prod\"");
    person.environment("bad", "nonsense");
    person.environment("agents", "");
    let all = person.folder().load();
    let loads: Vec<_> = all
        .environments
        .iter()
        .map(|one| (one.id.as_str(), one.content.is_ok(), one.kind.is_some()))
        .collect();
    let expected = [
        ("agents", false, false),
        ("bad", false, false),
        ("e", true, true),
    ];
    assert_eq!(loads, expected);
    for id in ["../e", "gone", "", "environments/e"] {
        assert!(matches!(
            person.folder().open(id),
            Err(OpenError::NoEnvironment { .. })
        ));
    }
}

/// `variables`, each one in the keychain.
fn kept(variables: &[&str]) -> Environment {
    let own = || {
        Value::Secret(SecretAt {
            secret: "keychain".into(),
        })
    };
    Environment {
        variables: variables.iter().map(|v| ((*v).into(), own())).collect(),
        ..Environment::default()
    }
}

fn written(variables: &[&str]) -> String {
    let own = |name: &&str| format!("{name} = {{ secret = \"keychain\" }}\n");
    let all: String = variables.iter().map(own).collect();
    format!("[variables]\n{all}")
}

fn renamed(all: &[(&str, &str)]) -> Vec<Renamed> {
    let one = |(from, to): &(&str, &str)| Renamed {
        from: (*from).into(),
        to: (*to).into(),
    };
    all.iter().map(one).collect()
}

const E: &str = "~/environment/e";

#[test]
fn a_secret_follows_a_name_that_changes_only_its_case() {
    for ignores_case in [true, false] {
        let mut person = Person::with(&written(&["Token"]));
        person.keychain = Arc::new(Memory {
            ignores_case,
            ..Memory::default()
        });
        person.keep(&format!("{E}/Token/value"));
        let (was, now) = (person.folder().open("e").unwrap().says, kept(&["token"]));
        let names = renamed(&[("Token", "token")]);
        let keychain = person.keychain.as_ref();
        let typed = BTreeMap::new();
        person
            .folder()
            .save("e", &was, &now, &typed, &names, keychain)
            .unwrap();
        let expected = BTreeMap::from([(format!("{E}/token/value"), SECRET.to_owned())]);
        assert_eq!(keychain.all(), expected, "ignores case: {ignores_case}");
        // And two of them are never one secret.
        let both = kept(&["token", "TOKEN"]);
        let was = person.folder().open("e").unwrap().says;
        let told = person
            .folder()
            .save("e", &was, &both, &typed, &[], keychain);
        assert!(matches!(told, Err(ChangeError::File(_))));
        assert_eq!(keychain.all(), expected);
    }
}

#[test]
fn a_save_that_the_keychain_stops_changes_nothing_and_can_be_done_again() {
    let names = ["a", "b", "gone", "old"];
    // Two exchange their names, one has another, one is removed and one is typed.
    let changes = renamed(&[("a", "b"), ("b", "a"), ("old", "new")]);
    let now = kept(&["a", "b", "new", "typed"]);
    let typed = BTreeMap::from([("typed".to_owned(), Secret::new("t"))]);
    let entry = |name: &str| format!("{E}/{name}/value");
    let mut stopped = 0;
    for takes in 0.. {
        let person = Person::with(&written(&names));
        for name in names {
            let secret = Secret::new(name);
            person.keychain.set(&entry(name), &secret).unwrap();
        }
        let before = person.keychain.all();
        let was = person.folder().open("e").unwrap().says;
        let keychain = person.keychain.as_ref();
        let save = || {
            person
                .folder()
                .save("e", &was, &now, &typed, &changes, keychain)
        };
        *keychain.takes.lock().unwrap() = Some(takes);
        let told = save();
        *keychain.takes.lock().unwrap() = None;
        if told.is_err() {
            assert!(matches!(told, Err(ChangeError::SecretsNotKept(_))));
            assert_eq!(person.folder().open("e").unwrap().says, was);
            // Locked, it cannot be put back either: nothing that there was is lost.
            if takes == 0 {
                assert_eq!(keychain.all(), before);
            }
            stopped += 1;
        }
        if takes == 0 || told.is_ok() {
            if told.is_err() {
                save().unwrap();
            }
            let expected = [("a", "b"), ("b", "a"), ("new", "old"), ("typed", "t")];
            let expected = expected.map(|(name, secret)| (entry(name), secret.to_owned()));
            assert_eq!(keychain.all(), expected.into(), "{takes}");
        }
        if told.is_ok() {
            break;
        }
    }
    assert_eq!(stopped, 6, "four are written and two forgotten");
}

#[test]
fn a_file_that_is_not_saved_leaves_the_keychain_as_it_was() {
    let person = Person::with(&written(&["old", "gone"]));
    for name in ["old", "gone"] {
        person.keep(&format!("{E}/{name}/value"));
    }
    let before = person.keychain.all();
    let was = person.folder().open("e").unwrap().says;
    // Somebody else changes it meanwhile.
    person.environment("e", &format!("name = \"x\"\n{}", written(&["old", "gone"])));
    let typed = BTreeMap::from([("new".to_owned(), Secret::new("typed"))]);
    let told = person.folder().save(
        "e",
        &was,
        &kept(&["new", "other"]),
        &typed,
        &renamed(&[("old", "other")]),
        person.keychain.as_ref(),
    );
    assert!(matches!(told, Err(ChangeError::File(_))));
    assert_eq!(person.keychain.all(), before);
}

#[test]
fn an_environment_is_deleted_with_its_secrets_or_not_at_all() {
    let own = written(&["token"]);
    for text in [
        own.clone(),
        // These do not load.
        format!("port = 8080\n{own}"),
        format!("{own}= nonsense"),
        "[variables.token]\nsecret = 'keychain'\nmore = 1".to_owned(),
        "variables.token.secret = \"keychain\"\nport = 1".to_owned(),
        format!("{own}TOKEN = \"\""),
    ] {
        let person = Person::with(&text);
        let entry = format!("{E}/token/value");
        person.keep(&entry);
        person.keep("~/environment/other/token/value");
        let keychain = person.keychain.as_ref();
        let file = person.personal().join("environments/e.toml");
        *keychain.takes.lock().unwrap() = Some(0);
        let told = person.folder().delete("e", keychain);
        assert!(
            matches!(told, Err(ChangeError::SecretsNotForgotten(_))),
            "{text}"
        );
        assert!(file.exists() && keychain.all().contains_key(&entry));
        *keychain.takes.lock().unwrap() = None;
        person.folder().delete("e", keychain).unwrap();
        assert!(!file.exists());
        assert_eq!(keychain.names(), ["~/environment/other/token/value"]);
    }
}

mod client_identity;
