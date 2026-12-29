//! What a request cannot do, whoever wrote it: send a file from outside its collection, hold a
//! secret, or have the app write somewhere else. A team's files come from whoever can push to
//! its repository. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use spelaion_files::FileOf;
use url::Url;

use super::reading::is_reserved;
use super::template::has_variable;
use crate::body::with_a_free_name;
use crate::trust::{Contents, FileNow, Vetted, body_item};

/// Whether the path `file` of the request `id` (`<collection>/…/<request>`), as it is written,
/// stays inside its collection. A team's request can name no other file: a pull could send
/// someone's private key.
///
/// This is half of the check: `open_body_file` asks again once its variables are replaced, and
/// refuses one that leaves through a link.
pub fn body_file_stays_inside(id: &str, file: &str) -> bool {
    // On Windows `\` separates too, and `:` starts at a drive or names a stream.
    if file.is_empty() || file.starts_with('/') || file.contains(['\\', ':', '\0']) {
        return false;
    }
    // Folders between the collection and the request: `shop/orders/import` has one.
    let mut inside = id.split('/').count().saturating_sub(2);
    for part in file.split('/') {
        match part {
            ".." => match inside.checked_sub(1) {
                Some(above) => inside = above,
                None => return false,
            },
            "" | "." => {}
            // Windows drops the dots and spaces a name ends in: `.. ` would be `..`.
            _ if part.ends_with(['.', ' ']) => return false,
            _ => inside += 1,
        }
    }
    true
}

/// Where a request is, which its body files are named from.
#[derive(Debug, Clone)]
pub(crate) struct Beside {
    pub apis: PathBuf,
    /// The folder it is in: `<collection>/…`.
    pub folder: String,
    pub of: FileOf,
    /// What a team's files have to be to be sent. `None`: it was not looked at.
    pub vetted: Option<Arc<Vetted>>,
}

/// What is sent of the file that a request of `beside` names `file`, and is open: a team's, only
/// as the person trusted it. That one is a copy of the bytes that were compared, which nobody can
/// write in later; the system deletes it once it is closed.
pub(crate) fn to_be_sent(
    file: &str,
    mut opened: File,
    beside: Option<&Beside>,
) -> io::Result<Result<File, Box<FileNow>>> {
    let Some(beside) = beside.filter(|beside| beside.of == FileOf::Team) else {
        return Ok(Ok(opened));
    };
    let vetted = beside
        .vetted
        .as_ref()
        .ok_or_else(|| io::Error::other("the team's folder is not trusted"))?;
    let mut copy = with_a_free_name(tempfile::tempfile)?;
    let contents = Contents::copied(&mut opened, &mut copy)?;
    Ok(vetted
        .check(body_item(beside, file), contents)
        .map(|()| copy))
}

impl Beside {
    /// Where `file` is, by its name alone.
    pub fn at(&self, file: &str) -> PathBuf {
        let mut path = self.apis.join(&self.folder);
        // As the system writes it: `/` separates everywhere.
        path.extend(Path::new(file).components());
        path
    }

    /// The name of the file that is in `path`, a whole one: from the request's folder when it is
    /// in its collection, so that it goes with it. One that is elsewhere, whole.
    pub fn name(&self, path: &Path) -> String {
        let whole = || path.display().to_string();
        let mut folders = self.folder.split('/');
        let collection = self.apis.join(folders.next().unwrap_or_default());
        let Ok(inside) = path.strip_prefix(&collection) else {
            return whole();
        };
        let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
        let Some(parts) = parts else {
            return whole();
        };
        let folders: Vec<&str> = folders.collect();
        let same = folders.iter().zip(&parts).take_while(|(a, b)| a == b);
        // The last one is the file's.
        let same = same.count().min(parts.len().saturating_sub(1));
        let up = vec![".."; folders.len() - same];
        [&up, &parts[same..]].concat().join("/")
    }
}

/// Why the file of a body is not sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BodyFileProblem {
    #[error("no file is named")]
    NoName,
    #[error("it is not there")]
    NotThere,
    #[error("it is a folder, or something else that is not a file")]
    NotAFile,
    /// Named by a team's request: a pull could have it send anything of the person's.
    #[error("it is outside the request's collection")]
    Outside,
    #[error("a request that is in no folder names it by its whole path")]
    NotWhole,
    #[error("it cannot be read: {detail}")]
    Unreadable { detail: String },
}

impl From<&io::Error> for BodyFileProblem {
    fn from(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::NotThere,
            io::ErrorKind::IsADirectory => Self::NotAFile,
            // Not our enum: the standard library adds to it.
            _ => Self::Unreadable {
                detail: error.to_string(),
            },
        }
    }
}

/// Opens the file that a request's body names, with no variables left in its name, and says where
/// it is. A team's request opens no file outside its collection, whatever links there are on the
/// way. The person's own request opens the one it names.
pub(crate) fn open_body_file(
    file: &str,
    beside: Option<&Beside>,
) -> Result<(PathBuf, File), BodyFileProblem> {
    if file.trim().is_empty() {
        return Err(BodyFileProblem::NoName);
    }
    let path = match beside {
        None if !Path::new(file).is_absolute() => return Err(BodyFileProblem::NotWhole),
        None => PathBuf::from(file),
        Some(
            beside @ Beside {
                apis, folder, of, ..
            },
        ) => {
            let named = beside.at(file);
            match of {
                FileOf::Person => named,
                FileOf::Team => {
                    let own = file.rsplit('/').next().unwrap_or(file);
                    let as_written = body_file_stays_inside(&format!("{folder}/_"), file);
                    if !as_written || is_reserved(own) || link_to_all(apis, *of).is_some() {
                        return Err(BodyFileProblem::Outside);
                    }
                    let collection = folder.split('/').next().unwrap_or(folder);
                    let top = apis.join(collection);
                    if is_link(&top) {
                        return Err(BodyFileProblem::Outside);
                    }
                    // What is opened is where the links end, and not a name that has them.
                    let real =
                        |path: &Path| path.canonicalize().map_err(|e| BodyFileProblem::from(&e));
                    let named: PathBuf = real(&named)?;
                    if !named.starts_with(real(&top)?) {
                        return Err(BodyFileProblem::Outside);
                    }
                    named
                }
            }
        }
    };
    // Before opening it: a pipe would wait for somebody to write in it.
    let is_file = |meta: io::Result<std::fs::Metadata>| match meta {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(BodyFileProblem::NotAFile),
        Err(error) => Err((&error).into()),
    };
    is_file(std::fs::metadata(&path))?;
    let opened = File::open(&path).map_err(|error| BodyFileProblem::from(&error))?;
    is_file(opened.metadata())?;
    Ok((path, opened))
}

/// Whether a `token`, a `password` or an API key's `value` leaves the secret to an environment.
/// One written here would be in git for everyone who can read it.
pub(super) fn is_by_variable(value: &str) -> bool {
    has_variable(value)
}

/// Whether `address` is of the server that `base_url` names: the same scheme, host and port. What
/// a folder gives that may be secret goes nowhere else (ADR-002). A folder with no `base_url`
/// does not say where it may go, and one that still has a variable is not known.
pub(crate) fn is_same_server(address: &str, base_url: Option<&str>) -> bool {
    let read = |address: &str| {
        let url = Url::parse(address.trim()).ok()?;
        let host = url.host()?.to_owned();
        Some((url.scheme().to_owned(), host, url.port_or_known_default()?))
    };
    let given = base_url.and_then(read);
    given.is_some() && given == read(address)
}

/// Whether the `Host` that a header says is the one that `base_url` names: a server that has
/// several answers as the one that it is told.
pub(super) fn is_same_host(host: &str, base_url: Option<&str>) -> bool {
    let scheme = base_url.and_then(|base| base.split_once("://"));
    scheme
        .is_some_and(|(scheme, _)| is_same_server(&format!("{scheme}://{}", host.trim()), base_url))
}

/// Whether `path` is a link, to a file or to a folder: what is written there lands elsewhere.
pub(crate) fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink())
}

/// The link that every request in `apis` would be read and written through, if there is one: a
/// pull can bring `apis`, or the whole `.spelaion/` it is in, as a link to anywhere. A person's
/// own requests are wherever they put them.
pub(super) fn link_to_all(apis: &Path, of: FileOf) -> Option<PathBuf> {
    match of {
        FileOf::Person => None,
        FileOf::Team => [apis.parent()?, apis]
            .into_iter()
            .find(|path| is_link(path))
            .map(Path::to_path_buf),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read as _;

    use super::*;

    const KEY: &str = "someone's private key";

    /// A folder with a request in `shop/orders`, and a key beside it that is of nobody's
    /// business.
    struct Made {
        dir: tempfile::TempDir,
    }

    impl Made {
        fn new() -> Self {
            let made = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            for (file, text) in [
                ("team/apis/shop/orders/a.json", "in the folder"),
                ("team/apis/shop/b.json", "in the collection"),
                ("team/apis/shop/orders/tools.toml", KEY),
                ("team/apis/other/c.json", KEY),
                ("home/id_rsa", KEY),
            ] {
                let file = made.at(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            made
        }

        fn at(&self, file: &str) -> PathBuf {
            self.dir.path().join(file)
        }

        fn open(&self, of: FileOf, file: &str) -> Result<String, BodyFileProblem> {
            let beside = Beside {
                apis: self.at("team/apis"),
                folder: "shop/orders".into(),
                of,
                vetted: None,
            };
            let (_, mut opened) = open_body_file(file, Some(&beside))?;
            let mut text = String::new();
            opened.read_to_string(&mut text).unwrap();
            Ok(text)
        }
    }

    /// Links a folder: on Windows with a junction, which needs no permission.
    fn link_folder(link: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")))
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    #[test]
    fn a_team_s_request_opens_nothing_outside_its_collection() {
        let made = Made::new();
        let open = |file: &str| made.open(FileOf::Team, file);
        assert_eq!(open("a.json").unwrap(), "in the folder");
        assert_eq!(open("../orders/./a.json").unwrap(), "in the folder");
        assert_eq!(open("../b.json").unwrap(), "in the collection");
        let whole = made.at("home/id_rsa").display().to_string();
        for file in [
            "../../other/c.json",
            "../../../../home/id_rsa",
            "../../shop/b.json",
            "..\\..\\other\\c.json",
            "tools.toml",
            "TOOLS.toml",
            &whole,
            &whole.replace('\\', "/"),
            "/etc/passwd",
            "a.json:stream",
        ] {
            assert_eq!(open(file), Err(BodyFileProblem::Outside), "{file}");
        }

        link_folder(&made.at("team/apis/shop/orders/linked"), &made.at("home"));
        assert_eq!(open("linked/id_rsa"), Err(BodyFileProblem::Outside));
        // One that stays inside is where it says.
        link_folder(
            &made.at("team/apis/shop/orders/up"),
            &made.at("team/apis/shop"),
        );
        assert_eq!(open("up/b.json").unwrap(), "in the collection");
        #[cfg(unix)]
        {
            let link = made.at("team/apis/shop/orders/key.json");
            std::os::unix::fs::symlink(made.at("home/id_rsa"), link).unwrap();
            assert_eq!(open("key.json"), Err(BodyFileProblem::Outside));
        }
    }

    #[test]
    fn a_collection_that_is_a_link_gives_a_team_s_request_no_file() {
        let made = Made::new();
        let shop = made.at("team/apis/shop");
        fs::rename(&shop, made.at("home/shop")).unwrap();
        link_folder(&shop, &made.at("home/shop"));
        let open = |of: FileOf| made.open(of, "a.json");
        assert_eq!(open(FileOf::Team), Err(BodyFileProblem::Outside));
        assert_eq!(open(FileOf::Person).unwrap(), "in the folder");

        let made = Made::new();
        let apis = made.at("team/apis");
        fs::rename(&apis, made.at("home/apis")).unwrap();
        link_folder(&apis, &made.at("home/apis"));
        let sent = made.open(FileOf::Team, "a.json");
        assert_eq!(sent, Err(BodyFileProblem::Outside));
    }

    #[test]
    fn a_file_of_the_collection_is_named_from_the_request() {
        let made = Made::new();
        // On Linux a `..` goes up only from a folder that is there, as a request's is.
        fs::create_dir_all(made.at("team/apis/shop/users/old")).unwrap();
        let beside = |folder: &str| Beside {
            apis: made.at("team/apis"),
            folder: folder.into(),
            of: FileOf::Team,
            vetted: None,
        };
        for (folder, file, name) in [
            ("shop/orders", "team/apis/shop/orders/a.json", "a.json"),
            ("shop/orders", "team/apis/shop/b.json", "../b.json"),
            (
                "shop/users/old",
                "team/apis/shop/orders/a.json",
                "../../orders/a.json",
            ),
            ("shop", "team/apis/shop/orders/a.json", "orders/a.json"),
        ] {
            let (beside, file) = (beside(folder), made.at(file));
            assert_eq!(beside.name(&file), name);
            assert!(open_body_file(name, Some(&beside)).is_ok(), "{name}");
        }
        for file in [
            "team/apis/other/c.json",
            "home/id_rsa",
            "team/apis/shopping/a",
        ] {
            let file = made.at(file);
            assert_eq!(beside("shop").name(&file), file.display().to_string());
        }
    }

    #[test]
    fn the_person_s_own_request_opens_the_file_it_names() {
        let made = Made::new();
        let open = |file: &str| made.open(FileOf::Person, file);
        let whole = made.at("home/id_rsa").display().to_string();
        assert_eq!(open("a.json").unwrap(), "in the folder");
        assert_eq!(open("../../../../home/id_rsa").unwrap(), KEY);
        assert_eq!(open(&whole).unwrap(), KEY);
        for (file, problem) in [
            ("", BodyFileProblem::NoName),
            (" ", BodyFileProblem::NoName),
            ("nothing.json", BodyFileProblem::NotThere),
            ("no/folder/a.json", BodyFileProblem::NotThere),
            ("../orders", BodyFileProblem::NotAFile),
        ] {
            assert_eq!(open(file), Err(problem), "{file}");
        }
        // In no folder there is nothing to name it from.
        let alone = |file: &str| open_body_file(file, None).map(|(path, _)| path);
        assert_eq!(alone("a.json"), Err(BodyFileProblem::NotWhole));
        assert_eq!(alone(&whole), Ok(PathBuf::from(&whole)));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_waited_for() {
        let made = Made::new();
        let pipe = made.at("team/apis/shop/orders/pipe");
        let done = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(done.unwrap().success());
        for of in [FileOf::Team, FileOf::Person] {
            assert_eq!(made.open(of, "pipe"), Err(BodyFileProblem::NotAFile));
        }
    }
}
