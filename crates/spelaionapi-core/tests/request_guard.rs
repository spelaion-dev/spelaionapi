//! What a request cannot do, whoever wrote it, and the ways around it: a body file from outside
//! its collection, a secret written in a file, a link to somewhere else.

use std::fs;
use std::path::PathBuf;

use spelaion_files::FileOf;
use spelaionapi_core::collections::{
    Auth, Body, CollectionsFolder, FolderDefaults, InvalidRequest, Request, RequestProblem,
    SaveError, body_file_stays_inside,
};
use spelaionapi_core::{FileProblem, ProblemReason};

const GET: &str = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.example\"\n";

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn empty() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self { dir }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("apis").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn folder(&self, of: FileOf) -> CollectionsFolder {
        CollectionsFolder::new(self.dir.path(), of)
    }
}

/// The problem of a request that ends in `text`, in the collection `c`.
fn problem_of(of: FileOf, text: &str) -> Option<FileProblem> {
    let place = Place::empty();
    place.write("c/r.toml", &format!("{GET}{text}"));
    let all = place.folder(of).load();
    all.request("c/r").unwrap().content.clone().err()
}

fn is(problem: &FileProblem, field: &str, expected: &RequestProblem) -> bool {
    matches!(problem.reason.as_ref(), ProblemReason::Request(InvalidRequest { field: found, problem })
        if found == field && problem == expected)
}

#[test]
fn a_teams_body_file_does_not_leave_its_collection() {
    for (id, file, inside) in [
        ("shop/r", "a.json", true),
        ("shop/r", "bodies/a.json", true),
        ("shop/r", "../a.json", false),
        ("shop/r", "bodies/../../a.json", false),
        ("shop/orders/r", "../a.json", true),
        ("shop/orders/r", "../../a.json", false),
        ("shop/orders/r", "../../shop/a.json", false),
        ("shop/orders/r", "./.././/x/../../shop", false),
        ("shop/r", "/etc/passwd", false),
        ("shop/r", "C:/Users/a", false),
        ("shop/r", "C:a", false),
        ("shop/r", "a.json:stream", false),
        ("shop/r", "..\\a.json", false),
        ("shop/r", "\\\\server\\share", false),
        ("shop/r", ".. /a.json", false),
        ("shop/r", ".../a.json", false),
        ("shop/r", "a\0", false),
        ("shop/r", "", false),
    ] {
        assert_eq!(body_file_stays_inside(id, file), inside, "{id}: {file:?}");
    }
}

/// In each place a request names a file.
#[test]
fn a_teams_request_with_a_file_outside_does_not_load() {
    let file = "../../.ssh/id_ed25519";
    for (body, field) in [
        (format!("type = \"file\"\nfile = \"{file}\""), "body.file"),
        (format!("type = \"json\"\nfile = \"{file}\""), "body.file"),
        (format!("type = \"xml\"\nfile = \"{file}\""), "body.file"),
        (format!("type = \"text\"\nfile = \"{file}\""), "body.file"),
        (
            format!(
                "type = \"multipart\"\nparts = [{{ name = \"a\", value = \"\" }}, {{ name = \"b\", file = \"{file}\", enabled = false }}]"
            ),
            "body.parts[2].file",
        ),
    ] {
        let text = format!("[body]\n{body}\n");
        let problem = problem_of(FileOf::Team, &text).unwrap();
        assert!(
            is(&problem, field, &RequestProblem::FileOutside),
            "{problem}"
        );
        assert_eq!(problem.line, Some(6));
        assert!(!format!("{problem} {problem:?}").contains("id_ed25519"));
        // A person's own request can name any file of theirs.
        assert_eq!(problem_of(FileOf::Person, &text), None);
    }
}

#[test]
fn a_secret_written_in_a_file_is_refused_and_not_repeated() {
    let secret = "s3cr3t";
    for value in [
        secret.to_owned(),
        String::new(),
        format!("{{{secret}}}"),
        format!("{{{{ {secret} }}}}"),
        format!("{{{{{secret}"),
        format!("${{env:{secret}}}"),
    ] {
        for (auth, field) in [
            (
                format!("type = \"bearer\"\ntoken = \"{value}\""),
                "auth.token",
            ),
            (
                format!("type = \"basic\"\npassword = \"{value}\"\nusername = \"{{{{u}}}}\""),
                "auth.password",
            ),
            (
                format!("type = \"api_key\"\nvalue = \"{value}\"\nname = \"k\"\nin = \"query\""),
                "auth.value",
            ),
        ] {
            // Whoever wrote it: a personal folder may be in git too.
            for of in [FileOf::Team, FileOf::Person] {
                let problem = problem_of(of, &format!("[auth]\n{auth}\n")).unwrap();
                assert!(
                    is(&problem, field, &RequestProblem::LiteralSecret),
                    "{problem}"
                );
                assert_eq!(problem.line, Some(6));
                assert!(!format!("{problem} {problem:?}").contains(secret));
            }
        }
    }
    let ours = "[auth]\ntype = \"bearer\"\ntoken = \"prefix-{{token}}\"\n";
    assert_eq!(problem_of(FileOf::Team, ours), None);
}

#[test]
fn neither_is_saved() {
    let place = Place::empty();
    let team = place.folder(FileOf::Team);
    let mut request = Request::new("POST", "https://a.example");
    request.auth = Some(Auth::Bearer {
        token: "s3cr3t".into(),
    });
    let error = team.save_request("c/r", None, &request).unwrap_err();
    assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    assert!(!format!("{error} {error:?}").contains("s3cr3t"));
    let folder = FolderDefaults {
        auth: request.auth.take(),
        ..FolderDefaults::default()
    };
    let error = team.save_folder("c", None, &folder).unwrap_err();
    assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    request.body = Some(Body::File {
        file: "../secrets".into(),
    });
    let error = team.save_request("c/r", None, &request).unwrap_err();
    assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    assert!(!place.path("").exists());
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &std::path::Path, to: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            // `/` would start an option.
            .args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

#[test]
fn nothing_is_read_nor_written_through_a_linked_folder() {
    let place = Place::empty();
    let outside = Place::empty();
    place.write("c/r.toml", GET);
    outside.write("c/r.toml", GET);
    link_folder(&place.path("linked"), &outside.path("c"));
    link_folder(&place.path("c/linked"), &outside.path("c"));
    let request = Request::new("GET", "https://b.example");
    for of in [FileOf::Team, FileOf::Person] {
        let all = place.folder(of).load();
        assert_eq!(all.collections.len(), 1);
        assert!(all.collections[0].folders.is_empty());
        assert_eq!(all.problems.len(), 2, "{:?}", all.problems);
        for id in ["linked/new", "c/linked/new", "c/linked/deep/new"] {
            let error = place.folder(of).save_request(id, None, &request);
            assert!(
                matches!(error, Err(SaveError::Link { .. })),
                "{id}: {error:?}"
            );
        }
        let error = place
            .folder(of)
            .save_folder("linked", None, &FolderDefaults::default());
        assert!(matches!(error, Err(SaveError::Link { .. })), "{error:?}");
    }
    assert_eq!(fs::read_dir(outside.path("c")).unwrap().count(), 1);
}

/// Unix alone: Windows asks for a permission to link a file.
#[cfg(unix)]
#[test]
fn a_teams_linked_file_is_not_written() {
    use std::os::unix::fs::symlink;
    let place = Place::empty();
    let outside = Place::empty();
    place.write("c/r.toml", GET);
    symlink(outside.path("none"), place.path("c/new.toml")).unwrap();
    symlink(outside.path("none"), place.path("c/_folder.toml")).unwrap();
    let request = Request::new("GET", "https://b.example");
    let team = place.folder(FileOf::Team);
    let error = team.save_request("c/new", None, &request);
    assert!(matches!(error, Err(SaveError::Link { .. })), "{error:?}");
    let error = team.save_folder("c", None, &FolderDefaults::default());
    assert!(matches!(error, Err(SaveError::Link { .. })), "{error:?}");
    assert!(!outside.path("none").exists());
}
