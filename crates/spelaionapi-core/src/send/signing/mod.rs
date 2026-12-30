//! What is made of a secret and of the request itself, once everything in it is replaced, as it is
//! sent. The key signs and is never sent. Who the signature is for is decided before: a request
//! that an answer points to, on another server, has nothing here to sign it with (`redirects`).
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

mod aws;

pub use aws::AwsField;
pub(crate) use aws::AwsKeys;
pub(super) use aws::Signed;

/// The SHA-256 of a body.
pub(super) type BodyHash = [u8; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
