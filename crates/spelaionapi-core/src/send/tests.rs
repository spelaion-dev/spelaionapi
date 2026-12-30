//! What only shows with a piece of the client replaced.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, ServerConfig, SignatureScheme};
use spelaion_files::Secret;
use spelaion_files::keychain::KeychainError;
use tokio::net::TcpListener;

use super::tls::TlsConfigs;
use super::*;
use crate::known_secrets::KnownSecrets;
use crate::proxy::tests::NoKeychain;
use crate::proxy::{ProxySource, ProxyType};

/// How long a verification blocks when nobody lets it go. Far more than a slow machine takes to
/// end a send: one that ends later was waiting for it.
const AT_MOST: Duration = Duration::from_secs(30);

#[derive(Debug, Default, PartialEq, Eq)]
enum Verification {
    #[default]
    NotAsked,
    Blocked,
    LetGo,
    /// Nobody let it go in `AT_MOST`.
    WaitedFor,
}

/// Keeps its thread until it is let go, as Windows does to ask whether a certificate was revoked.
#[derive(Debug, Default)]
struct Blocking {
    now: Mutex<Verification>,
    changed: Condvar,
}

impl Blocking {
    fn block(&self) {
        let mut now = self.now.lock().unwrap();
        if *now != Verification::NotAsked {
            return;
        }
        *now = Verification::Blocked;
        let is_blocked = |now: &mut Verification| *now == Verification::Blocked;
        let (mut now, waited) = self
            .changed
            .wait_timeout_while(now, AT_MOST, is_blocked)
            .unwrap();
        if waited.timed_out() {
            *now = Verification::WaitedFor;
        }
    }

    /// Lets it go once a send has ended, which has to be while it blocks. `false`: it had not
    /// begun, so that end says nothing.
    #[track_caller]
    fn let_go(&self) -> bool {
        let was = std::mem::replace(&mut *self.now.lock().unwrap(), Verification::LetGo);
        self.changed.notify_all();
        assert_ne!(was, Verification::WaitedFor, "the send waited for it");
        was == Verification::Blocked
    }
}

impl ServerCertVerifier for Blocking {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.block();
        Err(Error::General("too late".into()))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("never asked".into()))
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("never asked".into()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A server with TLS and a certificate of its own. It only shakes hands.
async fn server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(acceptor.accept(stream));
        }
    });
    port
}

async fn client_that_blocks() -> (Client, Outgoing, Arc<Blocking>) {
    let verification = Arc::new(Blocking::default());
    let shared = Shared {
        idle: Arc::default(),
        tls: Arc::new(TlsConfigs::verified_by(verification.clone())),
        ..Shared::default()
    };
    let client = Client {
        shared: Arc::new(shared),
    };
    // In numbers: with all of them at once, looking up a name takes most of the limit.
    let address = format!("https://127.0.0.1:{}/", server().await);
    let outgoing = Outgoing::new("GET", &address, &[], "").unwrap();
    (client, outgoing, verification)
}

/// Whether the verification blocked when the limit passed.
async fn a_limit_passes(after: Duration) -> bool {
    let (client, outgoing, verification) = client_that_blocks().await;
    let limits = Limits {
        connect: after,
        whole: None,
    };
    let terms = Terms {
        limits,
        ..Terms::default()
    };
    let state = client.send(outgoing, terms).ended().await;
    let blocked = verification.let_go();
    assert!(
        matches!(&state, SendState::Failed(failure)
            if (failure.error.phase == Phase::Tls || !blocked)
                && matches!(failure.error.problem, SendProblem::TimedOut { .. })),
        "{state:?}"
    );
    blocked
}

/// Whether the verification blocked when it was cancelled.
async fn a_cancel_is_heard(after: Duration) -> bool {
    let (client, outgoing, verification) = client_that_blocks().await;
    let mut sending = client.send(outgoing, Terms::default());
    tokio::time::sleep(after).await;
    sending.cancel();
    let state = sending.ended().await;
    let blocked = verification.let_go();
    assert!(matches!(state, SendState::Cancelled), "{state:?}");
    blocked
}

/// Ends a send while its certificate is verified. On a slow machine that may not have begun in
/// the time it is given, and then it is given twice as much.
async fn while_it_blocks<T: Future<Output = bool>>(end: impl Fn(Duration) -> T) {
    let mut after = Duration::from_millis(300);
    while !end(after).await {
        after *= 2;
        assert!(after < AT_MOST, "no certificate was verified");
    }
}

/// A blocked thread only holds the rest up when it was the one looking after the timers, about
/// one time in ten. So it is tried many times, each with threads of its own.
#[test]
fn neither_a_limit_nor_a_cancel_waits_for_a_verification_that_blocks() {
    std::thread::scope(|scope| {
        for at in 0..40 {
            scope.spawn(move || {
                let mut runtime = tokio::runtime::Builder::new_multi_thread();
                let runtime = runtime.worker_threads(2).enable_all().build().unwrap();
                if at % 2 == 0 {
                    runtime.block_on(while_it_blocks(a_limit_passes));
                } else {
                    runtime.block_on(while_it_blocks(a_cancel_is_heard));
                }
            });
        }
    });
}

/// Bigger than any buffer on its way, so that what is read ahead shows.
const BIG: u64 = 512 * 1024 * 1024;

/// A body that is a file of `BIG` with nothing in it, and the file, whose place is the same as
/// that of the one that is sent.
fn big_file() -> (tempfile::NamedTempFile, std::fs::File, Payload) {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(BIG).unwrap();
    let path = file.path().to_path_buf();
    let opened = std::fs::File::open(&path).unwrap();
    let watched = opened.try_clone().unwrap();
    let mut payload = Payload::default();
    payload.push_file(payload::OpenedFile::new(path, opened).unwrap());
    (file, watched, payload)
}

#[tokio::test]
async fn a_file_is_read_only_as_fast_as_it_is_taken() {
    use std::io::Seek as _;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (_file, mut watched, payload) = big_file();
    let outgoing = Outgoing::new("POST", &address, &[], payload).unwrap();
    let mut sending = Client::new().send(outgoing, Terms::default());
    let (stream, _) = listener.accept().await.unwrap();
    // It takes nothing: what is read is what fits on the way.
    let mut before = 0;
    let stuck = loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = watched.stream_position().unwrap();
        if now > 0 && now == before {
            break now;
        }
        before = now;
    };
    assert!(stuck < BIG / 8, "{stuck} bytes of it were read");
    sending.cancel();
    assert!(matches!(sending.ended().await, SendState::Cancelled));
    drop(stream);
}

#[tokio::test]
async fn a_file_that_is_cut_while_it_is_sent_is_named() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (file, _, payload) = big_file();
    let outgoing = Outgoing::new("POST", &address, &[], payload).unwrap();
    let mut sending = Client::new().send(outgoing, Terms::default());
    let (mut stream, _) = listener.accept().await.unwrap();
    file.as_file().set_len(1024 * 1024).unwrap();
    // Everything that comes: it is never taken for a whole request.
    let read = tokio::spawn(async move {
        let mut sink = tokio::io::sink();
        tokio::io::copy(&mut stream, &mut sink).await.unwrap_or(0)
    });
    let SendState::Failed(failure) = sending.ended().await else {
        panic!("{:?}", sending.state());
    };
    let path = file.path().to_path_buf();
    assert_eq!(failure.error.problem, SendProblem::FileCut { file: path });
    assert_eq!(
        (failure.error.phase, failure.error.arrival),
        (Phase::Upload, Arrival::Maybe)
    );
    assert!(read.await.unwrap() < BIG);
}

/// Whoever is told a password may repeat it, also when nobody waits for them any more.
#[tokio::test]
async fn what_a_proxy_is_told_is_known_though_its_connection_never_opens() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let route = Route::by_proxy(ProxyPart {
        kind: ProxyType::Socks5,
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        from: ProxySource::Own,
        user: Some("me".into()),
        password: Some(Secret::new("proxied-by-me")),
        entry: None,
        keychain: Arc::new(NoKeychain),
    });
    let terms = Terms {
        route: Some(route),
        ..Terms::default()
    };
    let outgoing = Outgoing::new("GET", "http://inside.test/", &[], Payload::default()).unwrap();
    let mut sending = Client::new().send(outgoing, terms);
    let secrets = sending.secrets();
    // It says nothing to who greets it.
    let (_silent, _) = listener.accept().await.unwrap();
    sending.cancel();
    assert!(matches!(sending.ended().await, SendState::Cancelled));
    let mut known = KnownSecrets::default();
    secrets.add_to(&mut known);
    assert_eq!(known.out_of("no proxied-by-me here"), "no *** here");
}

/// A keychain with a key, which gives it only while it is not held.
#[derive(Default)]
struct Slow {
    key: Mutex<Option<Secret>>,
    is_held: Mutex<bool>,
    changed: Condvar,
}

impl Slow {
    fn hold(&self, is_held: bool) {
        *self.is_held.lock().unwrap() = is_held;
        self.changed.notify_all();
    }
}

impl Keychain for Slow {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        let is_held = self.is_held.lock().unwrap();
        let (_now, waited) = (self.changed)
            .wait_timeout_while(is_held, AT_MOST, |is_held| *is_held)
            .unwrap();
        assert!(!waited.timed_out(), "the send waited for it");
        Ok(self.key.lock().unwrap().clone())
    }
    fn set(&self, _: &str, secret: &Secret) -> Result<(), KeychainError> {
        *self.key.lock().unwrap() = Some(secret.clone());
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Ok(())
    }
}

/// Whichever of the limits is the first: it says the keychain, and the server is asked for nothing.
#[tokio::test]
async fn a_slow_keychain_is_within_the_limits_of_a_send() {
    let person = tempfile::tempdir().unwrap();
    let keychain = Arc::new(Slow::default());
    let own = Some("prod".to_owned());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let outgoing = || Outgoing::new("GET", &address, &[], "").unwrap();
    let opened = || Client::keeping_cookies(person.path(), keychain.clone());

    let before = opened();
    before.keep_cookies("prod".into()).unwrap();
    let cookies = &before.shared.cookies;
    let set = [b"sid=1".as_slice()].into_iter();
    assert!(cookies.take(&own, &outgoing(), set, SystemTime::now()));
    cookies.save(&own, SystemTime::now());
    drop(before);

    let (short, long) = (Duration::from_millis(200), Duration::from_secs(20));
    let client = opened();
    keychain.hold(true);
    for (connect, whole) in [(long, Some(short)), (short, None), (short, Some(long))] {
        let terms = Terms {
            environment: own.clone(),
            limits: Limits { connect, whole },
            ..Terms::default()
        };
        let state = client.send(outgoing(), terms).ended().await;
        let SendState::Failed(failure) = state else {
            panic!("{state:?}");
        };
        let problem = SendProblem::KeychainSilent { after: short };
        assert_eq!(failure.error.problem, problem);
        assert_eq!(failure.error.arrival, Arrival::No);
    }
    let nobody = tokio::time::timeout(short, listener.accept()).await;
    assert!(nobody.is_err());

    // One that neither sends them nor takes them has nothing to wait for.
    let mut without = client.send(
        outgoing(),
        Terms {
            environment: own.clone(),
            cookies: CookieUse {
                go: false,
                are_taken: false,
            },
            ..Terms::default()
        },
    );
    listener.accept().await.unwrap();
    without.cancel();

    // It answers at last: the next send has them.
    keychain.hold(false);
    let mut sending = client.send(
        outgoing(),
        Terms {
            environment: own.clone(),
            ..Terms::default()
        },
    );
    let (server, _) = listener.accept().await.unwrap();
    let mut asked = Vec::new();
    while !asked.ends_with(b"\r\n\r\n") {
        server.readable().await.unwrap();
        // It may have nothing yet.
        let _ = server.try_read_buf(&mut asked);
    }
    let asked = String::from_utf8(asked).unwrap().to_lowercase();
    assert!(asked.contains("cookie: sid=1"), "{asked}");
    sending.cancel();
}
