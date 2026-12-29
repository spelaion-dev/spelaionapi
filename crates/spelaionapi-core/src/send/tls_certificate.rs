//! The public key of a certificate of any version. `webpki`, which rustls reads them with, takes
//! only version 3, and nobody asked it to vouch for these: a server that is not verified, and
//! this side's own certificate.

use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature_with_raw_key};
use rustls::pki_types::SubjectPublicKeyInfoDer;
use rustls::{CertificateError, DigitallySignedStruct, Error, PeerMisbehaved};

pub(super) const SEQUENCE: u8 = 0x30;
const BIT_STRING: u8 = 0x03;
/// The version, which one of version 1 does not say.
pub(super) const VERSION: u8 = 0xA0;

/// The `SubjectPublicKeyInfo` of a certificate (RFC 5280).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PublicKey<'a> {
    /// All of it.
    pub whole: &'a [u8],
    /// What is in its `AlgorithmIdentifier`.
    algorithm: &'a [u8],
    key: &'a [u8],
}

impl<'a> PublicKey<'a> {
    pub fn of(certificate: &'a [u8]) -> Result<Self, Error> {
        read(certificate).ok_or_else(|| CertificateError::BadEncoding.into())
    }

    /// Whether who has the key of this one signed `message`, as TLS 1.2 says.
    pub fn verify_tls12(
        &self,
        message: &[u8],
        signed: &DigitallySignedStruct,
        algorithms: &WebPkiSupportedAlgorithms,
    ) -> Result<(), Error> {
        let mut of_the_scheme = algorithms
            .mapping
            .iter()
            .filter(|(scheme, _)| *scheme == signed.scheme)
            .flat_map(|(_, algorithms)| *algorithms)
            .peekable();
        if of_the_scheme.peek().is_none() {
            return Err(PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme.into());
        }
        // One scheme can be of keys of several curves.
        of_the_scheme
            .find(|one| one.public_key_alg_id().as_ref() == self.algorithm)
            .and_then(|one| {
                let signature = signed.signature();
                one.verify_signature(self.key, message, signature).ok()
            })
            .ok_or_else(|| CertificateError::BadSignature.into())
    }

    /// The same, as TLS 1.3 says.
    pub fn verify_tls13(
        &self,
        message: &[u8],
        signed: &DigitallySignedStruct,
        algorithms: &WebPkiSupportedAlgorithms,
    ) -> Result<(), Error> {
        let key = SubjectPublicKeyInfoDer::from(self.whole);
        verify_tls13_signature_with_raw_key(message, &key, signed, algorithms).map(|_| ())
    }
}

fn read(certificate: &[u8]) -> Option<PublicKey<'_>> {
    let mut outside = certificate;
    let mut signed = next(&mut outside)?.of(SEQUENCE)?;
    let mut inside = next(&mut signed)?.of(SEQUENCE)?;
    if inside.first() == Some(&VERSION) {
        next(&mut inside)?;
    }
    // Its number, how it is signed, who issued it, its dates and whose it is.
    for _ in 0..5 {
        next(&mut inside)?;
    }
    let info = next(&mut inside)?;
    let mut parts = info.of(SEQUENCE)?;
    let algorithm = next(&mut parts)?.of(SEQUENCE)?;
    let bits = next(&mut parts)?.of(BIT_STRING)?;
    // How many bits of the last byte are not of it: a key has whole bytes.
    let (0, key) = bits.split_first()? else {
        return None;
    };
    Some(PublicKey {
        whole: info.whole,
        algorithm,
        key,
    })
}

/// A value of a DER.
pub(super) struct Value<'a> {
    pub tag: u8,
    whole: &'a [u8],
    pub inside: &'a [u8],
}

impl<'a> Value<'a> {
    pub fn of(&self, tag: u8) -> Option<&'a [u8]> {
        (self.tag == tag).then_some(self.inside)
    }
}

/// Takes the value that `from` starts with.
pub(super) fn next<'a>(from: &mut &'a [u8]) -> Option<Value<'a>> {
    let all = *from;
    let (&tag, after) = all.split_first()?;
    let (&first, after) = after.split_first()?;
    let (len, inside) = if first < 0x80 {
        (usize::from(first), after)
    } else {
        // In as many bytes as it says. No certificate needs more than four.
        let count = usize::from(first & 0x7F);
        if !(1..=4).contains(&count) {
            return None;
        }
        let (len, after) = after.split_at_checked(count)?;
        let len = len.iter().try_fold(0_usize, |len, byte| {
            len.checked_mul(256)?.checked_add(usize::from(*byte))
        })?;
        (len, after)
    };
    let (inside, rest) = inside.split_at_checked(len)?;
    *from = rest;
    let whole = &all[..all.len() - rest.len()];
    Some(Value { tag, whole, inside })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_that_is_cut_or_changed_is_an_error_and_not_a_panic() {
        let key = rcgen::KeyPair::generate().unwrap();
        let params = rcgen::CertificateParams::new(Vec::new()).unwrap();
        let whole = params.self_signed(&key).unwrap().der().to_vec();
        let found = PublicKey::of(&whole).unwrap();
        assert!(whole.windows(found.whole.len()).any(|at| at == found.whole));
        for end in 0..whole.len() {
            assert!(PublicKey::of(&whole[..end]).is_err());
        }
        for at in 0..whole.len() {
            for byte in [0, 0x7F, 0x80, 0x84, 0xFF] {
                let mut changed = whole.clone();
                changed[at] = byte;
                let _ = PublicKey::of(&changed);
            }
        }
    }
}
