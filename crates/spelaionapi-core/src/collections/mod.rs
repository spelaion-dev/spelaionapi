//! Requests and folders as files, in `apis/` of a team folder (`.spelaion/`) or of the personal
//! one (ADR-002): `apis/<collection>/…/<request>.toml`, and `_folder.toml` for what a folder
//! gives to everything below it.
//!
//! - `model`: what a file can say.
//! - `reading`: a file's text, checked, with the line of what is wrong.
//! - `path`: the values of an address's path.
//! - `guard`: what a request cannot do, whoever wrote it.
//! - `tree`: every collection of a folder. A file that does not load is there beside the rest.
//! - `inherit`: a request with what its folders give it, each value with the file it is from.
//! - `saving`: only the lines that change.
//! - `editing`: what a person does with the tree.
//! - `tab`: what a person changes of a request.
//! - `examples`: the answers that are kept beside a request (ADR-012).
//!
//! Nothing here sends, expands a variable or reads a secret.

mod editing;
mod examples;
mod guard;
mod inherit;
mod model;
mod ordering;
mod path;
mod reading;
mod rows;
mod saving;
mod schemas;
mod tab;
mod template;
mod tree;

pub use editing::{TreeItem, body_file_from};
pub(crate) use editing::{as_file_name, body_files, given, written_name};
pub(crate) use examples::body_of;
pub use examples::{
    EXAMPLE_SCHEMA_VERSION, Example, ExampleBody, ExampleContent, ExampleEntry, Examples,
    MOST_EXAMPLE,
};
pub(crate) use guard::{
    Beside, inside, is_folder, is_link, is_same_server, link_on_the_way, open_body_file, real_path,
    real_path_by_own_links, see_body_file, to_be_sent, without_leaving,
};
pub use guard::{BodyFileProblem, body_file_stays_inside};
pub(crate) use inherit::Together;
pub use inherit::{
    FolderOrigin, Inherited, Origin, ResolveError, Resolved, ResolvedOptions, ResolvedRequest,
};
pub use model::{
    ApiKeyPlace, Auth, Body, Capture, CaptureFrom, Content, FolderDefaults, Options, Part,
    REQUEST_SCHEMA_VERSION, Request, Row,
};
pub use path::PathProblem;
pub(crate) use path::{NotReplaced, encoded_in_path, fill_path, replace_in_address};
pub use reading::{InvalidRequest, RequestProblem};
pub(crate) use reading::{
    could_be_a_teams, is_reserved, is_token, split_address, start_of_address, with_lf,
};
pub use saving::SaveError;
pub(crate) use saving::{save, save_copy};
pub(crate) use schemas::schema;
pub use schemas::{example_schema, folder_schema, request_schema};
pub use tab::{Edited, Times};
pub(crate) use template::{
    Piece, Unreplaced, around_variables, has_made_up, has_mistyped, is_variable_name, pieces,
    replaced, variable_names, variables_in, with_made_up,
};
pub use tree::{Collections, CollectionsFolder, Defaults, Folder, RequestEntry};
pub(crate) use tree::{DEFAULTS_FILE, is_read, works_everywhere};
