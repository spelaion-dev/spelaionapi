//! Links Visual C++'s runtime into `spelaionapi.exe`, as Tauri does with the app: a Windows
//! without it could not start it. What stays outside, the Universal CRT, is part of Windows.

fn main() {
    static_vcruntime::metabuild();
}
