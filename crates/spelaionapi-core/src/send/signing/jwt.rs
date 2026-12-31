//! A JSON Web Token (RFC 7519), signed for each send: what the person wrote in its claims and in
//! its header, with the time of the send if it is asked for.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    self, EcdsaKeyPair, EcdsaSigningAlgorithm, RsaKeyPair, RsaSignatureEncoding,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject as _;
use serde_json::{Map, Value};

use super::{NotSigned, Token};
use crate::collections::JwtAlgorithm;

/// Why a token cannot be made. It says nothing of what is written there: it may be a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JwtProblem {
    #[error("its claims are not a JSON object")]
    Claims,
    #[error("its header is not a JSON object")]
    Header,
    /// The server would read it with another one.
    #[error("its header says `alg`, which is what `algorithm` says")]
    AlgorithmInHeader,
    #[error("its claims say `iat` or `exp`, and `expires_in` says them too")]
    TimesTwice,
    #[error("it lasts no time: `expires_in` is in seconds, from 1")]
    NoTime,
    #[error("its key is empty")]
    NoKey,
    #[error("there is no private key in its key, written as PEM")]
    NotPrivateKey,
    #[error("its private key has a password, and this version cannot ask for it")]
    KeyWithPassword,
    /// Of another kind or of another curve, or of RSA with less than 2048 bits.
    #[error("its key is not one for its algorithm")]
    AnotherKey,
}

/// What a token says, before it is signed.
pub(in crate::send) struct Says {
    pub algorithm: JwtAlgorithm,
    /// A JSON object, as the person wrote it: what is signed is what is written.
    pub claims: String,
    pub header: Option<String>,
    /// In seconds, from the moment of the send.
    pub expires_in: Option<u32>,
}

/// It has the key: it has no `Debug`.
pub(in crate::send) struct Jwt {
    says: Says,
    signer: Signer,
}

enum Signer {
    Hmac(hmac::Key),
    Rsa(&'static RsaSignatureEncoding, RsaKeyPair),
    Ecdsa(EcdsaKeyPair),
    /// The token is only looked at: no secret was read, and nothing can be signed.
    None,
}

/// How each algorithm signs (RFC 7518).
enum Way {
    Hmac(hmac::Algorithm),
    Rsa(&'static RsaSignatureEncoding),
    Ecdsa(&'static EcdsaSigningAlgorithm),
}

fn way(algorithm: JwtAlgorithm) -> Way {
    match algorithm {
        JwtAlgorithm::Hs256 => Way::Hmac(hmac::HMAC_SHA256),
        JwtAlgorithm::Hs384 => Way::Hmac(hmac::HMAC_SHA384),
        JwtAlgorithm::Hs512 => Way::Hmac(hmac::HMAC_SHA512),
        JwtAlgorithm::Rs256 => Way::Rsa(&signature::RSA_PKCS1_SHA256),
        JwtAlgorithm::Rs384 => Way::Rsa(&signature::RSA_PKCS1_SHA384),
        JwtAlgorithm::Rs512 => Way::Rsa(&signature::RSA_PKCS1_SHA512),
        JwtAlgorithm::Ps256 => Way::Rsa(&signature::RSA_PSS_SHA256),
        JwtAlgorithm::Ps384 => Way::Rsa(&signature::RSA_PSS_SHA384),
        JwtAlgorithm::Ps512 => Way::Rsa(&signature::RSA_PSS_SHA512),
        JwtAlgorithm::Es256 => Way::Ecdsa(&signature::ECDSA_P256_SHA256_FIXED_SIGNING),
        JwtAlgorithm::Es384 => Way::Ecdsa(&signature::ECDSA_P384_SHA384_FIXED_SIGNING),
        JwtAlgorithm::Es512 => Way::Ecdsa(&signature::ECDSA_P521_SHA512_FIXED_SIGNING),
    }
}

impl Says {
    /// Whether a token can say it.
    pub fn check(&self) -> Result<(), JwtProblem> {
        let claims = object(&self.claims).ok_or(JwtProblem::Claims)?;
        let says_when = claims.contains_key("iat") || claims.contains_key("exp");
        match self.expires_in {
            Some(0) => return Err(JwtProblem::NoTime),
            Some(_) if says_when => return Err(JwtProblem::TimesTwice),
            Some(_) | None => {}
        }
        let header = self.header.as_deref().map(object);
        match header {
            Some(None) => Err(JwtProblem::Header),
            Some(Some(header)) if header.contains_key("alg") => Err(JwtProblem::AlgorithmInHeader),
            Some(Some(_)) | None => Ok(()),
        }
    }

    /// `{"alg":"HS256","typ":"JWT"}`, and what the person adds to it.
    fn whole_header(&self) -> String {
        let own = self.header.as_deref().unwrap_or("{}");
        let algorithm = self.algorithm.name();
        let says_kind = object(own).is_some_and(|own| own.contains_key("typ"));
        let kind = if says_kind { "" } else { r#","typ":"JWT""# };
        with_first(own, &format!(r#""alg":"{algorithm}"{kind}"#))
    }

    fn claims_at(&self, at: SystemTime) -> String {
        let Some(expires_in) = self.expires_in else {
            return self.claims.clone();
        };
        let seconds = |at: SystemTime| at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let ends = at + Duration::from_secs(expires_in.into());
        let times = format!(r#""iat":{},"exp":{}"#, seconds(at), seconds(ends));
        with_first(&self.claims, &times)
    }
}

/// `text`, if it is a JSON object: its names, as a server reads them.
fn object(text: &str) -> Option<Map<String, Value>> {
    serde_json::from_str(text).ok()
}

/// `text`, which is a JSON object, with `first` before the rest. The rest is not written again:
/// a number of many digits stays as it is.
fn with_first(text: &str, first: &str) -> String {
    let text = text.trim();
    let rest = text.strip_prefix('{').unwrap_or(text).trim_start();
    let sign = if rest.starts_with('}') { "" } else { "," };
    format!("{{{first}{sign}{rest}")
}

impl Jwt {
    pub fn new(says: Says, key: &str) -> Result<Self, JwtProblem> {
        says.check()?;
        let signer = Signer::read(says.algorithm, key)?;
        Ok(Self { says, signer })
    }

    /// One whose key was not read.
    pub fn to_be_seen(says: Says) -> Self {
        let signer = Signer::None;
        Self { says, signer }
    }

    pub(super) fn sign(&self, at: SystemTime) -> Result<Token, NotSigned> {
        let encoded = |text: &str| URL_SAFE_NO_PAD.encode(text);
        let (header, claims) = (self.says.whole_header(), self.says.claims_at(at));
        let signed = format!("{}.{}", encoded(&header), encoded(&claims));
        let signature = self.signer.sign(signed.as_bytes())?;
        let signature = URL_SAFE_NO_PAD.encode(signature);
        Ok(Token {
            whole: format!("{signed}.{signature}"),
            signature,
        })
    }
}

impl Signer {
    fn read(algorithm: JwtAlgorithm, key: &str) -> Result<Self, JwtProblem> {
        if key.trim().is_empty() {
            return Err(JwtProblem::NoKey);
        }
        let another = |_| JwtProblem::AnotherKey;
        Ok(match way(algorithm) {
            Way::Hmac(algorithm) => Self::Hmac(hmac::Key::new(algorithm, key.as_bytes())),
            Way::Rsa(encoding) => {
                let pair = match private_key(key)? {
                    PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
                    PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
                    // Of a curve. It is not our enum, and it can have more.
                    _ => return Err(JwtProblem::AnotherKey),
                };
                Self::Rsa(encoding, pair.map_err(another)?)
            }
            Way::Ecdsa(algorithm) => {
                let pair = match private_key(key)? {
                    PrivateKeyDer::Pkcs8(key) => {
                        EcdsaKeyPair::from_pkcs8(algorithm, key.secret_pkcs8_der())
                    }
                    PrivateKeyDer::Sec1(key) => {
                        EcdsaKeyPair::from_private_key_der(algorithm, key.secret_sec1_der())
                    }
                    // Of RSA. It is not our enum, and it can have more.
                    _ => return Err(JwtProblem::AnotherKey),
                };
                Self::Ecdsa(pair.map_err(another)?)
            }
        })
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, NotSigned> {
        let random = SystemRandom::new();
        match self {
            Self::Hmac(key) => Ok(hmac::sign(key, message).as_ref().to_vec()),
            Self::Rsa(encoding, pair) => {
                let mut signature = vec![0; pair.public_modulus_len()];
                pair.sign(*encoding, &random, message, &mut signature)
                    .map_err(|_| NotSigned)?;
                Ok(signature)
            }
            Self::Ecdsa(pair) => {
                let signature = pair.sign(&random, message).map_err(|_| NotSigned)?;
                Ok(signature.as_ref().to_vec())
            }
            Self::None => Err(NotSigned),
        }
    }
}

fn private_key(text: &str) -> Result<PrivateKeyDer<'static>, JwtProblem> {
    PrivateKeyDer::from_pem_slice(text.as_bytes()).map_err(|_| {
        let has_password = ["BEGIN ENCRYPTED PRIVATE KEY", "Proc-Type: 4,ENCRYPTED"];
        if has_password.iter().any(|words| text.contains(words)) {
            JwtProblem::KeyWithPassword
        } else {
            JwtProblem::NotPrivateKey
        }
    })
}

#[cfg(test)]
mod tests;
