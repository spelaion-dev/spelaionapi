//! The person's settings: read, checked and saved by the core, and applied to the window at
//! once. The interface size is the webview's own zoom, set here; the rest the page applies when
//! it hears `SettingsChanged`. These types translate the core's own, generated to TypeScript.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core as core;
use spelaionapi_core::personal_folder;
use spelaionapi_core::proxy::{ProxyMode, ProxyType};
use spelaionapi_core::{KeepFor, Language, ResponsePlace, SidebarSide, Theme};
use spelaionapi_desktop_macros::command;
use tauri::Manager;
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;

macro_rules! mirror_enum {
    ($name:ident = $theirs:ident { $($variant:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($variant),+ }

        impl From<$theirs> for $name {
            fn from(value: $theirs) -> Self {
                match value { $($theirs::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for $theirs {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

mirror_enum!(
    ThemeItem = Theme {
        System,
        Light,
        Dark
    }
);
mirror_enum!(SidebarSideItem = SidebarSide { Left, Right });
mirror_enum!(ResponsePlaceItem = ResponsePlace { Below, Beside });
mirror_enum!(
    KeepForItem = KeepFor {
        Week,
        Month,
        Year,
        Always
    }
);
mirror_enum!(LanguageItem = Language { System, En, Es });
mirror_enum!(ProxyModeItem = ProxyMode { System, Own, None });
mirror_enum!(
    ProxyTypeItem = ProxyType {
        Http,
        Socks5,
        Socks4
    }
);

/// Every setting, as the settings page shows and saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsItem {
    pub theme: ThemeItem,
    /// In percent, one of `SettingsLimits::interface_sizes`.
    pub interface_size: u16,
    pub sidebar: SidebarSideItem,
    pub language: LanguageItem,
    /// The name of the font of the code; empty for the app's own.
    pub editor_font: String,
    pub editor_font_size: u16,
    pub editor_line_numbers: bool,
    pub editor_word_wrap: bool,
    /// Whether a saved request is saved again on its own while it is written.
    pub editor_auto_save: bool,
    /// Whether the history keeps what the servers answer.
    pub history_keep_responses: bool,
    /// How long a send stays in the history.
    pub history_keep_for: KeepForItem,
    pub response_place: ResponsePlaceItem,
    /// How much of its tab a response has below the request, in percent, and then beside it.
    pub response_size_below: u16,
    pub response_size_beside: u16,
    pub proxy_mode: ProxyModeItem,
    /// Of the person's own proxy, as the three after it.
    pub proxy_type: ProxyTypeItem,
    pub proxy_host: String,
    pub proxy_port: u16,
    /// The hosts that go without it.
    pub proxy_skip: Vec<String>,
    /// Who goes by the person's own, or by the system's.
    pub proxy_user: String,
    /// Whether the app looks for a newer version of itself when it starts.
    pub updates_check_on_start: bool,
    /// The person's own keys for the app's commands, by command id; `""` takes a command's
    /// keys away.
    pub shortcuts: BTreeMap<String, String>,
}

impl From<&core::Settings> for SettingsItem {
    fn from(s: &core::Settings) -> Self {
        Self {
            theme: s.appearance.theme.into(),
            interface_size: s.appearance.interface_size,
            sidebar: s.appearance.sidebar.into(),
            language: s.appearance.language.into(),
            editor_font: s.editor.font.clone(),
            editor_font_size: s.editor.font_size,
            editor_line_numbers: s.editor.line_numbers,
            editor_word_wrap: s.editor.word_wrap,
            editor_auto_save: s.editor.auto_save,
            history_keep_responses: s.history.keep_responses,
            history_keep_for: s.history.keep_for.into(),
            response_place: s.response.place.into(),
            response_size_below: s.response.size_below,
            response_size_beside: s.response.size_beside,
            proxy_mode: s.proxy.mode.into(),
            proxy_type: s.proxy.kind.into(),
            proxy_host: s.proxy.host.clone(),
            proxy_port: s.proxy.port,
            proxy_skip: s.proxy.skip.clone(),
            proxy_user: s.proxy.user.clone(),
            updates_check_on_start: s.updates.check_on_start,
            shortcuts: s.shortcuts.clone(),
        }
    }
}

/// One setting changed. The page never sends them all: the ones it shows may be older than the
/// file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum SettingChangeItem {
    Theme(ThemeItem),
    InterfaceSize(u16),
    Sidebar(SidebarSideItem),
    Language(LanguageItem),
    EditorFont(String),
    EditorFontSize(u16),
    EditorLineNumbers(bool),
    EditorWordWrap(bool),
    EditorAutoSave(bool),
    HistoryKeepResponses(bool),
    HistoryKeepFor(KeepForItem),
    ResponsePlace(ResponsePlaceItem),
    /// How much of the tab the response has when it is in `place`.
    ResponseSize {
        place: ResponsePlaceItem,
        percent: u16,
    },
    ProxyMode(ProxyModeItem),
    ProxyType(ProxyTypeItem),
    ProxyHost(String),
    ProxyPort(u16),
    ProxySkip(Vec<String>),
    ProxyUser(String),
    UpdatesCheckOnStart(bool),
    /// A command's keys: `""` takes them away, `null` puts back its default.
    Shortcut {
        command: String,
        keys: Option<String>,
    },
}

impl From<SettingChangeItem> for core::SettingChange {
    fn from(change: SettingChangeItem) -> Self {
        match change {
            SettingChangeItem::Theme(theme) => Self::Theme(theme.into()),
            SettingChangeItem::InterfaceSize(size) => Self::InterfaceSize(size),
            SettingChangeItem::Sidebar(side) => Self::Sidebar(side.into()),
            SettingChangeItem::Language(language) => Self::Language(language.into()),
            SettingChangeItem::EditorFont(font) => Self::EditorFont(font),
            SettingChangeItem::EditorFontSize(size) => Self::EditorFontSize(size),
            SettingChangeItem::EditorLineNumbers(shown) => Self::EditorLineNumbers(shown),
            SettingChangeItem::EditorWordWrap(wraps) => Self::EditorWordWrap(wraps),
            SettingChangeItem::EditorAutoSave(saves) => Self::EditorAutoSave(saves),
            SettingChangeItem::HistoryKeepResponses(keeps) => Self::HistoryKeepResponses(keeps),
            SettingChangeItem::HistoryKeepFor(time) => Self::HistoryKeepFor(time.into()),
            SettingChangeItem::ResponsePlace(place) => Self::ResponsePlace(place.into()),
            SettingChangeItem::ResponseSize { place, percent } => Self::ResponseSize {
                place: place.into(),
                percent,
            },
            SettingChangeItem::ProxyMode(mode) => Self::ProxyMode(mode.into()),
            SettingChangeItem::ProxyType(kind) => Self::ProxyType(kind.into()),
            SettingChangeItem::ProxyHost(host) => Self::ProxyHost(host),
            SettingChangeItem::ProxyPort(port) => Self::ProxyPort(port),
            SettingChangeItem::ProxySkip(skip) => Self::ProxySkip(skip),
            SettingChangeItem::ProxyUser(user) => Self::ProxyUser(user),
            SettingChangeItem::UpdatesCheckOnStart(checks) => Self::UpdatesCheckOnStart(checks),
            SettingChangeItem::Shortcut { command, keys } => Self::Shortcut { command, keys },
        }
    }
}

/// The settings as the file says them, or every default and why the file is not used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    pub settings: SettingsItem,
    /// The file does not load: the defaults apply, and saving is refused until it is fixed.
    pub problem: Option<FileProblemItem>,
}

/// What the settings may be, as the core checks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsLimits {
    pub interface_sizes: Vec<u16>,
    pub editor_font_size_min: u16,
    pub editor_font_size_max: u16,
}

/// The settings were saved: the page applies them.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    pub settings: SettingsItem,
}

/// The webview's zoom for an interface size in percent.
pub(crate) fn interface_scale(size: u16) -> f64 {
    f64::from(size) / 100.0
}

/// The settings now: what the file says, or every default when it does not exist or does not
/// load.
pub(crate) fn current() -> core::Settings {
    personal_folder()
        .and_then(|personal| core::load_settings(&personal).ok())
        .unwrap_or_default()
}

fn zoom(app: &tauri::AppHandle, interface_size: u16) {
    for window in app.webview_windows().values() {
        // A window that cannot zoom keeps its size.
        let _ = window.set_zoom(interface_scale(interface_size));
    }
}

/// The settings as the file is now, which the page applies: the person may have changed it by
/// hand. The interface size is applied here.
#[command]
pub async fn get_settings(app: tauri::AppHandle) -> CmdResult<SettingsState> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let (settings, problem) = match core::load_settings(&personal) {
        Ok(settings) => (settings, None),
        Err(problem) => (core::Settings::default(), Some((&problem).into())),
    };
    zoom(&app, settings.appearance.interface_size);
    Ok(SettingsState {
        settings: SettingsItem::from(&settings),
        problem,
    })
}

#[command]
pub async fn settings_limits() -> CmdResult<SettingsLimits> {
    Ok(SettingsLimits {
        interface_sizes: core::INTERFACE_SIZES.to_vec(),
        editor_font_size_min: *core::EDITOR_FONT_SIZES.start(),
        editor_font_size_max: *core::EDITOR_FONT_SIZES.end(),
    })
}

fn not_saved(error: core::SettingsError) -> CommandError {
    match error {
        core::SettingsError::Invalid(invalid) => CommandError::InvalidSetting {
            field: invalid.field.to_owned(),
            reason: (&invalid.problem).into(),
        },
        core::SettingsError::DoesNotLoad(problem) => CommandError::DoesNotLoad {
            problem: (&problem).into(),
        },
        core::SettingsError::Io { source, .. } => CommandError::NotSaved {
            detail: source.to_string(),
        },
        core::SettingsError::WouldNotReadBack { detail, .. } => CommandError::NotSaved { detail },
    }
}

/// Changes one setting in the file as it is now, then applies them all: the interface size here,
/// the rest in the page when it hears `SettingsChanged`. The core refuses a value it cannot
/// have, and then nothing changes.
#[command]
pub async fn change_setting(change: SettingChangeItem, app: tauri::AppHandle) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let settings = core::change_setting(&personal, change.into()).map_err(not_saved)?;
    zoom(&app, settings.appearance.interface_size);
    // A page that misses it keeps what it had until it reads the settings again.
    let _ = SettingsChanged {
        settings: SettingsItem::from(&settings),
    }
    .emit(&app);
    Ok(())
}
