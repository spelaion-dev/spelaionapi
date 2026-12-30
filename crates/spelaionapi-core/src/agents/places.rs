//! Where the person's files are, taken out of what an agent is told: their paths have the name of
//! the person, and of their projects.

use std::path::{Path, PathBuf};

use crate::collections::real_path;
use crate::folders::Folders;

/// The folders whose path is not told, and what is said instead. The longest first.
pub(super) struct Places(Vec<(String, &'static str)>);

impl Places {
    /// Of the person of `personal`: their home, that folder, and the teams' that are open.
    pub fn of(personal: &Path) -> Self {
        let mut places = Vec::new();
        places.extend(std::env::home_dir().map(|home| (home, "~")));
        places.push((personal.to_path_buf(), "<the person's folder>"));
        // With a list that does not load there is no team's folder to tell of.
        let teams = Folders::new(personal).teams().unwrap_or_default();
        let repositories = teams.iter().filter_map(|team| team.path().parent());
        places.extend(repositories.map(|one| (one.to_path_buf(), "<the team's folder>")));
        Self::new(places)
    }

    fn new(places: Vec<(PathBuf, &'static str)>) -> Self {
        let mut all = Vec::new();
        for (path, said) in places {
            // `/` is in every path.
            if path.parent().is_none() {
                continue;
            }
            // A pull can bring a link to another machine, which is asked for nothing.
            let real = real_path(&path, &path).ok().flatten();
            for path in [Some(path), real].into_iter().flatten() {
                let path = path.display().to_string();
                let path = as_compared(&path.replace(LONG_PATH, ""));
                all.push((path.trim_end_matches('/').to_owned(), said));
            }
        }
        all.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        Self(all)
    }

    /// `text` without them.
    pub fn out_of(&self, text: &str) -> String {
        let mut text = text.replace(LONG_PATH, "");
        for (path, said) in &self.0 {
            let mut from = 0;
            while let Some(at) = as_compared(&text)[from..].find(path.as_str()) {
                let (start, end) = (from + at, from + at + path.len());
                // `/home/ana` is not in `/home/anabel`.
                let after = text[end..].trim_start_matches(['.', '-']);
                let goes_on = after.starts_with(|next: char| next.is_alphanumeric() || next == '_');
                if goes_on {
                    from = end;
                } else {
                    text.replace_range(start..end, said);
                    from = start + said.len();
                }
            }
        }
        text
    }
}

/// How Windows starts a path that it has looked for.
const LONG_PATH: &str = r"\\?\";

/// `path` as it is compared, with every letter where it was: Windows does not tell `A` from `a`,
/// nor `\` from `/`.
fn as_compared(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/").to_ascii_lowercase()
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_told_from_where_the_person_knows_it() {
        let (home, inside) = if cfg!(windows) {
            (r"C:\Users\Ana", r"C:\Users\Ana\git\shop")
        } else {
            ("/home/ana", "/home/ana/git/shop")
        };
        let places = Places::new(vec![(home.into(), "~"), (inside.into(), "<team>")]);
        for (text, told) in [
            (format!("{inside}: no"), "<team>: no".to_owned()),
            (
                format!("in {home} and {inside}."),
                "in ~ and <team>.".to_owned(),
            ),
            (format!("{home}bel and {home}"), format!("{home}bel and ~")),
            (r"\\?\".to_owned() + home, "~".to_owned()),
            ("a ñ b".to_owned(), "a ñ b".to_owned()),
        ] {
            assert_eq!(places.out_of(&text), told, "{text}");
        }
        if cfg!(windows) {
            assert_eq!(places.out_of("c:/users/ana/x.toml"), "~/x.toml");
        }
        // Where it really is, too: that is how the system names it.
        let dir = tempfile::tempdir().unwrap();
        let (link, really) = (dir.path().join("link"), dir.path().join("really"));
        std::fs::create_dir(&really).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&really, &link).unwrap();
        #[cfg(windows)]
        {
            let mut made = std::process::Command::new("cmd");
            let made = made.args(["/C", "mklink", "/J"]).args([&link, &really]);
            assert!(made.output().unwrap().status.success());
        }
        let places = Places::new(vec![(link.clone(), "~")]);
        let really = really.canonicalize().unwrap();
        for path in [link, really] {
            let file = path.join("x.toml").display().to_string();
            assert_eq!(
                places.out_of(&file).replace('\\', "/"),
                "~/x.toml",
                "{file}"
            );
        }
        // Everything is in it.
        let root = Places::new(vec![("/".into(), "~")]);
        assert_eq!(root.out_of("/a/b"), "/a/b");
    }

    /// A pull can bring a link to another machine, here `\\localhost`: where it goes is not asked,
    /// so what it is there is not known.
    #[cfg(windows)]
    #[test]
    fn another_machine_is_not_asked_where_a_path_is() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let dir = tempfile::tempdir().unwrap();
            let whole = dir.path().canonicalize().unwrap().display().to_string();
            let (disk, rest) = whole.trim_start_matches(LONG_PATH).split_at(2);
            let shared = PathBuf::from(format!(r"\\localhost\{}${rest}", &disk[..1]));
            let link = dir.path().join("link");
            let linked = std::os::windows::fs::symlink_dir(&shared, &link);
            // Only an administrator can use it, and only who may make links can make one: GitHub's
            // runners are both.
            if !shared.is_dir() || linked.is_err() {
                assert!(std::env::var_os("CI").is_none(), "{linked:?}");
                println!("NOT TESTED: a link to another machine cannot be made here");
                return done.send(()).unwrap();
            }
            let really = link.canonicalize().unwrap().display().to_string();
            let places = Places::new(vec![(link, "~")]);
            assert!(!places.out_of(&really).contains('~'), "{really}");
            done.send(()).unwrap();
        });
        let limit = std::time::Duration::from_secs(60);
        wait.recv_timeout(limit).expect("it failed, or took long");
    }
}
