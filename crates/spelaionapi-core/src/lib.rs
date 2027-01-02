//! SpelaionAPI's core: everything the app, the CLI and the MCP server share. They are thin
//! adapters over it, and all security lives here or below. It never depends on Tauri.
//!
//! What goes where is in `docs/architecture.md`.

pub mod agents;
pub mod auto_save;
pub mod body;
mod bruno;
pub mod captures;
pub mod check;
pub mod code;
pub mod collections;
mod copied;
pub mod curl;
pub mod documentation;
pub mod drawer;
pub mod environments;
pub mod finder;
pub mod folders;
pub mod graphql;
pub mod history;
mod hoppscotch;
pub mod importing;
mod insomnia;
mod known_secrets;
pub mod made_up;
pub mod mcp_clients;
pub mod open_tabs;
pub mod openapi;
pub mod paths;
mod personal;
pub mod postman;
mod problem;
pub mod proxy;
#[cfg(test)]
mod random_texts;
#[cfg(test)]
#[path = "../tests/real_folder/mod.rs"]
mod real_folder;
pub mod running;
mod secrets;
pub mod send;
mod settings;
pub mod table;
pub mod trust;
mod unseen;
mod yaak;

pub use personal::{USER_DIR_VARIABLE, personal_folder};
pub use problem::{FileProblem, ProblemReason};
pub use secrets::literal_credentials;
pub use settings::{
    Appearance, EDITOR_FONT_SIZES, EditorSettings, HistorySettings, INTERFACE_SIZES,
    InvalidSetting, KeepFor, Language, RESPONSE_SIZES, ResponsePlace, ResponseSettings,
    SETTINGS_FILE, SETTINGS_SCHEMA_VERSION, SettingChange, SettingProblem, Settings, SettingsError,
    SidebarSide, Theme, change_setting, load_settings, settings_path,
};

/// The version of this build, the same for the app, the CLI and the MCP server.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
