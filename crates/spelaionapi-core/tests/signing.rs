//! A request that is signed for AWS, against servers that make its signature again with AWS's own
//! library, of what reached them, and answer as S3 does to one that is not the same: with all that
//! it was made of. And what tries to get around it: to have it signed for another server, and to
//! find a key, a token or a signature in what is kept, told or copied.

mod servers;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_credential_types::Credentials;
use aws_sigv4::http_request::{
    PayloadChecksumKind, PercentEncodingMode, SignableBody, SignableRequest, SigningSettings,
    UriPathNormalizationMode, sign,
};
use aws_sigv4::sign::v4;
use hyper::{Response, Version};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use servers::*;
use sha2::{Digest, Sha256};
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{
    Auth, Body, CollectionsFolder, Content, Options, Parameter, Request, Row,
};
use spelaionapi_core::environments::{EnvironmentsFolder, RequestOf, SavedRequest, Step, Unsent};
use spelaionapi_core::history::{History, Past};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Arrival, Client, Draft, NotFollowed, Phase, SendProblem, SendState, Terms,
};
use time::{Date, OffsetDateTime, PrimitiveDateTime, Time};

const ACCESS: &str = "AKIDOFTHETEST";
const SECRET: &str = "s3cret/key+of-the-test";
const TOKEN: &str = "s3ssion/token+of-the-test==";
const REGION: &str = "eu-west-1";

fn keys(service: &str) -> Auth {
    Auth::Aws {
        access_key: ACCESS.into(),
        secret_key: SECRET.into(),
        session_token: Some(TOKEN.into()),
        region: REGION.into(),
        service: service.into(),
    }
}

/// A request as it reached a server.
#[derive(Clone, Debug)]
struct Got {
    method: String,
    /// The path and the query.
    target: String,
    /// `Host` too, also by HTTP/2.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> Result<&str, String> {
        let is_it = |(own, _): &&(String, String)| own.eq_ignore_ascii_case(name);
        let all: Vec<_> = self.headers.iter().filter(is_it).collect();
        match all[..] {
            [(_, value)] => Ok(value),
            _ => Err(format!("{} headers `{name}`", all.len())),
        }
    }

    /// Whether anything of a signature came with it.
    fn is_signed(&self) -> bool {
        self.headers.iter().any(|(name, value)| {
            let name = name.to_ascii_lowercase();
            name == "authorization" || name.starts_with("x-amz-") || value.contains(ACCESS)
        })
    }

    /// As whoever answers for `service` looks at it, with the keys that it knows.
    fn check(&self, service: &str) -> Result<(), String> {
        let authorization = self.header("authorization")?;
        let said = authorization.strip_prefix("AWS4-HMAC-SHA256 ");
        let said = said.ok_or("it is not signed so")?;
        let part = |name: &str| {
            let found = said.split(", ").find_map(|part| part.strip_prefix(name));
            found.ok_or(format!("no {name}"))
        };
        let time = self.header("x-amz-date")?;
        let day = &time[..8];
        let scope = format!("{ACCESS}/{day}/{REGION}/{service}/aws4_request");
        if part("Credential=")? != scope {
            return Err("it is for something else".into());
        }
        let at = read_time(time);
        if (OffsetDateTime::now_utc() - at).abs() > time::Duration::minutes(5) {
            return Err(format!("it is of {time}"));
        }
        if self.header("x-amz-security-token")? != TOKEN {
            return Err("another session".into());
        }
        let hash = Sha256::digest(&self.body);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        if self.header("x-amz-content-sha256")? != hash {
            return Err("another body".into());
        }

        let names: Vec<&str> = part("SignedHeaders=")?.split(';').collect();
        let is_named = |name: &str| names.contains(&name.to_ascii_lowercase().as_str());
        for (name, _) in &self.headers {
            let lower = name.to_ascii_lowercase();
            let has_to_be = lower == "host" || lower.starts_with("x-amz-") || lower == "x-mine";
            if has_to_be && !is_named(name) {
                return Err(format!("`{name}` is not signed"));
            }
        }
        // The others are written by AWS's library itself.
        const ITS_OWN: [&str; 3] = ["x-amz-date", "x-amz-content-sha256", "x-amz-security-token"];
        let theirs = self.headers.iter().filter(|(name, _)| {
            is_named(name) && !ITS_OWN.contains(&name.to_ascii_lowercase().as_str())
        });

        let is_s3 = service == "s3";
        let (path, query) = self.target.split_once('?').unwrap_or((&self.target, ""));
        // S3 reads the name of an object, and writes it in its own way.
        const WRITTEN: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'.')
            .remove(b'_')
            .remove(b'~')
            .remove(b'/');
        let read: Vec<u8> = percent_decode_str(path).collect();
        let path = match is_s3 {
            true => percent_encode(&read, WRITTEN).to_string(),
            false => path.to_owned(),
        };
        let address = format!("http://{}{path}?{query}", self.header("host")?);

        let mut settings = SigningSettings::default();
        settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
        settings.excluded_headers = None;
        if is_s3 {
            settings.percent_encoding_mode = PercentEncodingMode::Single;
            settings.uri_path_normalization_mode = UriPathNormalizationMode::Disabled;
        }
        let who = Credentials::new(ACCESS, SECRET, Some(TOKEN.into()), None, "test").into();
        let params = v4::SigningParams::builder()
            .identity(&who)
            .region(REGION)
            .name(service)
            .time(at.into())
            .settings(settings)
            .build()
            .unwrap()
            .into();
        let request = SignableRequest::new(
            &self.method,
            address,
            theirs.map(|(name, value)| (&**name, &**value)),
            SignableBody::Bytes(&self.body),
        )
        .unwrap();
        let (_, signature) = sign(request, &params).unwrap().into_parts();
        if part("Signature=")? != signature {
            return Err("SignatureDoesNotMatch".into());
        }
        Ok(())
    }

    /// What S3 answers when it is not the same: all that it was made of, and its bytes. And each
    /// secret with nothing beside it that says that it is one.
    fn told(&self) -> String {
        let headers: Vec<String> = self
            .headers
            .iter()
            .map(|(name, value)| format!("{}:{value}", name.to_ascii_lowercase()))
            .collect();
        let request = format!("{}\n{}\n{}", self.method, self.target, headers.join("\n"));
        let bytes: Vec<String> = request.bytes().map(|byte| format!("{byte:02x}")).collect();
        let authorization = self.header("authorization").unwrap_or_default();
        let signature = authorization.rsplit('=').next().unwrap_or_default();
        format!(
            "<Error><Code>SignatureDoesNotMatch</Code><AWSAccessKeyId>{ACCESS}</AWSAccessKeyId>\
             <SignatureProvided>{signature}</SignatureProvided>\
             <CanonicalRequest>{request}</CanonicalRequest>\
             <CanonicalRequestBytes>{}</CanonicalRequestBytes></Error>\n\
             it was {signature} of {ACCESS} in {}",
            bytes.join(" "),
            self.header("x-amz-security-token").unwrap_or_default()
        )
    }
}

/// `20150830T123600Z`.
fn read_time(text: &str) -> OffsetDateTime {
    let number = |from: usize, to: usize| text[from..to].parse::<u8>().unwrap();
    let month = number(4, 6).try_into().unwrap();
    let date = Date::from_calendar_date(text[..4].parse().unwrap(), month, number(6, 8)).unwrap();
    let time = Time::from_hms(number(9, 11), number(11, 13), number(13, 15)).unwrap();
    assert!(
        text.len() == 16 && &text[8..9] == "T" && text.ends_with('Z'),
        "{text}"
    );
    PrimitiveDateTime::new(date, time).assume_utc()
}

#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<Got>>>);

impl Heard {
    fn all(&self) -> Vec<Got> {
        self.0.lock().unwrap().clone()
    }

    fn last(&self) -> Got {
        self.all().pop().expect("it was sent something")
    }
}

/// A server that keeps all that it is sent. It says `head` to what is asked for as `path`, and
/// tells whoever asks for another one all that it was sent.
async fn aws(points: Vec<(&'static str, String)>) -> (Server, Heard) {
    let heard = Heard::default();
    let ours = heard.clone();
    let server = server(move |mut talk| {
        let (points, ours) = (points.clone(), ours.clone());
        async move {
            while let Some(head) = talk.head().await {
                let mut line = head[0].split(' ').map(str::to_owned);
                let headers = head[1..].iter().map(|line| {
                    let (name, value) = line.split_once(':').unwrap();
                    (name.to_owned(), value.trim().to_owned())
                });
                let mut got = Got {
                    method: line.next().unwrap(),
                    target: line.next().unwrap(),
                    headers: headers.collect(),
                    body: Vec::new(),
                };
                let length = got
                    .header("content-length")
                    .map_or(0, |n| n.parse().unwrap());
                got.body = talk.body(length).await;
                ours.0.lock().unwrap().push(got.clone());
                match points.iter().find(|(from, _)| *from == got.target) {
                    Some((_, says)) => {
                        let gone = format!("HTTP/1.1 {says}\r\nContent-Length: 4\r\n\r\ngone");
                        talk.write(gone).await;
                    }
                    None => talk.answer(&got.told()).await,
                }
            }
        }
    })
    .await;
    (server, heard)
}

fn at(server: &Server, rest: &str) -> String {
    format!("http://127.0.0.1:{}{rest}", server.port)
}

fn draft(method: &str, address: String, service: &str) -> Draft {
    Draft {
        method: method.into(),
        address,
        auth: Some(keys(service)),
        ..Draft::default()
    }
}

fn typed(text: &str) -> Content {
    Content::Text {
        text: text.to_owned(),
        variables: true,
    }
}

/// Sends it as a tab with no folder nor environment does.
async fn send(draft: &Draft, terms: Terms) -> SendState {
    let outgoing = draft.outgoing().unwrap();
    end(&mut Client::new().send(outgoing, terms)).await
}

#[tokio::test]
async fn a_signed_request_is_the_one_that_aws_would_sign() {
    let (server, heard) = aws(vec![]).await;
    let mut file = tempfile::NamedTempFile::new().unwrap();
    // Longer than what is read of it at once.
    let long = "0123456789abcdef".repeat(20_000);
    std::io::Write::write_all(&mut file, long.as_bytes()).unwrap();
    let file = file.path().to_str().unwrap().to_owned();
    let bodies = [
        None,
        Some(Body::Json(typed("{\"a\": \"ñ\"}"))),
        Some(Body::Form {
            fields: vec![Row::new("a b", "c&d")],
        }),
        Some(Body::File { file }),
    ];
    let paths = [
        "/",
        "/a/b?z=1&a=2&a=1&A=0&empty&b=x%20y+z&c=%2F~*'()&é=ñ",
        "/with space/ñ/a%2Bb+c/@x:y,z;(1)!$'*=?list-type=2&prefix=a/b%3D",
        "/a//b/%25/",
        "/a%2Fb?",
    ];
    for service in ["s3", "execute-api"] {
        for body in &bodies {
            for path in paths {
                let mut draft = draft("PUT", at(&server, path), service);
                draft.body = body.clone();
                draft.headers = vec![
                    Row::new("X-Mine", "  a   b "),
                    Row::new("x-mine", "ñ"),
                    Row::new("X-Amz-Meta-Who", "me"),
                    Row::new("Cookie", "a=b"),
                    Row::new("User-Agent", "me"),
                ];
                let state = send(&draft, Terms::default()).await;
                assert!(matches!(state, SendState::Done(_)), "{state:?}");
                let got = heard.last();
                assert_eq!(got.check(service), Ok(()), "{service} {path}: {got:?}");
            }
        }
    }
    assert_eq!(heard.last().body.len(), long.len());
    assert_eq!(
        heard.all().len(),
        2 * bodies.len() * paths.len(),
        "each goes once"
    );
}

/// One that a file says is `encoded` goes as it is written there, and that is what is signed.
#[tokio::test]
async fn a_parameter_that_is_encoded_already_is_signed_as_it_goes() {
    let (server, heard) = aws(vec![]).await;
    let person = Person::new();
    let environment = format!("{ENVIRONMENT}more = \"1&a=b%2C+ c\"\n");
    person.write("environments/e.toml", &environment);
    let parameter = |name: &str, value: &str, encoded| Parameter {
        name: name.into(),
        value: Some(value.into()),
        encoded,
        enabled: true,
        description: None,
    };
    let mut says = Request::new("GET", "/orders");
    says.query = vec![
        parameter("z%5bz%5D", "%2f,x+y%2C{{more}}", true),
        parameter("a%2C", "%2C{{more}}", false),
        parameter("a", "%7e~%41", true),
    ];
    for service in ["s3", "execute-api"] {
        let folder = in_folder(&server).replace("\"s3\"", &format!("\"{service}\""));
        let (state, _) = person.send(Draft::of(&says), &folder).await;
        assert!(matches!(state, SendState::Done(_)), "{state:?}");
        let got = heard.last();
        let more = "1%26a%3Db%252C%2B%20c";
        assert_eq!(
            got.target,
            format!("/orders?z%5bz%5D=%2f,x+y%2C{more}&a%252C=%252C{more}&a=%7e~%41"),
        );
        assert_eq!(got.check(service), Ok(()), "{service}: {got:?}");
    }
}

/// So that the other tests say something: whatever changes, it is not accepted.
#[tokio::test]
async fn the_test_s_server_refuses_what_is_not_signed_well() {
    let (server, heard) = aws(vec![]).await;
    let mut draft = draft("POST", at(&server, "/a?b=1"), "s3");
    draft.body = Some(Body::Json(typed("{}")));
    draft.headers = vec![Row::new("X-Mine", "1")];
    send(&draft, Terms::default()).await;
    let got = heard.last();
    assert_eq!(got.check("s3"), Ok(()));
    let refused = |change: &dyn Fn(&mut Got)| {
        let mut other = got.clone();
        change(&mut other);
        assert!(other.check("s3").is_err(), "{other:?}");
    };
    refused(&|got| got.method = "PUT".into());
    refused(&|got| got.target = "/a?b=2".into());
    refused(&|got| got.target = "/b?b=1".into());
    refused(&|got| got.body = b"{ }".to_vec());
    for name in ["host", "x-mine", "x-amz-date", "x-amz-security-token"] {
        refused(&|got| {
            let is_it = |(own, _): &&mut (String, String)| own.eq_ignore_ascii_case(name);
            let value = &mut got.headers.iter_mut().find(is_it).unwrap().1;
            if name == "x-amz-date" {
                // Another second, and still of now.
                let second = if value.ends_with("0Z") { "1Z" } else { "0Z" };
                value.replace_range(14.., second);
            } else {
                value.push('0');
            }
        });
    }
    refused(&|got| got.headers.push(("X-Amz-Acl".into(), "public-read".into())));
    assert!(got.check("execute-api").is_err());

    let Some(Auth::Aws { secret_key, .. }) = &mut draft.auth else {
        panic!("it is another");
    };
    secret_key.push('x');
    send(&draft, Terms::default()).await;
    let told = heard.last().check("s3");
    assert_eq!(told, Err("SignatureDoesNotMatch".into()));
}

/// The same by HTTP/2, where there is no `Host`: who it is for is in the address.
async fn aws_by_http_2(authority: &Authority) -> (Server, Heard) {
    let heard = Heard::default();
    let ours = heard.clone();
    let server = secure(authority, &["localhost"], VALID, &["h2"], move |request| {
        assert_eq!(request.version(), Version::HTTP_2);
        assert!(!request.headers().contains_key("host"));
        let to = request.uri().authority().unwrap().to_string();
        let headers = request.headers().iter();
        let headers =
            headers.map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()));
        ours.0.lock().unwrap().push(Got {
            method: request.method().to_string(),
            target: request.uri().path_and_query().unwrap().to_string(),
            headers: headers.chain([("host".to_owned(), to)]).collect(),
            body: Vec::new(),
        });
        async { Ok(Response::new(Pieces::whole("ok"))) }
    })
    .await;
    (server, heard)
}

#[tokio::test]
async fn it_is_signed_by_http_2_too() {
    let authority = Authority::new();
    let (server, heard) = aws_by_http_2(&authority).await;
    let address = format!("https://localhost:{}/a//b?c=d", server.port);
    let state = send(&draft("GET", address, "s3"), authority.trusted()).await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    assert_eq!(heard.last().check("s3"), Ok(()));
}

struct Person {
    dir: tempfile::TempDir,
    client: Client,
}

/// How a folder says it, with a variable for each key.
const FOLDER: &str = "[auth]\ntype = \"aws\"\naccess_key = \"{{access}}\"\n\
                      secret_key = \"{{secret}}\"\nsession_token = \"{{session}}\"\n\
                      region = \"{{region}}\"\nservice = \"s3\"\n";

/// What those are worth.
const ENVIRONMENT: &str = "[variables]\naccess = { secret = \"env:ACCESS\" }\n\
                           secret = { secret = \"env:SECRET\" }\n\
                           session = { secret = \"env:SESSION\" }\nregion = \"eu-west-1\"\n";

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
            client: Client::new(),
        };
        person.write("environments/e.toml", ENVIRONMENT);
        person
    }

    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.at(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn unsent(&self, draft: Draft, folder: &str) -> Unsent {
        self.write("apis/c/_folder.toml", folder);
        let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
        Unsent {
            draft,
            given: Some(files.given_in("c").unwrap()),
            environment: Some(
                EnvironmentsFolder::personal(self.dir.path())
                    .open("e")
                    .unwrap(),
            ),
            request: RequestOf::Saved(Box::new(SavedRequest {
                id: "c/r".into(),
                says: Request::new("GET", "/"),
            })),
            proxy: PersonsProxy::directly(),
            trusted: None,
        }
    }

    fn sources() -> SecretSources {
        SecretSources {
            environment: Arc::new(|name| {
                let secret = match name {
                    "ACCESS" => ACCESS,
                    "SECRET" => SECRET,
                    "SESSION" => TOKEN,
                    _ => return None,
                };
                Some(secret.to_owned())
            }),
            ..SecretSources::system()
        }
    }

    /// Sends it, and keeps it in the history with all that came back.
    async fn send(&self, draft: Draft, folder: &str) -> (SendState, Past) {
        let unsent = self.unsent(draft, folder);
        let Step::Ready(ready) = unsent.prepare(&Self::sources()).unwrap() else {
            panic!("it asks");
        };
        let (mut sending, trace) = ready.send(&self.client);
        let state = end(&mut sending).await;
        let history = History::open(self.dir.path()).unwrap();
        history.keep(&trace, &state, true).unwrap();
        let last = history.list(None, 1).unwrap()[0].id;
        (state, history.past(last).unwrap().unwrap())
    }

    /// Whether anything that the history wrote has `text`, in any case.
    fn history_has(&self, text: &str) -> bool {
        let files = std::fs::read_dir(self.at("api")).unwrap();
        let mut looked = files.map(|file| std::fs::read(file.unwrap().path()).unwrap());
        looked.any(|bytes| {
            let mut all = bytes.windows(text.len());
            all.any(|one| one.eq_ignore_ascii_case(text.as_bytes()))
        })
    }
}

fn from_folder(address: String) -> Draft {
    Draft {
        method: "GET".into(),
        address,
        ..Draft::default()
    }
}

fn in_folder(server: &Server) -> String {
    format!("base_url = \"{}\"\n{FOLDER}", at(server, ""))
}

fn found(to: &str) -> String {
    format!("302 Found\r\nLocation: {to}")
}

/// The secrets of a request that is signed, however they may come back.
fn secrets_of(got: &Got) -> Vec<String> {
    let hex = |text: &str| {
        let bytes: Vec<String> = text.bytes().map(|byte| format!("{byte:02x}")).collect();
        bytes.join(" ")
    };
    let authorization = got.header("authorization").unwrap();
    let signature = authorization.rsplit('=').next().unwrap().to_owned();
    assert_eq!(signature.len(), 64);
    let mut all = vec![signature];
    for secret in [ACCESS, SECRET, TOKEN] {
        all.extend([secret.to_owned(), hex(secret)]);
    }
    all
}

#[tokio::test]
async fn a_folder_signs_its_requests_and_nothing_of_it_is_in_the_history() {
    let (server, heard) = aws(vec![]).await;
    let person = Person::new();
    let mut draft = from_folder("/orders?q=1".into());
    draft.method = "POST".into();
    // What is made up is made up before.
    draft.body = Some(Body::Json(typed("{\"a\": \"{{$guid}}\"}")));
    let (state, past) = person.send(draft, &in_folder(&server)).await;
    let SendState::Done(answer) = state else {
        panic!("{state:?}");
    };
    let got = heard.last();
    assert_eq!(got.check("s3"), Ok(()));
    let body = String::from_utf8_lossy(&got.body);
    assert!(body.len() > 40 && !body.contains("guid"), "{body}");
    let came = text(&answer);
    let address = &past.request.address;
    assert!(address.contains("/orders?q=1"), "{address}");
    assert!(
        person.history_has("SignatureDoesNotMatch"),
        "the answer is kept"
    );
    for secret in secrets_of(&got) {
        let is_sent = !secret.starts_with("s3cret") && !secret.starts_with("73 33 63");
        assert_eq!(came.contains(&secret), is_sent, "{secret}: {came}");
        assert!(!person.history_has(&secret), "{secret}");
    }
}

/// Nor when an environment has them in clear, in variables whose names say nothing.
#[tokio::test]
async fn nor_is_a_key_that_nobody_says_is_a_secret() {
    let (server, heard) = aws(vec![]).await;
    let person = Person::new();
    person.write(
        "environments/e.toml",
        &format!("[variables]\none = \"{ACCESS}\"\ntwo = \"{SECRET}\"\nthree = \"{TOKEN}\""),
    );
    let folder = in_folder(&server)
        .replace("{{access}}", "{{one}}")
        .replace("{{secret}}", "{{two}}")
        .replace("{{session}}", "{{three}}")
        .replace("{{region}}", REGION);
    person.send(from_folder("/a".into()), &folder).await;
    let got = heard.last();
    assert_eq!(got.check("s3"), Ok(()));
    for secret in secrets_of(&got) {
        assert!(!person.history_has(&secret), "{secret}");
    }
}

/// The keys that are typed in a tab are sent, and kept nowhere.
#[tokio::test]
async fn nor_is_a_key_that_is_typed() {
    let (server, heard) = aws(vec![]).await;
    let person = Person::new();
    let (_, past) = person.send(draft("GET", at(&server, "/a"), "s3"), "").await;
    let got = heard.last();
    assert_eq!(got.check("s3"), Ok(()));
    for secret in secrets_of(&got) {
        assert!(!person.history_has(&secret), "{secret}");
    }
    let Some(Auth::Aws {
        region, service, ..
    }) = &past.request.auth
    else {
        panic!("it says nothing of who sent it");
    };
    assert_eq!((&**region, &**service), (REGION, "s3"));
    for name in ["access_key", "secret_key", "session_token"] {
        let is_told = past.request.missing.iter().any(|own| own == name);
        assert!(is_told, "{name}: {:?}", past.request.missing);
    }
}

#[tokio::test]
async fn a_redirect_is_signed_again_for_its_server_and_never_for_another() {
    let (other, there) = aws(vec![("/taken", found("/on"))]).await;
    let (server, here) = aws(vec![
        ("/a?x=1", found("/b?x=2")),
        ("/b?x=2", found(&at(&other, "/taken"))),
    ])
    .await;
    let person = Person::new();
    let (state, _) = person
        .send(from_folder("/a?x=1".into()), &in_folder(&server))
        .await;
    let SendState::Done(answer) = state else {
        panic!("{state:?}");
    };
    let elsewhere: Vec<bool> = answer.hops.iter().map(|hop| hop.elsewhere).collect();
    assert_eq!(elsewhere, [false, true, false]);
    let [first, second] = &here.all()[..] else {
        panic!("{:?}", here.all());
    };
    assert_eq!((first.check("s3"), second.check("s3")), (Ok(()), Ok(())));
    assert_eq!(second.target, "/b?x=2");
    assert_ne!(
        first.header("authorization"),
        second.header("authorization")
    );
    // Not there, nor where that one points to.
    assert_eq!(there.all().len(), 2);
    for got in there.all() {
        assert!(!got.is_signed(), "{got:?}");
    }
    for got in here.all() {
        for secret in secrets_of(&got) {
            assert!(!person.history_has(&secret), "{secret}");
        }
    }
}

/// Each of the ones that are followed, up to how many the request or its folder says: more than the
/// usual ones too. Each points to an address with something that is encoded in its own way.
#[tokio::test]
async fn each_redirect_is_signed_up_to_how_many_are_followed() {
    const ALL: [&str; 14] = [
        "/0",
        "/1?n=a%2Cb",
        "/2?n=a,b",
        "/3?n=a%2cb+c",
        "/4",
        "/5",
        "/6",
        "/7",
        "/8",
        "/9",
        "/10",
        "/11",
        "/12?n=%7E~",
        "/13",
    ];
    let points = ALL.windows(2).map(|two| (two[0], found(two[1])));
    let (server, heard) = aws(points.collect()).await;
    let person = Person::new();
    for (own, folder, hops) in [
        (Some(2), None, 2),
        (None, Some(3), 3),
        (Some(12), Some(3), 12),
    ] {
        let before = heard.all().len();
        let mut says = in_folder(&server);
        if let Some(most) = folder {
            says.push_str(&format!("[options]\nmax_redirects = {most}\n"));
        }
        let draft = Draft {
            options: Options {
                max_redirects: own,
                ..Options::default()
            },
            ..from_folder(ALL[0].into())
        };
        let (state, _) = person.send(draft, &says).await;
        let SendState::Done(answer) = state else {
            panic!("{state:?}");
        };
        assert_eq!(answer.hops.len(), hops);
        assert_eq!(answer.not_followed, Some(NotFollowed::TooMany));
        let got = heard.all().split_off(before);
        let targets: Vec<&str> = got.iter().map(|got| &*got.target).collect();
        assert_eq!(targets, ALL[..=hops]);
        for got in &got {
            assert_eq!(got.check("s3"), Ok(()), "{got:?}");
        }
        // None is sent with what another one was signed with.
        let signed = got.iter().map(|got| got.header("authorization").unwrap());
        let signed: std::collections::BTreeSet<&str> = signed.collect();
        assert_eq!(signed.len(), hops + 1);
    }
}

/// What was left behind is not taken up again.
#[tokio::test]
async fn one_that_comes_back_is_not_signed() {
    let (server, here) = aws(vec![]).await;
    let (other, _) = aws(vec![("/taken", found(&at(&server, "/back")))]).await;
    // Which one it starts from has to be known by the other: it asks there itself.
    let (start, _) = aws(vec![("/a", found(&at(&other, "/taken")))]).await;
    let person = Person::new();
    let folder = in_folder(&start);
    let (state, _) = person.send(from_folder("/a".into()), &folder).await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    assert!(!here.last().is_signed());
}

/// The body goes again to the same server, and is signed again.
#[tokio::test]
async fn a_body_that_goes_again_is_signed_again() {
    let again = "307 Temporary Redirect\r\nLocation: /b".to_owned();
    let (server, heard) = aws(vec![("/a", again)]).await;
    let person = Person::new();
    let mut draft = from_folder("/a".into());
    draft.method = "PUT".into();
    draft.body = Some(Body::Text(typed("some text")));
    person.send(draft, &in_folder(&server)).await;
    let all = heard.all();
    assert_eq!(all.len(), 2);
    for got in &all {
        assert_eq!(
            (got.check("s3"), &got.body[..]),
            (Ok(()), &b"some text"[..])
        );
    }
}

/// An address that a request says itself takes nothing of its folder's (ADR-002).
#[test]
fn a_folder_s_keys_do_not_sign_for_another_server() {
    let person = Person::new();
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
    let mut hosted = from_folder("/x".into());
    hosted.headers = vec![Row::new("Host", "b.test")];
    assert!(
        person
            .unsent(hosted, &folder)
            .prepare(&Person::sources())
            .is_err()
    );
}

/// A service takes a signature for some minutes: it is of when it goes, and not of when the person
/// was asked something.
#[tokio::test]
async fn it_is_signed_when_it_goes() {
    let (server, heard) = aws(vec![]).await;
    let outgoing = draft("GET", at(&server, "/"), "s3").outgoing().unwrap();
    let client = Client::new();
    let mut times = Vec::new();
    for _ in 0..2 {
        end(&mut client.send(outgoing.clone(), Terms::default())).await;
        times.push(read_time(heard.last().header("x-amz-date").unwrap()));
        assert_eq!(heard.last().check("s3"), Ok(()));
        tokio::time::sleep(Duration::from_millis(1_100)).await;
    }
    assert!(times[0] < times[1], "{times:?}");
}

/// Nor of when it began to look for the way there, which can take what the person takes to answer.
#[tokio::test]
async fn it_is_signed_once_the_way_is_open() {
    let authority = Authority::new();
    let (server, heard) = aws_by_http_2(&authority).await;
    let way = between(&server).await;
    way.hold(1);
    let address = format!("https://localhost:{}/", way.port);
    let outgoing = draft("GET", address, "s3").outgoing().unwrap();
    let mut sending = Client::new().send(outgoing, authority.trusted());
    // What it is signed with has whole seconds.
    tokio::time::sleep(Duration::from_millis(2_100)).await;
    let opened = OffsetDateTime::now_utc();
    way.hold(0);
    let state = end(&mut sending).await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    let signed = read_time(heard.last().header("x-amz-date").unwrap());
    assert!(
        signed > opened - Duration::from_secs(1),
        "{signed} {opened}"
    );
}

#[tokio::test]
async fn a_send_that_fails_says_no_key_and_whether_it_went() {
    let port = closed_port();
    let address = format!("http://127.0.0.1:{}/", port.number);
    let person = Person::new();
    let (state, _) = person.send(draft("GET", address, "s3"), "").await;
    let SendState::Failed(failure) = state else {
        panic!("{state:?}");
    };
    let said = format!("{failure:?} {}", failure.error);
    for secret in [ACCESS, SECRET, TOKEN] {
        assert!(
            !said.contains(secret) && !person.history_has(secret),
            "{said}"
        );
    }

    // It is cut once it was opened, and before anything is asked of the network.
    let (server, heard) = aws(vec![]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(1024).unwrap();
    let mut draft = draft("PUT", at(&server, "/"), "s3");
    let path = file.path().to_path_buf();
    draft.body = Some(Body::File {
        file: path.to_str().unwrap().into(),
    });
    let outgoing = draft.outgoing().unwrap();
    file.as_file().set_len(1).unwrap();
    let state = end(&mut Client::new().send(outgoing, Terms::default())).await;
    let SendState::Failed(failure) = state else {
        panic!("{state:?}");
    };
    let error = &failure.error;
    assert_eq!(error.problem, SendProblem::FileCut { file: path });
    assert_eq!((error.phase, error.arrival), (Phase::Upload, Arrival::No));
    assert_eq!(server.seen.connections(), 0);
    assert!(heard.all().is_empty());
}

/// The whole send has a limit, and what is read to sign it is a part of the send.
#[tokio::test]
async fn a_body_that_takes_too_long_to_be_read_is_stopped() {
    let (server, _) = aws(vec![]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(4 * 1024 * 1024 * 1024).unwrap();
    let mut draft = draft("PUT", at(&server, "/"), "s3");
    draft.body = Some(Body::File {
        file: file.path().to_str().unwrap().into(),
    });
    let outgoing = draft.outgoing().unwrap();
    let state = end(&mut Client::new().send(outgoing.clone(), within(30_000, Some(50)))).await;
    let SendState::Failed(failure) = state else {
        panic!("{state:?}");
    };
    let error = &failure.error;
    assert!(
        matches!(error.problem, SendProblem::TimedOut { .. }),
        "{error}"
    );
    assert_eq!(error.arrival, Arrival::No);

    let mut sending = Client::new().send(outgoing, Terms::default());
    tokio::time::sleep(Duration::from_millis(50)).await;
    sending.cancel();
    assert!(matches!(end(&mut sending).await, SendState::Cancelled));
    assert_eq!(server.seen.connections(), 0);
}
