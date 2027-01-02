//! Environments as files, `environments/<name>.toml` of a team folder (`.spelaion/`) or of the
//! personal one (ADR-002): where a request goes, what its variables are worth there, and what is
//! asked before it is sent.
//!
//! - `model`: what a file can say.
//! - `reading`: a file's text, checked, with the line of what is wrong.
//! - `folder`: the environments of a folder, read, saved, copied and seen beside each other; and its
//!   network profiles.
//! - `tls_files`: the certificates that it names.
//! - `tunnel`: the network profile that it names.
//! - `types`: the types that say how each looks and what it asks.
//! - `secret_values`: what the variables are worth, with their secrets.
//! - `hosts_guard`: where its secrets may go.
//! - `send_guard`: what a send has to pass, and the question of a guarded environment.
//! - `preparing`: from what a tab has to what is sent.
//! - `preview`: what would be sent, with no secret read.
//! - `agent_guard`: what a send that an agent asks for has to pass besides.
//! - `active`: the one that was chosen last.

mod active;
mod agent_guard;
mod client_files;
mod client_identity;
mod folder;
mod graphql_guard;
mod hosts_guard;
mod model;
mod preparing;
mod preview;
mod reading;
mod secret_values;
mod send_guard;
#[cfg(test)]
mod tests;
mod tls_files;
mod tunnel;
mod types;

use schemars::Schema;

pub use active::{active_environment, set_active_environment};
pub use agent_guard::{NotForAgent, Writing};
pub(crate) use folder::UntilItFails;
pub use folder::{
    Cell, ChangeError, Column, EnvironmentEntry, Environments, EnvironmentsFolder, NewSecrets,
    OpenEnvironment, OpenError, OpenProfile, PasswordOf, ProfileEntry, ProfileSays, Profiles,
    SecretsInCopy, SecretsToCopy, UsedBy,
};
pub(crate) use hosts_guard::HostRules;
pub use model::{ENVIRONMENT_SCHEMA_VERSION, Environment, SecretAt, Tls, Value};
pub(crate) use preparing::WithWords;
pub use preparing::{
    NotSent, Ready, RequestOf, SavedRequest, SecretsAsked, Step, TypedSecret, Unsent,
};
pub use preview::{AsksFirst, BodyPiece, HeaderShown, Piece, Preview};
pub use reading::{EnvironmentProblem, InvalidEnvironment};
pub use secret_values::{AskedSecret, Renamed, SecretOf, Shown, ValueError};
pub(crate) use secret_values::{Texts, Values, texts_in};
pub(crate) use send_guard::covers;
pub(crate) use send_guard::is_read;
pub use send_guard::{Keeping, Question, Why};
pub use tls_files::{TlsField, TlsFileProblem};
pub(crate) use tunnel::{KNOWN_HOSTS_FILE, TeamsTunnel, team_known_hosts, team_profiles};
pub use tunnel::{TunnelProblem, from_home};
pub use types::{Asks, EnvironmentType};

/// The JSON Schema of an environment, for editors.
pub fn environment_schema() -> Schema {
    crate::collections::schema::<Environment>("environment.schema.json")
}
