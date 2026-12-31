//! The certificates that an environment names: which ones it can, and their files. A team's file
//! never names one of the person's (ADR-004), and never turns the verification of a server off.

use std::io;
use std::path::{Path, PathBuf};

use rustls::pki_types::pem::{self, PemObject as _};
use spelaion_files::FileOf;
use spelaion_files::secret_reading::{SecretError, SecretSources};
use spelaion_files::vars::{self, Variable};

use super::client_identity::{self, TypedPassword};
use super::folder::OpenEnvironment;
use super::model::Tls;
use super::preparing::NotSent;
use super::reading::{EnvironmentProblem, InvalidEnvironment};
use super::secret_values::{AskedSecret, check_reference};
use crate::collections::{
    body_file_stays_inside, link_on_the_way, real_path, with_its_first_link_followed,
};
use crate::send::{CertificateDer, DraftProblem, IdentityProblem, TlsSettings};
use crate::trust::{Vetted, file_item};

/// Far more than the certificates of one side take.
const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// On the way to a file of the person's. As many as Linux follows.
const MOST_LINKS: usize = 40;

/// Where an environment names a file of its `[tls]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TlsField {
    /// The first one is 1.
    #[error("tls.authorities[{0}]")]
    Authority(usize),
    #[error("tls.client_certificate")]
    ClientCertificate,
    #[error("tls.client_key")]
    ClientKey,
}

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
    #[error("it is not a file, or it is too large to be a certificate")]
    NotAFile,
    #[error("a link takes it out of the team's folder")]
    Outside,
    #[error("it cannot be read: {detail}")]
    Unreadable { detail: String },
    #[error("there is no certificate in it, as PEM or in a `.pfx`")]
    NoCertificate,
    #[error("there is no private key in it, as PEM or in a `.pfx`")]
    NoKey,
    #[error("the password does not open it")]
    WrongPassword,
    /// From where the environment says that it is.
    #[error("its password was not read: {0}")]
    PasswordNotRead(SecretError),
    #[error("it is encrypted in a way that is not read here: too old, too new or not common")]
    UnknownEncryption,
    /// It says itself how much.
    #[error("opening it takes too much work, more than any program gives it")]
    TooMuchWork,
    #[error("it is a `.pfx` that is not whole, or is written in a way that is not read here")]
    BadPfx,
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
        let Some(file) = file else { continue };
        if file.trim().is_empty() {
            return wrong(field, EnvironmentProblem::NoFile);
        }
        let Ok(found) = vars::variables(file) else {
            return wrong(field, EnvironmentProblem::NotReplaced);
        };
        if of == FileOf::Team && !is_only(file, &found) {
            return wrong(field, EnvironmentProblem::NotEachPersons);
        }
    }
    match identity {
        [(field, Some(_)), (_, None)] | [(_, None), (field, Some(_))] => {
            return wrong(field, EnvironmentProblem::HalfIdentity);
        }
        [(_, Some(_)), (_, Some(_))] | [(_, None), (_, None)] => {}
    }
    if let Some(password) = &tls.client_key_password {
        let field = "client_key_password";
        if let Err(problem) = check_reference(&password.secret, of) {
            return wrong(field, EnvironmentProblem::Reference(problem));
        }
        if tls.client_key.is_none() {
            return wrong(field, EnvironmentProblem::HalfIdentity);
        }
    }
    if of == FileOf::Team && tls.is_unverified() {
        return wrong("verify", EnvironmentProblem::Unverified);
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

/// `field` is the one that names `file`.
pub(super) fn failed(
    field: TlsField,
    file: &str,
) -> impl FnOnce(TlsFileProblem) -> NotSent + use<> {
    let file = file.to_owned();
    move |problem| NotSent::TlsFile {
        field,
        file,
        problem,
    }
}

impl NotSent {
    /// As an agent is told it: a file of the environment's `[tls]` by its field, and not by where it
    /// is, which can be in another disk or in another computer.
    pub(crate) fn without_paths(&self) -> Self {
        match self {
            Self::TlsFile { field, problem, .. } => {
                failed(*field, &field.to_string())(problem.clone())
            }
            other => other.clone(),
        }
    }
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
    for (n, file) in tls.authorities.iter().enumerate() {
        let failed = || failed(TlsField::Authority(n + 1), file);
        let text = authority(
            environment.folder(),
            &environment.beside(),
            environment.of(),
            file,
        )
        .and_then(|path| read(&path))
        .map_err(failed())?;
        if environment.of() == FileOf::Team {
            let vetted = vetted.ok_or(DraftProblem::NotTrusted)?;
            vetted
                .check_bytes(authority_item(file), &text)
                .map_err(DraftProblem::FileNotTrusted)?;
        }
        authorities.extend(certificates_in(&text).map_err(failed())?);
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

/// What `tls` says, with its files read; or the password of the client certificate, which the
/// person has to say. `typed` is the one that they already said.
pub(super) fn tls_settings(
    environment: &OpenEnvironment,
    tls: &Tls,
    typed: Option<&TypedPassword>,
    sources: &SecretSources,
    vetted: Option<&Vetted>,
) -> Result<Result<TlsSettings, AskedSecret>, NotSent> {
    // Nobody is asked about a server that is not verified.
    let authorities = if tls.is_unverified() {
        Vec::new()
    } else {
        authorities(environment, tls, vetted)?
    };
    let identity = match (&tls.client_certificate, &tls.client_key) {
        (Some(certificate), Some(key)) => {
            let read = client_identity::read(environment, tls, [certificate, key], typed, sources);
            match read? {
                Ok(identity) => Some(identity),
                Err(asked) => return Ok(Err(asked)),
            }
        }
        // A file with only one of them does not load.
        (Some(_) | None, None) | (None, Some(_)) => None,
    };
    Ok(Ok(TlsSettings {
        authorities,
        identity,
        unverified: tls.is_unverified(),
    }))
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
            real_inside(&named, beside, folder)
        }
    }
}

/// Where `named` really is, which is in `folder`, whatever links it has. `from` is of the team.
fn real_inside(named: &Path, folder: &Path, from: &Path) -> Result<PathBuf, TlsFileProblem> {
    // Each link is looked at before it is followed: one can go to another machine.
    let real = |path: &Path| {
        let real = real_path(path, from).map_err(|error| unread(&error))?;
        real.ok_or(TlsFileProblem::Outside)
    };
    // What is opened is where the links end, and not a name that has them.
    let named = real(named)?;
    if named.starts_with(real(folder)?) {
        Ok(named)
    } else {
        Err(TlsFileProblem::Outside)
    }
}

/// Where `named`, a file of the person's, is. Each link on the way is looked at on its own: one that
/// is in the repository of `folder`, which has the team's, can be a pull's and takes nothing out of
/// it; any other is the person's, and is followed.
fn persons_own(named: &Path, folder: &Path) -> Result<PathBuf, TlsFileProblem> {
    let failed = |error: io::Error| unread(&error);
    let has_git = |at: &&Path| std::fs::symlink_metadata(at.join(".git")).is_ok();
    let repository = folder.ancestors().find(has_git).unwrap_or(folder);
    let real = repository.canonicalize().map_err(failed)?;
    let mut path = std::path::absolute(named).map_err(failed)?;
    for _ in 0..=MOST_LINKS {
        let Some(link) = link_on_the_way(&path) else {
            return Ok(path);
        };
        let beside = link.parent().unwrap_or(&link).canonicalize();
        if beside.map_err(failed)?.starts_with(&real) {
            return real_inside(&path, repository, repository);
        }
        // One of a share that only its machine knows where it goes is left to it.
        let Some(next) = with_its_first_link_followed(&path).map_err(failed)? else {
            return Ok(path);
        };
        path = std::path::absolute(next).map_err(failed)?;
    }
    Err(failed(io::Error::other("it goes through too many links")))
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
pub(super) fn persons_file(
    environment: &OpenEnvironment,
    file: &str,
) -> Result<PathBuf, TlsFileProblem> {
    match environment.of() {
        FileOf::Person => Ok(environment.beside().join(file)),
        FileOf::Team => {
            let named = PathBuf::from(file);
            let folder = environment.folder();
            let folder = folder.parent().unwrap_or(folder);
            if !named.is_absolute() {
                Err(TlsFileProblem::NotWhole)
            } else if link_on_the_way(folder).is_some() {
                Err(TlsFileProblem::Outside)
            } else {
                persons_own(&named, folder)
            }
        }
    }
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

pub(super) fn read(path: &Path) -> Result<Vec<u8>, TlsFileProblem> {
    // Before opening it: a pipe would wait for somebody to write in it.
    let meta = std::fs::metadata(path).map_err(|error| unread(&error))?;
    if !meta.is_file() || meta.len() > MOST_BYTES {
        return Err(TlsFileProblem::NotAFile);
    }
    std::fs::read(path).map_err(|error| unread(&error))
}

fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, TlsFileProblem> {
    certificates_in(&read(path)?)
}

pub(super) fn certificates_in(text: &[u8]) -> Result<Vec<CertificateDer<'static>>, TlsFileProblem> {
    let found: Result<Vec<_>, pem::Error> = CertificateDer::pem_slice_iter(text).collect();
    match found {
        Ok(found) if !found.is_empty() => Ok(found),
        Ok(_) | Err(_) => Err(TlsFileProblem::NoCertificate),
    }
}
