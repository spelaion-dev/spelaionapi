use std::time::{Duration, UNIX_EPOCH};

use aws_lc_rs::encoding::{AsDer, EcPrivateKeyRfc5915Der};
use aws_lc_rs::rsa::KeySize;
use base64::engine::general_purpose::STANDARD;

use super::*;

fn says(algorithm: JwtAlgorithm, claims: &str) -> Says {
    Says {
        algorithm,
        claims: claims.into(),
        header: None,
        expires_in: None,
    }
}

fn pem(kind: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines: Vec<&str> = text
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    format!(
        "-----BEGIN {kind}-----\n{}\n-----END {kind}-----",
        lines.join("\n")
    )
}

/// What the header and the claims of a token are, as text.
fn read(token: &Token) -> [String; 2] {
    let parts: Vec<&str> = token.whole.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2], token.signature);
    [parts[0], parts[1]]
        .map(|part| String::from_utf8(URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap())
}

fn signed(says: Says) -> [String; 2] {
    let at = UNIX_EPOCH + Duration::from_millis(1_800_000_000_900);
    let token = Jwt::new(says, "a key").unwrap().sign(at).unwrap();
    read(&token)
}

/// A server that reads a number of many digits as it is has to get it so.
#[test]
fn a_token_says_what_is_written() {
    let claims = " { \"id\": 12345678901234567890123, \"b\" : 1.10,\n \"a\": \"ñ\" }\n";
    let [header, sent] = signed(says(JwtAlgorithm::Hs256, claims));
    assert_eq!(header, r#"{"alg":"HS256","typ":"JWT"}"#);
    assert_eq!(sent, claims);

    let with_more = Says {
        header: Some(r#"{ "kid": "1" }"#.into()),
        expires_in: Some(300),
        ..says(JwtAlgorithm::Hs512, claims)
    };
    let [header, sent] = signed(with_more);
    assert_eq!(header, r#"{"alg":"HS512","typ":"JWT","kid": "1" }"#);
    let rest = claims.trim().strip_prefix("{ ").unwrap();
    assert_eq!(
        sent,
        format!(r#"{{"iat":1800000000,"exp":1800000300,{rest}"#)
    );
}

#[test]
fn what_is_added_leaves_a_json_object() {
    let empty = Says {
        header: Some(" { } ".into()),
        expires_in: Some(1),
        ..says(JwtAlgorithm::Hs256, "{}")
    };
    let [header, claims] = signed(empty);
    let own_kind = Says {
        header: Some(r#"{"typ":"at+jwt"}"#.into()),
        ..says(JwtAlgorithm::Hs256, "{}")
    };
    let [of_a_kind, _] = signed(own_kind);
    assert_eq!(header, r#"{"alg":"HS256","typ":"JWT"}"#);
    assert_eq!(claims, r#"{"iat":1800000000,"exp":1800000001}"#);
    assert_eq!(of_a_kind, r#"{"alg":"HS256","typ":"at+jwt"}"#);
}

#[test]
fn what_no_token_can_say_is_refused() {
    let with = |claims: &str, header: Option<&str>, expires_in| Says {
        header: header.map(str::to_owned),
        expires_in,
        ..says(JwtAlgorithm::Hs256, claims)
    };
    for (says, problem) in [
        (with("", None, None), JwtProblem::Claims),
        (with("[1]", None, None), JwtProblem::Claims),
        (with("{} {}", None, None), JwtProblem::Claims),
        (with(r#"{"a": }"#, None, None), JwtProblem::Claims),
        (with("{}", Some("\"x\""), None), JwtProblem::Header),
        // Of two of them, a server could take the other.
        (
            with("{}", Some(r#"{"alg":"none"}"#), None),
            JwtProblem::AlgorithmInHeader,
        ),
        (
            with("{}", Some(r#"{"\u0061lg":"none"}"#), None),
            JwtProblem::AlgorithmInHeader,
        ),
        (with(r#"{"exp": 1}"#, None, Some(5)), JwtProblem::TimesTwice),
        (with(r#"{"iat": 1}"#, None, Some(5)), JwtProblem::TimesTwice),
        (with("{}", None, Some(0)), JwtProblem::NoTime),
    ] {
        assert_eq!(says.check(), Err(problem), "{}", says.claims);
        assert_eq!(Jwt::new(says, "key").err(), Some(problem));
    }
    assert_eq!(with(r#"{"exp": 1}"#, None, None).check(), Ok(()));
}

#[test]
fn a_private_key_is_read_as_programs_write_it() {
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let rsa = pem("PRIVATE KEY", rsa.as_der().unwrap().as_ref());
    let curve = EcdsaKeyPair::generate(&signature::ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
    let sec1: EcPrivateKeyRfc5915Der<'_> = curve.private_key().as_der().unwrap();
    let sec1 = pem("EC PRIVATE KEY", sec1.as_ref());
    let curve = pem("PRIVATE KEY", curve.to_pkcs8v1().unwrap().as_ref());
    let problem = |algorithm, key: &str| Jwt::new(says(algorithm, "{}"), key).err();

    assert_eq!(problem(JwtAlgorithm::Rs256, &rsa), None);
    assert_eq!(problem(JwtAlgorithm::Ps512, &rsa), None);
    // As Windows ends its lines, and with what is written before a key.
    let in_windows = format!("Bag Attributes\r\n{}\r\n", rsa.replace('\n', "\r\n"));
    assert_eq!(problem(JwtAlgorithm::Rs256, &in_windows), None);
    assert_eq!(problem(JwtAlgorithm::Es256, &curve), None);
    assert_eq!(problem(JwtAlgorithm::Es256, &sec1), None);

    let another = Some(JwtProblem::AnotherKey);
    assert_eq!(problem(JwtAlgorithm::Es256, &rsa), another);
    assert_eq!(problem(JwtAlgorithm::Rs256, &curve), another);
    assert_eq!(problem(JwtAlgorithm::Rs256, &sec1), another);
    // Of another curve.
    assert_eq!(problem(JwtAlgorithm::Es384, &curve), another);
    assert_eq!(problem(JwtAlgorithm::Es512, &sec1), another);
    let damaged = pem("PRIVATE KEY", b"nothing");
    assert_eq!(problem(JwtAlgorithm::Rs256, &damaged), another);
}

#[test]
fn what_is_no_key_is_told_without_it() {
    let locked = pem("ENCRYPTED PRIVATE KEY", b"0");
    let old = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\nMA==\n\
               -----END RSA PRIVATE KEY-----";
    let public = pem("PUBLIC KEY", b"0");
    for (algorithm, key, problem) in [
        (JwtAlgorithm::Hs256, "", JwtProblem::NoKey),
        (JwtAlgorithm::Hs256, " \n", JwtProblem::NoKey),
        (JwtAlgorithm::Es256, "", JwtProblem::NoKey),
        (JwtAlgorithm::Rs256, "h1dden", JwtProblem::NotPrivateKey),
        (JwtAlgorithm::Rs256, &public, JwtProblem::NotPrivateKey),
        (JwtAlgorithm::Rs256, &locked, JwtProblem::KeyWithPassword),
        (JwtAlgorithm::Es256, old, JwtProblem::KeyWithPassword),
    ] {
        let found = Jwt::new(says(algorithm, "{}"), key).err();
        assert_eq!(found, Some(problem), "{key}");
        assert!(!problem.to_string().contains("h1dden"));
    }
}

/// In what is only looked at there is no key: nothing can be sent with it.
#[test]
fn one_that_is_only_seen_signs_nothing() {
    let seen = Jwt::to_be_seen(says(JwtAlgorithm::Hs256, "{}"));
    assert!(seen.sign(UNIX_EPOCH).is_err());
}
