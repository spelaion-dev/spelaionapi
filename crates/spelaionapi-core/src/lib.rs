//! SpelaionAPI's core: everything the app, the CLI and the MCP server share. They are thin
//! adapters over it, and all security lives here or below. It never depends on Tauri.
//!
//! What goes where is in `docs/architecture.md`.

/// The version of this build, the same for the app, the CLI and the MCP server.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
