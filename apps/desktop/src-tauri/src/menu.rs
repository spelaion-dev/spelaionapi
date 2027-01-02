//! macOS's menu bar: the other systems have none. Tauri's own menu is not used, because its Quit
//! ends the app without asking the window, and its Close Window takes Cmd+W, which closes a tab.
//!
//! Its texts are here and not in the page's `locales/`: it is there before the page is. It is
//! compiled in every system, so that one that is not a Mac finds what is wrong in it.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::Language;
use spelaionapi_desktop_macros::command;
use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};

use crate::error::CmdResult;
use crate::window::refused;

const QUIT: &str = "quit";

/// A language that the interface is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ShownLanguage {
    En,
    Es,
}

/// What the menu says: what macOS's own apps say in each language. `{}` is the app's name.
struct Texts {
    about: &'static str,
    services: &'static str,
    hide: &'static str,
    hide_others: &'static str,
    show_all: &'static str,
    quit: &'static str,
    edit: &'static str,
    undo: &'static str,
    redo: &'static str,
    cut: &'static str,
    copy: &'static str,
    paste: &'static str,
    select_all: &'static str,
    window: &'static str,
    minimize: &'static str,
    zoom: &'static str,
}

const ENGLISH: Texts = Texts {
    about: "About {}",
    services: "Services",
    hide: "Hide {}",
    hide_others: "Hide Others",
    show_all: "Show All",
    quit: "Quit {}",
    edit: "Edit",
    undo: "Undo",
    redo: "Redo",
    cut: "Cut",
    copy: "Copy",
    paste: "Paste",
    select_all: "Select All",
    window: "Window",
    minimize: "Minimize",
    zoom: "Zoom",
};

const SPANISH: Texts = Texts {
    about: "Acerca de {}",
    services: "Servicios",
    hide: "Ocultar {}",
    hide_others: "Ocultar otros",
    show_all: "Mostrar todo",
    quit: "Salir de {}",
    edit: "Edición",
    undo: "Deshacer",
    redo: "Rehacer",
    cut: "Cortar",
    copy: "Copiar",
    paste: "Pegar",
    select_all: "Seleccionar todo",
    window: "Ventana",
    minimize: "Minimizar",
    zoom: "Zoom",
};

impl ShownLanguage {
    fn texts(self) -> &'static Texts {
        match self {
            Self::En => &ENGLISH,
            Self::Es => &SPANISH,
        }
    }
}

/// The menu that the app starts with. Which of the system's languages the interface takes is known
/// by the page, which says it once it is there (`set_menu_language`).
pub(crate) fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let language = match crate::settings::current().appearance.language {
        Language::Es => ShownLanguage::Es,
        Language::En | Language::System => ShownLanguage::En,
    };
    build_in(app, language)
}

fn build_in<R: Runtime>(app: &AppHandle<R>, language: ShownLanguage) -> tauri::Result<Menu<R>> {
    let name = &app.package_info().name;
    let texts = language.texts();
    let named = |text: &str| text.replace("{}", name);
    let separator = || PredefinedMenuItem::separator(app);
    let about = AboutMetadata {
        name: Some(name.clone()),
        version: Some(app.package_info().version.to_string()),
        ..Default::default()
    };
    let application = Submenu::with_items(
        app,
        name,
        true,
        &[
            &PredefinedMenuItem::about(app, Some(&named(texts.about)), Some(about))?,
            &separator()?,
            &PredefinedMenuItem::services(app, Some(texts.services))?,
            &separator()?,
            &PredefinedMenuItem::hide(app, Some(&named(texts.hide)))?,
            &PredefinedMenuItem::hide_others(app, Some(texts.hide_others))?,
            &PredefinedMenuItem::show_all(app, Some(texts.show_all))?,
            &separator()?,
            &MenuItem::with_id(app, QUIT, named(texts.quit), true, Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    // Without these the clipboard's keys do nothing in a page on macOS.
    let edit = Submenu::with_items(
        app,
        texts.edit,
        true,
        &[
            &PredefinedMenuItem::undo(app, Some(texts.undo))?,
            &PredefinedMenuItem::redo(app, Some(texts.redo))?,
            &separator()?,
            &PredefinedMenuItem::cut(app, Some(texts.cut))?,
            &PredefinedMenuItem::copy(app, Some(texts.copy))?,
            &PredefinedMenuItem::paste(app, Some(texts.paste))?,
            &PredefinedMenuItem::select_all(app, Some(texts.select_all))?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        texts.window,
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some(texts.minimize))?,
            &PredefinedMenuItem::maximize(app, Some(texts.zoom))?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit, &window])
}

/// The language that the page shows, for the menu to have the same one. Only macOS has a menu.
#[command]
pub async fn set_menu_language(language: ShownLanguage, app: AppHandle) -> CmdResult<()> {
    if cfg!(target_os = "macos") {
        let menu = build_in(&app, language).map_err(refused)?;
        app.set_menu(menu).map_err(refused)?;
    }
    Ok(())
}

/// Quit asks the window to close, as its own close button does: the page asks about what is not
/// saved, and the app ends with its last window.
pub(crate) fn on_event<R: Runtime>(app: &AppHandle<R>, event: tauri::menu::MenuEvent) {
    if event.id() == QUIT {
        for window in app.webview_windows().values() {
            let _ = window.close();
        }
    }
}

/// On Windows alone: macOS makes menus only in the main thread, and Linux with GTK started.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use tauri::menu::MenuItemKind;

    fn said<R: Runtime>(items: Vec<MenuItemKind<R>>) -> Vec<String> {
        let mut all = Vec::new();
        for item in items {
            match item {
                MenuItemKind::Submenu(menu) => {
                    all.push(menu.text().unwrap());
                    all.extend(said(menu.items().unwrap()));
                }
                MenuItemKind::MenuItem(item) => all.push(item.text().unwrap()),
                MenuItemKind::Predefined(item) => all.push(item.text().unwrap()),
                MenuItemKind::Check(_) | MenuItemKind::Icon(_) => unreachable!("it has none"),
            }
        }
        all.retain(|text| !text.is_empty());
        all
    }

    #[test]
    fn the_menu_says_everything_in_the_language_of_the_page() {
        let app = tauri::test::mock_app();
        let name = app.package_info().name.clone();
        let in_language = |language| {
            let menu = build_in(app.handle(), language).unwrap();
            said(menu.items().unwrap())
        };
        let (english, spanish) = (
            in_language(ShownLanguage::En),
            in_language(ShownLanguage::Es),
        );
        assert_eq!(english.len(), spanish.len());
        for (english, spanish) in english.iter().zip(&spanish) {
            let same = [name.as_str(), "Zoom"].contains(&english.as_str());
            assert_eq!(english == spanish, same, "{english}: {spanish}");
            assert!(!spanish.contains("{}"), "{spanish}");
        }
        assert!(spanish.contains(&format!("Salir de {name}")), "{spanish:?}");
    }
}
