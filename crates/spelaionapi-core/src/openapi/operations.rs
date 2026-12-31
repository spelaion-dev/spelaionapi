//! The requests of a document, in their folders.

use std::collections::BTreeMap;

use super::documents::At;
use super::node::Node;
use super::parameters::Path;
use super::reader::{BASE_URL, LONGEST_START, Reader, TooMuch, named};
use super::security::{Who, cost_of_ways, own_ways};
use super::tags::Tags;
use super::{FoldersBy, NamedBy};
use crate::collections::{Auth, FolderDefaults, Request, could_be_a_teams};
use crate::postman::{Import, NewFolder, NewRequest, What};
use crate::secrets::places_in_value_with;

/// More than these are no API that somebody wrote.
const MOST: usize = 20_000;
/// Folders in folders. What is deeper is in the last one.
pub(super) const DEEPEST: usize = 5;

const METHODS: [&str; 9] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace", "query",
];

struct Operation<'a> {
    path: &'a str,
    /// As it is sent.
    method: String,
    /// What the path says, and what the operation does.
    of: [At<'a>; 2],
}

/// The names of the folders that a request is in.
pub(super) type Inside = Vec<String>;

impl<'a> Reader<'a> {
    pub fn import(mut self) -> Result<Import, TooMuch> {
        let first = self.documents.first();
        let info = first.get("info");
        let title = named(info.and_then(|info| info.text("title")).unwrap_or_default());
        let place = [title.clone()];
        for name in &self.documents.not_read {
            self.leave_out(&place, What::Elsewhere(self.shown(name)))?;
        }
        for name in &self.documents.failed {
            self.leave_out(&place, What::NotRead(self.shown(name)))?;
        }
        for part in ["webhooks", "externalDocs"] {
            if first.get(part).is_some() {
                self.leave_part(&place, part)?;
            }
        }
        let operations = self.operations(&place)?;
        self.servers = self.of_the_document(&title)?;
        let ways = own_ways(first).unwrap_or_else(|| most_common(&operations));
        let who = self.who(&ways, &place)?;
        let auth = (who.auth != Auth::None).then(|| who.auth.clone());
        self.who = Some(who);

        let tags = match self.choices.folders {
            FoldersBy::Tag => self.tags(&place)?,
            FoldersBy::Path => Tags::default(),
        };
        let shared = shared_start(&operations);
        let mut requests: BTreeMap<Inside, Vec<NewRequest>> = BTreeMap::new();
        for operation in &operations {
            let inside = self.inside(operation, &tags, shared, &title)?;
            let made = self.request(operation, &title, &inside)?;
            requests.entry(inside).or_default().extend(made);
        }
        let mut collection = NewFolder {
            says: FolderDefaults {
                description: self
                    .described(info.and_then(|info| info.text("description")), &place)?,
                base_url: Some(format!("{{{{{BASE_URL}}}}}")),
                auth,
                ..FolderDefaults::default()
            },
            name: title.clone(),
            folders: Vec::new(),
            requests: Vec::new(),
        };
        for (inside, own) in requests {
            let mut folder = &mut collection;
            for (at, name) in inside.iter().enumerate() {
                // They come in order: when it is there, it is the last one.
                if folder.folders.last().is_none_or(|last| last.name != *name) {
                    folder.folders.push(NewFolder {
                        says: FolderDefaults {
                            description: tags.about.get(&inside[..=at]).cloned().flatten(),
                            ..FolderDefaults::default()
                        },
                        name: name.clone(),
                        folders: Vec::new(),
                        requests: Vec::new(),
                    });
                }
                let at = folder.folders.len() - 1;
                folder = &mut folder.folders[at];
            }
            folder.requests.extend(own);
        }
        let environments = self.environments()?;
        Ok(Import {
            collections: vec![collection],
            environments,
            left_out: self.left_out,
            no_value: Vec::new(),
        })
    }

    fn operations(&mut self, place: &[String]) -> Result<Vec<Operation<'a>>, TooMuch> {
        let mut found = Vec::new();
        for (path, item) in self.documents.first().fields("paths") {
            // An extension.
            if path.starts_with("x-") {
                continue;
            }
            let Some(item) = self.follow(item, place)? else {
                continue;
            };
            let own = METHODS
                .iter()
                .filter_map(|method| Some((method.to_uppercase(), item.get(method)?)));
            let mut own: Vec<(String, At<'a>)> = own.collect();
            let fixed = own.len();
            // Any other one, as it is sent.
            for (method, says) in item.fields("additionalOperations") {
                self.spend(method.len())?;
                let is_there = own[..fixed].iter().any(|(there, _)| there == method);
                if is_there || self.shown(method) != method {
                    self.leave_part(place, &format!("additionalOperations: {method} {path}"))?;
                    continue;
                }
                if found.len() + own.len() >= MOST {
                    return Err(TooMuch);
                }
                own.push((method.to_owned(), says));
            }
            for (method, says) in own {
                if found.len() >= MOST {
                    return Err(TooMuch);
                }
                self.spend(path.len() + cost_of_ways(says))?;
                found.push(Operation {
                    path,
                    method,
                    of: [item, says],
                });
            }
        }
        Ok(found)
    }

    /// The folders of `operation`, of which the first `shared` parts of its path say nothing.
    fn inside(
        &mut self,
        operation: &Operation<'a>,
        of_tags: &Tags<'a>,
        shared: usize,
        title: &str,
    ) -> Result<Inside, TooMuch> {
        let [_, says] = operation.of;
        match self.choices.folders {
            FoldersBy::Tag => {
                let mut tags = Vec::new();
                for tag in says.list("tags").filter_map(|tag| tag.node.as_text()) {
                    // Each one is looked at, also when it says nothing new.
                    self.spend(tag.len())?;
                    tags.push(tag);
                }
                let Some(chosen) = of_tags.place_of(&tags) else {
                    return Ok(Vec::new());
                };
                let inside = of_tags.folder(chosen);
                // The same for all of them: the path is read once, however many there are.
                let mut place = None;
                for other in tags {
                    // The folder is in the one of that tag, or it is that one.
                    if inside.starts_with(&of_tags.folder(other)) {
                        continue;
                    }
                    let place = place.get_or_insert_with(|| {
                        let mut place = vec![title.to_owned()];
                        place.extend(inside.iter().cloned());
                        place.push(self.name_of(operation));
                        place
                    });
                    self.leave_out(place, What::OtherTag(named(other)))?;
                }
                Ok(inside)
            }
            FoldersBy::Path => {
                let parts = parts_of(operation.path).skip(shared).take(DEEPEST);
                Ok(parts.map(named).collect())
            }
        }
    }

    fn name_of(&self, operation: &Operation<'a>) -> String {
        let [_, says] = operation.of;
        let field = match self.choices.names {
            NamedBy::Summary => "summary",
            NamedBy::OperationId => "operationId",
            NamedBy::Address => return self.address_of(operation),
        };
        let own = says.text(field).filter(|own| !own.trim().is_empty());
        own.map_or_else(|| self.address_of(operation), named)
    }

    /// What `operation` is called by its method and its path, whose query can have a secret.
    fn address_of(&self, operation: &Operation<'a>) -> String {
        let mut address = format!("{} ", operation.method);
        for part in operation.path.split_inclusive(['?', '#', '&']) {
            // It is said again for each thing that is told of it, and only how it starts.
            if address.len() > LONGEST_START || !self.documents.looks.clean(part) {
                break;
            }
            let own = part.trim_end_matches(['?', '#', '&']);
            let pair = url::form_urlencoded::parse(own.as_bytes()).next();
            let is_secret = pair.is_some_and(|(name, value)| {
                self.is_secret(&name, &value)
                    || !places_in_value_with(&name, &value, &self.taken_out.said).is_empty()
            });
            match own.split_once('=').filter(|_| is_secret) {
                Some((name, _)) => {
                    address.push_str(&format!("{name}=…{}", &part[own.len()..]));
                }
                None => address.push_str(part),
            }
        }
        named(&address)
    }

    fn request(
        &mut self,
        operation: &Operation<'a>,
        title: &str,
        inside: &[String],
    ) -> Result<Option<NewRequest>, TooMuch> {
        let [item, says] = operation.of;
        let name = self.name_of(operation);
        let mut place = vec![title.to_owned()];
        place.extend(inside.iter().cloned());
        place.push(name.clone());
        let place = place.as_slice();

        let path = Path::read(operation.path);
        self.spend(path.url.len())?;
        self.clean(&path.url)?;
        let url = self.taken_out.address(&mut self.names, &path.url);
        let mut request = Request::new(operation.method.as_str(), url);
        let summary = says.text("summary").or_else(|| item.text("summary"));
        let summary = summary.filter(|text| named(text) != name);
        let about = says
            .text("description")
            .or_else(|| item.text("description"));
        let about: Vec<&str> = summary.into_iter().chain(about).collect();
        request.description = self.described(Some(&about.join("\n\n")), place)?;

        self.parameters(&mut request, &path, operation.of, place)?;
        self.body(&mut request, says, place)?;
        let who = match own_ways(says) {
            Some(ways) => self.who(&ways, place)?,
            // With no `security` in the document, one that says nothing asks for nothing.
            None if self.documents.first().get("security").is_none() => Who::nobody(),
            None => self.who.clone().unwrap_or(Who::nobody()),
        };
        // Each request has its own.
        self.keep(who.size())?;
        self.one_credential(&mut request, &who, place)?;
        let of_all = self.who.as_ref().map(|who| &who.auth);
        let is_of_all = Some(&who.auth) == of_all;
        let other = self.other_server([says, item], place)?;
        // What the collection says goes only to its own server.
        if !is_of_all || (other.is_some() && who.auth != Auth::None) {
            request.auth = Some(who.auth);
        }
        if let Some(variable) = other {
            request.url.insert_str(0, &format!("{{{{{variable}}}}}"));
        }
        self.leave_the_rest(says, place)?;
        match could_be_a_teams(&request) {
            Ok(()) => Ok(Some(NewRequest {
                name,
                says: request,
            })),
            Err(problem) => {
                self.leave_out(place, What::Refused(problem))?;
                Ok(None)
            }
        }
    }

    /// What an operation says that has no place in a request.
    fn leave_the_rest(&mut self, says: At<'a>, place: &[String]) -> Result<(), TooMuch> {
        let is_there = |field: &str| match says.get(field).map(|at| at.node) {
            Some(Node::Fields(fields)) => !fields.is_empty(),
            Some(Node::Bool(is)) => *is,
            Some(Node::Null | Node::Number(_) | Node::Text(_) | Node::List(_)) | None => false,
        };
        for part in ["callbacks", "deprecated", "externalDocs"] {
            if is_there(part) {
                self.leave_part(place, part)?;
            }
        }
        let mut examples = 0;
        let mut has_links = false;
        for (_, answer) in says.fields("responses") {
            let Some(answer) = self.follow(answer, place)? else {
                continue;
            };
            has_links |= answer.fields("links").next().is_some();
            for (_, media) in answer.fields("content") {
                let Some(media) = self.follow(media, place)? else {
                    continue;
                };
                examples += usize::from(media.get("example").is_some());
                if let Some(Node::Fields(all)) = media.get("examples").map(|at| at.node) {
                    examples += all.len();
                }
            }
        }
        if has_links {
            self.leave_part(place, "links")?;
        }
        if examples > 0 {
            self.leave_out(place, What::Examples(examples))?;
        }
        Ok(())
    }
}

/// The parts of a path that are not a value.
fn parts_of(path: &str) -> impl Iterator<Item = &str> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    path.split('/')
        .filter(|part| !part.is_empty() && !part.contains('{'))
}

/// How many parts are the first ones of all the paths: `/api/v1` before each of them.
fn shared_start(operations: &[Operation<'_>]) -> usize {
    let Some((first, others)) = operations.split_first() else {
        return 0;
    };
    let first: Vec<&str> = parts_of(first.path).collect();
    others.iter().fold(first.len(), |shared, one| {
        let same = parts_of(one.path).zip(&first).take(shared);
        same.take_while(|(a, b)| a == *b).count()
    })
}

/// Who sends most of the operations, when the document says it only in each of them.
fn most_common(operations: &[Operation<'_>]) -> Vec<Vec<String>> {
    let mut times: BTreeMap<Vec<Vec<String>>, usize> = BTreeMap::new();
    for Operation { of: [_, says], .. } in operations {
        if let Some(ways) = own_ways(*says).filter(|ways| !ways.is_empty()) {
            *times.entry(ways).or_default() += 1;
        }
    }
    let most = times
        .into_iter()
        .max_by_key(|(ways, times)| (*times, std::cmp::Reverse(ways.clone())));
    most.map(|(ways, _)| ways).unwrap_or_default()
}
