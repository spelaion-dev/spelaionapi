//! `spelaionapi.exe` starts on a Windows without Visual C++'s redistributable: the runtime is
//! linked into it (`build.rs`), as Tauri links it into the app. Without it, Windows only says
//! that a DLL is missing.

#![cfg(all(windows, target_env = "msvc"))]

/// A program has the name of each DLL that it loads in plain ASCII. The redistributable's are
/// these with a version (`VCRUNTIME140.dll`). The Universal C Runtime (`api-ms-win-crt-*.dll`)
/// is not one of them: it is part of Windows.
#[test]
fn the_program_needs_no_visual_c_runtime() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_spelaionapi")).unwrap();
    let program = program.to_ascii_lowercase();
    for name in ["vcruntime", "msvcp", "concrt"] {
        let needed = program
            .windows(name.len() + 1)
            .any(|bytes| bytes.starts_with(name.as_bytes()) && bytes[name.len()].is_ascii_digit());
        assert!(!needed, "spelaionapi.exe needs {name}*.dll: see build.rs");
    }
}
