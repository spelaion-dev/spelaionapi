//! A client certificate and its key, out of what their files have: PEM, or a `.pfx` with both.
//! And what opens the ones that have a password. A file can come from anybody, and says itself
//! how much work it takes to be opened: that is looked at before any of it is done.

use std::cmp::Reverse;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::Decryptor;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{
    BlockCipherDecrypt, BlockModeDecrypt as _, InvalidLength, KeyInit, KeyIvInit as _,
};
use p12_keystore::error::Error as PfxError;
use p12_keystore::{CertificateBag, Pkcs12Archive, Pkcs12Limits};
use pkcs8::der::asn1::AnyRef;
use pkcs8::der::{self, Decode as _, ErrorKind, Reader as _, SliceReader};
use pkcs8::pkcs5::{self, EncryptionScheme, pbes2};
use pkcs8::spki::AlgorithmIdentifierRef;
use pkcs8::{EncryptedPrivateKeyInfoRef, Error as KeyError};
use rustls::pki_types::pem::PemObject as _;
use spelaion_files::Secret;
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::ParsedExtension;
use x509_parser::prelude::FromDer as _;

use super::tls_files::{TlsFileProblem, certificates_in};
use crate::send::{CertificateDer, ClientIdentity, IdentityProblem, PrivateKeyDer};

/// A `.pfx` has one certificate, its key and the ones that sign it: a few thousand bytes.
const MOST_BYTES_OF_A_PFX: usize = 1024 * 1024;

/// How many certificates and keys are looked at in one.
const MOST_IN_A_PFX: usize = 50;

/// How many times a password is worked on to make one key of it: some tenths of a second. The
/// programs that write these files do it from 2048 to 600 000 times. With `scrypt` it is also what
/// says how much memory it takes, of 128 bytes each: 128 MiB. A `.pfx` has some keys to make, and is
/// tried without the password too: a send with two written to take as long as they can takes some
/// eight seconds.
const MOST_ROUNDS: u64 = 1024 * 1024;

/// What is in the file of a client certificate, and in the one of its key if it is another.
pub(super) struct ClientFiles {
    certificate: Vec<u8>,
    key: Option<Vec<u8>>,
}

/// Which of the two files it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Certificate,
    Key,
}

/// Why a file is not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NotOpened {
    /// It has a password, which is not known.
    NeedsPassword,
    Problem(TlsFileProblem),
}

impl From<TlsFileProblem> for NotOpened {
    fn from(problem: TlsFileProblem) -> Self {
        Self::Problem(problem)
    }
}

/// The certificates of a file.
enum Certificates {
    /// As a PEM has them: the client's own, and then the ones that sign it.
    InOrder(Vec<CertificateDer<'static>>),
    /// As a `.pfx` has them.
    InAnyOrder(Vec<CertificateBag>),
}

/// A private key.
struct Key {
    der: PrivateKeyDer<'static>,
    /// What a `.pfx` calls it: its certificate has the same.
    called: Option<Vec<u8>>,
}

/// One certificate of a `.pfx`, and what it says.
struct Candidate<'a> {
    bag: &'a CertificateBag,
    says: X509Certificate<'a>,
}

impl ClientFiles {
    /// `key` is `None` when it is in the same file.
    pub fn new(certificate: Vec<u8>, key: Option<Vec<u8>>) -> Self {
        Self { certificate, key }
    }

    /// Who this side is. With no `password`, it says whether one is needed; with one that is not
    /// needed, it is not looked at.
    pub fn open(&self, password: Option<&Secret>) -> Result<ClientIdentity, (Part, NotOpened)> {
        let of = |part| move |told| (part, told);
        let first = Content::of(&self.certificate, password).map_err(of(Part::Certificate))?;
        let certificates = first
            .certificates()
            .map_err(|problem| (Part::Certificate, problem.into()))?;
        let keys = match &self.key {
            None => first.keys(password),
            Some(key) => Content::of(key, password).and_then(|key| key.keys(password)),
        };
        let keys = keys.map_err(of(Part::Key))?;
        identity(&certificates, keys).map_err(|problem| {
            let part = match problem {
                IdentityProblem::AnotherKey | IdentityProblem::BadKey => Part::Key,
                IdentityProblem::BadCertificate => Part::Certificate,
            };
            (part, TlsFileProblem::Identity(problem).into())
        })
    }
}

/// What a file has, by what is written in it: its name says nothing.
enum Content<'a> {
    /// Or anything that is no `.pfx`.
    Pem(&'a [u8]),
    Pfx(Pkcs12Archive),
}

impl<'a> Content<'a> {
    fn of(bytes: &'a [u8], password: Option<&Secret>) -> Result<Self, NotOpened> {
        if is_pfx(bytes) {
            open_pfx(bytes, password).map(Self::Pfx)
        } else {
            Ok(Self::Pem(bytes))
        }
    }

    fn certificates(&self) -> Result<Certificates, TlsFileProblem> {
        match self {
            Self::Pem(text) => certificates_in(text).map(Certificates::InOrder),
            Self::Pfx(pfx) if pfx.certs.is_empty() => Err(TlsFileProblem::NoCertificate),
            Self::Pfx(pfx) => Ok(Certificates::InAnyOrder(pfx.certs.clone())),
        }
    }

    fn keys(&self, password: Option<&Secret>) -> Result<Vec<Key>, NotOpened> {
        match self {
            Self::Pem(text) => Ok(vec![Key {
                der: key_in_pem(text, password)?,
                called: None,
            }]),
            Self::Pfx(pfx) if pfx.keys.is_empty() => Err(TlsFileProblem::NoKey.into()),
            Self::Pfx(pfx) => {
                let keys = pfx.keys.iter().map(|one| Key {
                    der: PrivateKeyDer::Pkcs8(one.key.as_der().to_vec().into()),
                    called: one.local_key_id.as_ref().map(|id| id.as_ref().to_vec()),
                });
                Ok(keys.collect())
            }
        }
    }
}

/// The first of `keys` that is of one of the certificates.
fn identity(
    certificates: &Certificates,
    keys: Vec<Key>,
) -> Result<ClientIdentity, IdentityProblem> {
    let mut told = None;
    for key in keys {
        let made = match certificates {
            Certificates::InOrder(chain) => ClientIdentity::new(chain.clone(), key.der),
            Certificates::InAnyOrder(all) => {
                chain_of(all, &key).and_then(|chain| ClientIdentity::new(chain, key.der))
            }
        };
        match made {
            Ok(identity) => return Ok(identity),
            Err(problem) => told = told.or(Some(problem)),
        }
    }
    Err(told.unwrap_or(IdentityProblem::BadKey))
}

/// The certificate of `key`, and each one that signs the one before it. A renewed one can be beside
/// the one before it, with the same key.
fn chain_of(
    all: &[CertificateBag],
    key: &Key,
) -> Result<Vec<CertificateDer<'static>>, IdentityProblem> {
    let read = |bag| Candidate::read(bag).ok_or(IdentityProblem::BadCertificate);
    let mut left: Vec<Candidate<'_>> = all.iter().map(read).collect::<Result<_, _>>()?;
    let mut told = IdentityProblem::AnotherKey;
    let own = best(&left, |one| {
        if let Err(problem) = ClientIdentity::new(vec![one.der()], key.der.clone_key()) {
            told = problem;
            return None;
        }
        // The date goes first: OpenSSL marks the first one that is of the key, also an old one.
        let is_called_so = key.called.is_some() && one.bag.local_key_id == key.called;
        Some((one.is_valid(), is_called_so, one.lasts_until()))
    });
    let mut last = left.remove(own.ok_or(told)?);
    let mut chain = vec![last.der()];
    while last.bag.cert.issuer() != last.bag.cert.subject()
        && let Some(signer) = best(&left, |one| {
            let is_sure = one.signed(&last)?;
            Some((is_sure, one.is_valid(), one.lasts_until()))
        })
    {
        last = left.remove(signer);
        chain.push(last.der());
    }
    Ok(chain)
}

/// Where the one that `how` says most of is, of the ones that it says something of. The first of
/// two that are as good.
fn best<T: Ord>(
    all: &[Candidate<'_>],
    mut how: impl FnMut(&Candidate<'_>) -> Option<T>,
) -> Option<usize> {
    let all = all.iter().map(&mut how).enumerate();
    let all = all.filter_map(|(at, how)| Some((how?, Reverse(at))));
    all.max().map(|(_, Reverse(at))| at)
}

impl<'a> Candidate<'a> {
    fn read(bag: &'a CertificateBag) -> Option<Self> {
        let (_, says) = X509Certificate::from_der(bag.cert.as_der()).ok()?;
        Some(Self { bag, says })
    }

    fn der(&self) -> CertificateDer<'static> {
        self.bag.cert.as_der().to_vec().into()
    }

    /// Whether it is of today.
    fn is_valid(&self) -> bool {
        self.says.validity().is_valid()
    }

    fn lasts_until(&self) -> i64 {
        self.says.validity().not_after.timestamp()
    }

    /// Whether it is sure that this one signed `other`, or only may have; `None` if it did not. Two
    /// can have the same name. What tells them apart is the signature, and what each one says that
    /// the key is called where it is of a kind that is not known here.
    fn signed(&self, other: &Candidate<'_>) -> Option<bool> {
        if self.bag.cert.subject() != other.bag.cert.issuer() {
            return None;
        }
        let signed = other.says.verify_signature(Some(self.says.public_key()));
        if signed.is_ok() {
            return Some(true);
        }
        let own = self.says.iter_extensions().find_map(|one| {
            if let ParsedExtension::SubjectKeyIdentifier(id) = one.parsed_extension() {
                Some(id.0)
            } else {
                None
            }
        });
        let theirs = other.says.iter_extensions().find_map(|one| {
            if let ParsedExtension::AuthorityKeyIdentifier(id) = one.parsed_extension() {
                id.key_identifier.as_ref().map(|id| id.0)
            } else {
                None
            }
        });
        let is_another = own.is_some() && theirs.is_some() && own != theirs;
        (!is_another).then_some(false)
    }
}

/// Whether `bytes` start as a `.pfx` does: a sequence of a length that is not short, and its
/// version, 3. No text starts so, nor a certificate or a key without PEM.
fn is_pfx(bytes: &[u8]) -> bool {
    match bytes {
        [0x30, length @ 0x80..=0x84, rest @ ..] => rest
            .get(usize::from(length - 0x80)..)
            .is_some_and(|inside| inside.starts_with(&[2, 1, 3])),
        _ => false,
    }
}

/// Whether a `.pfx` has what tells that a password is not its own. Without it, what a wrong one
/// makes of the file is noise.
fn has_mac(pfx: &[u8]) -> der::Result<bool> {
    AnyRef::from_der(pfx)?.sequence(|inside| {
        let (_version, _content) = (AnyRef::decode(inside)?, AnyRef::decode(inside)?);
        let has = !inside.is_finished();
        if has {
            AnyRef::decode(inside)?;
        }
        Ok::<_, der::Error>(has)
    })
}

fn open_pfx(bytes: &[u8], password: Option<&Secret>) -> Result<Pkcs12Archive, NotOpened> {
    if bytes.len() > MOST_BYTES_OF_A_PFX {
        return Err(TlsFileProblem::NotAFile.into());
    }
    let has_mac = has_mac(bytes).map_err(|_| TlsFileProblem::BadPfx)?;
    // What tells the password, the certificates and the key have one each, and an empty password
    // is tried in two ways. No program writes one with `scrypt`.
    let limits = Pkcs12Limits::default()
        .max_kdf_cost(4 * MOST_ROUNDS)
        .allow_scrypt(false);
    let open = |password: &str| {
        let opened = Pkcs12Archive::from_pkcs12_with_limits(bytes, password, &limits);
        match opened {
            Ok(pfx) if pfx.keys.len() + pfx.certs.len() > MOST_IN_A_PFX => {
                Err(TlsFileProblem::TooMuchWork.into())
            }
            Ok(pfx) => Ok(pfx),
            Err(error) => Err(why_not_opened(error, has_mac)),
        }
    };
    // One without a password has an empty one.
    let Some(password) = password else {
        return open("");
    };
    // In a `.pfx` it is written in characters of 16 bits: one with others opens none.
    let password = password.expose();
    let can_be = password.chars().all(|c| u32::from(c) <= 0xFFFF);
    let opened = if can_be {
        open(password)
    } else {
        Err(NotOpened::NeedsPassword)
    };
    match opened {
        Err(NotOpened::NeedsPassword) => open("").map_err(not_that_one),
        opened => opened,
    }
}

/// Of what was opened with a password.
fn not_that_one(told: NotOpened) -> NotOpened {
    match told {
        NotOpened::NeedsPassword => TlsFileProblem::WrongPassword.into(),
        problem @ NotOpened::Problem(_) => problem,
    }
}

fn why_not_opened(error: PfxError, has_mac: bool) -> NotOpened {
    let problem = match error {
        PfxError::MacError(_) | PfxError::UnpadError => return NotOpened::NeedsPassword,
        PfxError::Pkcs5Error(said) if said == pkcs5::Error::DecryptFailed.to_string() => {
            return NotOpened::NeedsPassword;
        }
        PfxError::Pkcs5Error(_)
        | PfxError::UnsupportedEncryptionScheme
        | PfxError::UnsupportedMacAlgorithm => TlsFileProblem::UnknownEncryption,
        PfxError::DerError(error) if is_unknown(&error) => TlsFileProblem::UnknownEncryption,
        PfxError::InvalidParameters => TlsFileProblem::TooMuchWork,
        PfxError::DerError(_)
        | PfxError::X509Error(_)
        | PfxError::InvalidPrivateKey
        | PfxError::InvalidVersion
        | PfxError::InvalidData
            if !has_mac =>
        {
            return NotOpened::NeedsPassword;
        }
        PfxError::DerError(_)
        | PfxError::X509Error(_)
        | PfxError::InvalidPrivateKey
        | PfxError::InvalidVersion
        | PfxError::InvalidData
        | PfxError::InvalidLength
        | PfxError::IoError(_)
        | PfxError::UnsupportedContentType
        | PfxError::UnsupportedCertificateType => TlsFileProblem::BadPfx,
    };
    problem.into()
}

/// Whether it names an algorithm that is not known here.
fn is_unknown(error: &der::Error) -> bool {
    matches!(error.kind(), ErrorKind::OidUnknown { .. })
}

/// The private key of a PEM: the first one without a password or, if none is, the first that has
/// one.
fn key_in_pem(text: &[u8], password: Option<&Secret>) -> Result<PrivateKeyDer<'static>, NotOpened> {
    if let Ok(key) = PrivateKeyDer::from_pem_slice(text) {
        return Ok(key);
    }
    let text = String::from_utf8_lossy(text);
    let locked = LockedKey::in_pem(&text).ok_or(TlsFileProblem::NoKey)?;
    let password = password.ok_or(NotOpened::NeedsPassword)?;
    locked.open(password).map_err(not_that_one)
}

const DAMAGED: TlsFileProblem = TlsFileProblem::Identity(IdentityProblem::BadKey);

/// A private key that has a password, as a PEM has it.
struct LockedKey {
    kind: String,
    /// `AES-256-CBC,<in hexadecimal>`: how it is locked when it says so outside, as OpenSSL wrote
    /// them before PKCS#8.
    outside: Option<String>,
    /// In Base64.
    inside: String,
}

impl LockedKey {
    fn in_pem(text: &str) -> Option<Self> {
        let mut rest = text;
        loop {
            let (_, after) = rest.split_once("-----BEGIN ")?;
            let (kind, after) = after.split_once("-----")?;
            let (within, after) = after.split_once(&format!("-----END {kind}-----"))?;
            rest = after;
            let (heads, inside): (Vec<&str>, Vec<&str>) =
                within.lines().partition(|line| line.contains(':'));
            let outside = heads
                .iter()
                .find_map(|head| head.trim().strip_prefix("DEK-Info:"))
                .map(|how| how.trim().to_owned());
            if kind == "ENCRYPTED PRIVATE KEY" || (kind.ends_with("KEY") && outside.is_some()) {
                return Some(Self {
                    kind: kind.to_owned(),
                    outside,
                    inside: inside.iter().map(|line| line.trim()).collect(),
                });
            }
        }
    }

    fn open(&self, password: &Secret) -> Result<PrivateKeyDer<'static>, NotOpened> {
        let locked = STANDARD.decode(&self.inside).map_err(|_| DAMAGED)?;
        let password = password.expose().as_bytes();
        let Some(how) = &self.outside else {
            let key = open_pkcs8(&locked, password)?;
            return Ok(PrivateKeyDer::Pkcs8(key.into()));
        };
        let key = open_old(how, locked, password)?;
        match self.kind.as_str() {
            "RSA PRIVATE KEY" => Ok(PrivateKeyDer::Pkcs1(key.into())),
            "EC PRIVATE KEY" => Ok(PrivateKeyDer::Sec1(key.into())),
            _ => Err(DAMAGED.into()),
        }
    }
}

/// Whether a key is whole and locked in one of the ways of before PBES2.
fn is_of_another_scheme(locked: &[u8]) -> bool {
    let scheme = AnyRef::from_der(locked).and_then(|key| {
        key.sequence(|inside| {
            let how = AlgorithmIdentifierRef::decode(inside)?;
            drained(inside)?;
            Ok::<_, der::Error>(how.oid)
        })
    });
    scheme.is_ok_and(|oid| oid != pbes2::PBES2_OID)
}

fn open_pkcs8(locked: &[u8], password: &[u8]) -> Result<Vec<u8>, NotOpened> {
    let locked = EncryptedPrivateKeyInfoRef::from_der(locked).map_err(|error| {
        if is_unknown(&error) || is_of_another_scheme(locked) {
            TlsFileProblem::UnknownEncryption
        } else {
            DAMAGED
        }
    })?;
    // Not our enums: whoever makes them adds to them.
    let EncryptionScheme::Pbes2(how) = &locked.encryption_algorithm else {
        return Err(TlsFileProblem::UnknownEncryption.into());
    };
    let rounds = match &how.kdf {
        pbes2::Kdf::Pbkdf2(pbkdf2) => u64::from(pbkdf2.iteration_count),
        // It is a power of 2, and the crate does not look at whether it is 0 before it uses it.
        pbes2::Kdf::Scrypt(scrypt) if !scrypt.cost_parameter.is_power_of_two() => {
            return Err(DAMAGED.into());
        }
        pbes2::Kdf::Scrypt(scrypt) => scrypt
            .cost_parameter
            .saturating_mul(scrypt.block_size.into())
            .saturating_mul(scrypt.parallelization.into()),
        _ => return Err(TlsFileProblem::UnknownEncryption.into()),
    };
    if rounds > MOST_ROUNDS {
        return Err(TlsFileProblem::TooMuchWork.into());
    }
    match locked.decrypt(password) {
        Ok(key) => Ok(key.as_bytes().to_vec()),
        // Noise is no DER.
        Err(KeyError::EncryptedPrivateKey(pkcs5::Error::DecryptFailed) | KeyError::Asn1(_)) => {
            Err(NotOpened::NeedsPassword)
        }
        Err(KeyError::EncryptedPrivateKey(pkcs5::Error::UnsupportedAlgorithm { .. })) => {
            Err(TlsFileProblem::UnknownEncryption.into())
        }
        Err(_) => Err(DAMAGED.into()),
    }
}

/// `how` is what `DEK-Info` says. The key is made of the password once, whatever the file says.
fn open_old(how: &str, locked: Vec<u8>, password: &[u8]) -> Result<Vec<u8>, NotOpened> {
    let (cipher, iv) = how.split_once(',').ok_or(DAMAGED)?;
    let iv = from_hex(iv).filter(|iv| iv.len() >= 8).ok_or(DAMAGED)?;
    let key = |length: usize| {
        let mut key = Vec::new();
        let mut last = Vec::new();
        while key.len() < length {
            last = md5::compute([&last, password, &iv[..8]].concat()).to_vec();
            key.extend(&last);
        }
        key.truncate(length);
        key
    };
    let opened = match cipher {
        "AES-128-CBC" => unlocked::<aes::Aes128>(&key(16), &iv, locked),
        "AES-192-CBC" => unlocked::<aes::Aes192>(&key(24), &iv, locked),
        "AES-256-CBC" => unlocked::<aes::Aes256>(&key(32), &iv, locked),
        "DES-EDE3-CBC" => unlocked::<des::TdesEde3>(&key(24), &iv, locked),
        _ => return Err(TlsFileProblem::UnknownEncryption.into()),
    }
    .map_err(|_| DAMAGED)?;
    // Nothing else tells a wrong password: what it makes is noise, which is no DER.
    opened
        .filter(|key| AnyRef::from_der(key).is_ok_and(|key| key.sequence(drained).is_ok()))
        .ok_or(NotOpened::NeedsPassword)
}

/// `None` when `key`, which is of the right length, does not open it.
fn unlocked<C: BlockCipherDecrypt + KeyInit>(
    key: &[u8],
    iv: &[u8],
    mut locked: Vec<u8>,
) -> Result<Option<Vec<u8>>, InvalidLength> {
    let cipher = Decryptor::<C>::new_from_slices(key, iv)?;
    let opened = cipher.decrypt_padded::<Pkcs7>(&mut locked);
    Ok(opened.ok().map(<[u8]>::to_vec))
}

/// Reads whole values up to the end.
fn drained(inside: &mut SliceReader<'_>) -> der::Result<()> {
    while !inside.is_finished() {
        AnyRef::decode(inside)?;
    }
    Ok(())
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u32>> = text.trim().chars().map(|c| c.to_digit(16)).collect();
    let digits = digits?;
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    let byte = |[high, low]: &[u32; 2]| u8::try_from(high * 16 + low).ok();
    pairs.iter().map(byte).collect()
}
