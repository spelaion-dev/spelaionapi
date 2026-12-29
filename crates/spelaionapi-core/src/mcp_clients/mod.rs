//! Adding `spelaionapi mcp` to the programs that run an agent: where each one keeps its MCP servers,
//! whether ours is there, and putting it there.
//!
//! Those files are of other programs, and hold their keys. Only our own entry is written, and in it
//! only what starts the server. Before a file is written, everything else in it is read again and has
//! to say the same. One that does not load is left alone, and no error quotes what a file says.

mod json;
mod program;
#[cfg(test)]
mod tests;
mod toml;

use std::io;
use std::path::{Path, PathBuf};

use spelaion_files::atomic::{self, NewFileMode};

pub use program::{Program, find_program};

/// What our entry is called in all of them.
pub const SERVER_NAME: &str = "spelaionapi";
/// A folder to look for every file in, instead of the person's own: for the tests of the app.
pub const CLIENTS_HOME: &str = "SPELAION_MCP_CLIENTS_HOME";

/// A program that runs an agent, and starts the MCP servers that its file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum McpClient {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Cursor,
    Windsurf,
    Antigravity,
}

impl McpClient {
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Codex,
        Self::Cursor,
        Self::Windsurf,
        Self::Antigravity,
    ];

    fn format(self) -> Format {
        match self {
            Self::Codex => Format::Toml,
            Self::ClaudeCode => Format::Json { says_type: true },
            Self::ClaudeDesktop | Self::Cursor | Self::Windsurf | Self::Antigravity => {
                Format::Json { says_type: false }
            }
        }
    }

    /// What its file has to say, for who writes it by hand.
    pub fn by_hand(self, program: &Program) -> String {
        match self.format() {
            Format::Toml => toml::by_hand(program),
            Format::Json { says_type } => json::by_hand(program, says_type),
        }
    }
}

#[derive(Clone, Copy)]
enum Format {
    /// `says_type`: the entry says that it goes by standard input and output.
    Json {
        says_type: bool,
    },
    Toml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    MacOs,
    Linux,
}

impl System {
    pub fn this() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// The folders where the programs keep their files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientFolders {
    pub system: System,
    pub home: PathBuf,
    /// `%APPDATA%`.
    pub roaming: Option<PathBuf>,
    /// `%LOCALAPPDATA%`.
    pub local: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME`.
    pub config: Option<PathBuf>,
    /// `$CODEX_HOME`.
    pub codex: Option<PathBuf>,
    /// `$CLAUDE_CONFIG_DIR`.
    pub claude: Option<PathBuf>,
}

impl ClientFolders {
    /// The person's. `None` if the system does not say which is their folder.
    pub fn of_the_person() -> Option<Self> {
        let folder = |name: &str| {
            let value = std::env::var_os(name).filter(|value| !value.is_empty());
            value.map(PathBuf::from)
        };
        let system = System::this();
        if let Some(home) = folder(CLIENTS_HOME) {
            return Some(Self::under(&home, system));
        }
        let home = match system {
            System::Windows => folder("USERPROFILE"),
            System::MacOs | System::Linux => folder("HOME"),
        };
        Some(Self {
            system,
            home: home?,
            roaming: folder("APPDATA"),
            local: folder("LOCALAPPDATA"),
            config: folder("XDG_CONFIG_HOME"),
            codex: folder("CODEX_HOME"),
            claude: folder("CLAUDE_CONFIG_DIR"),
        })
    }

    /// All of them inside `home`, as `system` has them.
    pub fn under(home: &Path, system: System) -> Self {
        let on_windows =
            |folder: &str| (system == System::Windows).then(|| home.join("AppData").join(folder));
        Self {
            system,
            home: home.to_path_buf(),
            roaming: on_windows("Roaming"),
            local: on_windows("Local"),
            config: None,
            codex: None,
            claude: None,
        }
    }

    /// The file where `client` reads its servers.
    pub fn file_of(&self, client: McpClient) -> PathBuf {
        let home = &self.home;
        match client {
            McpClient::ClaudeCode => self.claude.as_ref().unwrap_or(home).join(".claude.json"),
            McpClient::ClaudeDesktop => self.claude_desktop().join("claude_desktop_config.json"),
            McpClient::Codex => {
                let folder = self.codex.clone();
                folder
                    .unwrap_or_else(|| home.join(".codex"))
                    .join("config.toml")
            }
            McpClient::Cursor => home.join(".cursor/mcp.json"),
            McpClient::Windsurf => home.join(".codeium/windsurf/mcp_config.json"),
            McpClient::Antigravity => home.join(".gemini/antigravity/mcp_config.json"),
        }
        // In the system's own way, to be shown.
        .components()
        .collect()
    }

    fn claude_desktop(&self) -> PathBuf {
        match self.system {
            System::Windows => self.claude_of_the_store().unwrap_or_else(|| {
                let roaming = self.roaming.clone();
                let roaming = roaming.unwrap_or_else(|| self.home.join("AppData/Roaming"));
                roaming.join("Claude")
            }),
            System::MacOs => self.home.join("Library/Application Support/Claude"),
            System::Linux => {
                let config = self.config.clone();
                config
                    .unwrap_or_else(|| self.home.join(".config"))
                    .join("Claude")
            }
        }
    }

    /// The one of the Microsoft Store has its own copy of `%APPDATA%`, and reads it first.
    fn claude_of_the_store(&self) -> Option<PathBuf> {
        let packages = self.local.as_ref()?.join("Packages");
        let folders = std::fs::read_dir(packages).ok()?.filter_map(Result::ok);
        let mut found: Vec<PathBuf> = folders
            .filter(|folder| {
                let name = folder.file_name().to_string_lossy().to_ascii_lowercase();
                name.starts_with("claude_")
            })
            .map(|folder| folder.path().join("LocalCache/Roaming/Claude"))
            .filter(|folder| folder.is_dir())
            .collect();
        found.sort();
        found.into_iter().next()
    }
}

/// Why a client's file is left as it is. None of them quotes it: it may hold keys.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientFileError {
    #[error("the file cannot be read: {0}")]
    Unreadable(String),
    #[error("the file is not well written: look at its line {line}")]
    NotValid { line: usize },
    /// It is well written, and not as the client's own.
    #[error("the file has something else where the servers go")]
    Unexpected,
    /// There is no program for it to start.
    #[error("the program spelaionapi was not found")]
    NoProgram,
    #[error("the file changed while it was being written")]
    Changed,
    #[error("the file cannot be written: {0}")]
    NotWritten(String),
}

/// Whether a client starts our server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    /// Its file does not say it, or there is no file.
    NotThere,
    Ready,
    /// It has our entry, and starts something else: a program that moved, perhaps.
    Different,
    /// Its file is left alone.
    Unusable(ClientFileError),
}

/// Whether the client whose file is `file` starts `program`. Waits for the disk.
pub fn setup_of(client: McpClient, file: &Path, program: &Program) -> Setup {
    let text = match read(file) {
        Ok(text) => text.unwrap_or_default(),
        Err(error) => return Setup::Unusable(error),
    };
    match read_entry(client, body_of(&text).1) {
        Ok(None) => Setup::NotThere,
        Ok(Some(entry)) if entry.starts(program) => Setup::Ready,
        Ok(Some(_)) => Setup::Different,
        Err(error) => Setup::Unusable(error),
    }
}

/// Makes the client whose file is `file` start `program`. It makes the file if it is not there.
/// Waits for the disk.
pub fn set_up(client: McpClient, file: &Path, program: &Program) -> Result<(), ClientFileError> {
    if !program.is_found {
        return Err(ClientFileError::NoProgram);
    }
    let before = read(file)?;
    let (mark, body) = body_of(before.as_deref().unwrap_or_default());
    if read_entry(client, body)?.is_some_and(|entry| entry.starts(program)) {
        return Ok(());
    }
    let changed = match client.format() {
        Format::Toml => toml::with_entry(body, program)?,
        Format::Json { says_type } => json::with_entry(body, program, says_type)?,
    };
    let ours_is_there = read_entry(client, &changed)?.is_some_and(|entry| entry.starts(program));
    let says_the_same = match client.format() {
        Format::Toml => toml::others(body)? == toml::others(&changed)?,
        Format::Json { .. } => json::others(body)? == json::others(&changed)?,
    };
    if !ours_is_there || !says_the_same {
        return Err(ClientFileError::Unexpected);
    }
    let after = format!("{mark}{changed}");
    let not_written = |error: io::Error| ClientFileError::NotWritten(error.to_string());
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(not_written)?;
    }
    // Some of these programs write their file at any time.
    if read(file)? != before {
        return Err(ClientFileError::Changed);
    }
    atomic::replace(file, after.as_bytes(), NewFileMode::OwnerOnly).map_err(not_written)
}

/// What starts the server that an entry says, if it says it as it has to.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    command: Option<String>,
    args: Option<Vec<String>>,
}

impl Entry {
    fn starts(&self, program: &Program) -> bool {
        self.command.as_deref() == Some(program.command.as_str())
            && self.args.as_deref() == Some(program.args.as_slice())
    }
}

fn read_entry(client: McpClient, body: &str) -> Result<Option<Entry>, ClientFileError> {
    match client.format() {
        Format::Toml => toml::entry(body),
        Format::Json { .. } => json::entry(body),
    }
}

/// `None` if it is not there.
fn read(file: &Path) -> Result<Option<String>, ClientFileError> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ClientFileError::Unreadable(error.to_string())),
    }
}

/// The mark that some editors put at the start of a file, and the rest.
fn body_of(text: &str) -> (&str, &str) {
    match text.strip_prefix('\u{feff}') {
        Some(body) => (&text[..text.len() - body.len()], body),
        None => ("", text),
    }
}

/// `text`, with the ends of line that `like` has.
fn with_ends_of(like: &str, text: String) -> String {
    if like.contains("\r\n") {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    }
}
