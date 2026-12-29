//! A collection for whoever does not have this app, or does not have git (API-119): for Postman,
//! as an OpenAPI, as a `.http`, or our own files in a zip. Nobody is locked in.
//!
//! Everything is cleaned first, in one place (`secret_places`): the formats never see a secret,
//! only the variable that is where it was. What a format has no way to say is told.
//!
//! - `secret_places`: a collection and its environments without what may be secret.
//! - `whole`: a request with what its folders give, for a format that has no folders.
//! - `postman`, `openapi`, `http_text` and `archive`: each format.
//! - `writing`: the files, where the person says.

mod archive;
mod http_text;
mod openapi;
mod postman;
mod secret_places;
#[cfg(test)]
mod tests;
mod whole;
mod writing;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::collections::{Collections, Folder, SaveError};
use crate::environments::{Environment, Value};
use crate::folders::{Folders, Placed};
use crate::postman::secret_places::description;
use crate::problem::FileProblem;

pub use writing::NotWritten;

/// What a collection is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A collection of Postman's (v2.1), and a file for each environment.
    Postman,
    /// An OpenAPI 3.0, in JSON.
    OpenApi,
    /// A `.http`, and a file with the environments, as editors read them.
    Http,
    /// Our own files, in a zip.
    Files,
}

/// A collection in another format, still in no file. No secret is in it.
#[derive(Debug, Clone)]
pub struct Export {
    pub(crate) files: Vec<NewFile>,
    pub requests: usize,
    pub folders: usize,
    /// What is not there as it is here.
    pub left_out: Vec<LeftOut>,
    /// The variables that whoever gets it has to give a secret to.
    pub secrets: Vec<String>,
    /// The other ones that the requests use and that have no value there.
    pub no_value: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct NewFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl NewFile {
    fn json(name: String, says: &impl serde::Serialize) -> Self {
        let mut bytes = serde_json::to_vec_pretty(says).unwrap_or_default();
        bytes.push(b'\n');
        Self { name, bytes }
    }
}

impl Export {
    /// What its files are called.
    pub fn files(&self) -> Vec<String> {
        self.files.iter().map(|file| file.name.clone()).collect()
    }
}

/// Something that is not in the export as it is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The names of what it is in, from the collection in.
    pub place: Vec<String>,
    pub what: What,
}

/// What it is. A value is never here, nor a name that looks like a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// A secret was written there: now it is this variable.
    Secret(String),
    /// A secret was where no variable can be: there is a `…` now.
    Hidden,
    /// A file of ours that does not load.
    Broken(Box<FileProblem>),
    /// A file of a body goes by its name alone.
    File(String),
    /// The same: a secret is in it.
    FileWithSecret(String),
    /// The same: it is not there, it is not in the collection or it is too large.
    FileNotRead(String),
    /// Two say who sends the request: the header is what stays.
    SecondCredential,
    /// What a folder says of who sends is for its own server, and this request goes to another.
    CredentialElsewhere,
    /// Its address goes after one that no folder says.
    NoBaseUrl,
    /// The headers of a folder are in each of its requests.
    FolderHeaders,
    /// So many values that a request takes of its answer.
    Captures(usize),
    Timeouts,
    /// Whether an answer that points somewhere else is followed.
    Redirects,
    /// A `{{` that is sent as it is, and that would be a variable there.
    Braces,
    /// A value of the path that is only a part of a segment, or that has no name there.
    PathValue(String),
    /// A way to say who sends it, or a credential that cannot be written there.
    Auth,
    /// A row that is turned off.
    Off(String),
    /// A header that has no place there.
    Header(String),
    /// A method that is not there: the request is left out.
    Method(String),
    /// Another request has the same method and path: only the first one is there.
    SameOperation,
    /// Of a method that has none there, or of a kind that cannot be written.
    Body,
    /// The server that this variable says is not known.
    NoServer(String),
    /// What an environment's variable is worth is another in each computer.
    EachPersons(String),
    EnvironmentType(String),
    Tunnel(String),
    /// To which servers its secrets can go.
    Hosts,
    /// Its certificates, or how its servers are verified.
    Tls,
    /// A variable whose name would be more than a name there: it has another one.
    Renamed(String),
}

/// Why a collection is not exported.
#[derive(Debug, thiserror::Error)]
pub enum NotExported {
    #[error("there is no collection `{id}`")]
    NoCollection { id: String },
    #[error("there is no environment `{id}`")]
    NoEnvironment { id: String },
    #[error("{0}")]
    NotRead(#[from] SaveError),
    /// Something that looks like a secret is still in what would be written: nothing is.
    #[error("{file}: something that looks like a secret would be in it")]
    StillSecret { file: String },
    #[error("the zip could not be made: {detail}")]
    NoZip { detail: String },
}

/// An environment that can go with a collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// Among those of all the open folders.
    pub id: String,
    /// The one that people see.
    pub name: String,
    /// Whether it goes unless the person says otherwise: it is of the collection's own folder,
    /// and gives a value to something that the collection uses.
    pub is_suggested: bool,
}

/// An environment as it was read.
#[derive(Clone)]
pub(crate) struct Given {
    /// Among those of all the open folders; once clean, the name of its file.
    pub id: String,
    pub file: PathBuf,
    pub says: Environment,
    /// The person wants it with the collection.
    pub is_chosen: bool,
}

impl Given {
    /// What its file is called, without its extension.
    fn stem(&self) -> String {
        let stem = self.file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    /// What people see.
    fn name(&self) -> &str {
        self.says.name.as_deref().unwrap_or(&self.id)
    }
}

/// What each format is written from: it has no secret.
struct Clean {
    /// One alone, with its whole tree.
    collection: Collections,
    /// What each request sends of its files, by its id and by their names in it.
    files: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    environments: Vec<Given>,
    /// The variables that are worth a secret.
    secrets: BTreeSet<String>,
    left_out: Vec<LeftOut>,
    /// The variables that the format gave another name to.
    renamed: BTreeMap<String, String>,
}

impl Clean {
    /// What the variable `name` is called in what is written.
    fn called(&self, name: &str) -> String {
        let now = self.renamed.get(name).map(String::as_str);
        now.unwrap_or(name).to_owned()
    }

    fn folder(&self) -> &Folder {
        &self.collection.collections[0]
    }

    /// Tells that a request is not there for its method, which nobody looked at before.
    fn leave_out_method(&mut self, place: &[String], method: &str) {
        self.leave_out(place, What::Method(description(method)));
    }

    fn leave_out(&mut self, place: &[String], what: What) {
        let one = LeftOut {
            place: place.to_vec(),
            what,
        };
        if !self.left_out.contains(&one) {
            self.left_out.push(one);
        }
    }

    /// The variables with a secret that its requests use.
    fn secrets_used(&self) -> Vec<String> {
        let used = whole::used_in(self.folder()).into_iter();
        used.filter(|name| self.secrets.contains(name)).collect()
    }

    /// The variables that a path goes after: `{{base_url}}` and `/orders`.
    fn servers(&self) -> BTreeSet<String> {
        whole::servers_in(self.folder())
    }

    /// What the file `name` of the body of the request `id` says, to be written in the body: a
    /// text that would be read as it is.
    fn text_of_file(&self, id: &str, name: &str) -> Option<String> {
        let bytes = self.files.get(id)?.get(name)?;
        let text = String::from_utf8(bytes.clone()).ok()?;
        (!text.contains("{{") && !text.starts_with('\u{feff}')).then_some(text)
    }

    /// Tells what an environment says that only this app reads.
    fn leave_out_settings(&mut self, given: &Given) {
        let place = [given.name().to_owned()];
        let says = &given.says;
        let settings = [
            says.env.clone().map(What::EnvironmentType),
            says.tunnel.clone().map(What::Tunnel),
            says.hosts.as_ref().map(|_| What::Hosts),
            says.tls.as_ref().map(|_| What::Tls),
        ];
        for what in settings.into_iter().flatten() {
            self.leave_out(&place, what);
        }
    }

    /// What `name` is worth in an environment that goes with it, as another program reads it.
    /// `None`: a secret, or what each person has.
    fn worth(environment: &Environment, name: &str) -> Option<String> {
        match environment.variables.get(name)? {
            Value::Text(text) => plain(text),
            Value::Secret(_) => None,
        }
    }
}

/// A text of an environment without its `$$`; `None` when it is another in each computer.
fn plain(text: &str) -> Option<String> {
    let mut now = String::new();
    let mut left = text;
    while let Some(at) = left.find('$') {
        now.push_str(&left[..at]);
        left = left[at..].strip_prefix("$$")?;
        now.push('$');
    }
    now.push_str(left);
    Some(now)
}

/// `name`, `name-2`… : the first that is not in `taken`.
fn free(taken: &mut BTreeSet<String>, name: &str) -> String {
    let mut now = name.to_owned();
    let mut n = 2;
    while !taken.insert(now.to_lowercase()) {
        now = format!("{name}-{n}");
        n += 1;
    }
    now
}

impl Folders {
    /// The collection `id` and the environments that it can be sent in: the ones of its own
    /// folder, and the person's.
    fn to_export(&self, id: &str) -> Result<(Folder, Vec<(Given, String)>), NotExported> {
        let placed = Placed::read(id);
        let none = || NotExported::NoCollection { id: id.to_owned() };
        let all = self.load_requests();
        let loaded = match &placed.folder {
            None => Some(all.own),
            Some(_) => {
                let own = |team: &crate::folders::TeamFolder| team.id_of(&placed.id) == id;
                let found = all.teams.into_iter().find(|(team, _)| own(team));
                found.map(|(_, loaded)| loaded)
            }
        };
        let loaded = loaded.ok_or_else(none)?.collections;
        let folder = loaded.into_iter().find(|one| one.id == placed.id);
        let folder = folder.ok_or_else(none)?;

        let all = self.load_environments();
        let mut environments = Vec::new();
        let mut add = |loaded: crate::environments::Environments,
                       id_of: &dyn Fn(&str) -> String| {
            for entry in loaded.environments {
                let name = entry.name().to_owned();
                if let Ok(says) = entry.content {
                    let given = Given {
                        id: id_of(&entry.id),
                        file: entry.file,
                        says,
                        is_chosen: false,
                    };
                    environments.push((given, name));
                }
            }
        };
        for (team, loaded) in all.teams {
            if team.id_of(&placed.id) == id {
                add(loaded, &|id| team.id_of(id));
            }
        }
        add(all.own, &|id| id.to_owned());
        Ok((folder, environments))
    }

    /// The environments that can go with the collection `id`.
    pub fn environments_to_export(&self, id: &str) -> Result<Vec<Offered>, NotExported> {
        let (folder, environments) = self.to_export(id)?;
        let used = whole::used_in(&folder);
        let own = Placed::read(id).folder;
        let one = |(given, name): (Given, String)| Offered {
            is_suggested: Placed::read(&given.id).folder == own
                && given.says.variables.keys().any(|own| used.contains(own)),
            id: given.id,
            name,
        };
        Ok(environments.into_iter().map(one).collect())
    }

    /// The collection `id` in `format`, with the environments `chosen`. Nothing is written, and
    /// the keychain is not read.
    pub fn export(
        &self,
        id: &str,
        chosen: &[String],
        format: Format,
    ) -> Result<Export, NotExported> {
        let (folder, environments) = self.to_export(id)?;
        let mut given: Vec<Given> = environments.into_iter().map(|(given, _)| given).collect();
        for id in chosen {
            let one = given.iter_mut().find(|one| one.id == *id);
            let one = one.ok_or_else(|| NotExported::NoEnvironment { id: id.clone() })?;
            one.is_chosen = true;
        }
        let (mut clean, cleaner) = secret_places::clean(&folder, given);
        let files = match format {
            Format::Postman => postman::write(&mut clean),
            Format::OpenApi => openapi::write(&mut clean),
            Format::Http => http_text::write(&mut clean),
            Format::Files => archive::write(&mut clean, &cleaner)?,
        };
        if format != Format::Files {
            // A zip says it of what goes in it.
            for file in &files {
                cleaner.check(&file.name, &file.bytes)?;
            }
        }
        let mut used = whole::used_in(clean.folder());
        let is_worth = |name: &String| {
            let has = |one: &Given| one.says.variables.contains_key(name);
            clean.environments.iter().any(has)
        };
        let is_secret = |name: &&String| clean.secrets.contains(*name);
        let of_environments = clean.environments.iter().flat_map(|one| {
            let secret = |(name, value): (&String, &Value)| match value {
                Value::Secret(_) => Some(name.clone()),
                Value::Text(_) => None,
            };
            one.says.variables.iter().filter_map(secret)
        });
        let mut secrets: BTreeSet<String> = of_environments
            .chain(used.iter().filter(is_secret).cloned())
            .collect();
        if format != Format::Files {
            // What is turned off is not in all of them, nor is an environment.
            let texts = files
                .iter()
                .map(|file| String::from_utf8_lossy(&file.bytes));
            let text = texts.collect::<Vec<_>>().join("\n");
            let is_there = |name: &str| {
                let name = clean.called(name);
                text.contains(&format!("{{{{{name}}}}}"))
                    || (format != Format::OpenApi && text.contains(&format!("\"{name}\"")))
            };
            secrets.retain(|name| is_there(name));
            used.retain(|name| is_there(name));
        }
        let no_value = used
            .iter()
            .filter(|name| !is_worth(name) && !secrets.contains(*name))
            .map(|name| clean.called(name))
            .collect();
        let (requests, folders) = whole::count(clean.folder());
        Ok(Export {
            files,
            requests,
            folders,
            secrets: secrets.iter().map(|name| clean.called(name)).collect(),
            left_out: clean.left_out,
            no_value,
        })
    }
}
