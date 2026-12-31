//! The tokens that are signed for each send (JWT), read by libraries that are not ours; and what
//! tries to get around it: to have one sent to another server, to send the key itself, and to find
//! the key or the token in what is kept, shown or copied.

use std::collections::BTreeMap;

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeyPair as RsaKeyPair, KeySize};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING,
    ECDSA_P521_SHA512_FIXED_SIGNING, EcdsaKeyPair, EcdsaSigningAlgorithm, KeyPair as _,
};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use p521::ecdsa::signature::Verifier as _;
use p521::ecdsa::{Signature, VerifyingKey};
use serde_json::Value;
use spelaionapi_core::collections::{ApiKeyPlace, JwtAlgorithm};
use spelaionapi_core::curl::{Secrets, Shell, copy_as_curl};

use super::*;

const CLAIMS: &str = r#"{ "iss": "shop", "sub": "ana" }"#;

fn token(algorithm: JwtAlgorithm, key: &str) -> Auth {
    Auth::Jwt {
        algorithm,
        key: key.into(),
        claims: CLAIMS.into(),
        header: Some(r#"{ "kid": "of-2026" }"#.into()),
        expires_in: Some(300),
        place: None,
        name: None,
        prefix: None,
    }
}

fn pem(der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines = text.as_bytes().chunks(64);
    let lines: Vec<&str> = lines
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    let lines = lines.join("\n");
    format!("-----BEGIN PRIVATE KEY-----\n{lines}\n-----END PRIVATE KEY-----\n")
}

/// A key of its own for each algorithm, and what the server knows of it.
struct Pair {
    private: String,
    public: Vec<u8>,
}

fn rsa() -> Pair {
    let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    Pair {
        private: pem(pair.as_der().unwrap().as_ref()),
        public: pair.public_key().as_ref().to_vec(),
    }
}

fn curve(algorithm: &'static EcdsaSigningAlgorithm) -> Pair {
    let pair = EcdsaKeyPair::generate(algorithm).unwrap();
    Pair {
        private: pem(pair.to_pkcs8v1().unwrap().as_ref()),
        public: pair.public_key().as_ref().to_vec(),
    }
}

/// How a server reads each algorithm.
enum Reads {
    With(Algorithm, DecodingKey),
    /// `jsonwebtoken` has no ES512.
    P521(VerifyingKey),
}

impl Reads {
    /// The claims of `token`, if this server takes it.
    fn claims(&self, token: &str) -> Result<Value, String> {
        match self {
            Self::With(algorithm, key) => {
                let mut takes = Validation::new(*algorithm);
                takes.set_required_spec_claims(&["exp", "iss"]);
                takes.set_issuer(&["shop"]);
                decode::<Value>(token, key, &takes)
                    .map(|read| read.claims)
                    .map_err(|error| error.to_string())
            }
            Self::P521(key) => {
                let (signed, signature) = token.rsplit_once('.').ok_or("no signature")?;
                let bytes = URL_SAFE_NO_PAD.decode(signature);
                let bytes = bytes.map_err(|error| error.to_string())?;
                let signature = Signature::from_slice(&bytes).map_err(|error| error.to_string())?;
                key.verify(signed.as_bytes(), &signature)
                    .map_err(|error| error.to_string())?;
                let claims = signed.split_once('.').ok_or("no claims")?.1;
                let claims = URL_SAFE_NO_PAD.decode(claims).unwrap();
                Ok(serde_json::from_slice(&claims).unwrap())
            }
        }
    }
}

fn all_algorithms() -> Vec<(JwtAlgorithm, String, Reads)> {
    let mut all = Vec::new();
    for (ours, theirs) in [
        (JwtAlgorithm::Hs256, Algorithm::HS256),
        (JwtAlgorithm::Hs384, Algorithm::HS384),
        (JwtAlgorithm::Hs512, Algorithm::HS512),
    ] {
        let key = DecodingKey::from_secret(SECRET.as_bytes()).unwrap();
        all.push((ours, SECRET.to_owned(), Reads::With(theirs, key)));
    }
    let pair = rsa();
    for (ours, theirs) in [
        (JwtAlgorithm::Rs256, Algorithm::RS256),
        (JwtAlgorithm::Rs384, Algorithm::RS384),
        (JwtAlgorithm::Rs512, Algorithm::RS512),
        (JwtAlgorithm::Ps256, Algorithm::PS256),
        (JwtAlgorithm::Ps384, Algorithm::PS384),
        (JwtAlgorithm::Ps512, Algorithm::PS512),
    ] {
        let key = DecodingKey::from_rsa_der(&pair.public);
        all.push((ours, pair.private.clone(), Reads::With(theirs, key)));
    }
    for (ours, theirs, curved) in [
        (
            JwtAlgorithm::Es256,
            Algorithm::ES256,
            &ECDSA_P256_SHA256_FIXED_SIGNING,
        ),
        (
            JwtAlgorithm::Es384,
            Algorithm::ES384,
            &ECDSA_P384_SHA384_FIXED_SIGNING,
        ),
    ] {
        let pair = curve(curved);
        let key = DecodingKey::from_ec_der(&pair.public);
        all.push((ours, pair.private, Reads::With(theirs, key)));
    }
    let pair = curve(&ECDSA_P521_SHA512_FIXED_SIGNING);
    let key = VerifyingKey::from_sec1_bytes(&pair.public).unwrap();
    all.push((JwtAlgorithm::Es512, pair.private, Reads::P521(key)));
    all
}

fn bearer(got: &Got) -> String {
    let value = got.header("authorization").unwrap();
    value.strip_prefix("Bearer ").unwrap().to_owned()
}

#[tokio::test]
async fn a_token_of_each_algorithm_is_taken_by_another_library() {
    let (server, heard) = aws(vec![]).await;
    let all = all_algorithms();
    assert_eq!(all.len(), 12);
    for (algorithm, key, reads) in all {
        let draft = Draft {
            method: "GET".into(),
            address: at(&server, "/"),
            auth: Some(token(algorithm, &key)),
            ..Draft::default()
        };
        let before = OffsetDateTime::now_utc().unix_timestamp();
        send(&draft, Terms::default()).await;
        let after = OffsetDateTime::now_utc().unix_timestamp();
        let sent = bearer(&heard.last());

        let name = algorithm.name();
        let claims = reads
            .claims(&sent)
            .unwrap_or_else(|no| panic!("{name}: {no}"));
        assert_eq!(
            (&claims["iss"], &claims["sub"]),
            (&"shop".into(), &"ana".into())
        );
        let issued = claims["iat"].as_i64().unwrap();
        assert!((before..=after).contains(&issued), "{name}: {issued}");
        assert_eq!(claims["exp"], issued + 300, "{name}");
        let header = URL_SAFE_NO_PAD.decode(sent.split('.').next().unwrap());
        let header: Value = serde_json::from_slice(&header.unwrap()).unwrap();
        assert_eq!(header["alg"], name);
        assert_eq!(
            (&header["typ"], &header["kid"]),
            (&"JWT".into(), &"of-2026".into())
        );

        // That server does look at it.
        let (said, signature) = sent.rsplit_once('.').unwrap();
        let (header, claims) = said.split_once('.').unwrap();
        let another = URL_SAFE_NO_PAD.decode(claims).unwrap();
        let another = String::from_utf8(another).unwrap().replace("ana", "eva");
        let another = URL_SAFE_NO_PAD.encode(another);
        let forged = format!("{header}.{another}.{signature}");
        assert!(reads.claims(&forged).is_err(), "{name}");
    }
}

/// How a folder says it, with its key in a file of the person's.
const FOLDER: &str = "[auth]\ntype = \"jwt\"\nalgorithm = \"ES256\"\nkey = \"{{signer}}\"\n\
                      claims = '{ \"iss\": \"shop\", \"sub\": \"{{user}}\" }'\nexpires_in = 300\n";

/// A person whose environment has the file of a key, and what a server knows of it.
fn person() -> (Person, String, Reads) {
    let person = Person::new();
    let Pair { private, public } = curve(&ECDSA_P256_SHA256_FIXED_SIGNING);
    std::fs::create_dir_all(person.at("keys")).unwrap();
    std::fs::write(person.at("keys/signer.pem"), &private).unwrap();
    person.write(
        "environments/e.toml",
        "[variables]\nsigner = { secret_file = \"../keys/signer.pem\" }\nuser = \"ana\"\n\
         shared = { secret = \"env:SECRET\" }\n",
    );
    let key = DecodingKey::from_ec_der(&public);
    (person, private, Reads::With(Algorithm::ES256, key))
}

fn folder(server: &Server, more: &str) -> String {
    format!("base_url = \"{}\"\n{FOLDER}{more}", at(server, ""))
}

/// A line of the key, which no other text has.
fn line_of(private: &str) -> &str {
    private.lines().nth(1).unwrap()
}

#[tokio::test]
async fn a_folder_sends_its_token_and_neither_it_nor_its_key_is_in_the_history() {
    let (server, heard) = aws(vec![]).await;
    let (person, private, reads) = person();
    // The server says all that it was sent.
    let (state, past) = person
        .send(from_folder("/a".into()), &folder(&server, ""))
        .await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    let sent = bearer(&heard.last());
    assert_eq!(reads.claims(&sent).unwrap()["sub"], "ana");
    let signature = sent.rsplit('.').next().unwrap();
    // Without its signature too: one that is hidden alone leaves the rest.
    let (rest, _) = sent.rsplit_once('.').unwrap();
    let bytes = rest.bytes().map(|byte| format!("{byte:02x}"));
    let bytes = bytes.collect::<Vec<_>>().join(" ");
    let told = heard.last().told();
    assert!(told.contains(&format!("it was {signature} of")), "{told}");
    assert!(told.contains(&bytes), "{told}");
    for secret in [&sent, signature, &bytes, line_of(&private)] {
        assert!(!person.history_has(secret), "{secret}");
        assert!(!format!("{:?}", past.state).contains(secret), "{secret}");
    }
    // The body that was kept is the one that had it.
    assert!(person.history_has("SignatureDoesNotMatch"));
}

/// One that is typed is a secret too, whatever it is called.
#[tokio::test]
async fn nor_is_one_that_is_typed() {
    let (server, heard) = aws(vec![]).await;
    let (person, _, _) = person();
    let mut draft = from_folder(at(&server, "/a"));
    draft.auth = Some(token(JwtAlgorithm::Hs256, "typed by hand"));
    // Whoever reads the token has the key too, and can say it.
    draft.headers = vec![Row::new("X-Note", "typed by hand")];
    person.send(draft, "").await;
    let got = heard.last();
    assert_eq!(got.header("x-note").unwrap(), "typed by hand");
    let sent = bearer(&got);
    for secret in [&sent, sent.rsplit('.').next().unwrap(), "typed by hand"] {
        assert!(!person.history_has(secret), "{secret}");
    }
}

/// Whoever says what goes in `Cookie` says all of it, be it a key or a token: one that was kept
/// does not take its place.
#[tokio::test]
async fn one_that_goes_as_a_cookie_is_not_changed_for_one_that_was_kept() {
    let (server, heard) = aws(vec![(
        "/in",
        "200 OK\r\nSet-Cookie: s=kept-one; Path=/".to_owned(),
    )])
    .await;
    let (person, _, reads) = person();
    let base = format!("base_url = \"{}\"\n", at(&server, ""));
    person.send(from_folder("/in".into()), &base).await;
    person.send(from_folder("/a".into()), &base).await;
    assert_eq!(heard.last().header("cookie").unwrap(), "s=kept-one");

    let folder = folder(&server, "name = \"Cookie\"\nprefix = \"\"\n");
    person.send(from_folder("/a".into()), &folder).await;
    let sent = heard.last().header("cookie").unwrap().to_owned();
    assert_eq!(reads.claims(&sent).unwrap()["sub"], "ana");
    assert!(!person.history_has(&sent));

    let mut draft = from_folder("/a".into());
    draft.auth = Some(Auth::ApiKey {
        name: "Cookie".into(),
        value: "s=of-the-key".into(),
        place: ApiKeyPlace::Header,
    });
    person.send(draft, &base).await;
    assert_eq!(heard.last().header("cookie").unwrap(), "s=of-the-key");
}

#[tokio::test]
async fn in_the_query_it_goes_once_and_only_there() {
    let (other, there) = aws(vec![]).await;
    let (server, here) = aws(vec![]).await;
    let (person, _, reads) = person();
    let folder = folder(&server, "in = \"query\"\n");
    person.send(from_folder("/a?x=1".into()), &folder).await;
    let got = here.last();
    let sent = got.target.strip_prefix("/a?x=1&access_token=").unwrap();
    assert_eq!(reads.claims(sent).unwrap()["sub"], "ana");
    assert!(got.header("authorization").is_err());
    assert!(!person.history_has(sent));
    assert!(!person.history_has(sent.rsplit('.').next().unwrap()));

    person.send(from_folder("/a".into()), &folder).await;
    assert!(here.last().target.starts_with("/a?access_token="));
    drop((other, there));
}

/// A server that points to another with the token in the address is not followed there, and one
/// that points to itself with it is not sent two.
#[tokio::test]
async fn a_redirect_takes_no_token_to_another_server() {
    let (other, there) = aws(vec![]).await;
    let (server, here) = aws(vec![
        ("/a", found("/b")),
        ("/b", found(&at(&other, "/taken"))),
    ])
    .await;
    let (person, _, reads) = person();
    let (state, _) = person
        .send(from_folder("/a".into()), &folder(&server, ""))
        .await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    let all = here.all();
    assert_eq!(all.len(), 2);
    for got in &all {
        assert!(reads.claims(&bearer(got)).is_ok());
    }
    let taken = there.all();
    assert_eq!(taken.len(), 1);
    assert!(taken[0].header("authorization").is_err(), "{taken:?}");
    for got in &all {
        assert!(!person.history_has(&bearer(got)));
    }
}

/// Servers that send back what is in the address, as many do.
#[tokio::test]
async fn a_redirect_with_the_token_in_its_address_stays_at_home() {
    let (other, there) = aws(vec![]).await;
    let to = at(&other, "/taken");
    for (is_elsewhere, start) in [(false, "/b?".to_owned()), (true, format!("{to}?"))] {
        let heard = Heard::default();
        let ours = heard.clone();
        let echo = server(move |mut talk| {
            let (start, ours) = (start.clone(), ours.clone());
            async move {
                while let Some(head) = talk.head().await {
                    let target = head[0].split(' ').nth(1).unwrap().to_owned();
                    ours.0.lock().unwrap().push(Got {
                        method: "GET".into(),
                        target: target.clone(),
                        headers: Vec::new(),
                        body: Vec::new(),
                    });
                    match target.split_once("/a?") {
                        Some((_, query)) => {
                            let says = found(&format!("{start}{query}"));
                            talk.write(format!("HTTP/1.1 {says}\r\nContent-Length: 0\r\n\r\n"))
                                .await;
                        }
                        None => talk.answer("here").await,
                    }
                }
            }
        })
        .await;
        let (person, _, reads) = person();
        let folder = folder(&echo, "in = \"query\"\n");
        person.send(from_folder("/a".into()), &folder).await;
        let all = heard.all();
        assert_eq!(all.len(), if is_elsewhere { 1 } else { 2 }, "{all:?}");
        for got in &all {
            assert_eq!(got.target.matches("access_token=").count(), 1);
            let sent = got.target.rsplit('=').next().unwrap();
            assert!(reads.claims(sent).is_ok());
            assert!(!person.history_has(sent), "{sent}");
        }
    }
    assert!(there.all().is_empty());
}

/// Whoever writes a request, or a folder of a team, says where each variable goes. A key that is a
/// file only signs: nothing sends it, and its file is not even read.
#[test]
fn the_file_of_a_key_is_never_sent() {
    let (person, _, _) = person();
    // If it was read, this would be another error.
    std::fs::remove_file(person.at("keys/signer.pem")).unwrap();
    let base = "base_url = \"https://a.test\"\n";
    let signing = format!("{base}{FOLDER}");
    let with = |change: &dyn Fn(&mut Draft)| {
        let mut draft = from_folder("/a".into());
        change(&mut draft);
        draft
    };
    let row = || vec![Row::new("X-A", "{{signer}}")];
    let cases: Vec<(&str, Draft, String)> = vec![
        (
            "a header",
            with(&|draft| draft.headers = row()),
            base.into(),
        ),
        (
            "a header, and it signs too",
            with(&|draft| draft.headers = row()),
            signing.clone(),
        ),
        (
            "the address",
            with(&|draft| draft.address = "/a?x={{signer}}".into()),
            signing.clone(),
        ),
        (
            "the body",
            with(&|draft| draft.body = Some(Body::Text(typed("{{signer}}")))),
            signing.clone(),
        ),
        (
            "a bearer",
            with(&|draft| {
                draft.auth = Some(Auth::Bearer {
                    token: "{{signer}}".into(),
                });
            }),
            base.into(),
        ),
        (
            "a folder's header",
            with(&|_| {}),
            format!("{signing}[[headers]]\nname = \"X-A\"\nvalue = \"{{{{signer}}}}\"\n"),
        ),
        (
            "the claims",
            with(&|_| {}),
            signing.replace("{{user}}", "{{signer}}"),
        ),
        (
            "what goes before the token",
            with(&|_| {}),
            format!("{signing}prefix = \"{{{{signer}}}}\"\n"),
        ),
        (
            "the header of the token",
            with(&|_| {}),
            format!("{signing}header = '{{ \"kid\": \"{{{{signer}}}}\" }}'\n"),
        ),
    ];
    for (place, draft, folder) in cases {
        let refused = person.unsent(draft.clone(), &folder);
        let refused = refused.prepare(&Person::sources()).unwrap_err();
        assert!(
            refused.to_string().contains("can only sign"),
            "{place}: {refused}"
        );
        let seen = person.unsent(draft, &folder);
        let seen = seen.preview(&person.client, &Person::sources());
        let seen = seen.expect_err(place).to_string();
        assert!(seen.contains("can only sign"), "{place}: {seen}");
    }

    let unread = person.unsent(from_folder("/a".into()), &signing);
    let unread = unread.prepare(&Person::sources()).unwrap_err().to_string();
    assert!(unread.contains("../keys/signer.pem"), "{unread}");
}

/// A folder's token is for its own server.
#[test]
fn a_folder_s_token_is_not_made_for_another_server() {
    let (person, _, _) = person();
    let folder = format!("base_url = \"https://a.test\"\n{FOLDER}");
    for address in [
        "https://b.test/x",
        "http://a.test/x",
        "https://a.test:444/x",
    ] {
        let unsent = person.unsent(from_folder(address.into()), &folder);
        let refused = unsent.prepare(&Person::sources()).unwrap_err().to_string();
        assert!(refused.contains("Authorization"), "{address}: {refused}");
    }
}

/// The key is a secret of the environment: a token of it goes where they can.
#[test]
fn it_goes_only_to_the_servers_of_its_environment() {
    let (person, _, _) = person();
    let mut says = std::fs::read_to_string(person.at("environments/e.toml")).unwrap();
    says = says.replacen("[variables]", "hosts = [\"b.test\"]\n[variables]", 1);
    std::fs::write(person.at("environments/e.toml"), says).unwrap();
    let folder = format!("base_url = \"https://a.test\"\n{FOLDER}");
    let unsent = person.unsent(from_folder("/a".into()), &folder);
    let refused = unsent.prepare(&Person::sources()).unwrap_err().to_string();
    assert!(refused.contains("signer"), "{refused}");
}

/// What would be sent is seen with no key read, and with no token.
#[test]
fn what_is_shown_has_no_token() {
    let (person, _, _) = person();
    std::fs::remove_file(person.at("keys/signer.pem")).unwrap();
    let base = "base_url = \"https://a.test\"\n";
    let shown = |more: &str| {
        let unsent = person.unsent(
            from_folder("/a?x=1".into()),
            &format!("{base}{FOLDER}{more}"),
        );
        let shown = unsent.preview(&person.client, &Person::sources()).unwrap();
        format!("{shown:?}")
    };
    let in_header = shown("");
    let token = "[Text(\"Bearer \"), WhenSent]";
    assert!(in_header.contains(token), "{in_header}");
    let in_query = shown("in = \"query\"\n");
    let address = "[Text(\"https://a.test/a?x=1\"), Text(\"&access_token=\"), WhenSent]";
    assert!(in_query.contains(address), "{in_query}");
    assert!(!in_query.contains("Bearer"), "{in_query}");
    let own = shown("name = \"X-Token\"\nprefix = \"\"\n");
    let token = "{ name: \"X-Token\", value: [WhenSent]";
    assert!(own.contains(token) && !own.contains("Bearer"), "{own}");
    for shown in [in_header, in_query, own] {
        // What a token starts with: `{"alg"`, in base64.
        assert!(!shown.contains("eyJhbGci"), "{shown}");
    }
}

/// Nor what is copied, whatever was asked for.
#[test]
fn what_is_copied_has_no_token() {
    let auth = |place| match token(JwtAlgorithm::Hs256, "typed by hand") {
        Auth::Jwt {
            algorithm,
            key,
            claims,
            header,
            ..
        } => Auth::Jwt {
            algorithm,
            key,
            claims,
            header,
            expires_in: Some(60),
            place,
            name: None,
            prefix: None,
        },
        other => other,
    };
    for place in [None, Some(ApiKeyPlace::Query)] {
        let draft = Draft {
            method: "GET".into(),
            address: "https://a.test/x".into(),
            auth: Some(auth(place)),
            ..Draft::default()
        };
        for secrets in [Secrets::Hidden, Secrets::Shown] {
            let copied = copy_as_curl(&draft, None, Shell::Bash, secrets).unwrap();
            let text = format!("{} {:?}", copied.text, copied.hidden);
            assert!(!text.contains("typed by hand"), "{text}");
            assert!(!text.contains("eyJ"), "{text}");
            // It says that it goes with one, and where.
            let (told, name) = match place {
                Some(ApiKeyPlace::Query) => {
                    ("https://a.test/x?access_token=HIDDEN", "access_token")
                }
                None | Some(ApiKeyPlace::Header) => {
                    ("Authorization: Bearer HIDDEN", "Authorization")
                }
            };
            assert!(copied.text.contains(told), "{text}");
            assert!(copied.hidden.iter().any(|one| one == name), "{text}");
        }
    }
}

/// The names of what a request uses, with what each is worth, say where a key is and not what.
#[test]
fn a_variable_that_is_a_key_is_told_by_its_file() {
    let (person, private, _) = person();
    let folder = format!("base_url = \"https://a.test\"\n{FOLDER}");
    let unsent = person.unsent(from_folder("/a".into()), &folder);
    let told: BTreeMap<_, _> = unsent
        .variables(&Person::sources())
        .unwrap()
        .into_iter()
        .collect();
    let told = format!("{told:?}");
    assert!(told.contains("../keys/signer.pem"), "{told}");
    assert!(!told.contains(line_of(&private)));
}
