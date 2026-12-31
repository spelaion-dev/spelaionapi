//! An environment's own authorities, its client certificate, and a server that it does not
//! verify: from its file to a real server. And what tries to get around it: a team's folder that
//! turns the verification off or names a file of the person's, and a certificate shown to
//! another server than the environment's.

mod real_folder;
mod servers;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyper::Response;
use servers::*;
use spelaion_files::keychain::SystemKeychain;
use spelaion_files::secret_programs::SystemPrograms;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::ProblemReason;
use spelaionapi_core::collections::{Auth, JwtAlgorithm};
use spelaionapi_core::environments::{
    EnvironmentProblem as Wrong, EnvironmentsFolder, NotSent, OpenError, Ready, RequestOf, Step,
    TlsFileProblem as Problem, Unsent, ValueError,
};
use spelaionapi_core::history::History;
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Client, Draft, IdentityProblem, SendProblem, SendState, Sending, TlsProblem,
};
use spelaionapi_core::trust::TrustedFolders;

const BOTH: &[&str] = &["h2", "http/1.1"];

struct Made {
    dir: tempfile::TempDir,
}

impl Made {
    fn new() -> Self {
        let dir = real_folder::real_folder();
        for folder in ["personal/environments", "repo/.spelaion/environments"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        Self { dir }
    }

    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.at(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn person(&self, id: &str, says: &str) -> EnvironmentsFolder {
        let text = format!("schema_version = 1\n{says}");
        self.write(&format!("personal/environments/{id}.toml"), &text);
        EnvironmentsFolder::personal(&self.at("personal"))
    }

    fn team(&self, id: &str, says: &str) -> EnvironmentsFolder {
        let text = format!("schema_version = 1\n{says}");
        self.write(&format!("repo/.spelaion/environments/{id}.toml"), &text);
        EnvironmentsFolder::team(&self.at("repo/.spelaion"), &self.at("personal"))
    }
}

/// `CLIENT` is in the system's environment, and nothing else is.
fn sources(client: &Path) -> SecretSources {
    let client = client.display().to_string();
    SecretSources {
        keychain: Arc::new(SystemKeychain),
        programs: Arc::new(SystemPrograms::default()),
        environment: Arc::new(move |name| (name == "CLIENT").then(|| client.clone())),
    }
}

fn prepare(folder: &EnvironmentsFolder, id: &str, address: &str) -> Result<Ready, NotSent> {
    prepare_with(folder, id, address, Path::new("/nowhere"))
}

/// Whatever the team has now is trusted.
fn trusted(folder: &EnvironmentsFolder) -> TrustedFolders {
    // `<dir>/repo/.spelaion/<id>`, or `<dir>/personal/<id>`.
    let key = PathBuf::from(folder.key("x"));
    let own = key.parent().unwrap();
    let trusted = TrustedFolders::new(&own.with_file_name("personal"));
    if own.ends_with(".spelaion") {
        let review = trusted.review(own).unwrap();
        trusted.trust(&review).unwrap();
    }
    trusted
}

fn prepare_with(
    folder: &EnvironmentsFolder,
    id: &str,
    address: &str,
    client: &Path,
) -> Result<Ready, NotSent> {
    let draft = Draft {
        method: "GET".into(),
        address: address.into(),
        ..Draft::default()
    };
    prepare_draft(folder, id, draft, client)
}

fn prepare_draft(
    folder: &EnvironmentsFolder,
    id: &str,
    draft: Draft,
    client: &Path,
) -> Result<Ready, NotSent> {
    let environment = Some(folder.open(id).unwrap());
    let unsent = Unsent {
        draft,
        given: None,
        environment,
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: Some(trusted(folder)),
    };
    match unsent.prepare(&sources(client))? {
        Step::Ready(ready) => Ok(*ready),
        other => panic!("{other:?}"),
    }
}

fn wrong(folder: &EnvironmentsFolder, id: &str) -> (String, Wrong) {
    let OpenError::DoesNotLoad(problem) = folder.open(id).unwrap_err() else {
        panic!("it is there");
    };
    match *problem.reason {
        ProblemReason::Environment(wrong) => (wrong.field, wrong.problem),
        other => panic!("{other:?}"),
    }
}

fn problem(result: Result<Ready, NotSent>) -> Problem {
    match result {
        Err(NotSent::TlsFile { problem, .. }) => problem,
        other => panic!("{other:?}"),
    }
}

async fn answered(sending: &mut Sending) -> u16 {
    match end(sending).await {
        SendState::Done(answer) => answer.head.status,
        other => panic!("{other:?}"),
    }
}

async fn refused(sending: &mut Sending) -> TlsProblem {
    match end(sending).await {
        SendState::Failed(failure) => match failure.error.problem.clone() {
            SendProblem::Tls { reason, .. } => reason,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

async fn up(authority: &Authority, names: &[&str], valid: (i64, i64)) -> Server {
    secure(authority, names, valid, BOTH, |_| async {
        Ok(Response::new(Pieces::whole("")))
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_authority_is_trusted_in_its_environment_alone() {
    let made = Made::new();
    let authority = Authority::new();
    made.write("personal/environments/certs/ca.pem", &authority.pem());
    made.write("repo/.spelaion/environments/ca.pem", &authority.pem());
    let own = made.person("own", "[tls]\nauthorities = [\"certs/ca.pem\"]");
    let whole = made.at("personal/environments/certs/ca.pem");
    made.person(
        "whole",
        &format!("[tls]\nauthorities = ['{}']", whole.display()),
    );
    made.person("other", "");
    let team = made.team("own", "[tls]\nauthorities = [\"ca.pem\"]");
    let server = up(&authority, &["localhost"], VALID).await;
    let address = format!("https://localhost:{}/", server.port);
    // One client: a connection that one of them opened is not the other's.
    let client = Client::new();
    for (folder, id) in [(&own, "own"), (&own, "whole"), (&team, "own")] {
        let mut sending = prepare(folder, id, &address).unwrap().send(&client).0;
        assert!(!sending.is_unverified());
        assert_eq!(answered(&mut sending).await, 200);
        let mut other = prepare(&own, "other", &address).unwrap().send(&client).0;
        assert_eq!(refused(&mut other).await, TlsProblem::Untrusted);
    }
    // It vouches for its servers by their name.
    let another = up(&authority, &["example.test"], VALID).await;
    let address = format!("https://localhost:{}/", another.port);
    let mut sending = prepare(&own, "own", &address).unwrap().send(&client).0;
    assert_eq!(refused(&mut sending).await, TlsProblem::OtherName);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_is_not_verified_says_so_and_no_other_is_like_it() {
    let made = Made::new();
    let authority = Authority::new();
    let folder = made.person("open", "[tls]\nverify = false");
    made.person("closed", "[tls]\nverify = true");
    let client = Client::new();
    for (names, valid) in [
        (&["localhost"][..], VALID),
        (&["example.test"], VALID),
        (&["localhost"], (-60, -30)),
    ] {
        let server = up(&authority, names, valid).await;
        let address = format!("https://localhost:{}/", server.port);
        let mut sending = prepare(&folder, "open", &address).unwrap().send(&client).0;
        assert!(sending.is_unverified());
        assert_eq!(answered(&mut sending).await, 200);
        // Its connection is open, and is not used by one that is verified.
        let mut sending = prepare(&folder, "closed", &address)
            .unwrap()
            .send(&client)
            .0;
        assert!(!sending.is_unverified());
        refused(&mut sending).await;
        assert_eq!(server.seen.times(""), 1);
    }
    // In clear there is nothing that was not verified: its address says it.
    let clear = prepare(&folder, "open", "http://127.0.0.1:1/").unwrap();
    assert!(!clear.send(&client).0.is_unverified());
}

const VERSIONS: [&rustls::SupportedProtocolVersion; 2] =
    [&rustls::version::TLS12, &rustls::version::TLS13];

/// It answered, or it did not: whoever sees it again later is told too.
#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_was_not_verified_says_so_in_the_history() {
    let made = Made::new();
    let folder = made.person("open", "[tls]\nverify = false");
    made.person("closed", "");
    let history = History::open(&made.at("personal")).unwrap();
    let server = up(&Authority::new(), &["localhost"], VALID).await;
    let address = format!("https://localhost:{}/", server.port);
    for (id, address, expected) in [
        ("open", address.as_str(), true),
        ("closed", &address, false),
        ("open", "https://127.0.0.1:1/", true),
        ("open", "http://127.0.0.1:1/", false),
    ] {
        let ready = prepare(&folder, id, address).unwrap();
        let (mut sending, trace) = ready.send(&Client::new());
        history
            .keep(&trace, &end(&mut sending).await, true)
            .unwrap();
        let last = history.list(None, 1).unwrap().remove(0);
        assert_eq!(last.unverified, expected, "{id} {address}");
        let past = history.past(last.id).unwrap().unwrap();
        assert_eq!(past.unverified, expected, "{id} {address}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_of_version_1_is_enough_when_nobody_looks_at_it() {
    let made = Made::new();
    let mut authority = Authority::new();
    authority.old = true;
    let (certificate, key) = authority.client();
    let (another, _) = authority.client();
    made.write(
        "personal/environments/me.pem",
        &format!("{key}{certificate}"),
    );
    made.write("personal/environments/other.pem", &another);
    let folder = made.person("open", "[tls]\nverify = false");
    let who = |certificate: &str| {
        format!(
            "[tls]\nverify = false\nclient_certificate = \"{certificate}\"\nclient_key = \"me.pem\""
        )
    };
    made.person("mine", &who("me.pem"));
    made.person("another", &who("other.pem"));
    for only in VERSIONS {
        authority.only = Some(only);
        let server = up(&authority, &["localhost"], VALID).await;
        let address = format!("https://localhost:{}/", server.port);
        for id in ["open", "mine"] {
            let sent = prepare(&folder, id, &address).unwrap();
            assert_eq!(
                answered(&mut sent.send(&Client::new()).0).await,
                200,
                "{id}"
            );
        }
        assert_eq!(
            problem(prepare(&folder, "another", &address)),
            Problem::Identity(IdentityProblem::AnotherKey)
        );
    }
}

/// Not verifying a server is not knowing whose it is: it still has to have the key of what it
/// shows, or whoever has seen a certificate could show it.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_verified_has_the_key_of_its_certificate() {
    let made = Made::new();
    let folder = made.person("open", "[tls]\nverify = false");
    for only in VERSIONS {
        for old in [false, true] {
            let mut authority = Authority::new();
            authority.lies = true;
            authority.old = old;
            authority.only = Some(only);
            let server = up(&authority, &["localhost"], VALID).await;
            let address = format!("https://localhost:{}/", server.port);
            let sent = prepare(&folder, "open", &address).unwrap();
            let told = refused(&mut sent.send(&Client::new()).0).await;
            assert_eq!(told, TlsProblem::BadCertificate);
            assert_eq!(server.seen.times(""), 0);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_certificate_that_is_not_accepted_is_told() {
    let made = Made::new();
    let mut authority = Authority::new();
    authority.asks_who = true;
    let (certificate, key) = Authority::new().client();
    made.write("personal/environments/ca.pem", &authority.pem());
    made.write("personal/environments/me.pem", &(key + &certificate));
    let folder = made.person(
        "e",
        "[tls]\nauthorities = [\"ca.pem\"]\nclient_certificate = \"me.pem\"\nclient_key = \"me.pem\"",
    );
    for only in VERSIONS {
        authority.only = Some(only);
        let server = up(&authority, &["localhost"], VALID).await;
        let address = format!("https://localhost:{}/", server.port);
        let sent = prepare(&folder, "e", &address).unwrap();
        let (mut sending, trace) = sent.send(&Client::new());
        let told = refused(&mut sending).await;
        assert_eq!(told, TlsProblem::ClientCertificateRefused, "{only:?}");
        // And so does the history.
        let history = History::open(&made.at("personal")).unwrap();
        history.keep(&trace, &sending.state(), true).unwrap();
        let last = history.list(None, 1).unwrap().remove(0);
        let SendState::Failed(failure) = history.past(last.id).unwrap().unwrap().state else {
            panic!("it failed");
        };
        let is_it = |problem: &SendProblem| matches!(problem, SendProblem::Tls { reason, .. } if *reason == told);
        assert!(is_it(&failure.error.problem));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_certificate_is_shown_to_who_asks_for_it() {
    let made = Made::new();
    let mut authority = Authority::new();
    authority.asks_who = true;
    let (certificate, key) = authority.client();
    made.write("personal/environments/ca.pem", &authority.pem());
    made.write("personal/environments/c.pem", &certificate);
    made.write("personal/environments/k.pem", &key);
    made.write("personal/environments/both.pem", &(key + &certificate));
    let server = up(&authority, &["localhost"], VALID).await;
    let address = format!("https://localhost:{}/", server.port);
    let trusts = "[tls]\nauthorities = [\"ca.pem\"]\n";
    let folder = made.person("none", trusts);
    let client = Client::new();
    for (id, files) in [("two", ["c.pem", "k.pem"]), ("one", ["both.pem"; 2])] {
        let [certificate, key] = files;
        let who = format!("client_certificate = \"{certificate}\"\nclient_key = \"{key}\"");
        made.person(id, &format!("{trusts}{who}"));
        let mut sending = prepare(&folder, id, &address).unwrap().send(&client).0;
        assert_eq!(answered(&mut sending).await, 200, "{id}");
        // Not even by the connection that the other left open.
        let mut without = prepare(&folder, "none", &address).unwrap().send(&client).0;
        assert_eq!(refused(&mut without).await, TlsProblem::ClientCertificate);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_certificate_goes_to_the_hosts_of_its_environment_alone() {
    let made = Made::new();
    let (certificate, key) = Authority::new().client();
    made.write("personal/environments/both.pem", &(key + &certificate));
    let folder = made.person(
        "e",
        "hosts = [\"api.test\"]\n[tls]\nclient_certificate = \"both.pem\"\nclient_key = \"both.pem\"",
    );
    assert!(prepare(&folder, "e", "https://api.test/").is_ok());
    for address in ["https://evil.test/", "https://api.test.evil.test/"] {
        let error = prepare(&folder, "e", address).unwrap_err();
        assert!(
            matches!(error, NotSent::CertificateElsewhere { .. }),
            "{error:?}"
        );
    }
    // In clear it is shown to nobody.
    assert!(prepare(&folder, "e", "http://evil.test/").is_ok());
}

#[test]
fn a_teams_folder_never_turns_the_verification_off() {
    let made = Made::new();
    for says in [
        "[tls]\nverify = false",
        "tls = { verify = false }",
        "tls.verify = false",
        "[tls]\n\"verify\" = false",
    ] {
        let folder = made.team("e", says);
        let told = wrong(&folder, "e");
        assert_eq!(told, ("tls.verify".into(), Wrong::Unverified), "{says}");
    }
    assert!(made.team("e", "[tls]\nverify = true").open("e").is_ok());
}

#[test]
fn a_teams_file_names_no_file_of_the_person() {
    let made = Made::new();
    made.write("home/ca.pem", &Authority::new().pem());
    let whole = made.at("home/ca.pem").display().to_string();
    let slashes = whole.replace('\\', "/");
    for file in [
        "../ca.pem",
        "a/../../ca.pem",
        "..\\ca.pem",
        "/etc/ca.pem",
        &whole,
        &slashes,
    ] {
        let folder = made.team("e", &format!("[tls]\nauthorities = ['{file}']"));
        let told = wrong(&folder, "e");
        assert_eq!(
            told,
            ("tls.authorities[1]".into(), Wrong::FileOutside),
            "{file}"
        );
    }
    for file in [
        "k.pem",
        &whole,
        "${user.a}/k.pem",
        "x${user.a}",
        "${user.a}${user.b}",
        "$${user.a}",
    ] {
        let says = format!("[tls]\nclient_certificate = '${{user.a}}'\nclient_key = '{file}'");
        let told = wrong(&made.team("e", &says), "e");
        assert_eq!(told.1, Wrong::NotEachPersons, "{file}");
        assert_eq!(told.0, "tls.client_key");
        let says = format!("[variables]\nsigner = {{ secret_file = '{file}' }}");
        let told = wrong(&made.team("e", &says), "e");
        assert_eq!(told, ("variables.signer".into(), Wrong::NotEachPersons));
    }
}

/// The team says that there is a key, and each person which one: never a path that the team could
/// make lead to another of their files.
#[test]
fn a_team_shares_an_environment_and_each_person_their_key() {
    let made = Made::new();
    made.write("home/signer", "a shared secret\r\n");
    made.write("repo/.spelaion/environments/signer", "of the team");
    let prepare = |file: &str, client: &Path| {
        let says = format!("[variables]\nsigner = {{ secret_file = \"{file}\" }}");
        let draft = Draft {
            method: "GET".into(),
            address: "https://api.test/".into(),
            auth: Some(Auth::Jwt {
                algorithm: JwtAlgorithm::Hs256,
                key: "{{signer}}".into(),
                claims: "{}".into(),
                header: None,
                expires_in: None,
                place: None,
                name: None,
                prefix: None,
            }),
            ..Draft::default()
        };
        prepare_draft(&made.team("e", &says), "e", draft, client)
    };
    let problem = |file: &str, client: &Path| match prepare(file, client) {
        Err(NotSent::Value(ValueError::KeyFile {
            name,
            file: told,
            problem,
        })) => {
            assert_eq!((&*name, &*told), ("signer", file));
            problem
        }
        other => panic!("{other:?}"),
    };
    assert!(prepare("${env:CLIENT}", &made.at("home/signer")).is_ok());
    let relative = problem("${env:CLIENT}", Path::new("signer"));
    assert_eq!(relative, Problem::NotWhole);
    let gone = problem("${env:CLIENT}", &made.at("home/gone"));
    assert_eq!(gone, Problem::NotThere);
    let folder = problem("${env:CLIENT}", &made.at("home"));
    assert_eq!(folder, Problem::NotAFile);
    assert!(matches!(
        prepare("${user.signer}", Path::new("/nowhere")),
        Err(NotSent::Value(ValueError::Missing { .. }))
    ));
}

#[cfg(unix)]
#[test]
fn a_teams_authority_is_not_read_through_a_link() {
    let made = Made::new();
    made.write("home/ca.pem", &Authority::new().pem());
    let link = made.at("repo/.spelaion/environments/ca.pem");
    std::os::unix::fs::symlink(made.at("home/ca.pem"), link).unwrap();
    let folder = made.team("e", "[tls]\nauthorities = [\"ca.pem\"]");
    let told = problem(prepare(&folder, "e", "https://api.test/"));
    assert_eq!(told, Problem::Outside);
}

/// A junction, which needs no permission: it is a folder that is a link.
#[cfg(windows)]
#[test]
fn a_teams_authority_is_not_read_through_a_link() {
    let made = Made::new();
    made.write("home/ca.pem", &Authority::new().pem());
    let link = made.at("repo/.spelaion/environments/linked");
    let done = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, made.at("home")].map(|path| path.display().to_string().replace('/', "\\")))
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    let folder = made.team("e", "[tls]\nauthorities = [\"linked/ca.pem\"]");
    let told = problem(prepare(&folder, "e", "https://api.test/"));
    assert_eq!(told, Problem::Outside);
}

#[test]
fn a_team_shares_an_environment_and_each_person_their_certificate() {
    let made = Made::new();
    let (certificate, key) = Authority::new().client();
    made.write("home/me.pem", &(key + &certificate));
    let says = "[tls]\nclient_certificate = \"${env:CLIENT}\"\nclient_key = \"${env:CLIENT}\"";
    let folder = made.team("e", says);
    let send = |client: &Path| prepare_with(&folder, "e", "https://api.test/", client);
    assert!(send(&made.at("home/me.pem")).is_ok());
    // It would be one that the team chose.
    assert_eq!(problem(send(Path::new("me.pem"))), Problem::NotWhole);
    let says = "[tls]\nclient_certificate = \"${user.me}\"\nclient_key = \"${user.me}\"";
    let folder = made.team("e", says);
    let told = problem(prepare(&folder, "e", "https://api.test/"));
    assert_eq!(told, Problem::NoValue);
}

#[test]
fn a_file_that_cannot_be_used_says_why_and_nothing_of_itself() {
    let made = Made::new();
    let (certificate, key) = Authority::new().client();
    let (_, another) = Authority::new().client();
    let hidden = key.lines().nth(1).unwrap().to_owned();
    let broken = key.replace(&hidden, &hidden[..hidden.len() - 8]);
    let locked = key.replace("PRIVATE KEY", "ENCRYPTED PRIVATE KEY");
    for (file, text) in [
        ("c.pem", &certificate),
        ("k.pem", &key),
        ("another.pem", &another),
        ("broken.pem", &broken),
        ("locked.pem", &locked),
    ] {
        made.write(&format!("personal/environments/{file}"), text);
    }
    for (certificate, key, expected) in [
        ("gone.pem", "k.pem", Problem::NotThere),
        ("../environments", "k.pem", Problem::NotAFile),
        ("k.pem", "k.pem", Problem::NoCertificate),
        ("c.pem", "c.pem", Problem::NoKey),
        ("c.pem", "locked.pem", Problem::KeyWithPassword),
        (
            "c.pem",
            "another.pem",
            Problem::Identity(IdentityProblem::AnotherKey),
        ),
    ] {
        let says = format!("[tls]\nclient_certificate = \"{certificate}\"\nclient_key = \"{key}\"");
        let result = prepare(&made.person("e", &says), "e", "https://api.test/");
        assert!(!format!("{result:?}").contains(&hidden));
        assert_eq!(problem(result), expected, "{certificate} {key}");
    }
    let says = "[tls]\nclient_certificate = \"c.pem\"\nclient_key = \"broken.pem\"";
    let result = prepare(&made.person("e", says), "e", "https://api.test/");
    assert!(result.is_err() && !format!("{result:?}").contains(&hidden[..20]));
    let folder = made.person("e", "[tls]\nauthorities = [\"k.pem\"]");
    let told = problem(prepare(&folder, "e", "https://api.test/"));
    assert_eq!(told, Problem::NoCertificate);
    // What is ready to be sent holds the key, and does not say it.
    let says = "[tls]\nclient_certificate = \"c.pem\"\nclient_key = \"k.pem\"";
    let ready = prepare(&made.person("e", says), "e", "https://api.test/").unwrap();
    assert!(!format!("{ready:?}").contains("PrivateKey"), "{ready:?}");
}
