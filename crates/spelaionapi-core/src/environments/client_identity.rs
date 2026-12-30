//! Who this side is for the servers of an environment: the client certificate that it names, and
//! the password of its key. That password is one more secret of the environment (ADR-002): it is
//! read from where the file says, or the person is asked for it, and it is kept only in the
//! system's keychain. No error here holds it.

use spelaion_files::Secret;
use spelaion_files::keychain::{self, Keychain, KeychainError};
use spelaion_files::reference::{ReferenceIn, SecretReference, secret_source};
use spelaion_files::secret_reading::{ReadSecret, SecretSources, read_secret};
use spelaion_files::vars;

use super::client_files::{ClientFiles, NotOpened, Part};
use super::folder::OpenEnvironment;
use super::model::{SecretAt, Tls};
use super::preparing::{NotSent, persons_variables};
use super::secret_values::{AskedSecret, Changed, SecretOf, ValueError, references_in};
use super::tls_files::{TlsField, TlsFileProblem, failed, persons_file, read as read_file};
use crate::send::ClientIdentity;

/// How the password is called where its file is not to be told.
pub(super) const FIELD: &str = "tls.client_key_password";

/// The password that the person typed.
#[derive(Debug, Clone)]
pub(super) struct TypedPassword {
    pub secret: Secret,
    /// The entry of the keychain where it is kept, once it opened the file.
    pub keep_in: Option<String>,
}

/// The client certificate of the files `[certificate, key]` of `tls`, or the password that the
/// person has to say. No secret is read for files that have no password.
pub(super) fn read(
    environment: &OpenEnvironment,
    tls: &Tls,
    [certificate, key]: [&String; 2],
    typed: Option<&TypedPassword>,
    sources: &SecretSources,
) -> Result<Result<ClientIdentity, AskedSecret>, NotSent> {
    let user = persons_variables(environment, [certificate, key].into_iter())?;
    let at = |file: &str| {
        let named = vars::expand(file, &user, sources.environment.as_ref())
            .map_err(|_| TlsFileProblem::NoValue)?;
        persons_file(environment, &named)
    };
    let name = |part: Part| match part {
        Part::Certificate => certificate,
        Part::Key => key,
    };
    let failed = |part: Part| {
        let field = match part {
            Part::Certificate => TlsField::ClientCertificate,
            Part::Key => TlsField::ClientKey,
        };
        failed(field, name(part))
    };
    let certificate_at = at(certificate).map_err(failed(Part::Certificate))?;
    let first = read_file(&certificate_at).map_err(failed(Part::Certificate))?;
    let key_at = at(key).map_err(failed(Part::Key))?;
    let second = if key_at == certificate_at {
        None
    } else {
        Some(read_file(&key_at).map_err(failed(Part::Key))?)
    };
    let files = ClientFiles::new(first, second);
    let locked = match files.open(None) {
        Ok(identity) => return Ok(Ok(identity)),
        Err((part, NotOpened::Problem(problem))) => return Err(failed(part)(problem)),
        Err((part, NotOpened::NeedsPassword)) => part,
    };
    let needs = name(locked);
    let password = match typed {
        Some(typed) => typed.secret.clone(),
        None => match password(environment, tls, sources, failed(locked))? {
            ReadSecret::Found(password) => password,
            ReadSecret::Ask { remember_in } => {
                return Ok(Err(AskedSecret {
                    name: needs.clone(),
                    of: SecretOf::ClientKey,
                    entry: remember_in,
                }));
            }
        },
    };
    let identity = files.open(Some(&password)).map_err(|(part, told)| {
        failed(part)(match told {
            NotOpened::NeedsPassword => TlsFileProblem::WrongPassword,
            NotOpened::Problem(problem) => problem,
        })
    })?;
    // Only one that opened it.
    if let Some(TypedPassword { secret, keep_in }) = typed
        && let Some(entry) = keep_in
    {
        keychain::remember(sources.keychain.as_ref(), entry, secret).map_err(|error| {
            NotSent::NotKept {
                name: needs.clone(),
                error,
            }
        })?;
    }
    Ok(Ok(identity))
}

/// The password, from where `tls` says that it is. `failed` tells of the file that has it.
fn password(
    environment: &OpenEnvironment,
    tls: &Tls,
    sources: &SecretSources,
    failed: impl FnOnce(TlsFileProblem) -> NotSent,
) -> Result<ReadSecret, NotSent> {
    let Some(SecretAt { secret }) = &tls.client_key_password else {
        return Ok(ReadSecret::Ask { remember_in: None });
    };
    let of = references_in(environment.folder(), environment.of()).map_err(|error| {
        NotSent::Value(ValueError::Folder {
            detail: error.to_string(),
        })
    })?;
    let source =
        secret_source(secret, &of, &own_entry(&of, &environment.id)).map_err(|problem| {
            NotSent::Value(ValueError::Reference {
                name: FIELD.to_owned(),
                problem,
            })
        })?;
    read_secret(&source, &[], sources)
        .map_err(|error| failed(TlsFileProblem::PasswordNotRead(error)))
}

/// The entry of the password. No variable has the same: theirs end in `/value`.
fn own_entry(file: &ReferenceIn, environment: &str) -> String {
    let own = format!("environment/{environment}/tls/client_key_password");
    file.scope().entry(&own)
}

/// Whether the password is in that entry, which nothing else uses.
pub(super) fn has_own_password(tls: Option<&Tls>) -> bool {
    let password = tls.and_then(|tls| tls.client_key_password.as_ref());
    password
        .is_some_and(|SecretAt { secret }| matches!(secret.parse(), Ok(SecretReference::Keychain)))
}

/// Leaves the keychain as `now`, which is being saved, says it: what was typed is kept, and one
/// that nothing uses any more is forgotten. It is kept as it is typed, without looking at whether it
/// opens the file, which may not be there yet: a send tells it. `changed` can undo it.
pub(super) fn keep_password(
    changed: &mut Changed,
    keychain: &dyn Keychain,
    file: &ReferenceIn,
    environment: &str,
    [was, now]: [Option<&Tls>; 2],
    typed: Option<&Secret>,
) -> Result<(), KeychainError> {
    let entry = own_entry(file, environment);
    match (has_own_password(now), typed) {
        (true, Some(typed)) => changed.remember(keychain, entry, typed),
        (true, None) => Ok(()),
        (false, _) if has_own_password(was) => changed.forget(keychain, entry),
        (false, _) => Ok(()),
    }
}

/// Forgets the password of an environment that is being deleted.
pub(super) fn forget_password(
    changed: &mut Changed,
    keychain: &dyn Keychain,
    file: &ReferenceIn,
    environment: &str,
) -> Result<(), KeychainError> {
    changed.forget(keychain, own_entry(file, environment))
}
