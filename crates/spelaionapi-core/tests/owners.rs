//! What decides who is told a proxy's password is only changed with an owner's approval
//! (`.github/CODEOWNERS`), in whatever file it is.

use std::path::{Path, PathBuf};

use regex::Regex;

/// The patterns that have an owner, as GitHub reads the ones that are written there: from the
/// root, `**` for any folders, `*` for what is not a `/`, and a last `/` for all that is inside.
fn owned(root: &Path) -> Vec<Regex> {
    let file = std::fs::read_to_string(root.join(".github/CODEOWNERS")).unwrap();
    let lines = file.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines
        .map(|line| {
            let mut words = line.split_whitespace();
            let pattern = words.next().unwrap();
            assert!(words.next().is_some(), "{pattern} has no owner");
            let inside = if pattern.ends_with('/') { ".*" } else { "" };
            let pattern = regex::escape(pattern)
                .replace(r"\*\*/", "(.*/)?")
                .replace(r"\*", "[^/]*");
            Regex::new(&format!("^{pattern}{inside}$")).unwrap()
        })
        .collect()
}

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            into.push(path);
        }
    }
}

#[test]
fn whoever_decides_who_is_told_the_password_of_a_proxy_has_an_owner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().unwrap();
    let owned = owned(&root);
    let decides = [
        // Writing it in what is sent.
        r"\bPROXY_AUTHORIZATION\b",
        r"\bCredential\b",
        // Saying that a connection is to the proxy, which is what lets it be written.
        r"\bforwards(:|,| =)",
    ]
    .map(|one| Regex::new(one).unwrap());
    let mut files = Vec::new();
    sources(&root.join("crates/spelaionapi-core/src/send"), &mut files);
    let mut found = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let Some(why) = decides.iter().find(|one| one.is_match(&text)) else {
            continue;
        };
        found += 1;
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        let name = format!("/{}", name.replace('\\', "/"));
        assert!(
            owned.iter().any(|pattern| pattern.is_match(&name)),
            "{name} has `{why}` and no owner in .github/CODEOWNERS"
        );
    }
    assert!(found > 0, "what it looks for has another name now");
}
