//! What says that an answer is of this send: `state`, which comes back with it, and PKCE
//! (RFC 7636), without which the code is worth nothing to whoever takes it.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Of one login, and never used again. It has no `Debug`.
pub(super) struct Proof {
    pub state: String,
    pub verifier: String,
}

impl Proof {
    /// `None`: the system gives nothing at random, and then nothing can be proved.
    pub fn new() -> Option<Self> {
        Some(Self {
            state: random()?,
            verifier: random()?,
        })
    }

    /// `S256`: what goes by the browser, which does not say the verifier.
    pub fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// 32 bytes, as 43 characters that an address has as they are.
fn random() -> Option<String> {
    let mut bytes = [0; 32];
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.secure_random.fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

/// Whether both are the same, in a time that does not say how much of them is.
pub(super) fn is_same(one: &str, other: &str) -> bool {
    one.len() == other.len()
        && one
            .bytes()
            .zip(other.bytes())
            .fold(0, |differ, (a, b)| differ | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_the_one_of_the_standard() {
        // RFC 7636, appendix B.
        let proof = Proof {
            state: String::new(),
            verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_owned(),
        };
        assert_eq!(
            proof.challenge(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn no_two_logins_share_anything() {
        let all: Vec<Proof> = (0..50).map(|_| Proof::new().unwrap()).collect();
        let mut seen = std::collections::BTreeSet::new();
        for proof in &all {
            for own in [&proof.state, &proof.verifier] {
                assert_eq!(own.len(), 43);
                assert!(seen.insert(own.clone()));
            }
        }
    }

    #[test]
    fn a_state_is_the_same_only_whole() {
        assert!(is_same("abc", "abc"));
        for other in ["", "ab", "abd", "abcd", "ABC"] {
            assert!(!is_same("abc", other), "{other}");
        }
    }
}
