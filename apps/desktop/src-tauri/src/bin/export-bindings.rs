//! Writes `apps/desktop/src/bindings.ts`, the TypeScript types of the Tauri commands and events.
//! `npm run bindings` (`cargo run -p spelaionapi-desktop --features bindings --bin
//! export-bindings`). A binary and not a test because on Windows the tests of a Tauri crate do
//! not start (they lack the app manifest); the feature keeps it out of the app's bundle.

fn main() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
    if let Err(e) = spelaionapi_desktop_lib::export_bindings(&path) {
        eprintln!("could not write {}: {e}", path.display());
        std::process::exit(1);
    }
    println!("{}", path.display());
}
