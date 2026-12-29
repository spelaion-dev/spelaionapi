//! Environments as files, `environments/<name>.toml` of a team folder (`.spelaion/`) or of the
//! personal one (ADR-002): where a request goes, what its variables are worth there, and what is
//! asked before it is sent.
//!
//! - `model`: what a file can say.
//! - `reading`: a file's text, checked, with the line of what is wrong.
//! - `folder`: the environments of a folder, read and saved.
//! - `tls_files`: the certificates that it names.
//! - `tunnel`: the network profile that it names.
//! - `types`: the types that say how each looks and what it asks.
//! - `secret_values`: what the variables are worth, with their secrets.
//! - `hosts_guard`: where its secrets may go.
//! - `send_guard`: what a send has to pass, and the question of a guarded environment.
//! - `preparing`: from what a tab has to what is sent.
//! - `active`: the one that was chosen last.

mod active;
mod folder;
mod hosts_guard;
mod model;
mod preparing;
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
pub(crate) use folder::team_text;
pub use folder::{
    ChangeError, EnvironmentEntry, Environments, EnvironmentsFolder, OpenEnvironment, OpenError,
};
pub use model::{ENVIRONMENT_SCHEMA_VERSION, Environment, SecretAt, Tls, Value};
pub use preparing::{
    NotSent, Ready, RequestOf, SavedRequest, SecretsAsked, Step, TypedSecret, Unsent,
};
pub use reading::{EnvironmentProblem, InvalidEnvironment};
pub(crate) use secret_values::Values;
pub use secret_values::{AskedSecret, Renamed, Shown, ValueError};
pub(crate) use send_guard::covers;
pub use send_guard::{Question, Why};
pub use tls_files::TlsFileProblem;
pub(crate) use tls_files::{authority_to_share, is_a_teams};
pub use tunnel::TunnelProblem;
pub(crate) use tunnel::{KNOWN_HOSTS_FILE, TeamsTunnel, team_known_hosts, team_profiles};
pub use types::{Asks, EnvironmentType};

/// The JSON Schema of an environment, for editors.
pub fn environment_schema() -> Schema {
    crate::collections::schema::<Environment>("environment.schema.json")
}
