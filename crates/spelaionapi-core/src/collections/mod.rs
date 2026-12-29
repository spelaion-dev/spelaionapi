//! Requests and folders as files, in `apis/` of a team folder (`.spelaion/`) or of the personal
//! one (ADR-002): `apis/<collection>/…/<request>.toml`, and `_folder.toml` for what a folder
//! gives to everything below it.
//!
//! - `model`: what a file can say.
//! - `reading`: a file's text, checked, with the line of what is wrong.
//! - `redirect_url`: where the browser comes back to, with OAuth 2.0.
//! - `path`: the values of an address's path.
//! - `guard`: what a request cannot do, whoever wrote it.
//! - `tree`: every collection of a folder. A file that does not load is there beside the rest.
//! - `inherit`: a request with what its folders give it, each value with the file it is from.
//! - `saving`: only the lines that change.
//! - `editing`: what a person does with the tree.
//! - `tab`: what a person changes of a request.
//!
//! Nothing here sends, expands a variable or reads a secret.

mod editing;
mod guard;
mod inherit;
mod model;
mod path;
mod reading;
mod redirect_url;
mod rows;
mod saving;
mod schemas;
mod tab;
mod template;
mod tree;

pub use editing::{TreeItem, body_file_from};
pub(crate) use editing::{as_file_name, body_files, given, written_name};
pub(crate) use guard::{Beside, is_link, is_same_server, open_body_file, to_be_sent};
pub use guard::{BodyFileProblem, body_file_stays_inside};
pub(crate) use inherit::Together;
pub use inherit::{
    FolderOrigin, Inherited, Origin, ResolveError, Resolved, ResolvedOptions, ResolvedRequest,
};
pub use model::{
    ApiKeyPlace, Auth, Body, Capture, CaptureFrom, Content, FolderDefaults, Oauth2, Options, Part,
    REQUEST_SCHEMA_VERSION, Request, Row,
};
pub use path::PathProblem;
pub(crate) use path::{NotReplaced, encoded_in_path, fill_path, replace_in_address};
pub use reading::{InvalidRequest, RequestProblem};
pub(crate) use reading::{
    could_be_a_teams, is_reserved, is_token, own_parameter, split_address, with_lf,
};
pub(crate) use redirect_url::RedirectUrl;
pub use saving::SaveError;
pub(crate) use saving::save;
pub(crate) use schemas::schema;
pub use schemas::{folder_schema, request_schema};
pub use tab::Edited;
pub(crate) use template::{
    Piece, Unreplaced, around_variables, has_mistyped, is_variable_name, pieces, replaced,
    variable_names, variables_in,
};
pub use tree::{Collections, CollectionsFolder, Defaults, Folder, RequestEntry};
pub(crate) use tree::{DEFAULTS_FILE, is_read, works_everywhere};
