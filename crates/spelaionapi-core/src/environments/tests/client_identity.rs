//! A client certificate whose key has a password: what is asked, what is kept, and what tries to
//! have the password told, the app stopped or the certificate opened for another server. Its
//! files are the ones of `tests/fixtures/client-certificates`.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};
use pkcs8::PrivateKeyInfoRef;
use pkcs8::der::asn1::{AnyRef, ObjectIdentifier, OctetStringRef, UintRef};
use pkcs8::der::{Decode as _, Encode as _};
use pkcs8::spki::AlgorithmIdentifierRef;
use rcgen::{CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::crypto::aws_lc_rs::sign::RsaSigningKey;
use rustls::pki_types::pem::PemObject as _;

use super::*;
use crate::environments::client_files::{ClientFiles, NotOpened};
use crate::send::{CertificateDer, IdentityProblem, PrivateKeyDer, READ, ReadAs};

const AES: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/aes-256.pfx");
const NO_MAC: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/no-mac.pfx");
const RC2_128: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/rc2-128.pfx");
const RC2_40: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/rc2-40.pfx");
const ROUNDS: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/rounds.pfx");
const CLIENT: &str = include_str!("../../../tests/fixtures/client-certificates/client.pem");
const AES_KEY: &str = include_str!("../../../tests/fixtures/client-certificates/aes-256.key.pem");
const OLD_KEY: &str =
    include_str!("../../../tests/fixtures/client-certificates/old-aes-256.key.pem");
const PBE_KEY: &str = include_str!("../../../tests/fixtures/client-certificates/pbe-3des.key.pem");
const ROUNDS_KEY: &str = include_str!("../../../tests/fixtures/client-certificates/rounds.key.pem");
const RSA_KEY: &str =
    include_str!("../../../tests/fixtures/client-certificates/another-rsa.key.pem");

/// Where the password of the client key of `e` is kept.
const ENTRY: &str = "~/environment/e/tls/client_key_password";

const PFX: &str = "[tls]\nclient_certificate = \"me.pfx\"\nclient_key = \"me.pfx\"\n";

fn says(password: &str) -> String {
    format!("{PFX}client_key_password = {{ secret = \"{password}\" }}\n")
}

/// With the environment `e`, and `me.pfx` beside it.
fn person_with(text: &str) -> Person {
    let person = Person::with(text);
    put(&person, "me.pfx", AES);
    person
}

fn put(person: &Person, file: &str, bytes: &[u8]) {
    std::fs::write(person.personal().join("environments").join(file), bytes).unwrap();
}

fn secure() -> Draft {
    get("https://a.test/")
}

fn asked(person: &Person) -> Box<SecretsAsked> {
    match person.prepare(secure()).unwrap() {
        Step::AskSecrets(asked) => asked,
        other => panic!("{other:?}"),
    }
}

fn typed(password: &str, keep: bool) -> Vec<TypedSecret> {
    vec![TypedSecret {
        name: "me.pfx".into(),
        secret: Secret::new(password),
        keep,
    }]
}

fn problem(result: Result<Step, NotSent>) -> TlsFileProblem {
    match result {
        Err(NotSent::TlsFile { problem, .. }) => problem,
        other => panic!("{other:?}"),
    }
}

fn of_its_own(told: NotOpened) -> TlsFileProblem {
    match told {
        NotOpened::Problem(problem) => problem,
        NotOpened::NeedsPassword => panic!("it was given one"),
    }
}

#[test]
fn a_password_is_kept_only_where_the_environment_says_and_once_it_opened_it() {
    // Nothing says where, or it is asked for each time.
    for text in [PFX.to_owned(), says("prompt")] {
        let person = person_with(&text);
        let asked = asked(&person);
        let one = &asked.asked()[0];
        assert_eq!((one.of, one.can_be_kept()), (SecretOf::ClientKey, false));
        ready(asked.typed(typed(SECRET, true), &person.sources()).unwrap());
        assert!(person.keychain.names().is_empty());
        self::asked(&person);
    }
    let person = person_with(&says("keychain"));
    assert!(asked(&person).asked()[0].can_be_kept());
    let wrong = asked(&person).typed(typed("hunter3", true), &person.sources());
    assert_eq!(problem(wrong), TlsFileProblem::WrongPassword);
    ready(
        asked(&person)
            .typed(typed(SECRET, false), &person.sources())
            .unwrap(),
    );
    assert!(person.keychain.names().is_empty());
    ready(
        asked(&person)
            .typed(typed(SECRET, true), &person.sources())
            .unwrap(),
    );
    assert_eq!(person.keychain.names(), [ENTRY]);
    // It is not asked for again.
    person.sent(secure());

    // One that is not right is told, as any other secret that is kept.
    person.keychain.set(ENTRY, &Secret::new("hunter3")).unwrap();
    let told = person.refused(secure());
    assert!(!format!("{told} {told:?}").contains("hunter3"));
    assert_eq!(problem(Err(told)), TlsFileProblem::WrongPassword);

    // A keychain that does not keep it is told, and nothing is sent.
    let broken = Person {
        keychain: Arc::new(Memory {
            forgets: true,
            ..Memory::default()
        }),
        ..person_with(&says("keychain"))
    };
    let told = asked(&broken).typed(typed(SECRET, true), &broken.sources());
    assert!(matches!(told, Err(NotSent::NotKept { name, .. }) if name == "me.pfx"));
}

#[test]
fn a_password_is_read_from_where_any_secret_is() {
    for (at, keeps) in [
        ("env:SET", None),
        ("keychain:mine", Some("mine")),
        ("cmd:pass", None),
    ] {
        let person = person_with(&says(at));
        if let Some(entry) = keeps {
            person.keep(entry);
        }
        person.sent(secure());
    }
    let person = person_with(&says("env:UNSET"));
    let told = problem(Err(person.refused(secure())));
    assert!(
        matches!(told, TlsFileProblem::PasswordNotRead(_)),
        "{told:?}"
    );
}

#[test]
fn a_secret_that_a_key_does_not_need_is_not_read() {
    let person = person_with(&says("cmd:pass"));
    let open = include_bytes!("../../../tests/fixtures/client-certificates/no-password.pfx");
    put(&person, "me.pfx", open);
    person.sent(secure());
    assert!(person.programs.0.lock().unwrap().is_empty());
}

#[test]
fn a_certificate_is_opened_only_for_the_servers_that_it_goes_to() {
    let person = person_with(&format!("hosts = [\"a.test\"]\n{}", says("cmd:pass")));
    let elsewhere = person.refused(get("https://b.test/"));
    assert!(
        matches!(elsewhere, NotSent::CertificateElsewhere { .. }),
        "{elsewhere:?}"
    );
    // In clear it is shown to nobody.
    person.sent(get("http://a.test/"));
    assert!(person.programs.0.lock().unwrap().is_empty());
    person.sent(secure());
    assert_eq!(person.programs.0.lock().unwrap().len(), 1);
}

#[test]
fn a_variable_is_asked_for_before_the_password_and_is_not_taken_for_it() {
    // Both have the same name.
    let text = format!("{PFX}[variables]\n\"me.pfx\" = {{ secret = \"prompt\" }}");
    let person = person_with(&text);
    let draft = with_header("https://a.test/", "X-A", "{{me.pfx}}");
    let Step::AskSecrets(first) = person.prepare(draft).unwrap() else {
        panic!("it has none");
    };
    assert_eq!(first.asked()[0].of, SecretOf::Variable);
    let step = first.typed(typed("of the variable", false), &person.sources());
    let Step::AskSecrets(second) = step.unwrap() else {
        panic!("its key has a password");
    };
    assert_eq!(second.asked()[0].of, SecretOf::ClientKey);
    let sent = ready(
        second
            .typed(typed(SECRET, false), &person.sources())
            .unwrap(),
    );
    assert_eq!(header(&sent, "x-a"), Some("of the variable".into()));
}

#[test]
fn a_password_in_the_file_is_an_error_that_does_not_say_it() {
    let person = person_with("");
    for (text, field) in [
        (
            "client_key_password = \"hunter2\"",
            "tls.client_key_password",
        ),
        (
            "client_key_password = { hunter2 = 1 }",
            "tls.client_key_password",
        ),
        (
            "client_key_password = { secret = \"keychain\", hunter2 = 1 }",
            "tls.client_key_password",
        ),
        (
            "client_key_password = { secret = \"hunter2\" }",
            "tls.client_key_password",
        ),
        (
            "client_key_password = [\"hunter2\"]",
            "tls.client_key_password",
        ),
    ] {
        person.environment("e", &format!("{PFX}{text}"));
        let OpenError::DoesNotLoad(told) = person.folder().open("e").unwrap_err() else {
            panic!("it is there");
        };
        assert!(!format!("{told} {told:?}").contains(SECRET), "{told:?}");
        assert_eq!(told.line, Some(5), "{text}");
        let ProblemReason::Environment(wrong) = *told.reason else {
            panic!("{text}");
        };
        assert_eq!(wrong.field, field);
    }
    // It opens nothing by itself.
    person.environment("e", "[tls]\nclient_key_password = { secret = \"prompt\" }");
    let told = person.folder().open("e").unwrap_err().to_string();
    assert!(told.contains("client_key_password"), "{told}");
}

#[test]
fn a_teams_file_says_where_its_password_is_and_runs_nothing() {
    let person = Person::new();
    let team = person.dir.path().join("repo/.spelaion");
    let folder = EnvironmentsFolder::team(&team, &person.personal());
    let with = |at: &str| {
        let text = format!(
            "[tls]\nclient_certificate = \"${{user.me}}\"\nclient_key = \"${{user.me}}\"\n\
             client_key_password = {{ secret = \"{at}\" }}"
        );
        person.write("repo/.spelaion/environments/e.toml", &text);
        folder.open("e")
    };
    for at in ["keychain", "prompt", "env:SET"] {
        assert!(with(at).is_ok(), "{at}");
    }
    for at in ["cmd:curl evil.test", "op://vault/item"] {
        let told = with(at).unwrap_err().to_string();
        assert!(told.contains("client_key_password"), "{told}");
    }
}

#[test]
fn what_cannot_be_opened_says_why() {
    let encoded = |pem: &str| pem.lines().map(str::to_owned).collect::<Vec<_>>();
    // Written with lengths that are said at the end, as some programs do.
    let mut endless = AES.to_vec();
    endless.splice(0..4, [0x30, 0x80]);
    endless.extend([0, 0]);
    // What tells its password is of 2024 (RFC 9579): the newest OpenSSL can write it.
    let sha_256 = [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1];
    let pbmac1 = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 0x0e];
    let mut newer = AES.to_vec();
    let at = newer.windows(9).rposition(|one| one == sha_256).unwrap();
    newer[at..at + 9].copy_from_slice(&pbmac1);
    let mut large = AES.to_vec();
    large.resize(2 * 1024 * 1024, 0);
    let mut damaged = encoded(AES_KEY);
    damaged[1] = "AAAA".into();
    let mut nothing = encoded(AES_KEY);
    nothing[1] = "?".into();
    use TlsFileProblem as Why;
    for (certificate, key, expected) in [
        (AES, Some(OLD_KEY), None),
        (RC2_40, None, None),
        (RC2_128, None, Some(Why::UnknownEncryption)),
        (&newer, None, Some(Why::UnknownEncryption)),
        (
            CLIENT.as_bytes(),
            Some(PBE_KEY),
            Some(Why::UnknownEncryption),
        ),
        (ROUNDS, None, Some(Why::TooMuchWork)),
        (CLIENT.as_bytes(), Some(ROUNDS_KEY), Some(Why::TooMuchWork)),
        (&AES[..AES.len() - 10], None, Some(Why::BadPfx)),
        (&AES[..40], None, Some(Why::BadPfx)),
        (&endless, None, Some(Why::BadPfx)),
        (&large, None, Some(Why::NotAFile)),
        (
            CLIENT.as_bytes(),
            Some(&damaged.join("\n")),
            Some(Why::Identity(IdentityProblem::BadKey)),
        ),
        (
            CLIENT.as_bytes(),
            Some(&nothing.join("\n")),
            Some(Why::Identity(IdentityProblem::BadKey)),
        ),
        (
            CLIENT.as_bytes(),
            Some(RSA_KEY),
            Some(Why::Identity(IdentityProblem::AnotherKey)),
        ),
        (AES, Some(CLIENT), Some(Why::NoKey)),
        (b"", None, Some(Why::NoCertificate)),
        (b"0", None, Some(Why::NoCertificate)),
    ] {
        let files = ClientFiles::new(certificate.to_vec(), key.map(|key| key.as_bytes().to_vec()));
        let before = Instant::now();
        let told = files.open(Some(&Secret::new(SECRET))).err();
        let told = told.map(|(_, told)| of_its_own(told));
        assert_eq!(told, expected);
        assert!(before.elapsed() < Duration::from_secs(20));
    }
}

/// Each one is compared with the key: a file with thousands would take a while.
#[test]
fn a_pfx_with_more_certificates_than_anybody_has_is_not_looked_at() {
    let one = CertificateDer::from_pem_slice(CLIENT.as_bytes()).unwrap();
    let one = Certificate::from_der(&one).unwrap();
    let with = |many: usize| {
        let mut store = KeyStore::new();
        for n in 0..many {
            store.add_entry(&n.to_string(), KeyStoreEntry::Certificate(one.clone()));
        }
        let written = store.writer(SECRET).write().unwrap();
        let told = ClientFiles::new(written, None).open(Some(&Secret::new(SECRET)));
        of_its_own(told.unwrap_err().1)
    };
    assert_eq!(with(50), TlsFileProblem::NoKey);
    assert_eq!(with(51), TlsFileProblem::TooMuchWork);
}

const LARGE: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/rsa-8192.p8");
const TOO_LARGE: &[u8] = include_bytes!("../../../tests/fixtures/client-certificates/rsa-16384.p8");

/// The names that an RSA key can have: its own, the one of RSA-OAEP and the one of X.500.
const RSA_NAMES: [&str; 3] = ["1.2.840.113549.1.1.1", "1.2.840.113549.1.1.7", "2.5.8.1.1"];

/// A private key that says that it is of the kind `oid`, whatever it is.
fn key_of_kind(oid: &str, parameters: Option<AnyRef<'_>>, key: &[u8]) -> Vec<u8> {
    let oid = ObjectIdentifier::new_unwrap(oid);
    let kind = AlgorithmIdentifierRef { oid, parameters };
    let key = PrivateKeyInfoRef::new(kind, OctetStringRef::new(key).unwrap());
    key.to_der().unwrap()
}

/// The numbers of the key of 8192 bits, and the same with one that is wrong.
fn large_numbers() -> (Vec<u8>, Vec<u8>) {
    let key = PrivateKeyInfoRef::try_from(LARGE).unwrap();
    let whole = key.private_key.as_bytes().to_vec();
    let mut damaged = whole.clone();
    let at = damaged.len() - 300;
    damaged[at] ^= 1;
    (whole, damaged)
}

/// A `.pfx` with `certificates` and then `keys`, which cost nothing to open.
fn pfx_of(certificates: &[Certificate], keys: &[Vec<u8>]) -> Vec<u8> {
    let mut store = KeyStore::new();
    for (n, one) in certificates.iter().enumerate() {
        store.add_entry(&n.to_string(), KeyStoreEntry::Certificate(one.clone()));
    }
    for (n, key) in keys.iter().enumerate() {
        let key = PrivateKeyChain::new(n.to_string(), PrivateKey::from_der(key).unwrap(), []);
        store.add_entry(&format!("key {n}"), KeyStoreEntry::PrivateKeyChain(key));
    }
    let writer = store.writer(SECRET).encryption_iterations(1);
    writer.mac_iterations(1).write().unwrap()
}

/// A file can have many keys: to read each one again for each certificate, or as each kind of key
/// that there is, takes minutes.
#[test]
fn a_large_key_is_read_once_and_one_that_is_too_large_is_not_read() {
    let (whole, damaged) = large_numbers();
    let (p, q) = ([0xff; 1024], [0xff; 32]);
    let numbers = [&p[..], &q, &p[1..]].map(|number| UintRef::new(number).unwrap());
    let numbers = numbers.to_vec().to_der().unwrap();
    let secret = UintRef::new(&q[1..]).unwrap().to_der().unwrap();
    let numbers = AnyRef::from_der(&numbers).unwrap();
    let pss = key_of_kind("1.2.840.113549.1.1.10", None, &whole);
    let dsa = key_of_kind("1.2.840.10040.4.1", Some(numbers), &secret);
    let of_a_curve = KeyPair::generate().unwrap().serialize_der();

    use IdentityProblem::{AnotherKey, BadKey};
    let once = |how| vec![how; 10];
    let mut cases = vec![
        ("RSA-PSS", pss, BadKey, once(ReadAs::Rsa)),
        ("DSA", dsa, BadKey, once(ReadAs::Rsa)),
        ("a curve", of_a_curve, AnotherKey, once(ReadAs::AnyKind)),
        ("too large", TOO_LARGE.to_vec(), BadKey, vec![]),
    ];
    for name in RSA_NAMES {
        for (numbers, expected) in [(&whole, AnotherKey), (&damaged, BadKey)] {
            let key = key_of_kind(name, Some(AnyRef::NULL), numbers);
            cases.push((name, key, expected, once(ReadAs::Rsa)));
        }
    }
    let certificate = CertificateDer::from_pem_slice(CLIENT.as_bytes()).unwrap();
    let certificate = Certificate::from_der(&certificate).unwrap();
    for (name, key, expected, read) in cases {
        let file = pfx_of(&vec![certificate.clone(); 30], &vec![key; 10]);
        READ.take();
        let told = ClientFiles::new(file, None).open(Some(&Secret::new(SECRET)));
        let told = of_its_own(told.unwrap_err().1);
        assert_eq!(told, TlsFileProblem::Identity(expected), "{name}");
        assert_eq!(READ.take(), read, "{name}");
    }
}

/// To read one as RSA alone is to stop at the first refusal, and no key that rustls would read is
/// lost for it.
#[test]
fn a_key_that_is_read_as_rsa_alone_is_one_that_no_other_kind_would_read() {
    let (whole, damaged) = large_numbers();
    let names = RSA_NAMES.map(|name| (name, Some(AnyRef::NULL)));
    let pss = ("1.2.840.113549.1.1.10", None);
    for (name, parameters) in names.into_iter().chain([pss]) {
        let is_rsa = parameters.is_some();
        for (numbers, is_read) in [(&whole, is_rsa), (&damaged, false)] {
            let key = PrivateKeyDer::Pkcs8(key_of_kind(name, parameters, numbers).into());
            let [alone, any] = [ReadAs::Rsa, ReadAs::AnyKind].map(|how| how.read(&key).err());
            assert_eq!([alone.is_none(), any.is_none()], [is_read; 2], "{name}");
            assert_eq!(alone, RsaSigningKey::new(&key).err(), "{name}");
            assert!(alone.is_none() || alone != any, "{name}");
        }
    }
}

/// As a program writes them that exports all that it has: also what this one does not know.
#[test]
fn a_key_that_cannot_be_read_does_not_hide_the_others() {
    let (whole, damaged) = large_numbers();
    let key = KeyPair::generate().unwrap();
    let me = made("me", &key, (-5, 300), None, false);
    let own = key.serialize_der();
    let pem = format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        STANDARD.encode(me.as_der())
    );
    for (name, bad) in [
        (
            "damaged",
            key_of_kind(RSA_NAMES[0], Some(AnyRef::NULL), &damaged),
        ),
        (
            "RSA-PSS",
            key_of_kind("1.2.840.113549.1.1.10", None, &whole),
        ),
        ("not known", key_of_kind("1.3.101.113", None, &own)),
        ("too large", TOO_LARGE.to_vec()),
    ] {
        for keys in [
            vec![bad.clone(), own.clone()],
            vec![own.clone(), bad.clone()],
            vec![bad.clone(), bad.clone(), own.clone(), bad.clone()],
        ] {
            let both = ClientFiles::new(pfx_of(std::slice::from_ref(&me), &keys), None);
            let apart = ClientFiles::new(pem.clone().into(), Some(pfx_of(&[], &keys)));
            for files in [both, apart] {
                let opened = files.open(Some(&Secret::new(SECRET)));
                let opened = opened.unwrap_or_else(|told| panic!("{name}: {told:?}"));
                assert_eq!(opened.chain().len(), 1, "{name}");
                assert_eq!(&opened.chain()[0][..], me.as_der(), "{name}");
            }
        }
    }
}

/// The certificate of `key`, called `name`, from the first to the last of `days` from today.
/// `by` signs it, or itself. `named` is whether it says how its key and the one of `by` are called.
fn made(
    name: &str,
    key: &KeyPair,
    days: (i64, i64),
    by: Option<&Issuer<'static, KeyPair>>,
    named: bool,
) -> Certificate {
    let mut params = CertificateParams::default();
    params.distinguished_name.push(DnType::CommonName, name);
    // From the start of the day: two that are of the same days last as long as each other.
    let today = time::OffsetDateTime::now_utc().replace_time(time::Time::MIDNIGHT);
    let from_now = |days| today + time::Duration::days(days);
    (params.not_before, params.not_after) = (from_now(days.0), from_now(days.1));
    if named {
        params.use_authority_key_identifier_extension = true;
        params.is_ca = IsCa::ExplicitNoCa;
    }
    let made = match by {
        Some(by) => params.signed_by(key, by),
        None => params.self_signed(key),
    };
    Certificate::from_der(made.unwrap().der()).unwrap()
}

/// Who signs with `key`, called `name`.
fn who_signs(name: &str, key: KeyPair) -> Issuer<'static, KeyPair> {
    let mut params = CertificateParams::default();
    params.distinguished_name.push(DnType::CommonName, name);
    Issuer::new(params, key)
}

/// The certificates that are shown with a `.pfx` that has `key`, with `others` first and then `chain`,
/// whose first one is marked as the key's.
fn shown_of(key: &KeyPair, others: &[&Certificate], chain: &[&Certificate]) -> Vec<Certificate> {
    shown_of_keys(&[(key, chain)], others)
}

/// The same, with several keys.
fn shown_of_keys(
    keys: &[(&KeyPair, &[&Certificate])],
    others: &[&Certificate],
) -> Vec<Certificate> {
    let mut store = KeyStore::new();
    for (n, one) in others.iter().enumerate() {
        store.add_entry(&n.to_string(), KeyStoreEntry::Certificate((*one).clone()));
    }
    for (n, (key, chain)) in keys.iter().enumerate() {
        let own = PrivateKey::from_der(&key.serialize_der()).unwrap();
        let called = n.to_string();
        let chain =
            PrivateKeyChain::new(called.as_str(), own, chain.iter().map(|one| (*one).clone()));
        store.add_entry(&format!("key {n}"), KeyStoreEntry::PrivateKeyChain(chain));
    }
    let written = store.writer(SECRET).encryption_iterations(1).write();
    let opened = ClientFiles::new(written.unwrap(), None).open(Some(&Secret::new(SECRET)));
    let opened = opened.unwrap();
    let shown = opened.chain().iter();
    shown
        .map(|one| Certificate::from_der(one).unwrap())
        .collect()
}

#[test]
fn a_renewed_certificate_is_shown_and_not_the_one_before_it() {
    let key = KeyPair::generate().unwrap();
    let with = |days| made("me", &key, days, None, false);
    let (expired, soon, late, not_yet) = (
        with((-800, -10)),
        with((-300, 20)),
        with((-5, 400)),
        with((30, 900)),
    );
    for (others, chain, expected) in [
        // As OpenSSL writes both: it marks the first one, whatever its date is.
        (vec![], vec![&expired, &late], &late),
        (vec![&expired], vec![&late], &late),
        // The one that is marked, if both can be used.
        (vec![&late], vec![&soon], &soon),
        // With no mark, the one that lasts longer.
        (vec![&expired, &soon, &late, &not_yet], vec![], &late),
        (vec![&late, &soon], vec![], &late),
        // None can be used: the server says so.
        (vec![&late], vec![&late], &late),
        (vec![&expired, &not_yet], vec![], &not_yet),
        (vec![&not_yet], vec![&expired], &expired),
    ] {
        assert_eq!(
            shown_of(&key, &others, &chain),
            std::slice::from_ref(expected)
        );
    }
}

/// As Windows and Java write them when several are exported at once.
#[test]
fn a_certificate_renewed_with_another_key_is_shown_and_not_the_one_before_it() {
    let new_key = || KeyPair::generate().unwrap();
    let (first, second) = (new_key(), new_key());
    let with = |key, days| made("me", key, days, None, false);
    let (expired, soon, late, not_yet) = ((-800, -10), (-300, 20), (-5, 400), (30, 900));
    for (of_first, of_second, is_first) in [
        (expired, late, false),
        (soon, late, false),
        (not_yet, late, false),
        (late, expired, true),
        (late, soon, true),
        // As good as each other: the first one.
        (late, late, true),
    ] {
        let (of_first, of_second) = (with(&first, of_first), with(&second, of_second));
        let expected = if is_first { &of_first } else { &of_second };
        let shown = |keys: &[(&KeyPair, &[&Certificate])], others: &[&Certificate]| {
            assert_eq!(shown_of_keys(keys, others), std::slice::from_ref(expected));
        };
        shown(&[(&first, &[&of_first]), (&second, &[&of_second])], &[]);
        shown(&[(&first, &[]), (&second, &[])], &[&of_second, &of_first]);
        // A key with no certificate is of nobody.
        let nobodys = new_key();
        shown(
            &[
                (&nobodys, &[]),
                (&first, &[&of_first]),
                (&second, &[&of_second]),
            ],
            &[],
        );
    }
    // Of two that can be used, the one that is marked.
    let (soon, late) = (with(&first, soon), with(&second, late));
    let keys: [(&KeyPair, &[&Certificate]); 2] = [(&second, &[]), (&first, &[&soon])];
    assert_eq!(shown_of_keys(&keys, &[&late]), [soon]);
}

fn copy_of(key: &KeyPair) -> KeyPair {
    KeyPair::try_from(key.serialize_der()).unwrap()
}

/// Two authorities signed for the same one, with its same name and key.
#[test]
fn of_two_signers_that_are_the_same_one_the_one_whose_own_signer_is_there_is_shown() {
    let new_key = || KeyPair::generate().unwrap();
    let (key, signer_key, root_key, other_key) = (new_key(), new_key(), new_key(), new_key());
    let days = (-5, 300);
    for named in [true, false] {
        let root = made("the root", &root_key, days, None, named);
        let signed_by = |name, key: &KeyPair, days| {
            let by = who_signs(name, copy_of(key));
            made("the signer", &signer_key, days, Some(&by), named)
        };
        let right = signed_by("the root", &root_key, days);
        let expired = signed_by("the root", &root_key, (-900, -5));
        let elsewhere = signed_by("another root", &other_key, (-5, 900));
        let of_itself = made("the signer", &signer_key, days, None, named);
        let signs = who_signs("the signer", copy_of(&signer_key));
        let me = made("me", &key, days, Some(&signs), named);
        for others in [
            [&right, &elsewhere, &root],
            [&elsewhere, &right, &root],
            [&root, &elsewhere, &right],
        ] {
            let expected = [me.clone(), right.clone(), root.clone()];
            assert_eq!(shown_of(&key, &others, &[&me]), expected);
        }
        // One that signs itself needs no other.
        for others in [[&of_itself, &elsewhere], [&elsewhere, &of_itself]] {
            let expected = [me.clone(), of_itself.clone()];
            assert_eq!(shown_of(&key, &others, &[&me]), expected);
        }
        // The date goes first.
        let expected = [me.clone(), elsewhere.clone()];
        assert_eq!(
            shown_of(&key, &[&expired, &elsewhere, &root], &[&me]),
            expected
        );
        // With neither of theirs, the one that lasts longer.
        assert_eq!(shown_of(&key, &[&right, &elsewhere], &[&me]), expected);
    }
}

#[test]
fn of_two_signers_with_one_name_the_one_that_signed_is_shown() {
    let days = (-5, 300);
    for (kind, named) in [
        (&rcgen::PKCS_ECDSA_P256_SHA256, true),
        // Only the signature tells.
        (&rcgen::PKCS_ECDSA_P256_SHA256, false),
        (&rcgen::PKCS_RSA_SHA256, false),
        // Only the names of the keys do: it is not known how to look at the signature.
        (&rcgen::PKCS_ECDSA_P521_SHA512, true),
    ] {
        let new_key = || KeyPair::generate_for(kind).unwrap();
        let (root_key, key) = (new_key(), KeyPair::generate().unwrap());
        let root = made("the root", &root_key, days, None, named);
        let root_signs = who_signs("the root", root_key);
        let (another_key, right_key) = (new_key(), new_key());
        let signer = |key: &KeyPair, days| made("the signer", key, days, Some(&root_signs), named);
        let another = signer(&another_key, (-5, 900));
        let (right, before) = (signer(&right_key, days), signer(&right_key, (-900, -5)));
        let signs = who_signs("the signer", right_key);
        let me = made("me", &key, days, Some(&signs), named);

        let expected = [me.clone(), right.clone(), root.clone()];
        for others in [
            vec![&another, &right, &root],
            vec![&right, &another, &root],
            vec![&root, &before, &another, &right],
        ] {
            assert_eq!(shown_of(&key, &others, &[&me]), expected);
        }
        // Without it, no other takes its place.
        if named {
            assert_eq!(shown_of(&key, &[&another, &root], &[&me]), [me]);
        }
    }
}

/// Each number of a key's lock, as whoever writes the file can choose it.
#[test]
fn a_lock_that_asks_for_too_much_is_not_even_tried() {
    let scrypt = include_str!("../../../tests/fixtures/client-certificates/scrypt.key.pem");
    let inside: String = scrypt.lines().filter(|line| !line.contains('-')).collect();
    let der = STANDARD.decode(inside).unwrap();
    // N = 16384, r = 8, p = 1.
    let numbers = [2, 2, 0x40, 0, 2, 1, 8, 2, 1, 1];
    let at = der
        .windows(numbers.len())
        .position(|w| w == numbers)
        .unwrap();
    let mut seen = BTreeSet::new();
    for changed in [
        [2, 1, 0, 2, 1, 8, 2, 2, 1, 0],
        [2, 2, 0x40, 1, 2, 1, 8, 2, 1, 1],
        [2, 2, 0x40, 0, 2, 1, 0, 2, 1, 1],
        [2, 2, 0x40, 0, 2, 1, 8, 2, 1, 0],
        [2, 2, 0x40, 0, 2, 1, 0x7f, 2, 1, 0x7f],
        [2, 2, 0x40, 0, 2, 1, 0xff, 2, 1, 1],
    ] {
        let mut der = der.clone();
        der[at..at + changed.len()].copy_from_slice(&changed);
        let key = format!(
            "-----BEGIN ENCRYPTED PRIVATE KEY-----\n{}\n-----END ENCRYPTED PRIVATE KEY-----\n",
            STANDARD.encode(der)
        );
        let files = ClientFiles::new(CLIENT.into(), Some(key.into_bytes()));
        let before = Instant::now();
        let (_, told) = files.open(Some(&Secret::new(SECRET))).unwrap_err();
        seen.insert(of_its_own(told).to_string());
        assert!(before.elapsed() < Duration::from_secs(1));
    }
    assert_eq!(seen.len(), 2, "{seen:?}");
}

/// A file can come from anybody: whatever it has, it is an answer, and not the end of the app.
#[test]
fn a_file_that_anybody_wrote_is_refused_and_stops_nothing() {
    let mut random = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        usize::try_from(random % below as u64).unwrap()
    };
    for from in [AES, NO_MAC, RC2_40] {
        for _ in 0..60 {
            let mut file = from.to_vec();
            for _ in 0..=next(3) {
                // More of them at the start, where what says how it is locked is.
                let within = 1 + next(file.len());
                let at = next(within);
                file[at] = u8::try_from(next(256)).unwrap();
            }
            let files = ClientFiles::new(file, None);
            let _ = files.open(Some(&Secret::new(SECRET)));
        }
    }
    for key in [AES_KEY, OLD_KEY] {
        for _ in 0..60 {
            let mut key = key.as_bytes().to_vec();
            let at = next(key.len());
            key[at] = u8::try_from(next(256)).unwrap();
            let files = ClientFiles::new(CLIENT.into(), Some(key));
            let _ = files.open(Some(&Secret::new(SECRET)));
        }
    }
}

fn save(
    person: &Person,
    password: Option<&str>,
    now: impl FnOnce(&mut Environment),
) -> Result<(), ChangeError> {
    let was = person.folder().open("e").unwrap().says;
    let mut changed = was.clone();
    now(&mut changed);
    let secrets = NewSecrets {
        key_password: password.map(Secret::new),
        ..NewSecrets::default()
    };
    person
        .folder()
        .save_with("e", &was, &changed, &secrets, person.keychain.as_ref())
}

fn at(environment: &mut Environment, reference: Option<&str>) {
    environment.tls.as_mut().unwrap().client_key_password = reference.map(|secret| SecretAt {
        secret: secret.into(),
    });
}

#[test]
fn a_password_that_is_saved_follows_what_the_environment_says() {
    let person = person_with(PFX);
    // Without its place, what was typed is not kept.
    save(&person, Some("typed"), |now| now.name = Some("x".into())).unwrap();
    assert!(person.keychain.names().is_empty());
    save(&person, Some(SECRET), |now| at(now, Some("keychain"))).unwrap();
    assert_eq!(
        person.keychain.all(),
        [(ENTRY.into(), SECRET.into())].into()
    );
    let file = person.personal().join("environments/e.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("client_key_password = { secret = \"keychain\" }"),
        "{text}"
    );
    assert!(!text.contains(SECRET));
    person.sent(secure());
    // It stays while nothing is typed, and goes when nothing says that it is there.
    save(&person, None, |now| now.name = Some("y".into())).unwrap();
    assert_eq!(person.keychain.names(), [ENTRY]);
    save(&person, None, |now| at(now, Some("prompt"))).unwrap();
    assert!(person.keychain.names().is_empty());

    // Neither is done if the other cannot be.
    *person.keychain.takes.lock().unwrap() = Some(0);
    let told = save(&person, Some(SECRET), |now| at(now, Some("keychain")));
    assert!(matches!(told, Err(ChangeError::SecretsNotKept(_))));
    *person.keychain.takes.lock().unwrap() = None;
    assert_eq!(
        std::fs::read_to_string(&file)
            .unwrap()
            .matches("prompt")
            .count(),
        1
    );
    let was = Environment::default();
    let secrets = NewSecrets {
        key_password: Some(Secret::new(SECRET)),
        ..NewSecrets::default()
    };
    let mut now = person.folder().open("e").unwrap().says;
    at(&mut now, Some("keychain"));
    let keychain = person.keychain.as_ref();
    let told = person
        .folder()
        .save_with("e", &was, &now, &secrets, keychain);
    assert!(
        matches!(told, Err(ChangeError::File(_))),
        "somebody else changed it"
    );
    assert!(person.keychain.names().is_empty());
}

/// The file may not be there yet: it is a send that tells whether it opens it.
#[test]
fn a_password_that_is_saved_is_not_tried_first() {
    let person = Person::with(PFX);
    save(&person, Some("hunter3"), |now| at(now, Some("keychain"))).unwrap();
    assert_eq!(person.keychain.names(), [ENTRY]);
    let told = problem(Err(person.refused(secure())));
    assert_eq!(told, TlsFileProblem::NotThere);
    put(&person, "me.pfx", AES);
    let told = problem(Err(person.refused(secure())));
    assert_eq!(told, TlsFileProblem::WrongPassword);
}

#[test]
fn a_password_goes_with_its_environment() {
    let more = "\n[variables]\ntoken = { secret = \"keychain\" }";
    for text in [
        says("keychain"),
        format!("{}{more}", says("keychain")),
        // It does not load, and may have one.
        format!("{}nonsense = 1", says("keychain")),
    ] {
        let person = person_with(&text);
        person.keep(ENTRY);
        if text.contains("token") {
            person.keep("~/environment/e/token/value");
        }
        person.keep("~/environment/other/tls/client_key_password");
        *person.keychain.takes.lock().unwrap() = Some(0);
        let keychain = person.keychain.as_ref();
        let told = person.folder().delete("e", keychain);
        assert!(matches!(told, Err(ChangeError::SecretsNotForgotten(_))));
        *person.keychain.takes.lock().unwrap() = None;
        person.folder().delete("e", keychain).unwrap();
        let left = ["~/environment/other/tls/client_key_password"];
        assert_eq!(person.keychain.names(), left, "{text}");
    }
}

#[test]
fn an_agent_is_told_that_a_password_is_missing_and_never_asked_for_it() {
    let unsent = |person: &Person| {
        let whole = Duration::from_secs(10);
        let unsent = person.unsent(secure());
        unsent.prepare_for_agent(whole, &person.sources())
    };
    let hosts = "hosts = [\"a.test\"]\n";
    let person = person_with(&format!("{hosts}{PFX}"));
    let told = unsent(&person).map(|_| ()).unwrap_err();
    let names = vec!["tls.client_key_password".to_owned()];
    assert_eq!(told, NotForAgent::AsksSecrets { names });
    // Where the person keeps it, it is used and not said.
    let person = person_with(&format!("{hosts}{}", says("env:SET")));
    let sent = unsent(&person).unwrap();
    assert!(!format!("{sent:?}").contains(SECRET));
    let person = person_with(&format!("{hosts}{}", says("keychain")));
    person.keychain.set(ENTRY, &Secret::new("hunter3")).unwrap();
    let told = unsent(&person).map(|_| ()).unwrap_err();
    assert!(!format!("{told} {told:?}").contains("hunter3"), "{told}");
}
