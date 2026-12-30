//! What requests and folders have written inside: their headers, parameters, bodies… and the files
//! of their bodies, when they are in their collection. What may be secret is taken out before
//! anything is looked for, so that it is not found either.

use std::io::Read;
use std::path::Path;

use spelaion_files::FileOf;

use super::Target;
use crate::collections::{
    ApiKeyPlace, Auth, Body, Collections, CollectionsFolder, Content, Defaults, Folder,
    FolderDefaults, Request, Row,
};
use crate::folders::All;
use crate::known_secrets::HIDDEN;
use crate::secrets::Hiding;

/// The most that is read of the file of a body, in bytes. A longer one is not looked in: what is
/// secret in it could not be told where it is cut.
const LONGEST_FILE: u64 = 256 * 1024;
/// The same for the files of all the bodies.
const MOST_OF_FILES: u64 = 64 * 1024 * 1024;
/// What is shown of a line, in characters, and how much of it before what is found.
const SHOWN: usize = 120;
const SHOWN_BEFORE: usize = 30;

/// The part of a request, or of what a folder gives, that has something written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Address,
    Parameter,
    Header,
    Auth,
    Body,
    /// The file that is the body, or a part of it.
    BodyFile,
    Description,
}

/// Where something is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub part: Part,
    /// The line that has it, or what is around it in a long one.
    pub line: String,
    /// How many places of the same request have it besides this one.
    pub others: usize,
}

struct Text {
    part: Part,
    text: String,
    /// The same in lower case.
    lower: String,
}

/// What a request or a folder has written.
pub(super) struct Inside {
    pub target: Target,
    texts: Vec<Text>,
}

impl Inside {
    /// Whether it has `text`, which is in lower case.
    pub fn has(&self, text: &str) -> bool {
        self.texts.iter().any(|one| one.lower.contains(text))
    }

    /// The first place that has it.
    pub fn place(&self, text: &str) -> Option<Place> {
        let mut with = self.texts.iter().filter(|one| one.lower.contains(text));
        let first = with.next()?;
        Some(Place {
            part: first.part,
            line: first.line_with(text)?,
            others: with.count(),
        })
    }

    fn add(&mut self, part: Part, text: String) {
        if !text.trim().is_empty() {
            let lower = text.to_lowercase();
            self.texts.push(Text { part, text, lower });
        }
    }

    fn row(&mut self, part: Part, row: &Row) {
        self.add(part, named(part, &row.name, row.value.as_deref()));
        self.describe(row.description.as_deref());
    }

    fn describe(&mut self, description: Option<&str>) {
        if let Some(description) = description {
            self.add(Part::Description, Hiding::new(HIDDEN).text(description));
        }
    }

    fn auth(&mut self, auth: Option<&Auth>) {
        let Some(mut auth) = auth.cloned() else {
            return;
        };
        Hiding::new(HIDDEN).auth(&mut auth);
        match auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                self.add(Part::Auth, username);
                self.add(Part::Auth, password);
            }
            Auth::Bearer { token } => self.add(Part::Auth, format!("Bearer {token}")),
            Auth::ApiKey { name, value, place } => {
                let part = match place {
                    ApiKeyPlace::Header => Part::Header,
                    ApiKeyPlace::Query => Part::Parameter,
                };
                self.add(part, named(part, &name, Some(&value)));
            }
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                let keys = [access_key, secret_key].into_iter().chain(session_token);
                for text in keys.chain([region, service]) {
                    self.add(Part::Auth, text);
                }
            }
            Auth::Jwt {
                algorithm,
                key,
                claims,
                header,
                expires_in: _,
                place: _,
                name,
                prefix,
            } => {
                self.add(Part::Auth, format!("{} {key}", algorithm.name()));
                let texts = [Some(claims), header, name, prefix].into_iter().flatten();
                for text in texts {
                    self.add(Part::Auth, text);
                }
            }
        }
    }
}

impl Text {
    fn line_with(&self, text: &str) -> Option<String> {
        // Lower case can take more or fewer bytes, but has the same lines.
        let at = self.lower.find(text)?;
        let before = &self.lower[..at];
        let line = self.text.lines().nth(before.matches('\n').count())?;
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        let from = before[start..].chars().count().saturating_sub(SHOWN_BEFORE);
        let long = line.chars().count() > SHOWN;
        let from = if long { from } else { 0 };
        let shown: String = line.chars().skip(from).take(SHOWN).collect();
        let start = if from > 0 { "…" } else { "" };
        let end = if line.chars().count() > from + SHOWN {
            "…"
        } else {
            ""
        };
        Some(format!("{start}{}{end}", shown.trim()))
    }
}

/// As it is written where it goes.
fn named(part: Part, name: &str, value: Option<&str>) -> String {
    match value {
        Some(value) if part == Part::Parameter => format!("{name}={value}"),
        Some(value) => format!("{name}: {value}"),
        None => name.to_owned(),
    }
}

/// All that is written in `requests`, those of the person whose folder is `personal` first.
pub(super) fn read(personal: &Path, requests: &All<Collections>) -> Vec<Inside> {
    let mut reader = Reader {
        all: Vec::new(),
        left: MOST_OF_FILES,
    };
    // Its files are read as a team's, whose folder is kept by where it really is: a link on the way
    // to the person's is theirs, as when `~/.config` is one.
    let real = personal.canonicalize();
    let personal = real.as_deref().unwrap_or(personal);
    reader.collections(&requests.own, personal, &str::to_owned);
    for (team, collections) in &requests.teams {
        reader.collections(collections, team.path(), &|id| team.id_of(id));
    }
    reader.all
}

struct Reader {
    all: Vec<Inside>,
    /// How much more is read of files.
    left: u64,
}

impl Reader {
    fn collections(
        &mut self,
        collections: &Collections,
        folder: &Path,
        id: &dyn Fn(&str) -> String,
    ) {
        // As a team's, also for the person's own: it opens no file outside the collection, by
        // whatever path or link it is named.
        let files = CollectionsFolder::new(folder, FileOf::Team);
        for collection in &collections.collections {
            self.folder(collection, &files, id);
        }
    }

    fn folder(&mut self, folder: &Folder, files: &CollectionsFolder, id: &dyn Fn(&str) -> String) {
        if let Defaults::Loaded { says, .. } = &folder.defaults {
            self.all
                .push(given_by(Target::Folder(id(&folder.id)), says));
        }
        for inner in &folder.folders {
            self.folder(inner, files, id);
        }
        for request in &folder.requests {
            if let Ok(says) = &request.content {
                let target = Target::Request(id(&request.id));
                self.request(target, says, &folder.id, files);
            }
        }
    }

    /// Of a request that is in the folder `folder` of `files`.
    fn request(
        &mut self,
        target: Target,
        request: &Request,
        folder: &str,
        files: &CollectionsFolder,
    ) {
        let mut inside = Inside {
            target,
            texts: Vec::new(),
        };
        let mut hiding = Hiding::new(HIDDEN);
        inside.add(Part::Address, hiding.address(&request.url));
        for (name, value) in &request.path {
            let value = hiding.value(name, value);
            inside.add(Part::Address, named(Part::Address, name, Some(&value)));
        }
        for (part, rows) in [
            (Part::Parameter, &request.query),
            (Part::Header, &request.headers),
        ] {
            let mut rows = rows.clone();
            hiding.rows(&mut rows);
            rows.iter().for_each(|row| inside.row(part, row));
        }
        inside.auth(request.auth.as_ref());
        if let Some(mut body) = request.body.clone() {
            hiding.body(&mut body);
            self.body(&mut inside, &body, folder, files);
        }
        inside.describe(request.description.as_deref());
        self.all.push(inside);
    }

    fn body(&mut self, inside: &mut Inside, body: &Body, folder: &str, files: &CollectionsFolder) {
        match body {
            Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
                Content::Text { text, .. } => inside.add(Part::Body, text.clone()),
                Content::File { file } => self.file(inside, file, folder, files),
            },
            Body::Form { fields } => fields.iter().for_each(|row| inside.row(Part::Body, row)),
            Body::Multipart { parts } => {
                for part in parts {
                    inside.add(
                        Part::Body,
                        named(Part::Body, &part.name, part.value.as_deref()),
                    );
                    if let Some(file) = &part.file {
                        self.file(inside, file, folder, files);
                    }
                    inside.describe(part.description.as_deref());
                }
            }
            Body::File { file } => self.file(inside, file, folder, files),
        }
    }

    /// The name of a file, and what is in it when it is a text of its collection.
    fn file(&mut self, inside: &mut Inside, file: &str, folder: &str, files: &CollectionsFolder) {
        inside.add(Part::BodyFile, file.to_owned());
        let Ok((_, opened)) = files.body_file(folder, file) else {
            return;
        };
        let most = LONGEST_FILE.min(self.left);
        let mut text = String::new();
        // One that is no text ends here, before it is read whole.
        let read = opened.take(most + 1).read_to_string(&mut text);
        let length = text.len() as u64;
        self.left = self.left.saturating_sub(length);
        if read.is_ok() && length <= most {
            inside.add(Part::BodyFile, Hiding::new(HIDDEN).text(&text));
        }
    }
}

/// What a folder gives to the requests that are in it.
fn given_by(target: Target, says: &FolderDefaults) -> Inside {
    let mut inside = Inside {
        target,
        texts: Vec::new(),
    };
    let mut hiding = Hiding::new(HIDDEN);
    if let Some(base_url) = &says.base_url {
        inside.add(Part::Address, hiding.address(base_url));
    }
    let mut headers = says.headers.clone();
    hiding.rows(&mut headers);
    headers.iter().for_each(|row| inside.row(Part::Header, row));
    inside.auth(says.auth.as_ref());
    inside.describe(says.description.as_deref());
    inside
}
