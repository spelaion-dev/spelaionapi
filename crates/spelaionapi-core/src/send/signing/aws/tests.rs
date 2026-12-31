use std::time::Duration;

use serde::Deserialize;

use super::*;

/// AWS's own cases, each a request and what is made of it at every step.
#[derive(Deserialize)]
struct Vectors {
    cases: Vec<Case>,
    encoded_twice: Vec<PathCase>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    access_key: String,
    secret_key: String,
    session_token: Option<String>,
    #[serde(default)]
    token_is_not_signed: bool,
    region: String,
    service: String,
    time: String,
    tidied: bool,
    signs_body: bool,
    request: String,
    canonical: String,
    to_sign: String,
    signature: String,
}

#[derive(Deserialize)]
struct PathCase {
    name: String,
    path: String,
    canonical: String,
}

fn vectors() -> Vectors {
    serde_json::from_str(include_str!("vectors.json")).unwrap()
}

/// A request as those cases have it: a line, the headers, and the body after an empty one.
struct Read {
    method: String,
    path: String,
    query: String,
    headers: HeaderMap,
    body: String,
}

fn read(request: &str) -> Read {
    let (head, body) = request.split_once("\n\n").unwrap_or((request, ""));
    let head = head.trim_end().replace("\n ", " ");
    let mut lines = head.lines();
    let line = lines.next().unwrap();
    let (method, rest) = line.split_once(' ').unwrap();
    let (target, _) = rest.rsplit_once(' ').unwrap();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = HeaderMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').unwrap();
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_bytes(value.as_bytes()).unwrap(),
        );
    }
    Read {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
        body: body.to_owned(),
    }
}

#[test]
fn what_is_signed_is_what_aws_signs() {
    let Vectors { cases, .. } = vectors();
    assert_eq!(cases.len(), 39);
    for case in cases {
        let name = &case.name;
        let keys = AwsKeys::new(
            case.access_key,
            case.secret_key,
            case.session_token,
            &case.region,
            &case.service,
        )
        .unwrap();
        let time = case.time.replace(['-', ':'], "");
        let request = read(&case.request);
        let hash = hex(&Sha256::digest(&request.body));
        let mut headers = Headers::new();
        for name in request.headers.keys() {
            let value = written_values(&request.headers, name);
            headers.insert(name.as_str().to_owned(), value);
        }
        for (name, value) in keys.own(&time, &hash) {
            let is_signed = if name == BODY {
                case.signs_body
            } else {
                name != TOKEN || !case.token_is_not_signed
            };
            if is_signed {
                headers.insert(name.as_str().to_owned(), value.into_bytes());
            }
        }
        // What the address has encoded is encoded once in all of these.
        let paths = Paths {
            twice: false,
            tidied: case.tidied,
        };
        let request = canonical(
            &request.method,
            &paths.written(&request.path),
            &written_query(&request.query),
            &headers,
            &hash,
        );
        let request = String::from_utf8(request).unwrap();
        assert_eq!(request, case.canonical, "{name}");
        let to_sign = keys.to_sign(&time, request.as_bytes());
        assert_eq!(to_sign, case.to_sign, "{name}");
        assert_eq!(keys.signature(&time, &to_sign), case.signature, "{name}");
    }
}

#[test]
fn what_an_address_has_encoded_is_encoded_again_but_for_s3() {
    for case in vectors().encoded_twice {
        let written = Paths::of("execute-api").written(&case.path);
        assert_eq!(written, case.canonical, "{}", case.name);
    }
    for (service, path, expected) in [
        (
            "s3",
            "/a//b/./c d/%C3%B1+@%2f",
            "/a//b/./c%20d/%C3%B1%2B%40/",
        ),
        ("s3express", "/a%20b", "/a%20b"),
        ("execute-api", "/a//b/./c/../%20", "/a/b/%2520"),
        ("lambda", "/", "/"),
        ("lambda", "//", "/"),
        ("lambda", "/a/", "/a/"),
        ("lambda", "/../a", "/a"),
    ] {
        assert_eq!(
            Paths::of(service).written(path),
            expected,
            "{service} {path}"
        );
    }
}

#[test]
fn a_query_is_put_in_order_once_it_is_encoded() {
    for (query, expected) in [
        ("", ""),
        ("b=2&a=1", "a=1&b=2"),
        ("a=2&a=1&a", "a=&a=1&a=2"),
        ("&&a=b=c&", "a=b%3Dc"),
        ("a=x+y%20z", "a=x%20y%20z"),
        // What is no text stays as it was.
        ("a=%ff&%2F=~*", "%2F=~%2A&a=%FF"),
        // `%C3%B1` goes before `z`, and `ñ` after it.
        ("z=1&ñ=1", "%C3%B1=1&z=1"),
    ] {
        assert_eq!(written_query(query), expected, "{query}");
    }
}

#[test]
fn a_time_is_written_as_aws_reads_it() {
    let start = time::OffsetDateTime::UNIX_EPOCH;
    let mut at = Duration::ZERO;
    let shown = |at: Duration| {
        let of = start + at;
        let (hour, minute, second) = of.to_hms();
        format!(
            "{:04}{:02}{:02}T{hour:02}{minute:02}{second:02}Z",
            of.year(),
            u8::from(of.month()),
            of.day()
        )
    };
    // Every day until 2170, each at another time of it.
    for _ in 0..200 * 366 {
        assert_eq!(written_time(UNIX_EPOCH + at), shown(at));
        at += Duration::from_secs(86_400 + 61);
    }
    let of_the_cases = UNIX_EPOCH + Duration::from_secs(1_440_938_160);
    assert_eq!(written_time(of_the_cases), "20150830T123600Z");
    assert_eq!(day("20150830T123600Z"), "20150830");
}

fn keys(service: &str) -> AwsKeys {
    let token = Some("t0ken-of-mine".to_owned());
    AwsKeys::new(
        "AKIDMINE".into(),
        "s3cret-of-mine".into(),
        token,
        "eu-west-1",
        service,
    )
    .unwrap()
}

fn asked(headers: &[(&str, &str)]) -> Outgoing {
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Outgoing::new("PUT", "https://a.test/b?c=d", &headers, "e").unwrap()
}

/// The headers of a request that is signed, by their names.
fn signed(outgoing: &Outgoing, at: u64) -> BTreeMap<String, String> {
    let at = UNIX_EPOCH + Duration::from_secs(at);
    let body = Sha256::digest(outgoing.body.read()).into();
    let signed = keys("s3").sign(outgoing, body, at).unwrap();
    let text = |value: HeaderValue| value.to_str().unwrap().to_owned();
    let headers = signed.headers.into_iter();
    headers
        .map(|(name, value)| (name.as_str().to_owned(), text(value)))
        .collect()
}

/// Whoever carries a request may change some, and a header of the person's is of what they ask.
#[test]
fn the_signature_says_which_headers_it_has() {
    let outgoing = asked(&[
        ("X-Amz-Meta-B", "1"),
        ("Content-Type", "text/plain"),
        ("X-Mine", "2"),
        ("User-Agent", "me"),
        ("Cookie", "a=b"),
        ("Proxy-Authorization", "Basic a"),
        ("Accept", "a/b"),
        ("Host", "c.test:81"),
    ]);
    let authorization = &signed(&outgoing, 0)["authorization"];
    let names = "SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date;x-amz-meta-b;\
                 x-amz-security-token;x-mine, ";
    assert!(authorization.contains(names), "{authorization}");
    let start = "AWS4-HMAC-SHA256 Credential=AKIDMINE/19700101/eu-west-1/s3/aws4_request, ";
    assert!(authorization.starts_with(start), "{authorization}");
}

/// Whatever changes on its way, the server does not take it.
#[test]
fn a_signature_is_of_one_request_alone() {
    let own = asked(&[("X-Mine", "1")]);
    let signature = |outgoing: &Outgoing, at| signed(outgoing, at)["authorization"].clone();
    let first = signature(&own, 0);
    assert_eq!(first, signature(&own, 0));
    assert_ne!(first, signature(&own, 1), "at another time");
    assert_ne!(first, signature(&asked(&[("X-Mine", "2")]), 0));
    assert_ne!(
        first,
        signature(&asked(&[("X-Mine", "1"), ("Host", "b.test")]), 0)
    );
    let change = |change: fn(&mut Outgoing)| {
        let mut other = own.clone();
        change(&mut other);
        signature(&other, 0)
    };
    assert_ne!(first, change(|o| o.method = hyper::Method::POST));
    assert_ne!(first, change(|o| o.target = "/b?c=e".parse().unwrap()));
    assert_ne!(first, change(|o| o.target = "/c?c=d".parse().unwrap()));
    assert_ne!(first, change(|o| o.body = "f".into()));
}

/// What the preview shows is what goes, but for what is not known until then.
#[test]
fn what_is_shown_before_is_what_is_sent() {
    let outgoing = asked(&[("X-Mine", "1")]);
    let keys = keys("s3");
    let body = Sha256::digest("e").into();
    let sent = keys.sign(&outgoing, body, UNIX_EPOCH).unwrap();
    let shown = keys.shown(&outgoing, "LATER");
    let names: Vec<&str> = sent.headers.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(keys.header_names().collect::<Vec<_>>(), names);
    for ((name, value), (shown_name, shown)) in sent.headers.iter().zip(&shown) {
        let value = value.to_str().unwrap();
        let mut rest = value;
        assert_eq!(name.as_str(), shown_name);
        for part in shown.split("LATER") {
            let at = rest
                .find(part)
                .unwrap_or_else(|| panic!("{shown}: {value}"));
            rest = &rest[at + part.len()..];
        }
        assert!(!value.contains("s3cret-of-mine"));
        assert_eq!(shown.contains("LATER"), name != TOKEN);
        assert!(sent.secrets.iter().all(|secret| !shown.contains(secret)));
        let is_secret = [AUTHORIZATION, TOKEN].contains(name);
        assert_eq!(
            sent.headers
                .iter()
                .any(|(own, v)| own == name && v.is_sensitive()),
            is_secret
        );
    }
    assert_eq!(sent.body, Some(body));
}

#[test]
fn a_field_cannot_write_another_part_of_the_signature() {
    let refused = |access: &str, secret: &str, token: Option<&str>, region: &str, service: &str| {
        let token = token.map(str::to_owned);
        let keys = AwsKeys::new(access.into(), secret.into(), token, region, service);
        keys.map(|_| ()).err()
    };
    let (a, s, r) = ("AKID", "s3cret", "eu-west-1");
    for (told, expected) in [
        (refused("", s, None, r, "s3"), Some(AwsField::AccessKey)),
        (
            refused("AK/ID", s, None, r, "s3"),
            Some(AwsField::AccessKey),
        ),
        (
            refused("AK,ID", s, None, r, "s3"),
            Some(AwsField::AccessKey),
        ),
        (
            refused("AKID\n", s, None, r, "s3"),
            Some(AwsField::AccessKey),
        ),
        (refused(a, "", None, r, "s3"), Some(AwsField::SecretKey)),
        (
            refused(a, "s3cret\n", None, r, "s3"),
            Some(AwsField::SecretKey),
        ),
        (
            refused(a, " s3cret", None, r, "s3"),
            Some(AwsField::SecretKey),
        ),
        (
            refused(a, s, Some("a\r\nb: c"), r, "s3"),
            Some(AwsField::SessionToken),
        ),
        (refused(a, s, None, "", "s3"), Some(AwsField::Region)),
        (refused(a, s, None, "eu/west", "s3"), Some(AwsField::Region)),
        (
            refused(a, s, None, r, "s3/aws4_request, x"),
            Some(AwsField::Service),
        ),
        (refused(a, s, None, r, " "), Some(AwsField::Service)),
        (
            refused(a, "s3/c+r=t et", Some("a/b+c=="), " eu-west-1 ", "s3"),
            None,
        ),
    ] {
        assert_eq!(told, expected);
    }
    // One that is worth nothing is none: the keys of that environment last.
    let last = AwsKeys::new(a.into(), s.into(), Some(String::new()), r, "s3").unwrap();
    assert!(
        !last
            .header_names()
            .any(|name| name == "x-amz-security-token")
    );
}
