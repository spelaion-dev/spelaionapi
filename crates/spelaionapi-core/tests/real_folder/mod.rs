//! A temporary folder by where it really is, as a team's is kept once it is open: on macOS there is
//! a link on the way to all of them, which would be taken for one that a pull brought.

pub fn real_folder() -> tempfile::TempDir {
    let all = std::env::temp_dir();
    // Windows has none there, and would write it as `\\?\C:\…`, where a `/` is part of a name.
    #[cfg(not(windows))]
    let all = all.canonicalize().unwrap();
    tempfile::tempdir_in(all).unwrap()
}
