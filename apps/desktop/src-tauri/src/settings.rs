//! The person's settings: read, checked and saved by the core, and applied to the window at
//! once. The interface size is the webview's own zoom, set here; the rest the page applies when
//! it hears `SettingsChanged`. These types translate the core's own, generated to TypeScript.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core as core;
use spelaionapi_core::personal_folder;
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

        impl From<core::$theirs> for $name {
            fn from(value: core::$theirs) -> Self {
                match value { $(core::$theirs::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for core::$theirs {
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
mirror_enum!(LanguageItem = Language { System, En, Es });

/// Every setting, as the settings page shows and saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsItem {
    pub theme: ThemeItem,
    /// In percent, one of `SettingsLimits::interface_sizes`.
    pub interface_size: u16,
    pub sidebar: SidebarSideItem,
    pub language: LanguageItem,
    pub editor_font_size: u16,
    pub editor_line_numbers: bool,
    pub editor_word_wrap: bool,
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
            editor_font_size: s.editor.font_size,
            editor_line_numbers: s.editor.line_numbers,
            editor_word_wrap: s.editor.word_wrap,
            shortcuts: s.shortcuts.clone(),
        }
    }
}

impl From<SettingsItem> for core::Settings {
    fn from(s: SettingsItem) -> Self {
        core::Settings {
            schema_version: core::SETTINGS_SCHEMA_VERSION,
            appearance: core::Appearance {
                theme: s.theme.into(),
                interface_size: s.interface_size,
                sidebar: s.sidebar.into(),
                language: s.language.into(),
            },
            editor: core::EditorSettings {
                font_size: s.editor_font_size,
                line_numbers: s.editor_line_numbers,
                word_wrap: s.editor_word_wrap,
            },
            shortcuts: s.shortcuts,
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

#[command]
pub async fn get_settings() -> CmdResult<SettingsState> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(match core::load_settings(&personal) {
        Ok(settings) => SettingsState {
            settings: SettingsItem::from(&settings),
            problem: None,
        },
        Err(problem) => SettingsState {
            settings: SettingsItem::from(&core::Settings::default()),
            problem: Some((&problem).into()),
        },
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

/// Saves every setting, then applies them: the interface size here, the rest in the page when
/// it hears `SettingsChanged`. The core refuses a value it cannot have, and then nothing
/// changes. Returns what was saved.
#[command]
pub async fn save_settings(
    settings: SettingsItem,
    app: tauri::AppHandle,
) -> CmdResult<SettingsItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let settings = core::Settings::from(settings);
    core::save_settings(&personal, &settings).map_err(not_saved)?;
    let saved = SettingsItem::from(&settings);
    for window in app.webview_windows().values() {
        // A window that cannot zoom keeps its size.
        let _ = window.set_zoom(interface_scale(saved.interface_size));
    }
    // A page that misses it keeps what it had until it reads the settings again.
    let _ = SettingsChanged {
        settings: saved.clone(),
    }
    .emit(&app);
    Ok(saved)
}
