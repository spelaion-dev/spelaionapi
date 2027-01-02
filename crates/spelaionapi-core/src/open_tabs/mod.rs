//! The open tabs, kept in the personal folder so that they come back when the app starts again:
//! what is written in each one, never an answer, and never what may be secret (`redacted`).
//! Bringing them back sends nothing.

mod closed;
mod description;
mod redacted;

use std::fs::{File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};

use crate::collections::{Body, Edited, Request, Times};
pub use closed::{ClosedTabs, Reopened};
use description::{KeptDescription, with_description_hidden};
use redacted::{Kept, seen};

/// In the personal folder.
const FILE: &str = "api/open-tabs.toml";
/// One that cannot be read or shown is put here, and not written over.
const OLD_FILE: &str = "api/open-tabs.old.toml";
/// Beside it: who has it locked is the only one that reads it and writes it.
const LOCK: &str = "api/open-tabs.lock";
const VERSION: u32 = 1;
/// In bytes, of the file: it is written again and again while somebody types.
const MOST: usize = 16 * 1024 * 1024;

/// What is written in a tab. It may hold a secret: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Written {
    pub edited: Edited,
    /// What is written for the types of body that it does not have now.
    pub others: Vec<Body>,
}

/// A tab to be kept.
#[derive(Clone)]
pub struct OpenTab {
    pub place: Place,
    /// The one in front.
    pub active: bool,
    /// Before the others, and left open when those are closed.
    pub pinned: bool,
    /// `None`: what its file says.
    pub written: Option<Written>,
    /// With `written`; without it, they are its file's too.
    pub times: Times,
    /// The documentation, in the same way.
    pub description: Option<String>,
    /// What was not kept another time and the tab still tells of, by its name.
    pub missing: Vec<String>,
}

#[derive(Clone)]
pub enum Place {
    /// In no file yet.
    New {
        /// The one in its name.
        number: u32,
        folder: Option<String>,
    },
    Saved {
        request: String,
        /// What its file said when the tab read it.
        was: Option<Box<Request>>,
    },
}

/// A tab that comes back.
#[derive(Clone)]
pub struct RestoredTab {
    pub place: RestoredPlace,
    pub active: bool,
    pub pinned: bool,
    pub written: Option<Written>,
    /// With `written`; without it, they are its file's too.
    pub times: Times,
    /// The documentation, in the same way.
    pub description: Option<String>,
    /// What it had and may be secret, by its name: it was not kept.
    pub missing: Vec<String>,
}

#[derive(Clone)]
pub enum RestoredPlace {
    New {
        number: u32,
        folder: Option<String>,
    },
    Saved {
        request: String,
        /// Its file, as it is now. `None`: it is gone, or does not load.
        now: Option<Box<Request>>,
        /// Whether that is what the tab had read.
        is_same: bool,
    },
}

#[derive(Serialize, Deserialize)]
struct KeptTabs {
    schema_version: u32,
    #[serde(default)]
    tabs: Vec<KeptTab>,
}

#[derive(Serialize, Deserialize)]
struct KeptTab {
    place: KeptPlace,
    #[serde(default)]
    active: bool,
    #[serde(default, skip_serializing_if = "is_not")]
    pinned: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<Kept>,
    /// With `written`. An earlier version did not keep them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    times: Option<Times>,
    /// In the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<KeptDescription>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum KeptPlace {
    New {
        number: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    Saved {
        request: String,
        /// What its file said, without its secrets, when there is something written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<String>,
    },
}

/// The open tabs of the folder `personal`, which are of one program at a time: two that wrote
/// them would each lose the other's.
pub struct OpenTabs {
    personal: PathBuf,
    /// Locked until this goes, or the program ends however it ends.
    _claim: File,
}

impl OpenTabs {
    /// `None` when another program that is running has them.
    pub fn claim(personal: &Path) -> io::Result<Option<Self>> {
        let file = personal.join(LOCK);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let claim = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)?;
        match claim.try_lock() {
            Ok(()) => Ok(Some(Self {
                personal: personal.to_path_buf(),
                _claim: claim,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Writes the open tabs, instead of those that were there. Says, for each one, the names of
    /// what it has and is not written because it may be secret. What its file still says in
    /// `files` is not lost.
    pub fn keep(
        &self,
        tabs: &[OpenTab],
        files: &impl Fn(&str) -> Option<Request>,
    ) -> io::Result<Vec<Vec<String>>> {
        let (tabs, lost) = tabs.iter().map(|tab| kept(tab, files)).unzip();
        let text = toml::to_string(&KeptTabs {
            schema_version: VERSION,
            tabs,
        })
        .map_err(io::Error::other)?;
        if text.len() > MOST {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let file = self.personal.join(FILE);
        if !std::fs::read(&file).is_ok_and(|now| now == text.as_bytes()) {
            atomic::replace(&file, text.as_bytes(), NewFileMode::OwnerOnly)?;
        }
        Ok(lost)
    }

    /// The tabs that were open, with the files of their requests as they are now in `files`. One
    /// that only showed a file that is gone does not come back: it had nothing else.
    pub fn restore(
        &self,
        files: &impl Fn(&str) -> Option<Request>,
    ) -> io::Result<Vec<RestoredTab>> {
        let file = self.personal.join(FILE);
        let mut bytes = Vec::new();
        match File::open(&file) {
            Ok(open) => open.take(MOST as u64 + 1).read_to_end(&mut bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let Some(kept) = read_kept(&bytes) else {
            // A newer version's, or cut: what is in it may be all that there is of somebody's work.
            self.set_aside()?;
            return Ok(Vec::new());
        };
        let tabs = kept.tabs.into_iter();
        Ok(tabs.filter_map(|tab| restored(tab, files)).collect())
    }

    /// Puts what is kept in another file, for the next time to start with nothing: what was
    /// restored could not even be shown.
    pub fn set_aside(&self) -> io::Result<()> {
        match std::fs::rename(self.personal.join(FILE), self.personal.join(OLD_FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// The addresses that are written in the tabs that are kept of the folder `personal`, whoever has
/// them: they are only read. One that was just written may not be there yet.
pub(crate) fn addresses(personal: &Path) -> Vec<String> {
    let mut bytes = Vec::new();
    let read = File::open(personal.join(FILE))
        .and_then(|open| open.take(MOST as u64 + 1).read_to_end(&mut bytes));
    let kept = read_kept(&bytes).filter(|_| read.is_ok());
    let tabs = kept.into_iter().flat_map(|kept| kept.tabs);
    let written = tabs.filter_map(|tab| tab.written);
    written
        .map(|written| written.address().to_owned())
        .collect()
}

fn read_kept(bytes: &[u8]) -> Option<KeptTabs> {
    (bytes.len() <= MOST)
        .then(|| toml::from_slice::<KeptTabs>(bytes).ok())
        .flatten()
        .filter(|kept| kept.schema_version == VERSION)
}

fn is_not(it: &bool) -> bool {
    !it
}

/// The names of what is only in `tab` and may be secret: the file of its request, in `files`, does
/// not say it, or says something else since the tab read it.
pub fn only_in_tab(tab: &OpenTab, files: &impl Fn(&str) -> Option<Request>) -> Vec<String> {
    kept(tab, files).1
}

/// A tab as it is written, and the names of what it loses.
fn kept(tab: &OpenTab, files: &impl Fn(&str) -> Option<Request>) -> (KeptTab, Vec<String>) {
    let (written, description, lost) = match &tab.written {
        Some(written) => {
            // The file may be gone, or somebody may have changed it: nothing is there any more.
            let file = match &tab.place {
                Place::New { .. } => None,
                Place::Saved { request, was } => was.as_deref().filter(|was| {
                    let now = files(request);
                    now.as_ref() == Some(*was)
                }),
            };
            let (written, mut lost) = Kept::of(written, file);
            let description = KeptDescription::of(tab.description.as_deref(), file, &mut lost);
            (Some(written), Some(description), lost)
        }
        None => (None, None, Vec::new()),
    };
    let mut missing = tab.missing.clone();
    missing.extend(
        lost.iter()
            .filter(|name| !tab.missing.contains(name))
            .cloned(),
    );
    let place = match &tab.place {
        Place::New { number, folder } => KeptPlace::New {
            number: *number,
            folder: folder.clone(),
        },
        Place::Saved { request, was } => KeptPlace::Saved {
            request: request.clone(),
            seen: was
                .as_deref()
                .filter(|_| written.is_some())
                .and_then(seen_without_secrets),
        },
    };
    let kept = KeptTab {
        place,
        active: tab.active,
        pinned: tab.pinned,
        missing,
        times: written.is_some().then_some(tab.times),
        description,
        written,
    };
    (kept, lost)
}

/// What a file said, to know it again: its documentation too is without what may be secret.
fn seen_without_secrets(file: &Request) -> Option<String> {
    seen(&with_description_hidden(file))
}

fn restored(tab: KeptTab, files: &impl Fn(&str) -> Option<Request>) -> Option<RestoredTab> {
    let KeptTab {
        place,
        active,
        pinned,
        mut missing,
        written,
        times,
        description,
    } = tab;
    let place = match place {
        KeptPlace::New { number, folder } => RestoredPlace::New { number, folder },
        KeptPlace::Saved { request, seen: was } => {
            let now = files(&request).map(Box::new);
            if written.is_none() && now.is_none() {
                return None;
            }
            let is_same = written.is_none()
                || (was.is_some() && now.as_deref().and_then(seen_without_secrets) == was);
            RestoredPlace::Saved {
                request,
                now,
                is_same,
            }
        }
    };
    let times = times.unwrap_or_else(|| match &place {
        RestoredPlace::Saved { now: Some(now), .. } => Times::of(now),
        RestoredPlace::Saved { now: None, .. } | RestoredPlace::New { .. } => Times::default(),
    });
    let file = match &place {
        RestoredPlace::Saved {
            now, is_same: true, ..
        } => now.as_deref(),
        RestoredPlace::Saved { is_same: false, .. } | RestoredPlace::New { .. } => None,
    };
    let written = written.map(|written| {
        let (written, more) = written.read(file);
        for name in more {
            if !missing.contains(&name) {
                missing.push(name);
            }
        }
        written
    });
    let description = match description {
        Some(description) => description.read(file, &mut missing),
        None => match &place {
            RestoredPlace::Saved { now: Some(now), .. } => now.description.clone(),
            RestoredPlace::Saved { now: None, .. } | RestoredPlace::New { .. } => None,
        },
    };
    Some(RestoredTab {
        place,
        active,
        pinned,
        written,
        times,
        description,
        missing,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use spelaion_files::FileOf;

    use super::*;
    use crate::collections::{
        ApiKeyPlace, Auth, CollectionsFolder, Content, GraphQl, GraphQlDocument, Part, Row, Times,
    };
    use crate::graphql::LOGIN;

    struct Person {
        dir: tempfile::TempDir,
        files: CollectionsFolder,
        tabs: OpenTabs,
    }

    const FILE_SAYS: &str = "schema_version = 1\nmethod = \"GET\"\nurl = \"http://a/{id}\"\nheaders = [{ name = \"Authorization\", value = \"Bearer hunter1\" }, { name = \"X-A\", value = \"1\" }]\n[path]\nid = \"7\"\n[body]\ntype = \"json\"\ntext = '{\"password\": \"hunter1\"}'\n";

    impl Person {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let files = CollectionsFolder::new(dir.path(), FileOf::Person);
            let tabs = OpenTabs::claim(dir.path()).unwrap().unwrap();
            let person = Self { dir, files, tabs };
            person.write(FILE_SAYS);
            person
        }

        fn write(&self, text: &str) {
            let file = self.dir.path().join("apis/c/r.toml");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn read(&self, id: &str) -> Option<Request> {
            self.files.read_request(id).ok().flatten()
        }

        fn request(&self) -> Request {
            self.files.read_request("c/r").unwrap().unwrap()
        }

        /// The request of the file in a tab, with something else in it.
        fn tab(&self, change: impl FnOnce(&mut Edited)) -> OpenTab {
            let was = self.request();
            let mut edited = Edited::of(&was);
            change(&mut edited);
            OpenTab {
                place: Place::Saved {
                    request: "c/r".into(),
                    was: Some(Box::new(was)),
                },
                active: true,
                pinned: false,
                written: Some(Written {
                    edited,
                    others: Vec::new(),
                }),
                times: Times::default(),
                description: None,
                missing: Vec::new(),
            }
        }

        fn kept(&self) -> String {
            fs::read_to_string(self.dir.path().join(FILE)).unwrap()
        }

        /// What comes back of `tabs`, and what was lost of each.
        fn again(&self, tabs: &[OpenTab]) -> (Vec<RestoredTab>, Vec<Vec<String>>) {
            let lost = self.tabs.keep(tabs, &|id| self.read(id)).unwrap();
            assert!(!self.kept().contains("hunter"), "{}", self.kept());
            (self.restore(), lost)
        }

        fn restore(&self) -> Vec<RestoredTab> {
            self.tabs.restore(&|id| self.read(id)).unwrap()
        }
    }

    fn new_tab(edited: Edited, others: Vec<Body>) -> OpenTab {
        OpenTab {
            place: Place::New {
                number: 3,
                folder: Some("c".into()),
            },
            active: false,
            pinned: false,
            written: Some(Written { edited, others }),
            times: Times::default(),
            description: None,
            missing: Vec::new(),
        }
    }

    fn text(text: &str) -> Content {
        Content::Text {
            text: text.into(),
            variables: false,
        }
    }

    fn blank() -> Edited {
        Edited {
            method: "GET".into(),
            url: String::new(),
            query: Vec::new(),
            path: BTreeMap::new(),
            headers: Vec::new(),
            auth: None,
            body: None,
            follow_redirects: None,
        }
    }

    #[test]
    fn what_is_written_comes_back_whatever_it_is() {
        let person = Person::new();
        let part = |value: Option<&str>, file: Option<&str>| Part {
            name: "p".into(),
            value: value.map(str::to_owned),
            file: file.map(str::to_owned),
            content_type: Some("text/csv".into()),
            enabled: false,
            description: Some("d".into()),
        };
        let off = Row {
            enabled: false,
            value: None,
            ..Row::new("off", "")
        };
        let asked = |query: &str, variables: &str| {
            Body::Graphql(GraphQl {
                document: GraphQlDocument::Query {
                    query: query.into(),
                },
                query_variables: Some(variables.into()),
                operation: None,
                variables: true,
            })
        };
        let query = |query: &str| asked(query, "{\"first\": ");
        let bodies = vec![
            Body::Json(text("{\"a\":\n\t'''\"\"\"\\ \u{1} ñ}")),
            Body::Xml(Content::File {
                file: "a.xml".into(),
            }),
            Body::Form {
                fields: vec![Row::new("a", "1"), off.clone()],
            },
            Body::Multipart {
                parts: vec![part(Some("1"), None), part(None, Some("b.png"))],
            },
            Body::File {
                file: "c.bin".into(),
            },
            query("{ users { id key: name } }"),
            query("{ viewer { apiTokens(first: 10) { nodes { id token: name } } } }"),
            query("{ users {\n  id key: na"),
            query("query A(\n  $token: String!\n  $first: Int = 10\n) { a }"),
            asked(
                LOGIN,
                "{\"email\": \"ana@b.test\", \"password\": {{password}}}",
            ),
        ];
        for body in bodies.iter().cloned().map(Some).chain([None]) {
            // Half written: no request can be this.
            let edited = Edited {
                url: "htt".into(),
                query: vec![off.clone(), Row::new("a", "1"), Row::new("a", "")],
                path: [("id".to_owned(), String::new())].into(),
                headers: vec![Row::new("", "x")],
                body,
                follow_redirects: Some(false),
                ..blank()
            };
            let tab = new_tab(edited, bodies.clone());
            let (back, lost) = person.again(std::slice::from_ref(&tab));
            assert!(back[0].written == tab.written);
            assert_eq!((lost, back[0].missing.len()), (vec![vec![]], 0));
            assert!(
                matches!(&back[0].place, RestoredPlace::New { number: 3, folder: Some(f) } if f == "c")
            );
        }
    }

    #[test]
    fn the_times_that_are_written_come_back() {
        let person = Person::new();
        person.write(&format!("{FILE_SAYS}[options]\ntimeout = 5\n"));
        let own = [
            (None, None),
            (Some(2), None),
            (None, Some(90)),
            // What was typed was no time: it is still to be put right.
            (Some(0), Some(7)),
        ];
        for (connect_timeout, timeout) in own {
            let times = Times {
                connect_timeout,
                timeout,
            };
            let of_a_file = OpenTab {
                times,
                ..person.tab(|_| {})
            };
            let new = OpenTab {
                times,
                ..new_tab(blank(), Vec::new())
            };
            let (back, _) = person.again(&[of_a_file, new]);
            assert_eq!([back[0].times, back[1].times], [times, times]);
        }
    }

    /// An earlier version kept what was written in a tab without its times, which it did not show.
    #[test]
    fn a_tab_that_was_kept_without_its_times_has_the_ones_of_its_file() {
        let person = Person::new();
        person.write(&format!("{FILE_SAYS}[options]\ntimeout = 5\n"));
        let tab = person.tab(|edited| edited.method = "PUT".into());
        let tabs = [tab, new_tab(blank(), Vec::new())];
        person.tabs.keep(&tabs, &|id| person.read(id)).unwrap();
        let mut kept: toml::Table = person.kept().parse().unwrap();
        for tab in kept["tabs"].as_array_mut().unwrap() {
            assert!(tab.as_table_mut().unwrap().remove("times").is_some());
        }
        fs::write(person.dir.path().join(FILE), kept.to_string()).unwrap();
        let back = person.restore();
        assert_eq!(back[0].written.as_ref().unwrap().edited.method, "PUT");
        assert_eq!(back[0].times.timeout, Some(5));
        assert_eq!(back[1].times, Times::default());
    }

    #[test]
    fn the_documentation_that_is_written_comes_back() {
        let person = Person::new();
        person.write(&format!("description = \"of the file\"\n{FILE_SAYS}"));
        for says in [None, Some("# One\n\n| a |\n|---|\n| ''' \"\"\" |\n")] {
            let description = says.map(str::to_owned);
            let of_a_file = OpenTab {
                description: description.clone(),
                ..person.tab(|_| {})
            };
            let new = OpenTab {
                description: description.clone(),
                ..new_tab(blank(), Vec::new())
            };
            let (back, lost) = person.again(&[of_a_file, new]);
            assert_eq!(back[0].description, description);
            assert_eq!(back[1].description, description);
            assert!(lost.iter().all(Vec::is_empty), "{lost:?}");
        }
        // A version that did not show it kept the tab.
        let tab = person.tab(|edited| edited.method = "PUT".into());
        person.tabs.keep(&[tab], &|id| person.read(id)).unwrap();
        let mut kept: toml::Table = person.kept().parse().unwrap();
        let tab = kept["tabs"][0].as_table_mut().unwrap();
        assert!(tab.remove("description").is_some());
        fs::write(person.dir.path().join(FILE), kept.to_string()).unwrap();
        let back = person.restore();
        assert_eq!(back[0].description.as_deref(), Some("of the file"));
    }

    #[test]
    fn what_may_be_secret_in_the_documentation_is_only_in_the_file() {
        let person = Person::new();
        let says = "Send `Authorization: Bearer hunter2hunter2`";
        let tab = || OpenTab {
            description: Some(says.into()),
            ..person.tab(|_| {})
        };
        let (back, lost) = person.again(&[tab()]);
        assert_eq!(lost, [["Authorization"]]);
        assert_eq!(back[0].missing, ["Authorization"]);

        // The file says the same: nothing is lost while it does.
        person.write(&format!("description = \"{says}\"\n{FILE_SAYS}"));
        let (back, lost) = person.again(&[tab()]);
        assert!(lost[0].is_empty(), "{lost:?}");
        assert_eq!(back[0].description.as_deref(), Some(says));
        person.write(FILE_SAYS);
        let back = person.restore();
        assert!(back[0].missing.contains(&"Authorization".to_owned()));
        assert!(!back[0].description.as_deref().unwrap().contains("hunter"));
    }

    #[test]
    fn what_may_be_secret_is_not_written_and_is_named() {
        let person = Person::new();
        let edited = Edited {
            url: "https://ana:hunter2@a.test/{token}".into(),
            query: vec![Row::new("api_key", "hunter2"), Row::new("page", "1")],
            path: [("token".to_owned(), "hunter2".to_owned())].into(),
            headers: vec![
                Row::new("Authorization", "Bearer hunter2"),
                Row::new("X-Key", "{{key}}"),
            ],
            body: Some(Body::Json(text("{\"password\": \"hunter2\", \"a\": 1}"))),
            ..blank()
        };
        let other = Body::Form {
            fields: vec![Row::new("secret", "hunter2")],
        };
        let (back, lost) = person.again(&[new_tab(edited, vec![other])]);
        let names = [
            "user:password",
            "api_key",
            "token",
            "Authorization",
            "password",
            "secret",
        ];
        assert_eq!(lost, [names]);
        assert_eq!(back[0].missing, names);
        let Some(Written { edited, .. }) = &back[0].written else {
            panic!("nothing came back");
        };
        assert_eq!(edited.headers[1].value.as_deref(), Some("{{key}}"));
        assert!(edited.body == Some(Body::Json(text("{\"password\": \"\", \"a\": 1}"))));
        // They are still told of until somebody writes them.
        let again = OpenTab {
            missing: back[0].missing.clone(),
            ..new_tab(edited.clone(), Vec::new())
        };
        let (back, lost) = person.again(&[again]);
        assert_eq!(lost, [[""; 0]]);
        assert_eq!(back[0].missing, names);
    }

    /// `again` fails when the file that is written has `hunter2`.
    #[test]
    fn a_secret_inside_a_value_with_a_plain_name_is_not_written() {
        for (value, name) in [
            ("https://john.doe:1234 hunter2@a.test/x", "user:password"),
            ("https://ana maria: hunter2@a.test", "user:password"),
            ("https://a.test/?token=hunter2&b=1", "token"),
            ("Server=a.test;Password=hunter2;b=1", "Password"),
        ] {
            let person = Person::new();
            let fields = vec![Row::new("note", value)];
            let edited = Edited {
                url: "https://a.test".into(),
                query: fields.clone(),
                path: [("note".to_owned(), value.to_owned())].into(),
                headers: fields.clone(),
                body: Some(Body::Form { fields }),
                ..blank()
            };
            let (_, lost) = person.again(&[new_tab(edited, Vec::new())]);
            assert_eq!(lost, [[name]], "{value}");
        }
    }

    /// `again` fails when the file that is written has `hunter2`.
    #[test]
    fn an_email_with_what_it_is_of_comes_back() {
        let person = Person::new();
        let body = Body::Json(text(
            r#"{"members": ["user:ana@example.com", "SMTP:a@b.test"]}"#,
        ));
        let email = Row::new("X-User-Email", "accounts.google.com:ana@example.com");
        let edited = Edited {
            url: "https://a.test/?q=from:ana@b.test".into(),
            headers: vec![email.clone()],
            body: Some(body.clone()),
            ..blank()
        };
        let (back, lost) = person.again(&[new_tab(edited, Vec::new())]);
        assert_eq!(lost, [Vec::<String>::new()]);
        let Some(Written { edited, .. }) = &back[0].written else {
            panic!("nothing came back");
        };
        assert_eq!(edited.url, "https://a.test/?q=from:ana@b.test");
        assert!(edited.headers == [email] && edited.body == Some(body));
    }

    #[test]
    fn the_credential_of_a_tab_is_not_written_and_its_variables_are() {
        let person = Person::new();
        let key = |value: &str, place| Auth::ApiKey {
            name: "X-Team".into(),
            value: value.into(),
            place,
        };
        let basic = |password: &str| Auth::Basic {
            username: "ana".into(),
            password: password.into(),
        };
        let bearer = |token: &str| Auth::Bearer {
            token: token.into(),
        };
        let aws = |access: &str, secret: &str| Auth::Aws {
            access_key: access.into(),
            secret_key: secret.into(),
            session_token: Some("{{t}}".into()),
            region: "eu-west-1".into(),
            service: "s3".into(),
        };
        for (auth, kept, named) in [
            (basic("hunter2"), basic(""), true),
            (basic("{{password}}"), basic("{{password}}"), false),
            (bearer("hunter2"), bearer(""), true),
            (bearer("{{token}}"), bearer("{{token}}"), false),
            (
                key("hunter2", ApiKeyPlace::Header),
                key("", ApiKeyPlace::Header),
                true,
            ),
            (
                key("hunter2", ApiKeyPlace::Query),
                key("", ApiKeyPlace::Query),
                true,
            ),
            (aws("{{a}}", "hunter2"), aws("{{a}}", ""), true),
            (aws("hunter2", "{{s}}"), aws("", "{{s}}"), true),
            (aws("{{a}}", "{{s}}"), aws("{{a}}", "{{s}}"), false),
        ] {
            let edited = Edited {
                auth: Some(auth),
                ..blank()
            };
            let (back, lost) = person.again(&[new_tab(edited, Vec::new())]);
            let Some(Written { edited, .. }) = &back[0].written else {
                panic!("nothing came back");
            };
            assert!(edited.auth == Some(kept), "{lost:?}");
            assert_eq!(lost[0].len(), usize::from(named), "{lost:?}");
            assert_eq!(back[0].missing, lost[0]);
        }
    }

    /// `again` fails when the file that is written has `hunter2`.
    #[test]
    fn a_text_that_only_starts_as_a_json_is_not_written_with_its_secrets() {
        for (body, name) in [
            (
                "[default]\naws_secret_access_key = hunter2",
                "aws_secret_access_key",
            ),
            ("[INFO] GET https://b.test/?token=hunter2 200", "token"),
            ("{user=ana, password=hunter2}", "password"),
        ] {
            let person = Person::new();
            let edited = Edited {
                body: Some(Body::Text(text(body))),
                ..blank()
            };
            let (back, lost) = person.again(&[new_tab(edited, Vec::new())]);
            assert_eq!(lost, [[name]], "{body}");
            assert_eq!(back[0].missing, [name], "{body}");
        }
    }

    #[test]
    fn what_the_file_has_is_taken_from_it_again() {
        let person = Person::new();
        let tab = person.tab(|edited| {
            edited.method = "PUT".into();
            edited.headers.insert(0, Row::new("X-B", "2"));
            edited
                .headers
                .push(Row::new("Authorization", "Bearer hunter2"));
        });
        let (back, lost) = person.again(std::slice::from_ref(&tab));
        assert_eq!(lost, [["Authorization"]], "the one that the file has not");
        let Some(Written { edited, .. }) = &back[0].written else {
            panic!("nothing came back");
        };
        assert_eq!(edited.headers[1].value.as_deref(), Some("Bearer hunter1"));
        assert_eq!(edited.headers[3].value.as_deref(), Some(""));
        assert!(edited.body == person.request().body);
        assert!(matches!(
            back[0].place,
            RestoredPlace::Saved { is_same: true, .. }
        ));

        // A pull may bring its place in the tree, which is not of the tab.
        person.write(&format!("order = 5\n{FILE_SAYS}"));
        let back = person.restore();
        assert!(matches!(
            back[0].place,
            RestoredPlace::Saved { is_same: true, .. }
        ));

        // Of a file that says something else nothing is taken.
        person.write(&FILE_SAYS.replace("GET", "POST"));
        let back = person.restore();
        assert!(
            matches!(&back[0].place, RestoredPlace::Saved { is_same: false, now: Some(now), .. } if now.method == "POST")
        );
        assert_eq!(back[0].missing, ["Authorization", "password"]);
        assert!(
            back[0]
                .written
                .as_ref()
                .is_some_and(|w| w.edited.method == "PUT")
        );

        fs::remove_file(person.dir.path().join("apis/c/r.toml")).unwrap();
        let back = person.restore();
        assert!(matches!(
            back[0].place,
            RestoredPlace::Saved {
                now: None,
                is_same: false,
                ..
            }
        ));
        assert!(back[0].written.is_some());
    }

    #[test]
    fn what_a_file_has_no_more_is_lost_and_is_told_before() {
        let person = Person::new();
        let tab = person.tab(|edited| edited.method = "PUT".into());
        let file = person.dir.path().join("apis/c/r.toml");
        let tells = |now: Option<String>| {
            match now {
                Some(says) => person.write(&says),
                None => fs::remove_file(&file).unwrap(),
            }
            let (back, lost) = person.again(std::slice::from_ref(&tab));
            let Some(Written { edited, .. }) = &back[0].written else {
                panic!("nothing came back");
            };
            let value = edited.headers[0].value.clone().unwrap();
            (value, lost.concat(), back[0].missing.clone())
        };
        let names = ["Authorization", "password"].map(str::to_owned).to_vec();
        let gone = (String::new(), names.clone(), names);
        // One with another secret is the same file, and not the same secret.
        let another = FILE_SAYS.replace("Bearer hunter1", "Bearer hunter2");
        assert_eq!(tells(Some(another)), gone);
        assert_eq!(tells(Some(FILE_SAYS.replace("GET", "POST"))), gone);
        assert_eq!(tells(Some("schema_version = 1".into())), gone);
        let there = ("Bearer hunter1".to_owned(), Vec::new(), Vec::new());
        assert_eq!(tells(Some(FILE_SAYS.into())), there);
        assert_eq!(tells(None), gone);
    }

    #[test]
    fn a_secret_that_is_the_name_of_something_is_not_written() {
        const TOKEN: &str = "ghp_hunter0123456789abcd";
        let person = Person::new();
        let part = Part {
            name: TOKEN.into(),
            value: None,
            file: Some("a".into()),
            content_type: None,
            enabled: true,
            description: None,
        };
        let edited = Edited {
            url: format!("https://a.test/{{{TOKEN}}}"),
            query: vec![Row::new(TOKEN, "")],
            path: [(TOKEN.to_owned(), "1".to_owned())].into(),
            headers: vec![Row::new(TOKEN, "1")],
            body: Some(Body::Json(text(&format!("{{\"{TOKEN}\": 1}}")))),
            ..blank()
        };
        let others = vec![
            Body::Form {
                fields: vec![Row::new(TOKEN, "1")],
            },
            Body::Multipart { parts: vec![part] },
        ];
        let (back, lost) = person.again(&[new_tab(edited, others)]);
        assert_eq!(lost, [["ghp_…"]]);
        assert_eq!(back[0].missing, ["ghp_…"]);

        // One that its file has too comes back whole.
        person.write(&FILE_SAYS.replace("X-A", TOKEN));
        let tab = person.tab(|edited| edited.method = "PUT".into());
        let (back, lost) = person.again(std::slice::from_ref(&tab));
        assert!(back[0].written == tab.written);
        assert_eq!((lost, back[0].missing.len()), (vec![vec![]], 0));
    }

    #[test]
    fn a_tab_with_nothing_of_its_own_is_what_its_file_says_now() {
        let person = Person::new();
        let tab = OpenTab {
            written: None,
            ..person.tab(|_| {})
        };
        person.tabs.keep(&[tab], &|id| person.read(id)).unwrap();
        assert!(!person.kept().contains("http"), "{}", person.kept());
        person.write(&FILE_SAYS.replace("GET", "POST"));
        let back = person.restore();
        assert!(back[0].written.is_none() && back[0].active);
        assert!(
            matches!(&back[0].place, RestoredPlace::Saved { is_same: true, now: Some(now), .. } if now.method == "POST")
        );
        fs::remove_file(person.dir.path().join("apis/c/r.toml")).unwrap();
        assert!(person.restore().is_empty());
    }

    #[test]
    fn a_file_that_is_not_understood_is_put_aside() {
        let person = Person::new();
        assert!(person.restore().is_empty(), "there is none");
        let long = "#".repeat(MOST + 1);
        for text in [
            "schema_version = 2\nother = 1\n",
            "schema_ver",
            "\u{0}",
            &long,
        ] {
            fs::write(person.dir.path().join(FILE), text).unwrap();
            assert!(person.restore().is_empty());
            let old = fs::read_to_string(person.dir.path().join(OLD_FILE)).unwrap();
            assert!(old == text);
            assert!(!person.dir.path().join(FILE).exists());
        }
    }

    #[test]
    fn what_cannot_be_shown_is_put_aside_once() {
        let person = Person::new();
        let tab = person.tab(|_| {});
        person.tabs.keep(&[tab], &|id| person.read(id)).unwrap();
        let kept = person.kept();
        // Told twice, the second one takes nothing away.
        person.tabs.set_aside().unwrap();
        person.tabs.set_aside().unwrap();
        let old = fs::read_to_string(person.dir.path().join(OLD_FILE)).unwrap();
        assert_eq!(old, kept);
        assert!(person.restore().is_empty());
    }

    #[test]
    fn only_one_program_at_a_time_has_them() {
        let person = Person::new();
        assert!(OpenTabs::claim(person.dir.path()).unwrap().is_none());
        let Person { dir, tabs, .. } = person;
        drop(tabs);
        assert!(OpenTabs::claim(dir.path()).unwrap().is_some());
    }

    #[test]
    fn what_is_too_long_is_not_kept_and_what_was_stays() {
        let person = Person::new();
        let with = |body: &str| {
            let body = Some(Body::Text(text(body)));
            new_tab(Edited { body, ..blank() }, Vec::new())
        };
        let keep = |tab: OpenTab| person.tabs.keep(&[tab], &|id| person.read(id));
        keep(with("short")).unwrap();
        let before = person.kept();
        assert!(keep(with(&"a".repeat(MOST))).is_err());
        assert!(person.kept() == before);
    }
}
