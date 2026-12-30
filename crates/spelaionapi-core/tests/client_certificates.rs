//! A client certificate whose key has a password, from its file to a server that asks for one: a
//! `.pfx`, and a key apart, locked in each way that people have (`fixtures/client-certificates`).
//! And that its password is nowhere afterwards.

mod servers;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyper::Response;
use rustls::pki_types::pem::PemObject;
use servers::*;
use spelaion_files::Secret;
use spelaion_files::keychain::SystemKeychain;
use spelaion_files::secret_programs::SystemPrograms;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::environments::{
    EnvironmentsFolder, NotSent, Ready, RequestOf, SecretOf, SecretsAsked, Step,
    TlsFileProblem as Problem, TypedSecret, Unsent,
};
use spelaionapi_core::history::History;
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{CertificateDer, Client, Draft, SendState};

const PASSWORD: &str = "hunter2";

/// A person whose environments have the files of the fixtures beside, and a server that takes no
/// client without a certificate of theirs.
struct Person {
    dir: tempfile::TempDir,
    server: Server,
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/client-certificates")
}

/// No secret of these is in the keychain, so the system's is never looked at.
fn sources() -> SecretSources {
    SecretSources {
        keychain: Arc::new(SystemKeychain),
        programs: Arc::new(SystemPrograms::default()),
        environment: Arc::new(|_| None),
    }
}

impl Person {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let environments = dir.path().join("personal/environments");
        std::fs::create_dir_all(&environments).unwrap();
        for file in std::fs::read_dir(fixtures()).unwrap() {
            let file = file.unwrap();
            // The scripts that make them say the password.
            if file
                .path()
                .extension()
                .is_some_and(|e| e == "pfx" || e == "pem")
            {
                std::fs::copy(file.path(), environments.join(file.file_name())).unwrap();
            }
        }
        let mut authority = Authority::new();
        authority.asks_who = true;
        let clients = CertificateDer::from_pem_file(fixtures().join("ca.pem")).unwrap();
        authority.clients = Some(clients);
        std::fs::write(environments.join("server.pem"), authority.pem()).unwrap();
        let answer = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
        let server = secure(
            &authority,
            &["localhost"],
            VALID,
            &["h2", "http/1.1"],
            answer,
        )
        .await;
        Self { dir, server }
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn prepare(&self, certificate: &str, key: &str) -> Result<Step, NotSent> {
        let says = format!(
            "schema_version = 1\n[tls]\nauthorities = [\"server.pem\"]\n\
             client_certificate = \"{certificate}\"\nclient_key = \"{key}\""
        );
        std::fs::write(self.personal().join("environments/e.toml"), says).unwrap();
        let folder = EnvironmentsFolder::personal(&self.personal());
        let unsent = Unsent {
            draft: Draft {
                method: "GET".into(),
                address: format!("https://localhost:{}/", self.server.port),
                ..Draft::default()
            },
            given: None,
            environment: Some(folder.open("e").unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        };
        unsent.prepare(&sources())
    }

    fn asked(&self, certificate: &str, key: &str) -> Box<SecretsAsked> {
        match self.prepare(certificate, key) {
            Ok(Step::AskSecrets(asked)) => asked,
            other => panic!("{certificate} {key}: {other:?}"),
        }
    }

    /// Sends it, and keeps it in the history.
    async fn send(&self, ready: Ready) -> u16 {
        let (mut sending, trace) = ready.send(&Client::new());
        let state = end(&mut sending).await;
        let history = History::open(&self.personal()).unwrap();
        history.keep(&trace, &state, true).unwrap();
        match state {
            SendState::Done(answer) => answer.head.status,
            other => panic!("{other:?}"),
        }
    }
}

fn typed(asked: Box<SecretsAsked>, password: &str) -> Result<Step, NotSent> {
    let [one] = asked.asked() else {
        panic!("{asked:?}");
    };
    assert_eq!(one.of, SecretOf::ClientKey);
    let secret = TypedSecret {
        name: one.name.clone(),
        secret: Secret::new(password),
        keep: true,
    };
    asked.typed(vec![secret], &sources())
}

fn ready(step: Result<Step, NotSent>) -> Ready {
    match step {
        Ok(Step::Ready(ready)) => *ready,
        other => panic!("{other:?}"),
    }
}

/// Every file below `folder`, with what it has.
fn all_files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for one in std::fs::read_dir(folder).unwrap() {
        let path = one.unwrap().path();
        if path.is_dir() {
            files.extend(all_files(&path));
        } else {
            files.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    files
}

/// The certificate and the key, each in a file.
const LOCKED: [(&str, &str); 11] = [
    ("aes-256.pfx", "aes-256.pfx"),
    ("windows.pfx", "windows.pfx"),
    ("3des.pfx", "3des.pfx"),
    ("rc2-40.pfx", "rc2-40.pfx"),
    ("no-mac.pfx", "no-mac.pfx"),
    ("client.pem", "aes-256.key.pem"),
    ("client.pem", "scrypt.key.pem"),
    ("client.pem", "3des.key.pem"),
    ("client.pem", "old-aes-256.key.pem"),
    ("client.pem", "old-3des.key.pem"),
    // One password for both.
    ("aes-256.pfx", "old-3des.key.pem"),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_with_a_password_is_shown_to_who_asks_for_it() {
    let person = Person::new().await;
    for (certificate, key) in LOCKED {
        let asked = person.asked(certificate, key);
        let name = if certificate == "client.pem" {
            key
        } else {
            certificate
        };
        assert_eq!(asked.asked()[0].name, name);
        assert!(!asked.asked()[0].can_be_kept(), "nothing says where");
        let ready = ready(typed(asked, PASSWORD));
        assert!(!format!("{ready:?}").contains(PASSWORD));
        assert_eq!(person.send(ready).await, 200, "{certificate} {key}");
    }
    // What has none is not asked about.
    let sent = person.send(ready(person.prepare("no-password.pfx", "no-password.pfx")));
    assert_eq!(sent.await, 200);
    assert_eq!(person.server.seen.times(""), LOCKED.len() + 1);
    // Nor the environment, nor the history, nor anything else of the person's has it.
    let files = all_files(person.dir.path());
    assert!(
        files.iter().any(|(file, _)| file.ends_with("history.db")),
        "{files:?}"
    );
    for (file, has) in files {
        let is_there = has
            .windows(PASSWORD.len())
            .any(|w| w == PASSWORD.as_bytes());
        assert!(!is_there, "{}", file.display());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_that_does_not_open_it_is_told_and_not_said() {
    let person = Person::new().await;
    for (certificate, key) in LOCKED {
        for wrong in ["hunter3", "Hunter2", "hunter2 ", "", "contraseña", "🔑"] {
            let told = typed(person.asked(certificate, key), wrong).map(|_| ());
            let told = told.unwrap_err();
            let NotSent::TlsFile { file, problem, .. } = &told else {
                panic!("{certificate} {key}: {told:?}");
            };
            assert!([certificate, key].contains(&file.as_str()));
            assert_eq!(*problem, Problem::WrongPassword, "{certificate} {key}");
            if !wrong.is_empty() {
                assert!(!format!("{told} {told:?}").contains(wrong));
            }
        }
    }
    assert_eq!(person.server.seen.connections(), 0);
}
