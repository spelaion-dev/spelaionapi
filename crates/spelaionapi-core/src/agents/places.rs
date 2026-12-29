//! Where the person's files are, taken out of what an agent is told: their paths have the name of
//! the person, and of their projects.

use std::path::{Path, PathBuf};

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
            let real = path.canonicalize().ok();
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
        // Everything is in it.
        let root = Places::new(vec![("/".into(), "~")]);
        assert_eq!(root.out_of("/a/b"), "/a/b");
    }
}
