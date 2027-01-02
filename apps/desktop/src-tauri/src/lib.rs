//! The desktop app: the window and the commands the page calls. A view over the core that
//! translates calls and events and decides nothing (`docs/architecture.md`). No rule about
//! secrets, trust, environments or agents lives here.
//!
//! Every command is declared with `#[command]` (`spelaionapi-desktop-macros`), never with
//! `#[tauri::command]`: it is typed for TypeScript and answers even when it panics (`panics`).
//! `npm run check` fails on a command declared otherwise.

mod agents;
mod answers;
mod browser;
mod code;
mod cookies;
mod curl;
mod documentation;
mod drawings;
mod environment_copies;
mod environments;
mod error;
mod finder;
mod folders;
mod history;
mod k6;
mod menu;
mod open_tabs;
mod page_window;
mod panics;
mod paths;
mod postman;
mod preview;
mod problems;
mod profiles;
mod proxy;
mod requests;
mod sends;
mod settings;
mod startup;
mod tables;
mod update;
mod window;
mod written;

pub use error::{CmdResult, CommandError};

/// The commands and events the page may use, typed for TypeScript by tauri-specta into
/// `src/bindings.ts`.
fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            sends::new_send,
            sends::send_request,
            sends::answer_secrets,
            sends::confirm_send,
            sends::answer_route,
            sends::cancel_send,
            sends::forget_send,
            answers::format_body,
            answers::read_body,
            answers::find_in_body,
            paths::filter_body,
            paths::stop_filter,
            paths::place_in_body,
            paths::recent_paths,
            paths::keep_path,
            tables::make_table,
            tables::arrange_table,
            tables::stop_table,
            tables::table_columns,
            tables::read_table,
            tables::copy_table,
            tables::copy_cell,
            tables::save_table,
            answers::read_picture,
            drawings::open_page,
            drawings::read_svg,
            drawings::read_media,
            drawings::read_pdf_page,
            answers::save_body,
            folders::choose_folder,
            folders::open_folder,
            folders::close_folder,
            folders::review_folder,
            folders::read_review,
            folders::trust_review,
            folders::stop_trusting,
            requests::list_requests,
            requests::open_request,
            requests::inherited_auth,
            requests::inherited_redirects,
            requests::inherited_times,
            requests::save_request,
            requests::save_on_its_own,
            requests::save_new_request,
            requests::credentials_to_save,
            requests::create_folder,
            requests::rename_item,
            requests::move_item,
            requests::place_item,
            requests::sort_folder,
            requests::duplicate_item,
            requests::delete_item,
            requests::choose_body_file,
            requests::choose_part_files,
            finder::open_finder,
            finder::find,
            finder::mark_used,
            open_tabs::restore_tabs,
            open_tabs::keep_tabs,
            open_tabs::set_tabs_aside,
            open_tabs::only_in_tabs,
            open_tabs::close_tabs,
            open_tabs::reopen_tab,
            environments::list_environments,
            environments::choose_environment,
            environments::choose_certificate_file,
            environments::open_environment,
            environments::create_environment,
            environments::save_environment,
            environments::delete_environment,
            environment_copies::environments_side_by_side,
            environment_copies::secrets_to_copy,
            environment_copies::duplicate_environment,
            environments::variables_used,
            environments::variables_of,
            environments::made_up_values,
            preview::preview_request,
            profiles::list_network_profiles,
            profiles::open_network_profile,
            profiles::create_network_profile,
            profiles::save_network_profile,
            profiles::delete_network_profile,
            profiles::choose_key_file,
            cookies::list_cookies,
            cookies::read_cookie,
            cookies::read_set_cookie,
            cookies::write_cookie,
            cookies::delete_cookie,
            cookies::clear_cookies,
            cookies::cookies_kept,
            cookies::keep_cookies,
            cookies::keep_cookies_no_more,
            history::list_history,
            history::beside_past,
            history::open_past,
            history::recall_past,
            history::delete_past,
            history::clear_history,
            agents::list_calls,
            agents::mcp_setup,
            agents::set_up_client,
            curl::read_curl,
            curl::copy_as_curl,
            code::copy_as_code,
            k6::copy_as_k6,
            documentation::read_documentation,
            documentation::read_documentation_picture,
            documentation::ask_for_documentation_picture,
            documentation::open_documentation_link,
            documentation::read_folder_documentation,
            documentation::save_folder_documentation,
            written::lay_out_body,
            written::wrong_json,
            postman::choose_postman_files,
            postman::read_postman,
            postman::import_postman,
            postman::forget_postman,
            settings::get_settings,
            settings::settings_limits,
            settings::change_setting,
            startup::page_ready,
            update::check_for_update,
            update::download_update,
            update::install_update,
            menu::set_menu_language,
            window::set_window_title,
            window::toggle_full_screen,
            window::page_closes_window,
            window::close_request_heard,
            window::close_window,
        ])
        .events(tauri_specta::collect_events![
            settings::SettingsChanged,
            update::UpdateProgress,
            history::HistoryChanged,
            window::WindowCloseRequested,
        ])
        .typ::<CommandError>()
}

/// Writes the TypeScript types of the commands and events to `path` (`src/bindings.ts`).
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    specta_builder()
        .export(
            specta_typescript::Typescript::default()
                .header("// @ts-nocheck\n// Generated by tauri-specta: do not edit by hand."),
            path,
        )
        .map_err(|e| e.to_string())
}

/// Starts the app and opens its window, as `tauri.conf.json` describes it.
pub fn run() {
    let builder = specta_builder();

    // A development build writes the bindings again on every start, so the page never compiles
    // against types older than the commands it calls.
    #[cfg(debug_assertions)]
    if let Err(e) = export_bindings(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts"),
    ) {
        eprintln!("could not write the TypeScript bindings: {e}");
    }

    let typed = builder.invoke_handler();
    let context = tauri::generate_context!();
    let updates = update::Updates::new(&context, spelaionapi_core::personal_folder().as_deref());
    let app = tauri::Builder::default();
    let app = if updates.configured() {
        app.plugin(update::plugin())
    } else {
        app
    };
    let app = if cfg!(target_os = "macos") {
        app.menu(menu::build).on_menu_event(menu::on_event)
    } else {
        app
    };
    let result = app
        // A sync command that panics is answered with an error instead of ending the app.
        .invoke_handler(move |invoke| {
            if !page_window::is_from_the_app(invoke.message.webview_ref()) {
                invoke
                    .resolver
                    .reject("only the app's own page has commands");
                return true;
            }
            panics::catch_sync(invoke, &typed)
        })
        .register_uri_scheme_protocol(page_window::SCHEME, |asked, _| {
            page_window::answer(asked.app_handle(), asked.webview_label())
        })
        // Only for `save_body`: no capability lets the page call it.
        .plugin(tauri_plugin_dialog::init())
        .manage(sends::Sends::of_the_person())
        .manage(requests::Requests::default())
        .manage(finder::Finding::default())
        .manage(postman::ReadImport::default())
        .manage(folders::Reviews::default())
        .manage(history::Histories::default())
        .manage(open_tabs::Keeping::default())
        .manage(open_tabs::Closed::default())
        .manage(window::WindowClosing::default())
        .manage(updates)
        .manage(page_window::OpenPage::default())
        .on_window_event(window::on_window_event)
        .setup(move |app| {
            builder.mount_events(app);
            window::build(app.handle())?;
            history::start(app.handle());
            sends::start(app.handle());
            Ok(())
        })
        .run(context);
    if let Err(e) = result {
        eprintln!("could not start SpelaionAPI: {e}");
        std::process::exit(1);
    }
}
