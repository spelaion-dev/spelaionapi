//! The person's settings, `api/settings.toml` in the personal folder (ADR-002): read, checked and
//! saved here, whichever adapter asks. A file that does not load is never rewritten: the
//! defaults apply and saving is refused until it is fixed, so nothing in it is lost. After
//! SpelaionSSH's `spelaionssh-config` (`a854f14`).

use std::collections::BTreeMap;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::edit::merge_tables;
use toml_edit::DocumentMut;

use crate::problem::{FileProblem, ProblemReason, check_version};
use crate::proxy::{ProxyMode, ProxySettings, ProxyType};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// The settings file, under the personal folder.
pub const SETTINGS_FILE: &str = "api/settings.toml";

/// The interface's sizes, in percent.
pub const INTERFACE_SIZES: [u16; 5] = [90, 100, 110, 125, 150];

/// The code editor's font sizes, in pixels.
pub const EDITOR_FONT_SIZES: RangeInclusive<u16> = 8..=32;
/// How much of a tab the response has, in percent: the request has the rest.
pub const RESPONSE_SIZES: RangeInclusive<u16> = 20..=80;

pub fn settings_path(personal: &Path) -> PathBuf {
    personal.join(SETTINGS_FILE)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub schema_version: u32,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub editor: EditorSettings,
    #[serde(default)]
    pub history: HistorySettings,
    #[serde(default)]
    pub response: ResponseSettings,
    #[serde(default)]
    pub proxy: ProxySettings,
    #[serde(default)]
    pub updates: UpdateSettings,
    /// The person's own keys for the app's commands, by command id; `""` takes a command's
    /// keys away. An id no command has is kept: a newer version may have written it.
    #[serde(default)]
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            appearance: Appearance::default(),
            editor: EditorSettings::default(),
            history: HistorySettings::default(),
            response: ResponseSettings::default(),
            proxy: ProxySettings::default(),
            updates: UpdateSettings::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Appearance {
    pub theme: Theme,
    /// In percent, one of [`INTERFACE_SIZES`].
    pub interface_size: u16,
    pub sidebar: SidebarSide,
    pub language: Language,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            interface_size: 100,
            sidebar: SidebarSide::Left,
            language: Language::System,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    System,
    En,
    Es,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EditorSettings {
    /// The name of the font that code is written with; empty for the app's own.
    pub font: String,
    /// In pixels, in [`EDITOR_FONT_SIZES`].
    pub font_size: u16,
    pub line_numbers: bool,
    pub word_wrap: bool,
    /// Whether a saved request is saved again on its own while it is written (`auto_save`).
    pub auto_save: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 13,
            line_numbers: true,
            word_wrap: false,
            auto_save: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HistorySettings {
    /// Whether the history keeps what the servers answer, and not only how each send ended.
    pub keep_responses: bool,
    /// How long a send stays there. The oldest go before when there are too many.
    pub keep_for: KeepFor,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            keep_responses: true,
            keep_for: KeepFor::Always,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepFor {
    Week,
    Month,
    Year,
    Always,
}

impl KeepFor {
    /// `None`: it does not end.
    pub fn time(self) -> Option<Duration> {
        let days = match self {
            Self::Week => 7,
            Self::Month => 30,
            Self::Year => 365,
            Self::Always => return None,
        };
        Some(Duration::from_secs(days * 24 * 60 * 60))
    }
}

/// Where a response goes in its tab, and how much of the tab it has in each place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ResponseSettings {
    pub place: ResponsePlace,
    /// In percent, in [`RESPONSE_SIZES`].
    pub size_below: u16,
    /// In percent, in [`RESPONSE_SIZES`].
    pub size_beside: u16,
}

impl Default for ResponseSettings {
    fn default() -> Self {
        Self {
            place: ResponsePlace::Below,
            size_below: 50,
            size_beside: 50,
        }
    }
}

/// From the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponsePlace {
    Below,
    Beside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UpdateSettings {
    /// Whether the app looks for a newer version of itself when it starts. It installs none
    /// until the person says so.
    pub check_on_start: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check_on_start: true,
        }
    }
}

/// One setting changed, as the person changes them: one at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingChange {
    Theme(Theme),
    InterfaceSize(u16),
    Sidebar(SidebarSide),
    Language(Language),
    EditorFont(String),
    EditorFontSize(u16),
    EditorLineNumbers(bool),
    EditorWordWrap(bool),
    EditorAutoSave(bool),
    HistoryKeepResponses(bool),
    HistoryKeepFor(KeepFor),
    ResponsePlace(ResponsePlace),
    /// How much of the tab the response has when it is in `place`.
    ResponseSize {
        place: ResponsePlace,
        percent: u16,
    },
    ProxyMode(ProxyMode),
    ProxyType(ProxyType),
    ProxyHost(String),
    ProxyPort(u16),
    ProxyUser(String),
    ProxySkip(Vec<String>),
    UpdatesCheckOnStart(bool),
    /// A command's keys: `""` takes them away, and `None` puts back its default.
    Shortcut {
        command: String,
        keys: Option<String>,
    },
}

impl SettingChange {
    fn apply(self, settings: &mut Settings) {
        match self {
            Self::Theme(theme) => settings.appearance.theme = theme,
            Self::InterfaceSize(size) => settings.appearance.interface_size = size,
            Self::Sidebar(side) => settings.appearance.sidebar = side,
            Self::Language(language) => settings.appearance.language = language,
            Self::EditorFont(font) => settings.editor.font = font.trim().to_owned(),
            Self::EditorFontSize(size) => settings.editor.font_size = size,
            Self::EditorLineNumbers(shown) => settings.editor.line_numbers = shown,
            Self::EditorWordWrap(wraps) => settings.editor.word_wrap = wraps,
            Self::EditorAutoSave(saves) => settings.editor.auto_save = saves,
            Self::HistoryKeepResponses(keeps) => settings.history.keep_responses = keeps,
            Self::HistoryKeepFor(time) => settings.history.keep_for = time,
            Self::ResponsePlace(place) => settings.response.place = place,
            Self::ResponseSize { place, percent } => match place {
                ResponsePlace::Below => settings.response.size_below = percent,
                ResponsePlace::Beside => settings.response.size_beside = percent,
            },
            Self::ProxyMode(mode) => settings.proxy.mode = mode,
            Self::ProxyType(kind) => settings.proxy.kind = kind,
            Self::ProxyHost(host) => settings.proxy.host = host.trim().to_owned(),
            Self::ProxyPort(port) => settings.proxy.port = port,
            Self::ProxyUser(user) => settings.proxy.user = user.trim().to_owned(),
            Self::ProxySkip(skip) => settings.proxy.skip = skip,
            Self::UpdatesCheckOnStart(checks) => settings.updates.check_on_start = checks,
            Self::Shortcut {
                command,
                keys: Some(keys),
            } => {
                settings.shortcuts.insert(command, keys);
            }
            Self::Shortcut {
                command,
                keys: None,
            } => {
                settings.shortcuts.remove(&command);
            }
        }
    }
}

/// Why a setting cannot have its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingProblem {
    #[error("{found} is not an interface size: use 90, 100, 110, 125 or 150")]
    InterfaceSize { found: u16 },
    /// It is not said: it is text of the file, which may be anything.
    #[error(
        "it is not the name of a font: one name, of letters, digits, spaces and - _ . + & ' ( )"
    )]
    NotFont,
    #[error("{found} is not a font size from {min} to {max}")]
    FontSize { found: u16, min: u16, max: u16 },
    #[error("{found} is not a size from {min} to {max} percent")]
    ResponseSize { found: u16, min: u16, max: u16 },
    /// It is not said, as what is written in the place of a host may have a password.
    #[error("it is not a host: only its name or its address, with no user, scheme or port")]
    NotProxyHost,
    #[error("0 is not a port")]
    NotProxyPort,
    #[error("it is not a user: it has a `:`, which is where a password starts, or is too long")]
    NotProxyUser,
    #[error("number {number} is not a host, a network such as 10.0.0.0/8 or a pattern with `*`")]
    NotProxySkip { number: usize },
    #[error("{command} is not a command's id: lowercase letters, digits and _")]
    NotCommandId { command: String },
    /// The keys are not said: they are text of the file, which may be anything.
    #[error("{command}: its keys are not a shortcut: Ctrl or Alt and a key, or a function key")]
    NotShortcut { command: String },
}

/// A value the settings cannot have: its place in the file (`editor.font_size`), and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{field}`: {problem}")]
pub struct InvalidSetting {
    pub field: &'static str,
    pub problem: SettingProblem,
}

impl Settings {
    /// The first value it cannot have: what the types cannot say.
    fn invalid(&self) -> Option<InvalidSetting> {
        let invalid = |field, problem| Some(InvalidSetting { field, problem });
        let size = self.appearance.interface_size;
        if !INTERFACE_SIZES.contains(&size) {
            return invalid(
                "appearance.interface_size",
                SettingProblem::InterfaceSize { found: size },
            );
        }
        if !is_font(&self.editor.font) {
            return invalid("editor.font", SettingProblem::NotFont);
        }
        let size = self.editor.font_size;
        if !EDITOR_FONT_SIZES.contains(&size) {
            return invalid(
                "editor.font_size",
                SettingProblem::FontSize {
                    found: size,
                    min: *EDITOR_FONT_SIZES.start(),
                    max: *EDITOR_FONT_SIZES.end(),
                },
            );
        }
        for (field, size) in [
            ("response.size_below", self.response.size_below),
            ("response.size_beside", self.response.size_beside),
        ] {
            if !RESPONSE_SIZES.contains(&size) {
                return invalid(
                    field,
                    SettingProblem::ResponseSize {
                        found: size,
                        min: *RESPONSE_SIZES.start(),
                        max: *RESPONSE_SIZES.end(),
                    },
                );
            }
        }
        if let Some((field, problem)) = self.proxy.invalid() {
            return invalid(field, problem);
        }
        for (command, keys) in &self.shortcuts {
            let command = command.clone();
            if !is_command_id(&command) {
                return invalid("shortcuts", SettingProblem::NotCommandId { command });
            }
            if !is_shortcut(keys) {
                return invalid("shortcuts", SettingProblem::NotShortcut { command });
            }
        }
        None
    }
}

/// The keys a shortcut can end in besides one character: the names a browser gives them.
const NAMED_KEYS: &[&str] = &[
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Space",
];

/// Whether `name` can be a font's, or none. The page writes it between quotes in a style: nothing
/// in it can end them, nor write another name after it.
fn is_font(name: &str) -> bool {
    name.chars().count() <= 64
        && name.trim() == name
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_.+&'()".contains(c))
}

fn is_command_id(id: &str) -> bool {
    id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `keys` can be a shortcut: `""` (none), or `Ctrl`, `Shift` and `Alt`, each at most
/// once, then one key. Without Ctrl or Alt only a function key can be one: a plain letter, or
/// Shift and a letter, is what a person types. The page's `isShortcut` checks the same.
fn is_shortcut(keys: &str) -> bool {
    if keys.is_empty() {
        return true;
    }
    let parts: Vec<&str> = keys.split('+').collect();
    // `Ctrl++` is Ctrl and the key `+`.
    let (modifiers, key) = match parts.as_slice() {
        [rest @ .., "", ""] => (rest, "+"),
        [rest @ .., key] => (rest, *key),
        [] => return false,
    };
    let mut seen: Vec<&str> = Vec::new();
    for modifier in modifiers {
        if !matches!(*modifier, "Ctrl" | "Shift" | "Alt") || seen.contains(modifier) {
            return false;
        }
        seen.push(modifier);
    }
    let one_character = key.chars().count() == 1 && !key.chars().all(char::is_whitespace);
    let function = key
        .strip_prefix('F')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=12).contains(&number) && key.len() <= 3);
    let known = one_character || function || NAMED_KEYS.contains(&key);
    known && (seen.contains(&"Ctrl") || seen.contains(&"Alt") || function)
}

/// Reads the settings of the personal folder `personal`: every default when the file does not
/// exist; the problem when it does not load or holds a value it cannot have.
pub fn load_settings(personal: &Path) -> Result<Settings, FileProblem> {
    let file = settings_path(personal);
    match std::fs::read_to_string(&file) {
        Ok(text) => parse_settings(&file, &text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(FileProblem::unreadable(&file, &error)),
    }
}

/// Reads a settings file's text. `file` only names it in the problem.
fn parse_settings(file: &Path, text: &str) -> Result<Settings, FileProblem> {
    check_version(file, text, SETTINGS_SCHEMA_VERSION)?;
    let settings: Settings =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    match settings.invalid() {
        Some(invalid) => Err(FileProblem::new(file, ProblemReason::Setting(invalid))),
        None => Ok(settings),
    }
}

/// Why the settings were not saved. The file, if there was one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("{0}")]
    Invalid(InvalidSetting),

    /// The file on disk does not load: it is never rewritten.
    #[error("not saved, the file as it is does not load: {0}")]
    DoesNotLoad(FileProblem),

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as the settings given: a fault of this
    /// program, refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

/// Held while a change is made: two at once would each write the file without the other's.
static CHANGING: Mutex<()> = Mutex::new(());

/// Changes one setting in the personal folder `personal` and returns them all. The change is
/// made on the file as it is now, never on what someone read before, so what the person wrote
/// in it since is kept.
pub fn change_setting(personal: &Path, change: SettingChange) -> Result<Settings, SettingsError> {
    let _one_at_a_time = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let file = settings_path(personal);
    let existing = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(source) => return Err(SettingsError::Io { file, source }),
    };
    let mut settings = match &existing {
        Some(text) => parse_settings(&file, text).map_err(SettingsError::DoesNotLoad)?,
        None => Settings::default(),
    };
    change.apply(&mut settings);
    if let Some(invalid) = settings.invalid() {
        return Err(SettingsError::Invalid(invalid));
    }
    write_settings(&file, existing.as_deref(), &settings)?;
    Ok(settings)
}

/// Writes `settings` over the text `existing`, whole and atomically, keeping its comments, its
/// order and the way each unchanged value is written.
fn write_settings(
    file: &Path,
    existing: Option<&str>,
    settings: &Settings,
) -> Result<(), SettingsError> {
    let io_error = |source| SettingsError::Io {
        file: file.to_path_buf(),
        source,
    };
    let would_not_read_back = |detail: String| SettingsError::WouldNotReadBack {
        file: file.to_path_buf(),
        detail,
    };
    let fresh =
        toml::to_string(settings).map_err(|error| would_not_read_back(error.to_string()))?;
    let text = match existing {
        Some(old) => {
            // Not the reader's message: it may quote the file.
            let document = |text: &str| {
                text.parse::<DocumentMut>()
                    .map_err(|_| would_not_read_back("it is not a TOML document".into()))
            };
            let mut merged = document(old)?;
            merge_tables(merged.as_table_mut(), document(&fresh)?.as_table(), false);
            merged.to_string()
        }
        None => fresh,
    };
    match parse_settings(file, &text) {
        Ok(read_back) if read_back == *settings => {}
        Ok(_) => return Err(would_not_read_back("a value differs".into())),
        Err(problem) => return Err(would_not_read_back(problem.reason.to_string())),
    }
    if existing == Some(text.as_str()) {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(file, text.as_bytes(), NewFileMode::OwnerOnly).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn write(personal: &Path, text: &str) {
        let file = settings_path(personal);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn shortcut(command: &str, keys: Option<&str>) -> SettingChange {
        SettingChange::Shortcut {
            command: command.into(),
            keys: keys.map(Into::into),
        }
    }

    fn reason(text: &str) -> ProblemReason {
        parse_settings(Path::new("settings.toml"), text)
            .unwrap_err()
            .reason
            .as_ref()
            .clone()
    }

    #[test]
    fn with_no_file_every_default_applies_and_nothing_is_written() {
        let dir = folder();
        assert_eq!(load_settings(dir.path()).unwrap(), Settings::default());
        assert!(!settings_path(dir.path()).exists());
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let dir = folder();
        let mut expected = Settings::default();
        expected.appearance.theme = Theme::Dark;
        expected.appearance.interface_size = 125;
        expected.appearance.sidebar = SidebarSide::Right;
        expected.appearance.language = Language::Es;
        expected.editor.font = "JetBrains Mono".into();
        expected.editor.font_size = 20;
        expected.editor.line_numbers = false;
        expected.editor.word_wrap = true;
        expected.editor.auto_save = true;
        expected.history.keep_for = KeepFor::Month;
        expected.response.place = ResponsePlace::Beside;
        expected.response.size_below = 80;
        expected.response.size_beside = 20;
        expected.proxy = ProxySettings {
            mode: ProxyMode::Own,
            kind: ProxyType::Socks5,
            host: "proxy.test".into(),
            port: 1080,
            user: "me".into(),
            skip: vec!["*.corp".into(), "10.0.0.0/8".into()],
        };
        expected.updates.check_on_start = false;
        expected
            .shortcuts
            .insert("full_screen".into(), "Ctrl+Shift+F".into());
        for change in [
            SettingChange::Theme(Theme::Dark),
            SettingChange::InterfaceSize(125),
            SettingChange::Sidebar(SidebarSide::Right),
            SettingChange::Language(Language::Es),
            SettingChange::EditorFont(" JetBrains Mono ".into()),
            SettingChange::EditorFontSize(20),
            SettingChange::HistoryKeepFor(KeepFor::Month),
            SettingChange::EditorLineNumbers(false),
            SettingChange::EditorWordWrap(true),
            SettingChange::EditorAutoSave(true),
            SettingChange::ResponsePlace(ResponsePlace::Beside),
            SettingChange::ResponseSize {
                place: ResponsePlace::Below,
                percent: 80,
            },
            SettingChange::ResponseSize {
                place: ResponsePlace::Beside,
                percent: 20,
            },
            SettingChange::ProxyMode(ProxyMode::Own),
            SettingChange::ProxyType(ProxyType::Socks5),
            SettingChange::ProxyHost(" proxy.test ".into()),
            SettingChange::ProxyPort(1080),
            SettingChange::ProxyUser("me".into()),
            SettingChange::ProxySkip(vec!["*.corp".into(), "10.0.0.0/8".into()]),
            SettingChange::UpdatesCheckOnStart(false),
            shortcut("full_screen", Some("Ctrl+Shift+F")),
        ] {
            change_setting(dir.path(), change).unwrap();
        }
        assert_eq!(load_settings(dir.path()).unwrap(), expected);
    }

    #[test]
    fn a_change_keeps_what_the_person_wrote_in_the_file_since_it_was_read() {
        let dir = folder();
        // The app starts with a typo in the file, and the person fixes it while it is open.
        write(dir.path(), "schema_version = 1\n[editor]\nfont_sise = 20\n");
        assert!(load_settings(dir.path()).is_err());
        write(
            dir.path(),
            "schema_version = 1\n[appearance]\nlanguage = \"en\"\n[editor]\nfont_size = 20\n[shortcuts]\nclose_tab = \"Ctrl+J\"\n",
        );
        let saved = change_setting(dir.path(), SettingChange::Theme(Theme::Dark)).unwrap();
        assert_eq!(saved, load_settings(dir.path()).unwrap());
        assert_eq!(saved.appearance.theme, Theme::Dark);
        assert_eq!(saved.appearance.language, Language::En);
        assert_eq!(saved.editor.font_size, 20);
        assert_eq!(saved.shortcuts["close_tab"], "Ctrl+J");
    }

    #[test]
    fn changing_a_shortcut_keeps_those_of_commands_this_version_does_not_know() {
        let dir = folder();
        write(
            dir.path(),
            "schema_version = 1\n[shortcuts]\nsend_request = \"Ctrl+J\"\n",
        );
        change_setting(dir.path(), shortcut("full_screen", Some(""))).unwrap();
        let saved = change_setting(dir.path(), shortcut("close_tab", Some("F4"))).unwrap();
        assert_eq!(saved.shortcuts.len(), 3);
        let saved = change_setting(dir.path(), shortcut("full_screen", None)).unwrap();
        assert_eq!(saved.shortcuts["send_request"], "Ctrl+J");
        assert_eq!(saved.shortcuts["close_tab"], "F4");
        assert!(!saved.shortcuts.contains_key("full_screen"));
    }

    #[test]
    fn changes_made_at_once_are_all_kept() {
        let dir = folder();
        std::thread::scope(|scope| {
            for number in 0..8 {
                let personal = dir.path();
                scope.spawn(move || {
                    let command = format!("command_{number}");
                    change_setting(personal, shortcut(&command, Some("F2"))).unwrap();
                });
            }
        });
        assert_eq!(load_settings(dir.path()).unwrap().shortcuts.len(), 8);
    }

    #[test]
    fn saving_again_keeps_the_persons_comments_order_and_spelling() {
        let dir = folder();
        write(
            dir.path(),
            "# mine\nschema_version = 1\n\n[editor]\nfont_size = 0x0E # big\n\n[appearance]\ntheme = 'light'\n",
        );
        let settings = change_setting(dir.path(), SettingChange::Theme(Theme::Dark)).unwrap();
        assert_eq!(settings.editor.font_size, 14);
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        assert!(text.contains("font_size = 0x0E # big"), "{text}");
        assert!(text.contains("theme = \"dark\""), "{text}");
        assert!(text.find("[editor]") < text.find("[appearance]"), "{text}");
    }

    #[test]
    fn a_file_that_does_not_load_is_never_rewritten() {
        for text in [
            "schema_version = 2\n[from_the_future]\nx = 1\n",
            "schema_version = 1\n[appearance]\nteme = \"dark\"\n",
            "not toml",
        ] {
            let dir = folder();
            write(dir.path(), text);
            assert!(load_settings(dir.path()).is_err(), "{text}");
            let error = change_setting(dir.path(), SettingChange::Theme(Theme::Dark)).unwrap_err();
            assert!(matches!(error, SettingsError::DoesNotLoad(_)), "{error}");
            assert_eq!(fs::read_to_string(settings_path(dir.path())).unwrap(), text);
        }
    }

    #[test]
    fn why_a_file_does_not_load_is_typed() {
        assert_eq!(
            reason("schema_version = 2\n[from_the_future]\nx = 1\n"),
            ProblemReason::NewerVersion { found: 2, reads: 1 }
        );
        assert_eq!(
            reason("schema_version = 0\n"),
            ProblemReason::WrongSchemaVersion {
                expected: 1,
                found: 0
            }
        );
        assert_eq!(
            reason("[appearance]\n"),
            ProblemReason::MissingSchemaVersion { expected: 1 }
        );
        assert_eq!(
            reason("schema_version = 1\n[appearance]\nteme = \"dark\"\n"),
            ProblemReason::UnknownField {
                field: "teme".into()
            }
        );
        assert!(matches!(
            reason("schema_version = 1\n[editor]\nfont_size = 99\n"),
            ProblemReason::Setting(InvalidSetting {
                field: "editor.font_size",
                problem: SettingProblem::FontSize { found: 99, .. }
            })
        ));
        assert_eq!(
            reason("schema_version = 1\n[editor]\nfont = \"hunter2;\"\n"),
            ProblemReason::Setting(InvalidSetting {
                field: "editor.font",
                problem: SettingProblem::NotFont,
            })
        );
        // Neither the request nor the response can be left with nothing.
        for size in ["size_below = 0", "size_beside = 100"] {
            assert!(matches!(
                reason(&format!("schema_version = 1\n[response]\n{size}\n")),
                ProblemReason::Setting(InvalidSetting {
                    problem: SettingProblem::ResponseSize { .. },
                    ..
                })
            ));
        }
    }

    #[test]
    fn a_font_is_one_name_that_ends_no_quotes() {
        for name in [
            "",
            "Fira Code",
            "M+ 1m",
            "源ノ角ゴシック Code",
            "O'Mono (Bold)",
        ] {
            assert!(is_font(name), "{name}");
        }
        let long = "a".repeat(65);
        for name in [
            "a\"; color: red",
            "a\\",
            "a, b",
            "a;b",
            "a}b",
            "url(a:b)",
            "a\nb",
            "a/*b",
            " a",
            &long,
        ] {
            assert!(!is_font(name), "{name}");
        }
    }

    #[test]
    fn a_problem_says_where_and_never_quotes_the_line() {
        let text = "schema_version = 1\n[appearance]\ntheme = 7 # hunter2\n";
        let problem = parse_settings(Path::new("settings.toml"), text).unwrap_err();
        assert_eq!((problem.line, problem.column), (Some(3), Some(9)));
        assert!(!problem.to_string().contains("hunter2"), "{problem}");
    }

    /// What is written in the file may be a secret in the wrong place: wherever it is, the
    /// problem says where and why, and never what.
    #[test]
    fn a_problem_never_says_a_value_of_the_file() {
        for (line, expected) in [
            (
                "[appearance]\ntheme = \"hunter2\"",
                Some(ProblemReason::UnknownValue {
                    expected: vec!["system".into(), "light".into(), "dark".into()],
                }),
            ),
            (
                "[appearance]\nsidebar = \"hunter2, expected `hunter2`\"",
                Some(ProblemReason::UnknownValue {
                    expected: vec!["left".into(), "right".into()],
                }),
            ),
            (
                "[editor]\nfont_size = \"hunter2\"",
                Some(ProblemReason::WrongType),
            ),
            (
                "[shortcuts]\nclose_tab = [\"hunter2\"]",
                Some(ProblemReason::WrongType),
            ),
            ("[shortcuts]\nclose_tab = \"hunter2\"", None),
            // A password has no field, and is not told where one is looked for.
            (
                "[proxy]\nmode = \"hunter2\"",
                Some(ProblemReason::UnknownValue {
                    expected: vec!["system".into(), "own".into(), "none".into()],
                }),
            ),
            (
                "[proxy]\npassword = \"hunter2\"",
                Some(ProblemReason::UnknownField {
                    field: "password".into(),
                }),
            ),
            ("[proxy]\nhost = \"me:hunter2@proxy.test\"", None),
            ("[proxy]\nuser = \"me:hunter2\"", None),
            ("[proxy]\nskip = [\"me:hunter2@corp.test\"]", None),
            ("theme = hunter2", Some(ProblemReason::Syntax)),
            ("theme = \"hunter2", Some(ProblemReason::Syntax)),
            ("theme = 'hunter2' hunter2", Some(ProblemReason::Syntax)),
        ] {
            let text = format!("schema_version = 1\n{line}\n");
            let problem = parse_settings(Path::new("settings.toml"), &text).unwrap_err();
            let shown = format!("{problem} {problem:?}");
            assert!(!shown.contains("hunter2"), "{shown}");
            if let Some(expected) = expected {
                assert_eq!(*problem.reason, expected, "{line}");
            }
        }
        let version = reason("schema_version = \"hunter2\"\n");
        assert_eq!(version, ProblemReason::WrongType);
    }

    #[test]
    fn a_value_it_cannot_have_is_refused_and_nothing_is_written() {
        let dir = folder();
        for change in [
            SettingChange::InterfaceSize(105),
            SettingChange::EditorFontSize(7),
            shortcut("Not an id", Some("")),
            shortcut("close_tab", Some("W")),
            SettingChange::ProxyHost("http://me:hunter2@proxy.test:3128".into()),
            SettingChange::ProxyUser("me:hunter2".into()),
            SettingChange::ProxyPort(0),
            SettingChange::ProxySkip(vec!["me:hunter2@corp.test".into()]),
        ] {
            let error = change_setting(dir.path(), change).unwrap_err();
            assert!(matches!(error, SettingsError::Invalid(_)), "{error}");
        }
        assert!(!settings_path(dir.path()).exists());
    }

    #[test]
    fn a_shortcut_has_ctrl_or_alt_or_is_a_function_key() {
        for good in [
            "",
            "Ctrl+Shift+P",
            "Ctrl+,",
            "F11",
            "Alt+F4",
            "Ctrl++",
            "Shift+F10",
        ] {
            assert!(is_shortcut(good), "{good}");
        }
        for bad in [
            "P",
            "Shift+P",
            "Ctrl+Ctrl+P",
            "Cmd+P",
            "Ctrl+Foo",
            "F13",
            "F0",
            "Ctrl+",
        ] {
            assert!(!is_shortcut(bad), "{bad}");
        }
    }
}
