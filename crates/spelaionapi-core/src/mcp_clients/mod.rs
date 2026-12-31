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

use std::ffi::OsStr;
use std::fs::File;
#[cfg(any(not(windows), test))]
use std::fs::TryLockError;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
#[cfg(any(not(windows), test))]
use std::time::Duration;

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
    /// Its folder is not there: it is not installed, or it was never opened.
    #[error("the folder where the client keeps the file is not there")]
    NoFolder,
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
    /// It has our entry as it has to be, and the person turned it off in the client.
    TurnedOff,
    /// The client does not have its own folder: it is not installed, or it was never opened.
    NoClient,
    /// It has our entry, and starts something else: a program that moved, perhaps.
    Different,
    /// Its file is left alone.
    Unusable(ClientFileError),
}

/// Whether the client whose file is `file` starts `program`. What an app that ended in the middle of
/// writing it left beside it is deleted: nobody may ask for it to be written again. Waits for the
/// disk.
pub fn setup_of(client: McpClient, file: &Path, program: &Program) -> Setup {
    delete_leftovers(file);
    let text = match read(file) {
        Ok(text) => text.unwrap_or_default(),
        Err(error) => return Setup::Unusable(error),
    };
    if !has_folder(file) {
        return Setup::NoClient;
    }
    match read_entry(client, body_of(&text).1) {
        Ok(None) => Setup::NotThere,
        Ok(Some(entry)) if entry.starts(program) && entry.is_off => Setup::TurnedOff,
        Ok(Some(entry)) if entry.starts(program) => Setup::Ready,
        Ok(Some(_)) => Setup::Different,
        Err(error) => Setup::Unusable(error),
    }
}

/// Makes the client whose file is `file` start `program`. It makes the file if it is not there, but
/// not the client's folder. Waits for the disk.
pub fn set_up(client: McpClient, file: &Path, program: &Program) -> Result<(), ClientFileError> {
    // Before anything that ends this: our entry may be right already.
    delete_leftovers(file);
    if !program.is_found {
        return Err(ClientFileError::NoProgram);
    }
    if !has_folder(file) {
        return Err(ClientFileError::NoFolder);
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
    replace(file, before.as_deref(), &after, || {})
}

/// Puts `after` in the place of what `file` said, `before`. `once_whole` is what happens when the new
/// file is whole and is not in its place yet: only the tests have something to do there.
fn replace(
    file: &Path,
    before: Option<&str>,
    after: &str,
    once_whole: impl FnOnce(),
) -> Result<(), ClientFileError> {
    let not_written = |error: io::Error| ClientFileError::NotWritten(error.to_string());
    // Replacing it would go over that, but on Windows.
    if std::fs::metadata(file).is_ok_and(|file| file.permissions().readonly()) {
        return Err(not_written(io::ErrorKind::PermissionDenied.into()));
    }
    // Some of these programs write their file at any time. It is looked at when the new one is
    // whole: between that and its change of name there is still an instant, which cannot be closed,
    // as none of them says that it is writing.
    let mut has_changed = false;
    let replaced = atomic::replace_with(file, NewFileMode::OwnerOnly, |new| {
        // Another app sees by it that this one is not a leftover. The system takes it off when this
        // program ends, however it ends. On Windows that it is open says it.
        #[cfg(not(windows))]
        let _ = new.try_lock();
        new.write_all(after.as_bytes())?;
        new.sync_all()?;
        once_whole();
        has_changed = !read(file).is_ok_and(|now| now.as_deref() == before);
        if has_changed {
            return Err(io::Error::other("it changed"));
        }
        Ok(())
    });
    match replaced {
        Err(_) if has_changed => Err(ClientFileError::Changed),
        replaced => replaced.map_err(not_written),
    }
}

fn has_folder(file: &Path) -> bool {
    file.parent().is_some_and(Path::is_dir)
}

/// Deletes the new files that were left half written beside `file`, by an app that ended in the
/// middle: they have all that it says. The ones that are being written now stay, also the ones of
/// SpelaionDB and SpelaionSSH, which write these files too.
fn delete_leftovers(file: &Path) {
    // This app has not ended.
    let this_app = std::process::id().to_string();
    // They are beside what a link points to.
    let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let (Some(folder), Some(name)) = (file.parent(), file.file_name().and_then(OsStr::to_str))
    else {
        return;
    };
    let start = format!(".{name}.");
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
    for one in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let is_left = one.file_name().to_str().is_some_and(|name| {
            // The disk can have the file by the same name with other capitals.
            let own = name
                .split_at_checked(start.len())
                .filter(|(own, _)| own.eq_ignore_ascii_case(&start));
            let number = own
                .map(|(_, rest)| rest)
                .and_then(|name| name.strip_suffix(".spelaion-tmp"));
            number
                .and_then(|number| number.split_once('-'))
                .is_some_and(|(app, count)| is_number(app) && is_number(count) && app != this_app)
        });
        if is_left && one.file_type().is_ok_and(|kind| kind.is_file()) {
            delete_if_nobody_has_it(&one.path());
        }
    }
}

/// Deleting it by its name opens it and then marks it: if its app gave it the name of the program's
/// file between the two, that one would be deleted. Opened so, nobody else has it open nor can
/// change its name before it is deleted, which is as it is closed.
#[cfg(windows)]
fn delete_if_nobody_has_it(left: &Path) {
    use std::os::windows::fs::OpenOptionsExt as _;
    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let _ = File::options()
        .access_mode(DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(left);
}

/// Here a name is deleted, whatever has it open: the program's file is never the one that goes, but
/// the app that was writing would fail. SpelaionDB and SpelaionSSH lock nothing, so it has to be old
/// too.
#[cfg(not(windows))]
fn delete_if_nobody_has_it(left: &Path) {
    let Ok(file) = File::open(left) else { return };
    let locked = file.try_lock();
    let written = file.metadata().and_then(|file| file.modified()).ok();
    if let Some(since) = written.and_then(|at| at.elapsed().ok())
        && nobody_has_it(locked, since)
    {
        let _ = std::fs::remove_file(left);
    }
}

/// Whether what was written `since` that long is of nobody any more, by what came of locking it.
/// Some disks have no locks, and there only the time says it.
#[cfg(any(not(windows), test))]
fn nobody_has_it(locked: Result<(), TryLockError>, since: Duration) -> bool {
    const RECENT: Duration = Duration::from_secs(60);
    const RECENT_WITHOUT_LOCKS: Duration = Duration::from_secs(60 * 60);
    match locked {
        Ok(()) => since > RECENT,
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(_)) => since > RECENT_WITHOUT_LOCKS,
    }
}

/// What starts the server that an entry says, if it says it as it has to.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    command: Option<String>,
    args: Option<Vec<String>>,
    is_off: bool,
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
