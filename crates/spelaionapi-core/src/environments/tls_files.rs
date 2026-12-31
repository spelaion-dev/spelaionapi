//! The certificates and the private keys that an environment names: which ones it can, and their
//! files. A team's file never names one of the person's (ADR-004), and never turns the
//! verification of a server off.

use std::io;
use std::path::{Path, PathBuf};

use rustls::pki_types::pem::{self, PemObject};
use spelaion_files::secret_reading::SecretSources;
use spelaion_files::vars::{self, Variable};
use spelaion_files::{FileOf, Secret};

use super::folder::OpenEnvironment;
use super::model::Tls;
use super::preparing::{NotSent, persons_variables};
use super::reading::{EnvironmentProblem, InvalidEnvironment};
use crate::collections::{body_file_stays_inside, link_on_the_way, real_path};
use crate::send::{
    CertificateDer, ClientIdentity, DraftProblem, IdentityProblem, PrivateKeyDer, TlsSettings,
};
use crate::trust::{Vetted, file_item};

/// Far more than the certificates of one side take.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// Why a certificate or a key is not used. It says nothing of what is in its file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TlsFileProblem {
    #[error("one of its variables has no value")]
    NoValue,
    /// It would be looked for in the team's folder.
    #[error("each person's own file is named by its whole path")]
    NotWhole,
    #[error("it is not there")]
    NotThere,
    #[error("it is not a file, or it is too large to be a certificate or a key")]
    NotAFile,
    #[error("it is outside the team's environments")]
    Outside,
    #[error("it cannot be read: {detail}")]
    Unreadable { detail: String },
    #[error("there is no certificate in it, written as PEM")]
    NoCertificate,
    #[error("there is no private key in it, written as PEM")]
    NoKey,
    #[error("its private key has a password, and this version cannot ask for it")]
    KeyWithPassword,
    #[error("{0}")]
    Identity(IdentityProblem),
}

/// Whether an environment of `of`'s can say `tls`.
pub(super) fn check_tls(tls: &Tls, of: FileOf) -> Result<(), InvalidEnvironment> {
    let wrong = |field: &str, problem| {
        let field = format!("tls.{field}");
        Err(InvalidEnvironment { field, problem })
    };
    for (n, file) in tls.authorities.iter().enumerate() {
        let field = format!("authorities[{}]", n + 1);
        if file.trim().is_empty() {
            return wrong(&field, EnvironmentProblem::NoFile);
        }
        if of == FileOf::Team && !is_beside(file) {
            return wrong(&field, EnvironmentProblem::FileOutside);
        }
    }
    let identity = [
        ("client_certificate", &tls.client_certificate),
        ("client_key", &tls.client_key),
    ];
    for (field, file) in identity {
        if let Some(file) = file
            && let Err(problem) = check_persons_file(file, of)
        {
            return wrong(field, problem);
        }
    }
    match identity {
        [(field, Some(_)), (_, None)] | [(_, None), (field, Some(_))] => {
            return wrong(field, EnvironmentProblem::HalfIdentity);
        }
        [(_, Some(_)), (_, Some(_))] | [(_, None), (_, None)] => {}
    }
    if of == FileOf::Team && tls.is_unverified() {
        return wrong("verify", EnvironmentProblem::Unverified);
    }
    Ok(())
}

/// Whether an environment of `of`'s can name `file`, which is one of the person's.
pub(super) fn check_persons_file(file: &str, of: FileOf) -> Result<(), EnvironmentProblem> {
    if file.trim().is_empty() {
        return Err(EnvironmentProblem::NoFile);
    }
    let found = vars::variables(file).map_err(|_| EnvironmentProblem::NotReplaced)?;
    if of == FileOf::Team && !is_only(file, &found) {
        return Err(EnvironmentProblem::NotEachPersons);
    }
    Ok(())
}

/// Whether `file`, as it is written, is in the folder of the environments, or below.
fn is_beside(file: &str) -> bool {
    body_file_stays_inside("environments/_", file)
}

/// Whether `text` is one variable and nothing else.
fn is_only(text: &str, found: &[Variable]) -> bool {
    found.len() == 1 && text.starts_with("${") && text.find('}') == Some(text.len() - 1)
}

fn failed(file: &str) -> impl FnOnce(TlsFileProblem) -> NotSent + use<> {
    let file = file.to_owned();
    move |problem| NotSent::TlsFile { file, problem }
}

/// How a team's authority is told from the other files of its folder.
fn authority_item(file: &str) -> String {
    file_item("environments", file)
}

/// The authorities of `environment` and where they are, without the ones that it cannot name.
pub(super) fn authority_files(environment: &OpenEnvironment) -> Vec<(String, PathBuf)> {
    let files = environment.says.tls.iter().flat_map(|tls| &tls.authorities);
    let (folder, beside) = (environment.folder(), environment.beside());
    let at = |file: &String| {
        let path = authority(folder, &beside, environment.of(), file).ok()?;
        Some((authority_item(file), path))
    };
    files.filter_map(at).collect()
}

/// `vetted` is what a team's have to be: with none, no authority of a team is used.
fn authorities(
    environment: &OpenEnvironment,
    tls: &Tls,
    vetted: Option<&Vetted>,
) -> Result<Vec<CertificateDer<'static>>, NotSent> {
    let mut authorities = Vec::new();
    for file in &tls.authorities {
        let text = authority(
            environment.folder(),
            &environment.beside(),
            environment.of(),
            file,
        )
        .and_then(|path| read(&path))
        .map_err(failed(file))?;
        if environment.of() == FileOf::Team {
            let vetted = vetted.ok_or(DraftProblem::NotTrusted)?;
            vetted
                .check_bytes(authority_item(file), &text)
                .map_err(DraftProblem::FileNotTrusted)?;
        }
        authorities.extend(certificates_in(&text).map_err(failed(file))?);
    }
    Ok(authorities)
}

/// What `tls` says for what is sent in clear, which can be pointed to a server that is not: that
/// one is another, always verified and never told who this is.
pub(super) fn tls_after_clear(
    environment: &OpenEnvironment,
    tls: &Tls,
    vetted: Option<&Vetted>,
) -> Result<TlsSettings, NotSent> {
    Ok(TlsSettings {
        authorities: authorities(environment, tls, vetted)?,
        ..TlsSettings::default()
    })
}

/// What `tls` says, with its files read.
pub(super) fn tls_settings(
    environment: &OpenEnvironment,
    tls: &Tls,
    sources: &SecretSources,
    vetted: Option<&Vetted>,
) -> Result<TlsSettings, NotSent> {
    // Nobody is asked about a server that is not verified.
    let authorities = if tls.is_unverified() {
        Vec::new()
    } else {
        authorities(environment, tls, vetted)?
    };
    let identity = match (&tls.client_certificate, &tls.client_key) {
        (Some(certificate), Some(key)) => {
            let user = persons_variables(environment, [certificate, key].into_iter())?;
            let at = |file: &str| {
                let named = vars::expand(file, &user, sources.environment.as_ref())
                    .map_err(|_| TlsFileProblem::NoValue)?;
                persons_file(environment, &named)
            };
            let chain = at(certificate)
                .and_then(|path| certificates(&path))
                .map_err(failed(certificate))?;
            let private = at(key)
                .and_then(|path| private_key(&path))
                .map_err(failed(key))?;
            let identity = ClientIdentity::new(chain, private).map_err(|problem| {
                let file = match problem {
                    IdentityProblem::AnotherKey | IdentityProblem::BadKey => key,
                    IdentityProblem::BadCertificate => certificate,
                };
                failed(file)(TlsFileProblem::Identity(problem))
            })?;
            Some(identity)
        }
        // A file with only one of them does not load.
        (Some(_) | None, None) | (None, Some(_)) => None,
    };
    Ok(TlsSettings {
        authorities,
        identity,
        unverified: tls.is_unverified(),
    })
}

/// Where an authority is. A team's is in its folder, whatever links there are on the way.
/// `beside` is where the environments are, in `folder`.
fn authority(
    folder: &Path,
    beside: &Path,
    of: FileOf,
    file: &str,
) -> Result<PathBuf, TlsFileProblem> {
    let named = beside.join(file);
    match of {
        FileOf::Person => Ok(named),
        FileOf::Team => {
            if !is_beside(file) || link_on_the_way(beside).is_some() {
                return Err(TlsFileProblem::Outside);
            }
            // Each link is looked at before it is followed: one can go to another machine.
            let real = |path: &Path| {
                let real = real_path(path, folder).map_err(|error| unread(&error))?;
                real.ok_or(TlsFileProblem::Outside)
            };
            // What is opened is where the links end, and not a name that has them.
            let named = real(&named)?;
            if named.starts_with(real(beside)?) {
                Ok(named)
            } else {
                Err(TlsFileProblem::Outside)
            }
        }
    }
}

/// What is wrong with the authorities that a team's environment names, each by its file.
pub(super) fn check_authorities(
    folder: &Path,
    beside: &Path,
    tls: Option<&Tls>,
) -> Vec<(String, TlsFileProblem)> {
    let files = tls
        .map(|tls| tls.authorities.as_slice())
        .unwrap_or_default();
    let problem = |file: &String| {
        authority(folder, beside, FileOf::Team, file)
            .and_then(|path| certificates(&path))
            .err()
            .map(|problem| (file.clone(), problem))
    };
    files.iter().filter_map(problem).collect()
}

/// Where `file`, with nothing left to replace, is: from the person's own environment, or whole.
fn persons_file(environment: &OpenEnvironment, file: &str) -> Result<PathBuf, TlsFileProblem> {
    match environment.of() {
        FileOf::Person => Ok(environment.beside().join(file)),
        FileOf::Team if Path::new(file).is_absolute() => Ok(PathBuf::from(file)),
        FileOf::Team => Err(TlsFileProblem::NotWhole),
    }
}

/// What the file of a key has: `file` has nothing left to replace. Without the end of its last
/// line, which an editor writes and nobody sees.
pub(super) fn key_in(environment: &OpenEnvironment, file: &str) -> Result<Secret, TlsFileProblem> {
    let bytes = read(&persons_file(environment, file)?)?;
    let text = String::from_utf8(bytes).map_err(|_| TlsFileProblem::NoKey)?;
    let whole = text.strip_suffix('\n').unwrap_or(&text);
    let whole = whole.strip_suffix('\r').unwrap_or(whole);
    Ok(Secret::new(whole))
}

fn unread(error: &io::Error) -> TlsFileProblem {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => TlsFileProblem::NotThere,
        // Not our enum: the standard library adds to it.
        _ => TlsFileProblem::Unreadable {
            detail: error.to_string(),
        },
    }
}

/// Whether there is a file that could have a key. It is not opened.
pub(super) fn key_is_there(
    environment: &OpenEnvironment,
    file: &str,
) -> Result<(), TlsFileProblem> {
    check_is_file(&persons_file(environment, file)?)
}

fn check_is_file(path: &Path) -> Result<(), TlsFileProblem> {
    let meta = std::fs::metadata(path).map_err(|error| unread(&error))?;
    if !meta.is_file() || meta.len() > MOST_BYTES {
        return Err(TlsFileProblem::NotAFile);
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>, TlsFileProblem> {
    // Before opening it: a pipe would wait for somebody to write in it.
    check_is_file(path)?;
    std::fs::read(path).map_err(|error| unread(&error))
}

fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, TlsFileProblem> {
    certificates_in(&read(path)?)
}

fn certificates_in(text: &[u8]) -> Result<Vec<CertificateDer<'static>>, TlsFileProblem> {
    let found: Result<Vec<_>, pem::Error> = CertificateDer::pem_slice_iter(text).collect();
    match found {
        Ok(found) if !found.is_empty() => Ok(found),
        Ok(_) | Err(_) => Err(TlsFileProblem::NoCertificate),
    }
}

fn private_key(path: &Path) -> Result<PrivateKeyDer<'static>, TlsFileProblem> {
    let text = read(path)?;
    PrivateKeyDer::from_pem_slice(&text).map_err(|_| {
        let has = |words: &str| String::from_utf8_lossy(&text).contains(words);
        if has("BEGIN ENCRYPTED PRIVATE KEY") || has("Proc-Type: 4,ENCRYPTED") {
            TlsFileProblem::KeyWithPassword
        } else {
            TlsFileProblem::NoKey
        }
    })
}
