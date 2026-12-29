//! What a request cannot do, whoever wrote it: send a file from outside its collection, hold a
//! secret, or have the app write somewhere else. A team's files come from whoever can push to
//! its repository. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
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
/// This is half of the check: `place_of` asks again once its variables are replaced, and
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
    let path = place_of(file, beside)?;
    // Before opening it: a pipe would wait for somebody to write in it.
    len_of_a_file(std::fs::metadata(&path))?;
    let opened = File::open(&path).map_err(|error| BodyFileProblem::from(&error))?;
    len_of_a_file(opened.metadata())?;
    Ok((path, opened))
}

/// Where that file is and how many bytes it has, without opening it: what is only being seen
/// neither reads it nor asks another machine for anything. On Windows, asking for a path such as
/// `\\server\share` is enough to offer that server the person's session. `None`: it is, or its
/// links go, somewhere else than this machine and the folder of the request.
pub(crate) fn see_body_file(
    file: &str,
    beside: Option<&Beside>,
) -> Result<(PathBuf, Option<u64>), BodyFileProblem> {
    let from = beside.map(|beside| beside.apis.as_path());
    let here = |path: &Path| without_leaving(path, from).map_err(|e| BodyFileProblem::from(&e));
    let path = place_of(file, beside)?;
    let real = match beside.map(|beside| beside.of) {
        // Its links were followed already.
        Some(FileOf::Team) => Some(path.clone()),
        Some(FileOf::Person) | None => here(&path)?,
    };
    let len = real.map(|real| len_of_a_file(std::fs::metadata(real)));
    Ok((path, len.transpose()?))
}

/// Where the file that a request's body names is. A team's is where its links end, and not a name
/// that has them; none is followed to another machine, which cannot be inside the collection.
fn place_of(file: &str, beside: Option<&Beside>) -> Result<PathBuf, BodyFileProblem> {
    if file.trim().is_empty() {
        return Err(BodyFileProblem::NoName);
    }
    let Some(beside) = beside else {
        let path = PathBuf::from(file);
        return match path.is_absolute() {
            true => Ok(path),
            false => Err(BodyFileProblem::NotWhole),
        };
    };
    let Beside {
        apis, folder, of, ..
    } = beside;
    let named = beside.at(file);
    match of {
        FileOf::Person => Ok(named),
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
            let real = |path: &Path| {
                let real = real_path(path, apis).map_err(|e| BodyFileProblem::from(&e))?;
                real.ok_or(BodyFileProblem::Outside)
            };
            let named = real(&named)?;
            if !named.starts_with(real(&top)?) {
                return Err(BodyFileProblem::Outside);
            }
            Ok(named)
        }
    }
}

/// How many bytes it has, if it is a file.
fn len_of_a_file(meta: io::Result<std::fs::Metadata>) -> Result<u64, BodyFileProblem> {
    match meta {
        Ok(meta) if meta.is_file() => Ok(meta.len()),
        Ok(_) => Err(BodyFileProblem::NotAFile),
        Err(error) => Err((&error).into()),
    }
}

/// How many links are followed: they can go round.
const MOST_LINKS: usize = 40;

/// Where the links of `path` end, each looked at before it is followed: the system would go
/// through all of them at once. `None`: one goes, or `path` does, to another machine than the one
/// that `from` is in.
pub(crate) fn without_leaving(path: &Path, from: Option<&Path>) -> io::Result<Option<PathBuf>> {
    // On Windows a `..` goes up before any link is followed, and this is what does it. Neither
    // looks at the disk.
    let mut path = std::path::absolute(path)?;
    for _ in 0..=MOST_LINKS {
        if !is_on_the_same_machine(&path, from) {
            return Ok(None);
        }
        let Some(next) = with_its_first_link_followed(&path)? else {
            return Ok(Some(path));
        };
        path = std::path::absolute(next)?;
    }
    Err(io::Error::other("it goes through too many links"))
}

/// Where `path` really is, as the system says it. `None`: in another machine than the folder
/// `from`, and nothing was asked of it.
pub(crate) fn real_path(path: &Path, from: &Path) -> io::Result<Option<PathBuf>> {
    let path = without_leaving(path, Some(from))?;
    path.map(|path| path.canonicalize()).transpose()
}

fn with_its_first_link_followed(path: &Path) -> io::Result<Option<PathBuf>> {
    let mut parts = path.components();
    let mut so_far = PathBuf::new();
    while let Some(part) = parts.next() {
        let folder = so_far.clone();
        so_far.push(part);
        if matches!(part, Component::Normal(_)) && is_link(&so_far) {
            let to = folder.join(std::fs::read_link(&so_far)?);
            let rest = parts.as_path();
            // With nothing after it, `join` would leave a `/` at its end, and no file has one.
            let to = match rest.as_os_str().is_empty() {
                true => to,
                false => to.join(rest),
            };
            return Ok(Some(to));
        }
    }
    Ok(None)
}

/// Whether `path`, a whole one, is in a disk of this machine, or in the share that `from` is in.
/// Only Windows names another machine in a path.
fn is_on_the_same_machine(path: &Path, from: Option<&Path>) -> bool {
    let prefix_of = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => Some(prefix.as_os_str().to_owned()),
        Some(_) | None => None,
    };
    let is_in_the_same_share = || from.is_some_and(|from| is_same_share(path, from));
    let is_known = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            let is_a_disk = match prefix.kind() {
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
                Prefix::Verbatim(name) => is_a_volume(&name.to_string_lossy()),
                Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_) | Prefix::UNC(..) => false,
            };
            is_a_disk || is_in_the_same_share() || prefix_of(path) == from.and_then(prefix_of)
        }
        Some(_) | None => true,
    };
    // `\??\UNC\server` is another way to say it, and no name has a `?` there.
    let mut parts = path.components();
    let has_question = |part: Component<'_>| match part {
        Component::Normal(name) => name.to_string_lossy().contains('?'),
        Component::Prefix(_) | Component::RootDir | Component::CurDir | Component::ParentDir => {
            false
        }
    };
    is_known && !(cfg!(windows) && parts.any(has_question))
}

/// Whether both are in the same share of Windows, which writes it in two ways, `\\server\share` and
/// `\\?\UNC\server\share`, and does not tell case apart in either.
fn is_same_share(one: &Path, other: &Path) -> bool {
    let share = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                Some((server.to_owned(), share.to_owned()))
            }
            Prefix::Disk(_)
            | Prefix::VerbatimDisk(_)
            | Prefix::Verbatim(_)
            | Prefix::DeviceNS(_) => None,
        },
        Some(_) | None => None,
    };
    let (Some(one), Some(other)) = (share(one), share(other)) else {
        return false;
    };
    one.0.eq_ignore_ascii_case(other.0) && one.1.eq_ignore_ascii_case(other.1)
}

/// What is after `folder` in `path`, when it is in it. Both are where they really are.
pub(crate) fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    if let Ok(rest) = path.strip_prefix(folder) {
        return Some(rest.to_path_buf());
    }
    // `strip_prefix` tells the case of a share apart, and only that is not the same here.
    let without_share = |path: &Path| path.components().skip(1).collect::<PathBuf>();
    let rest = is_same_share(path, folder).then(|| without_share(path))?;
    let rest = rest.strip_prefix(without_share(folder)).ok()?;
    Some(rest.to_path_buf())
}

/// Whether `name` is `Volume{…}`, with its number: a disk of this machine, as Windows names one
/// that is mounted in a folder.
fn is_a_volume(name: &str) -> bool {
    let number = name.strip_prefix("Volume{");
    number
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|number| {
            number.len() == 36 && number.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        })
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

/// The first link on the way to `path`, from the top down, or `path` itself: to ask whether what is
/// after it is a link would be to go through it already.
///
/// A team's folder is kept by where it really is, with no links ([`FolderRoot`]). So one that is on
/// the way to it was put there later, by a pull: above it too, when it is not at the top of its
/// repository. Everything that reaches a team's folder asks this before anything else. One that is
/// given by another path, as to `check`, is taken to where it really is first.
///
/// [`FolderRoot`]: spelaion_files::keychain_names::FolderRoot
pub(crate) fn link_on_the_way(path: &Path) -> Option<PathBuf> {
    let mut so_far = PathBuf::new();
    path.components().find_map(|part| {
        so_far.push(part);
        let is_one = matches!(part, Component::Normal(_)) && is_link(&so_far);
        (is_one && !is_a_mounted_disk(&so_far)).then(|| so_far.clone())
    })
}

/// Whether the link `path` is a whole disk of this machine that is mounted in a folder: Windows
/// says that one is a link too, and it can be in where a folder really is.
fn is_a_mounted_disk(path: &Path) -> bool {
    std::fs::read_link(path).is_ok_and(|to| {
        let mut parts = to.components();
        let is_a_disk = match parts.next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Verbatim(name) => is_a_volume(&name.to_string_lossy()),
                Prefix::Disk(_)
                | Prefix::VerbatimDisk(_)
                | Prefix::UNC(..)
                | Prefix::VerbatimUNC(..)
                | Prefix::DeviceNS(_) => false,
            },
            Some(_) | None => false,
        };
        is_a_disk && !parts.any(|part| matches!(part, Component::Normal(_)))
    })
}

/// Whether `path` is a folder, or a link to one. On Windows a link says itself which it is, and
/// where it goes is not asked: it can be another machine, and a pull can bring one.
pub(crate) fn is_folder(path: &Path) -> bool {
    #[cfg(windows)]
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        use std::os::windows::fs::FileTypeExt as _;
        return meta.is_dir() || meta.file_type().is_symlink_dir();
    }
    path.is_dir()
}

/// The link that every request in `apis` would be read and written through, if there is one: a
/// pull can bring `apis`, or any folder that it is in, as a link to anywhere. A person's own
/// requests are wherever they put them.
pub(super) fn link_to_all(apis: &Path, of: FileOf) -> Option<PathBuf> {
    match of {
        FileOf::Person => None,
        FileOf::Team => link_on_the_way(apis),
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
                dir: crate::real_folder::real_folder(),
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
    fn what_is_seen_is_in_the_same_place_as_what_is_sent() {
        let made = Made::new();
        link_folder(&made.at("team/apis/shop/orders/out"), &made.at("home"));
        link_folder(
            &made.at("team/apis/shop/orders/up"),
            &made.at("team/apis/shop"),
        );
        let round = made.at("team/apis/shop/orders/round");
        fs::create_dir(&round).unwrap();
        link_folder(&round.join("a"), &round);
        let whole = made.at("home/id_rsa").display().to_string();
        for of in [FileOf::Team, FileOf::Person] {
            let beside = Beside {
                apis: made.at("team/apis"),
                folder: "shop/orders".into(),
                of,
                vetted: None,
            };
            for file in [
                "a.json",
                "../b.json",
                "up/b.json",
                "up/../../other/c.json",
                "round/a/a/a/../../a.json",
                "out/id_rsa",
                "tools.toml",
                "../../../../home/id_rsa",
                &whole,
                "gone.json",
                "../orders",
                "",
            ] {
                let opened = open_body_file(file, Some(&beside)).map(|(path, opened)| {
                    let len = opened.metadata().unwrap().len();
                    (path, Some(len))
                });
                assert_eq!(see_body_file(file, Some(&beside)), opened, "{file}");
            }
        }
    }

    #[test]
    fn links_that_go_round_end() {
        let made = Made::new();
        let one = made.at("home/one");
        link_folder(&one, &made.at("home/gone"));
        fs::create_dir(made.at("home/gone")).unwrap();
        fs::remove_dir(made.at("home/gone")).unwrap();
        link_folder(&made.at("home/gone"), &one);
        without_leaving(&one.join("x"), None).unwrap_err();
    }

    /// Nothing answers by these names, and nothing asks for them: a path is told by how it is
    /// written, and a link by where it says that it goes.
    #[cfg(windows)]
    #[test]
    fn another_machine_is_known_by_its_path() {
        let see = |path: &str, from: Option<&str>| {
            let from = from.map(Path::new);
            is_on_the_same_machine(&std::path::absolute(path).unwrap(), from)
        };
        for path in [
            r"\\a.invalid\s\x",
            "//a.invalid/s/x",
            r"\\?\UNC\a.invalid\s\x",
            r"\\.\UNC\a.invalid\s\x",
            r"\\?\GLOBALROOT\Device\Mup\a.invalid\s\x",
            r"\??\UNC\a.invalid\s\x",
            r"C:\a\..\??\UNC\a.invalid\s\x",
            r"\\?\Volume{a.invalid}\s\x",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}x\s\x",
        ] {
            assert!(!see(path, None), "{path}");
            assert!(!see(path, Some(r"C:\team")), "{path}");
            assert!(!see(path, Some(r"\\b.invalid\s\team")), "{path}");
        }
        assert!(see(r"C:\a\x", None));
        assert!(see(r"\\?\C:\a\x", None));
        let volume = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\a\x";
        assert!(see(volume, None));
        // A folder that is there already is being read from there.
        let team = r"\\a.invalid\s\team";
        assert!(see(&format!(r"{team}\x"), Some(team)));
        // However each of them is written.
        let really = r"\\?\UNC\a.invalid\s\team";
        for (path, from) in [(r"\\A.INVALID\S\x", really), (really, r"\\A.INVALID\S\x")] {
            assert!(see(path, Some(from)), "{path}");
        }
        for path in [r"\\a.invalid\other\x", r"\\b.invalid\s\x"] {
            assert!(!see(path, Some(really)), "{path}");
        }
        let rest = |path: &str| inside(Path::new(path), Path::new(really));
        assert_eq!(rest(r"\\A.invalid\S\team\c\x"), Some(r"c\x".into()));
        assert_eq!(rest(r"\\a.invalid\s\teams\x"), None);
        assert_eq!(rest(r"\\a.invalid\other\team\x"), None);

        let made = Made::new();
        let link = made.at("home/linked");
        match std::os::windows::fs::symlink_dir(r"\\a.invalid\s", &link) {
            Ok(()) => {
                let found = without_leaving(&link.join("x"), Some(&made.at("team/apis")));
                assert_eq!(found.unwrap(), None);
            }
            // Only who may make links can try this: GitHub's runners can.
            Err(error) => assert!(std::env::var_os("CI").is_none(), "{error}"),
        }
    }

    /// The link is the file itself, and nothing goes after it.
    #[test]
    fn a_link_to_a_file_of_the_collection_is_that_file() {
        let made = Made::new();
        let (link, to) = (
            made.at("team/apis/shop/linked.json"),
            made.at("team/apis/shop/b.json"),
        );
        #[cfg(unix)]
        let done = std::os::unix::fs::symlink(&to, &link);
        #[cfg(windows)]
        let done = std::os::windows::fs::symlink_file(&to, &link);
        // Only who may make links can try this: GitHub's runners can.
        if let Err(error) = done {
            assert!(std::env::var_os("CI").is_none(), "{error}");
            return;
        }
        let found = without_leaving(&link, None).unwrap().unwrap();
        let written = found.to_str().unwrap();
        assert!(written.ends_with("b.json"), "{written}");
        let beside = Beside {
            apis: made.at("team/apis"),
            folder: "shop".into(),
            of: FileOf::Team,
            vetted: None,
        };
        let (_, len) = see_body_file("linked.json", Some(&beside)).unwrap();
        assert_eq!(len, Some(17));
    }

    /// Had it been asked for, it would not be there. A review opens them so, and a send.
    #[cfg(windows)]
    #[test]
    fn a_body_s_file_that_is_a_link_to_another_machine_is_not_asked_for() {
        let made = Made::new();
        let beside = Beside {
            apis: made.at("team/apis"),
            folder: "shop".into(),
            of: FileOf::Team,
            vetted: None,
        };
        let links = [("file.bin", "file.bin"), ("folder", "folder/x.bin")];
        for (link, file) in links {
            let link = made.at("team/apis/shop").join(link);
            let done = match file.contains('/') {
                true => std::os::windows::fs::symlink_dir(r"\\nothing.invalid\s", &link),
                false => std::os::windows::fs::symlink_file(r"\\nothing.invalid\s\x", &link),
            };
            // Only who may make links can try this: GitHub's runners can.
            if let Err(error) = done {
                assert!(std::env::var_os("CI").is_none(), "{error}");
                return;
            }
            let opened = open_body_file(file, Some(&beside)).map(|(path, _)| path);
            assert_eq!(opened, Err(BodyFileProblem::Outside), "{file}");
            let seen = see_body_file(file, Some(&beside));
            assert_eq!(seen, Err(BodyFileProblem::Outside), "{file}");
        }
    }

    /// Above it, at it, or at none. One that is after another is not asked about.
    #[test]
    fn the_first_link_on_the_way_is_the_one_that_is_told() {
        let made = Made::new();
        assert_eq!(link_on_the_way(&made.at("team/apis/shop/b.json")), None);
        assert_eq!(link_on_the_way(&made.at("team/gone/x")), None);
        link_folder(&made.at("team/apis/shop/in"), &made.at("home"));
        let deep = made.at("team/apis/shop/in/id_rsa");
        let expected = Some(made.at("team/apis/shop/in"));
        assert_eq!(link_on_the_way(&deep), expected);
        fs::rename(made.at("team/apis"), made.at("away")).unwrap();
        link_folder(&made.at("team/apis"), &made.at("away"));
        assert_eq!(link_on_the_way(&deep), Some(made.at("team/apis")));
    }

    /// As one that is mounted in a folder is named: `\\?\Volume{…}`. It is of this machine.
    #[cfg(windows)]
    #[test]
    fn a_disk_that_is_named_by_its_number_is_of_this_machine() {
        let made = Made::new();
        let shop = made.at("team/apis/shop").canonicalize().unwrap();
        let shop = shop.to_str().unwrap().strip_prefix(r"\\?\").unwrap();
        let (disk, rest) = shop.split_at(2);
        let volume = std::process::Command::new("mountvol")
            .args([disk, "/L"])
            .output()
            .unwrap();
        let volume = String::from_utf8_lossy(&volume.stdout).trim().to_owned();
        assert!(volume.starts_with(r"\\?\Volume{"), "{volume}");
        let to = format!("{volume}{}", rest.trim_start_matches('\\'));
        fs::write(made.at("team/apis/shop/here.json"), "here").unwrap();
        link_folder(&made.at("team/apis/shop/mounted"), Path::new(&to));
        let read = made.open(FileOf::Team, "../mounted/here.json");
        assert_eq!(read.unwrap(), "here");
        // A folder can really be in one that is mounted, whole. A part of one is a link.
        link_folder(&made.at("disk"), Path::new(&volume));
        assert_eq!(link_on_the_way(&made.at("disk/a")), None);
        let part = made.at("team/apis/shop/mounted");
        assert_eq!(link_on_the_way(&part.join("a")), Some(part));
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
