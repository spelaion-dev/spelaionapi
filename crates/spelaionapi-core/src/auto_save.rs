//! Saves a request on its own, while the person writes it, when they turned that on. Nobody looks at
//! what is about to be written, so it does less than a save that is asked for: it never writes over
//! a file that is not as the tab read it, nor puts in one what may be secret.

use crate::collections::{Request, SaveError, described};
use crate::folders::Folders;
use crate::open_tabs::{OpenTab, Place, only_in_tab};

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoSaved {
    Saved,
    /// It has something that may be secret and its file does not, by these names: whether that
    /// goes to the file is for the person to say.
    MayBeSecret(Vec<String>),
}

/// Saves what `tab` has written over the request that it shows, in `files`. With another file
/// than the one that the tab read, or with none, it is `SaveError::Changed`.
pub fn save(files: &Folders, tab: &OpenTab) -> Result<AutoSaved, SaveError> {
    let (Place::Saved { request: id, was }, Some(written)) = (&tab.place, &tab.written) else {
        return Ok(AutoSaved::Saved);
    };
    let is = files.read_request(id)?;
    let (Some(is), Some(was)) = (&is, was.as_deref()) else {
        return Err(changed(id));
    };
    if !is.says_but_order(was) {
        return Err(changed(id));
    }
    let names = only_in_tab(tab, &|_| Some(is.clone()));
    if !names.is_empty() {
        return Ok(AutoSaved::MayBeSecret(names));
    }
    let now: Request = tab.times.over(written.edited.clone().over(Some(is)));
    let now = described(now, tab.description.clone());
    files.save_request(id, Some(is), Some(was), &now)?;
    Ok(AutoSaved::Saved)
}

fn changed(id: &str) -> SaveError {
    SaveError::Changed { file: id.into() }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::collections::{Auth, Body, Content, Edited, Row, Times};
    use crate::open_tabs::Written;

    type Change = fn(&mut Edited);

    const SAYS: &str = "# mine\nschema_version = 1\nmethod = \"GET\"\nurl = \"http://a/1\"\nheaders = [{ name = \"Authorization\", value = \"Bearer hunter1\" }]\n";

    struct Person {
        dir: tempfile::TempDir,
        files: Folders,
    }

    impl Person {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let files = Folders::new(dir.path());
            let person = Self { dir, files };
            fs::create_dir_all(person.file().parent().unwrap()).unwrap();
            fs::write(person.file(), SAYS).unwrap();
            person
        }

        fn file(&self) -> std::path::PathBuf {
            self.dir.path().join("apis/c/r.toml")
        }

        fn says(&self) -> String {
            fs::read_to_string(self.file()).unwrap()
        }

        fn tab(&self, change: impl FnOnce(&mut Edited)) -> OpenTab {
            let was = self.files.read_request("c/r").unwrap().unwrap();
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
    }

    #[test]
    fn what_is_written_goes_to_its_file() {
        let person = Person::new();
        let tab = person.tab(|edited| edited.url = "http://a/2".into());
        assert_eq!(save(&person.files, &tab).unwrap(), AutoSaved::Saved);
        let says = person.says();
        assert!(says.starts_with("# mine\n") && says.contains("http://a/2"));
        // What was there already and may be secret stays.
        assert!(says.contains("Bearer hunter1"));
    }

    #[test]
    fn its_times_go_to_its_file_unless_one_is_none() {
        let person = Person::new();
        let with = |connect_timeout, timeout| OpenTab {
            times: Times {
                connect_timeout,
                timeout,
            },
            ..person.tab(|_| {})
        };
        assert_eq!(
            save(&person.files, &with(Some(2), Some(9))).unwrap(),
            AutoSaved::Saved
        );
        let says = person.says();
        assert!(says.starts_with("# mine\n"), "{says}");
        assert!(says.contains("connect_timeout = 2\ntimeout = 9"), "{says}");
        let refused = save(&person.files, &with(Some(2), Some(0)));
        assert!(matches!(refused, Err(SaveError::Invalid(_))));
        assert_eq!(person.says(), says);
        save(&person.files, &with(None, Some(9))).unwrap();
        assert!(!person.says().contains("connect_timeout"));
    }

    #[test]
    fn its_documentation_goes_to_its_file_unless_it_may_have_a_secret() {
        let person = Person::new();
        let with = |says: &str| OpenTab {
            description: Some(says.into()),
            ..person.tab(|_| {})
        };
        let done = save(&person.files, &with("One.\nTwo.")).unwrap();
        assert_eq!(done, AutoSaved::Saved);
        let says = person.says();
        assert!(says.contains("description = '''\nOne.\nTwo.'''"), "{says}");
        let waits = save(&person.files, &with("Authorization: Bearer hunter2hunter2")).unwrap();
        assert_eq!(waits, AutoSaved::MayBeSecret(vec!["Authorization".into()]));
        assert_eq!(person.says(), says);
    }

    #[test]
    fn a_file_that_changed_outside_is_never_written_over() {
        let person = Person::new();
        let tab = person.tab(|edited| edited.url = "http://a/2".into());
        let theirs = SAYS.replace("http://a/1", "http://a/theirs");
        fs::write(person.file(), &theirs).unwrap();
        let refused = save(&person.files, &tab);
        assert!(matches!(refused, Err(SaveError::Changed { .. })));
        assert_eq!(person.says(), theirs);

        // Nor made again when somebody deleted it, nor when it does not load.
        fs::write(person.file(), "not even toml").unwrap();
        assert!(save(&person.files, &tab).is_err());
        assert_eq!(person.says(), "not even toml");
        fs::remove_file(person.file()).unwrap();
        let refused = save(&person.files, &tab);
        assert!(matches!(refused, Err(SaveError::Changed { .. })));
        assert!(!person.file().exists());

        // A tab that does not know what its file said cannot tell.
        fs::write(person.file(), SAYS).unwrap();
        let lost = OpenTab {
            place: Place::Saved {
                request: "c/r".into(),
                was: None,
            },
            ..tab
        };
        let refused = save(&person.files, &lost);
        assert!(matches!(refused, Err(SaveError::Changed { .. })));
        assert_eq!(person.says(), SAYS);
    }

    #[test]
    fn what_may_be_secret_waits_for_the_person() {
        let person = Person::new();
        let tries: [(&str, Change); 7] = [
            ("token", |edited| {
                edited
                    .headers
                    .push(Row::new("X-From", "https://a/?token=hunter2"));
            }),
            ("Password", |edited| {
                edited.query = vec![Row::new("db", "Server=x;Password=hunter2")];
            }),
            ("Authorization", |edited| {
                edited.headers[0] = Row::new("Authorization", "Bearer hunter2");
            }),
            ("api_key", |edited| {
                edited.query = vec![Row::new("api_key", "hunter2")];
            }),
            ("user:password", |edited| {
                edited.url = "http://ana:hunter2@a/1".into();
            }),
            ("password", |edited| {
                edited.auth = Some(Auth::Basic {
                    username: "ana".into(),
                    password: "hunter2".into(),
                });
            }),
            ("password", |edited| {
                edited.body = Some(Body::Json(Content::Text {
                    text: "{\"password\": \"hunter2\"}".into(),
                    variables: false,
                }));
            }),
        ];
        for (name, change) in tries {
            let tab = person.tab(change);
            let saved = save(&person.files, &tab).unwrap();
            assert_eq!(saved, AutoSaved::MayBeSecret(vec![name.to_owned()]));
            assert_eq!(person.says(), SAYS, "{name}");
        }
        // A variable is not the secret.
        let tab = person.tab(|edited| {
            edited.headers[0] = Row::new("Authorization", "Bearer {{token}}");
        });
        assert_eq!(save(&person.files, &tab).unwrap(), AutoSaved::Saved);
    }
}
