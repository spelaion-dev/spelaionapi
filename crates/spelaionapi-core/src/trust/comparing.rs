//! What a send uses of a team's folder, or all that the folder has, against what is trusted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use serde::Serialize;
use spelaion_files::FileOf;
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::profiles::{ProfileFile, TUNNELS_DIR};
use spelaion_files::trust::Snapshot;
use spelaion_files::types::{CONNECTION_TYPES_FILE, TypeConfig};

use super::kept::{KeptFolder, TrustError, TrustedFolders, root_of};
use super::snapshots::{
    self, Contents, FOR_PEOPLE, differences, known_hosts, read_whole, said_of_server, snapshot,
    variable_field,
};
use super::{Change, Now, Review, Reviewed, Said};
use crate::collections::{
    Beside, Body, CollectionsFolder, DEFAULTS_FILE, Defaults, Folder, FolderDefaults, Inherited,
    Request, open_body_file, see_body_file, start_of_address, variable_names, without_leaving,
};
use crate::environments::{
    Environment, EnvironmentsFolder, KNOWN_HOSTS_FILE, OpenEnvironment, TeamsTunnel, Value,
    team_known_hosts, team_profiles,
};
use crate::open_tabs;
use crate::secrets::Kind;
use crate::send::For;

/// A file of a team that is not as it was trusted, with what it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNow {
    root: PathBuf,
    is_new: bool,
    file: Reviewed,
}

impl From<FileNow> for Review {
    fn from(FileNow { root, is_new, file }: FileNow) -> Self {
        Self {
            root,
            is_new,
            items: vec![file],
        }
    }
}

/// A send whose request, folders and environment are as they were trusted. Its files are looked
/// at with this as each one is opened.
#[derive(Debug)]
pub(crate) struct Vetted {
    root: FolderRoot,
    files: BTreeMap<String, Contents>,
}

impl Vetted {
    /// Whether the file `item` can be sent, having `contents`.
    pub fn check(&self, item: String, contents: Contents) -> Result<(), Box<FileNow>> {
        let before = self.files.get(&item);
        match changed_file(item, before, contents) {
            None => Ok(()),
            Some(file) => Err(Box::new(FileNow {
                root: self.root.as_path().to_path_buf(),
                is_new: false,
                file,
            })),
        }
    }

    pub fn check_bytes(&self, item: String, bytes: &[u8]) -> Result<(), Box<FileNow>> {
        self.check(item, Contents::of(bytes))
    }
}

/// The file `file`, as it is written in something of `folder`, from the team's folder. It is told
/// by the name that is used, and not by where its links end: one that is now a link to another
/// that is trusted has something else.
pub(crate) fn file_item(folder: &str, file: &str) -> String {
    let mut parts: Vec<&str> = folder.split('/').collect();
    for part in file.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The same, of a file that a body names.
pub(crate) fn body_item(beside: &Beside, file: &str) -> String {
    file_item(&format!("apis/{}", beside.folder), file)
}

pub(super) fn request_item(id: &str) -> String {
    format!("apis/{id}.toml")
}

pub(super) fn folder_item(id: &str) -> String {
    format!("apis/{id}/{DEFAULTS_FILE}")
}

pub(super) fn environment_item(id: &str) -> String {
    format!("environments/{id}.toml")
}

fn type_item(id: &str) -> String {
    format!("{CONNECTION_TYPES_FILE}: {id}")
}

pub(super) fn tunnel_item(name: &str) -> String {
    format!("{TUNNELS_DIR}/{name}.toml")
}

fn changed_file(item: String, before: Option<&Contents>, now: Contents) -> Option<Reviewed> {
    if before == Some(&now) {
        return None;
    }
    let bytes = now.bytes;
    Some(another_file(item, before, bytes, Now::Has(now)))
}

/// `item`, which has `bytes` now, and was `before` when it was trusted.
fn another_file(item: String, before: Option<&Contents>, bytes: u64, now: Now) -> Reviewed {
    Reviewed {
        item,
        changes: vec![Change {
            field: String::new(),
            before: before.map(|before| Said::Bytes(before.bytes)),
            after: Some(Said::Bytes(bytes)),
            kind: Kind::Any,
        }],
        now,
    }
}

/// What was looked at, and what of it is not as it was trusted.
struct Comparing {
    root: FolderRoot,
    kept: Option<KeptFolder>,
    items: Vec<Reviewed>,
    seen: BTreeSet<String>,
    /// The variables that have a part in the server of an address, and the items that say so.
    servers: BTreeMap<String, BTreeSet<String>>,
    environments: Vec<(String, Environment)>,
}

/// Whether what is called `name` says a server: a request that the person has in a tab may use it,
/// and be in no file yet.
fn is_called_as_a_server(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "host", "hostname", "server", "domain", "url", "uri", "endpoint", "address", "origin",
        "base", "gateway", "site",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

/// What of the item that a send names is its address.
const ADDRESSES: [&str; 2] = ["url", "base_url"];

impl Comparing {
    fn new(trusted: &TrustedFolders, folder: &Path) -> Result<Self, TrustError> {
        let root = root_of(folder)?;
        Ok(Self {
            kept: trusted.folder(&root)?,
            root,
            items: Vec::new(),
            seen: BTreeSet::new(),
            servers: BTreeMap::new(),
            environments: Vec::new(),
        })
    }

    fn says<T: Serialize>(&mut self, item: String, says: Option<&T>) -> Result<(), TrustError> {
        self.says_all_but(&FOR_PEOPLE, item, says)
    }

    fn says_all_but<T: Serialize>(
        &mut self,
        skip: &[&str],
        item: String,
        says: Option<&T>,
    ) -> Result<(), TrustError> {
        let place = format!("{}\n{item}", self.root);
        let now = match says {
            None => None,
            Some(says) => Some(
                snapshot(says, skip, &place, snapshots::For::Keeping).ok_or_else(|| {
                    TrustError::File {
                        file: self.root.as_path().join(&item),
                        detail: "what it says cannot be compared".to_owned(),
                    }
                })?,
            ),
        };
        let before = self.items.len();
        self.says_now(item, now);
        let seen = || snapshot(says?, skip, &place, snapshots::For::Reading);
        if let Some(changed) = self.items.get_mut(before)
            && let Some(seen) = seen()
        {
            read_whole(&mut changed.changes, &seen);
        }
        Ok(())
    }

    fn says_now(&mut self, item: String, now: Option<Snapshot>) {
        let before = self.kept.as_ref().and_then(|kept| kept.items.get(&item));
        let changes = differences(before, now.as_ref());
        if !changes.is_empty() {
            self.items.push(Reviewed {
                item,
                changes,
                now: now.map_or(Now::Gone, Now::Says),
            });
        }
    }

    /// What the file `item` has. One that cannot be read is not sent, which is
    /// told when it is opened for that.
    fn has(&mut self, item: String, opened: &mut File) {
        if !self.seen.insert(item.clone()) {
            return;
        }
        let Ok(contents) = Contents::of_file(opened) else {
            return;
        };
        let before = self.kept.as_ref().and_then(|kept| kept.files.get(&item));
        self.items.extend(changed_file(item, before, contents));
    }

    /// The files of `body`, of a request that is in `beside`. They are read again as they are
    /// opened to be sent: here it is known before a secret is read or asked for.
    fn body(&mut self, body: Option<&Body>, beside: &Beside) {
        for file in files_of(body) {
            if let Ok((_, mut opened)) = open_body_file(file, Some(beside)) {
                self.has(body_item(beside, file), &mut opened);
            }
        }
    }

    /// The same, when it is only going to be seen, each time that the person stops writing: by how
    /// many bytes each one has, with none read. Whether they are the same ones is found out when
    /// it is sent.
    fn seen_body(&mut self, body: Option<&Body>, beside: &Beside) {
        for file in files_of(body) {
            // One that cannot be seen is told by what is seen next.
            let Ok((_, Some(len))) = see_body_file(file, Some(beside)) else {
                continue;
            };
            let item = body_item(beside, file);
            let before = self.kept.as_ref().and_then(|kept| kept.files.get(&item));
            let is_the_same = before.is_some_and(|before| before.bytes == len);
            if !is_the_same && self.seen.insert(item.clone()) {
                let changed = another_file(item, before, len, Now::NotRead);
                self.items.push(changed);
            }
        }
    }

    /// `item` sends to `address`. One whose server is after its start is not sent.
    fn sends_to(&mut self, item: &str, address: &str) {
        for name in variable_names(start_of_address(address.trim())) {
            let items = self.servers.entry(name.to_owned()).or_default();
            items.insert(item.to_owned());
        }
    }

    /// What the person has of their own, in `personal`, can be sent in an environment of the team,
    /// so its addresses say which of the team's variables are servers. Nothing of it is reviewed.
    fn sent_by_the_person(&mut self, personal: &Path) {
        let own = CollectionsFolder::new(personal, FileOf::Person).load();
        self.sent_from(&own.collections);
        for address in open_tabs::addresses(personal) {
            self.sends_to("", &address);
        }
    }

    /// The addresses of all that `folders` have, which are not in the review for it.
    fn sent_from(&mut self, folders: &[Folder]) {
        for folder in folders {
            if let Defaults::Loaded { says, .. } = &folder.defaults
                && let Some(address) = &says.base_url
            {
                self.sends_to("", address);
            }
            for says in folder.requests.iter().flat_map(|one| &one.content) {
                self.sends_to("", &says.url);
            }
            self.sent_from(&folder.folders);
        }
    }

    fn request(&mut self, id: &str, says: &Request) -> Result<(), TrustError> {
        let item = request_item(id);
        self.sends_to(&item, &says.url);
        self.says(item, Some(says))
    }

    fn folder(&mut self, id: &str, says: Option<&FolderDefaults>) -> Result<(), TrustError> {
        let item = folder_item(id);
        if let Some(address) = says.and_then(|says| says.base_url.as_ref()) {
            self.sends_to(&item, address);
        }
        // One that gives nothing, with an order or a name, is as if it was not there: unless it
        // was trusted with something, which is gone.
        let is_kept = |kept: &KeptFolder| kept.items.contains_key(&item);
        let gives = |says: &&FolderDefaults| {
            !says.gives_nothing() || self.kept.as_ref().is_some_and(is_kept)
        };
        let says = says.filter(gives);
        self.says(item, says)
    }

    fn is_a_server(&self, name: &str) -> bool {
        self.servers.contains_key(name) || is_called_as_a_server(name)
    }

    /// Whether a variable changed that a person cannot tell where it goes by what they read: a part
    /// of it is hidden, or a letter may seem another, and nothing says yet that it is a server.
    fn may_hide_a_server(&self) -> bool {
        self.environments.iter().any(|(item, says)| {
            let changes = self.items.iter().filter(|one| one.item == *item);
            let changes: Vec<&Change> = changes.flat_map(|one| &one.changes).collect();
            says.variables.iter().any(|(name, value)| {
                let Value::Text(text) = value else {
                    return false;
                };
                let field = variable_field(name);
                let mut changes = changes.iter().filter(|change| change.field == field);
                !self.is_a_server(name)
                    && changes.any(|change| {
                        matches!(change.after, Some(Said::WithSecrets(_))) || !text.is_ascii()
                    })
            })
        })
    }

    /// Shows whole, and as a server, each variable that says where something goes, whatever it is
    /// called: when it changed, and when an address that changed uses it now. What is kept of it
    /// hides it still.
    fn show_servers(&mut self) {
        let has_another_address = |item: &String| {
            let mut items = self.items.iter().filter(|one| one.item == *item);
            items.any(|one| {
                let mut changes = one.changes.iter();
                changes.any(|change| ADDRESSES.contains(&change.field.as_str()))
            })
        };
        let new_servers: BTreeSet<String> = self
            .servers
            .iter()
            .filter(|(_, items)| items.iter().any(has_another_address))
            .map(|(name, _)| name.clone())
            .collect();
        for (item, says) in std::mem::take(&mut self.environments) {
            let place = format!("{}\n{item}", self.root);
            let Some(now) = snapshot(&says, &FOR_PEOPLE, &place, snapshots::For::Keeping) else {
                continue;
            };
            for (name, value) in &says.variables {
                let Value::Text(text) = value else { continue };
                if !self.is_a_server(name) {
                    continue;
                }
                let field = variable_field(name);
                let at = self.items.iter().position(|one| one.item == item);
                let mut of_it = at.and_then(|at| {
                    let mut changes = self.items[at].changes.iter_mut();
                    changes.find(|change| change.field == field)
                });
                if let Some(change) = &mut of_it {
                    change.kind = Kind::Server;
                }
                let hidden = differences(None, Some(&now));
                let hidden = hidden.into_iter().find(|change| change.field == field);
                let Some(Said::WithSecrets(hidden)) = hidden.and_then(|change| change.after) else {
                    continue;
                };
                if let Some(change) = of_it {
                    change.after = Some(said_of_server(name, text));
                    continue;
                }
                if !new_servers.contains(name) {
                    continue;
                }
                let change = Change {
                    field,
                    before: Some(Said::WithSecrets(hidden)),
                    after: Some(said_of_server(name, text)),
                    kind: Kind::Server,
                };
                match at {
                    Some(at) => self.items[at].changes.push(change),
                    None => self.items.push(Reviewed {
                        item: item.clone(),
                        changes: vec![change],
                        now: Now::Says(now.clone()),
                    }),
                }
            }
        }
    }

    fn environment(&mut self, environment: &OpenEnvironment) -> Result<(), TrustError> {
        let item = environment_item(&environment.id);
        self.says(item.clone(), Some(&environment.says))?;
        self.environments.push((item, environment.says.clone()));
        for (item, path) in environment.authority_files() {
            if let Ok(mut opened) = File::open(&path) {
                self.has(item, &mut opened);
            }
        }
        Ok(())
    }

    /// A type that says nothing still counts: with it the person's own waives nothing. Its name
    /// does too: it is what the person is shown before they send.
    fn kind(&mut self, id: &str, says: Option<&TypeConfig>) -> Result<(), TrustError> {
        self.says_all_but(&[], type_item(id), says)
    }

    fn profile(&mut self, name: &str, says: Option<&ProfileFile>) -> Result<(), TrustError> {
        self.says_all_but(&[], tunnel_item(name), says)
    }

    /// The keys of the team's SSH servers. One line that is not there any more counts as much as
    /// a new one: it may have said that a key is revoked.
    fn known_hosts(&mut self, text: Option<&str>) {
        self.says_now(KNOWN_HOSTS_FILE.to_owned(), text.map(known_hosts));
    }

    fn review(mut self) -> Review {
        self.show_servers();
        Review {
            root: self.root.as_path().to_path_buf(),
            is_new: self.kept.is_none(),
            items: self.items,
        }
    }
}

/// The names of the files of `body`, without the ones that have a variable: which file that is
/// is known when it is sent.
fn files_of(body: Option<&Body>) -> impl Iterator<Item = &String> {
    let files = body.map(crate::send::files_of).unwrap_or_default();
    files.into_iter().filter(|file| !file.contains("{{"))
}

/// What a send uses of a team.
pub(crate) struct Used<'a> {
    /// What its folders give, when they are the team's.
    pub given: Option<&'a Inherited>,
    /// The saved request that it was, as its file said.
    pub request: Option<(&'a str, &'a Request)>,
    /// The address that has the server it goes to, which can be the `base_url` of a folder of the
    /// person's own: what is theirs can go where a team's variable says.
    pub address: &'a str,
    pub body: Option<&'a Body>,
    pub made_for: For,
    /// When it is the team's.
    pub environment: Option<&'a OpenEnvironment>,
    /// The network profile that a team's environment names, whoever's it is.
    pub tunnel: Option<TeamsTunnel<'a>>,
}

impl TrustedFolders {
    /// All that is not as it was trusted in the team's `folder`, a `.spelaion/`. A file that does
    /// not load is not in it: nothing of it can be sent.
    pub fn review(&self, folder: &Path) -> Result<Review, TrustError> {
        let mut comparing = Comparing::new(self, folder)?;
        comparing.sent_by_the_person(&self.personal);
        // Nothing of the person's is looked at here: an environment of a team is what the team
        // says.
        let environments = EnvironmentsFolder::team(folder, folder);
        for environment in environments.of_the_team() {
            comparing.environment(&environment)?;
        }
        let types = environments.types_of_the_team();
        for (id, says) in types.iter().flatten() {
            comparing.kind(id, Some(says))?;
        }
        let profiles = team_profiles(folder);
        for (name, says) in &profiles {
            comparing.profile(name, Some(says))?;
        }
        // One that cannot be read stops every send that would use it.
        if let Ok(text) = team_known_hosts(folder) {
            comparing.known_hosts(text.as_deref());
        }
        let requests = CollectionsFolder::new(folder, FileOf::Team);
        for collection in &requests.load().collections {
            of_folder(&mut comparing, &requests, collection)?;
        }
        // What is gone gives nothing any more, and that can change what is sent too.
        let items = comparing.kept.iter().flat_map(|kept| kept.items.keys());
        // What goes to another machine is not looked for there: it is refused as it is.
        let is_there = |item: &str| match without_leaving(&folder.join(item), Some(folder)) {
            Ok(Some(path)) => path.exists(),
            Ok(None) => true,
            Err(_) => false,
        };
        let is_gone = |item: &&String| match item.strip_prefix(&type_item("")) {
            Some(id) => types.as_ref().is_some_and(|types| !types.contains_key(id)),
            None => {
                (item.ends_with(&format!("/{DEFAULTS_FILE}"))
                    || item.starts_with(&format!("{TUNNELS_DIR}/")))
                    && !is_there(item)
            }
        };
        let gone: Vec<String> = items.filter(is_gone).cloned().collect();
        for item in gone {
            comparing.says_now(item, None);
        }
        let mut review = comparing.review();
        review.items.sort_by(|a, b| a.item.cmp(&b.item));
        Ok(review)
    }

    /// Whether what a send uses is as it was trusted: what it needs to go on, or what has to be
    /// reviewed first.
    pub(crate) fn vet(
        &self,
        folder: &Path,
        used: &Used<'_>,
    ) -> Result<Result<Vetted, Review>, TrustError> {
        let mut comparing = Comparing::new(self, folder)?;
        comparing.sends_to("", used.address);
        if let Some(environment) = used.environment {
            comparing.environment(environment)?;
            if let Some((id, says)) = environment.teams_type() {
                comparing.kind(&id, says)?;
            }
        }
        if let Some(tunnel) = &used.tunnel {
            // It may have been the team's: then the way is another.
            comparing.profile(tunnel.name, tunnel.says)?;
            comparing.known_hosts(tunnel.known_hosts);
        }
        if let Some(given) = used.given {
            for (id, says) in given.levels() {
                comparing.folder(id, says.as_ref())?;
            }
            if let Some((id, says)) = used.request {
                comparing.request(id, says)?;
            }
            if let Some(beside) = given.beside() {
                match used.made_for {
                    For::Sending => comparing.body(used.body, beside),
                    For::Seeing => comparing.seen_body(used.body, beside),
                }
            }
        }
        // Without having been trusted there is no yes to go on with, even if there is nothing to
        // show.
        if !comparing.items.is_empty() || comparing.kept.is_none() {
            // A yes is to the whole environment, and lets go all that uses it: not this send
            // alone. It is a lot to read, and nearly never needed.
            if comparing.may_hide_a_server() {
                comparing.sent_by_the_person(&self.personal);
                let team = CollectionsFolder::new(folder, FileOf::Team).load();
                comparing.sent_from(&team.collections);
            }
            return Ok(Err(comparing.review()));
        }
        let files = comparing.kept.map(|kept| kept.files).unwrap_or_default();
        Ok(Ok(Vetted {
            root: comparing.root,
            files,
        }))
    }
}

fn of_folder(
    comparing: &mut Comparing,
    requests: &CollectionsFolder,
    folder: &Folder,
) -> Result<(), TrustError> {
    match &folder.defaults {
        Defaults::Loaded { says, .. } => {
            comparing.folder(&folder.id, Some(says))?;
        }
        Defaults::None | Defaults::Broken(_) => {}
    }
    for request in &folder.requests {
        let Ok(says) = &request.content else { continue };
        comparing.request(&request.id, says)?;
        let beside: Beside = requests.beside(&folder.id);
        comparing.body(says.body.as_ref(), &beside);
    }
    for inner in &folder.folders {
        of_folder(comparing, requests, inner)?;
    }
    Ok(())
}
