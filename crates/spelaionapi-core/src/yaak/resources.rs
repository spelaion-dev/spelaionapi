//! What an export has: a list of each kind of thing, in any order, each one with the id of what
//! it is in.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::environments::{Environments, variables};
use super::items::{self, Given, Room, text};
use crate::importing::{DEEPEST, Folder, Key, Request, Theirs};
use crate::postman::{LeftOut, NotPostman, What, for_people, list, name_of};

#[derive(Clone, Copy)]
enum Kind {
    Folder,
    Request,
    /// What it is called.
    Other(&'static str),
}

/// The lists that have what is in a workspace. The first name of one is what older files say.
const LISTS: [(&str, Kind); 5] = [
    ("folders", Kind::Folder),
    ("requests", Kind::Request),
    ("httpRequests", Kind::Request),
    ("grpcRequests", Kind::Other("gRPC")),
    ("websocketRequests", Kind::Other("WebSocket")),
];

struct One<'a> {
    kind: Kind,
    says: &'a Value,
}

/// What something is in, by its place in a list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// What says no workspace that is here is of the first one.
    Workspace(usize),
    Folder(usize),
}

struct All<'a> {
    list: Vec<One<'a>>,
    /// Nothing is in two, whatever the file says.
    inside: BTreeMap<Place, Vec<usize>>,
    reached: BTreeSet<usize>,
    room: Room,
}

pub(super) fn read(says: &Value) -> Result<Vec<Theirs>, NotPostman> {
    let resources = says.get("resources").unwrap_or(&Value::Null);
    let no_workspace = Value::Null;
    let mut workspaces: Vec<&Value> = list(resources, "workspaces").iter().collect();
    let mut found: Vec<One<'_>> = Vec::new();
    for (name, kind) in LISTS {
        let all = list(resources, name).iter();
        found.extend(all.map(|says| One { kind, says }));
    }
    let environments = list(resources, "environments");
    if workspaces.is_empty() && !(found.is_empty() && environments.is_empty()) {
        workspaces.push(&no_workspace);
    }
    let by_workspace = by_id(workspaces.iter().copied());
    let workspace_of = |says: &Value| {
        let id = says.get("workspaceId").and_then(Value::as_str);
        id.and_then(|id| by_workspace.get(id)).copied().unwrap_or(0)
    };
    // As people see them there: of two in the same place, first the one that was made first.
    let place = |one: &One<'_>| one.says.get("sortPriority").and_then(Value::as_f64);
    found.sort_by(|a, b| {
        let of = |one| place(one).unwrap_or_default();
        (of(a).total_cmp(&of(b)))
            .then_with(|| made_at(a.says).cmp(&made_at(b.says)))
            .then_with(|| id_of(a.says).cmp(&id_of(b.says)))
    });
    let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
    for (n, one) in found.iter().enumerate() {
        if let (Kind::Folder, Some(id)) = (one.kind, id_of(one.says)) {
            folders.entry(id).or_insert(n);
        }
    }
    let mut inside: BTreeMap<Place, Vec<usize>> = BTreeMap::new();
    for (n, one) in found.iter().enumerate() {
        let folder = one.says.get("folderId").and_then(Value::as_str);
        let place = match folder.and_then(|id| folders.get(id)) {
            Some(folder) => Place::Folder(*folder),
            None => Place::Workspace(workspace_of(one.says)),
        };
        inside.entry(place).or_default().push(n);
    }
    let mut all = All {
        list: found,
        inside,
        reached: BTreeSet::new(),
        room: Room::default(),
    };
    let mut environments_of: Vec<Vec<&Value>> = vec![Vec::new(); workspaces.len()];
    for one in environments {
        // There is none only when there is no workspace.
        if let Some(own) = environments_of.get_mut(workspace_of(one)) {
            own.push(one);
        }
    }
    let mut theirs = Vec::new();
    for (n, (says, own)) in workspaces.iter().zip(environments_of).enumerate() {
        let mut left_out = Vec::new();
        let environments = Environments::read(says, &own, &mut left_out)?;
        left_out.extend(environments.of_no_folder(|id| folders.contains_key(id)));
        // Its own variables are those of everybody.
        let mut collection = items::folder(says, Default::default(), left_out);
        let given = Given::default().with(says);
        all.fill(
            &mut collection,
            Place::Workspace(n),
            &environments,
            &given,
            1,
        )?;
        theirs.push(Theirs {
            collections: vec![collection],
            base: environments.base,
            environments: environments.chosen,
            ..Theirs::default()
        });
    }
    if let Some(first) = theirs.first_mut() {
        first.left_out = all.missing(resources);
    }
    Ok(theirs)
}

fn id_of(says: &Value) -> Option<&str> {
    says.get("id").and_then(Value::as_str)
}

fn made_at(says: &Value) -> Option<&str> {
    says.get("createdAt").and_then(Value::as_str)
}

fn by_id<'a>(all: impl Iterator<Item = &'a Value>) -> BTreeMap<&'a str, usize> {
    let mut found = BTreeMap::new();
    for (n, one) in all.enumerate() {
        if let Some(id) = id_of(one) {
            found.entry(id).or_insert(n);
        }
    }
    found
}

impl All<'_> {
    /// Puts in `folder`, which is so deep, what is in `place`.
    fn fill(
        &mut self,
        folder: &mut Folder,
        place: Place,
        environments: &Environments<'_>,
        given: &Given,
        depth: usize,
    ) -> Result<(), NotPostman> {
        let inside = self.inside.remove(&place).unwrap_or_default();
        // They are in order already.
        for (n, number) in inside.into_iter().zip((1..).map(f64::from)) {
            self.reached.insert(n);
            let key = Some(Key {
                number,
                ..Key::default()
            });
            let One { kind, says } = self.list[n];
            let name = text(says, "name");
            match kind {
                Kind::Request => {
                    let request = items::request(says, given, &mut self.room)?;
                    folder.requests.push(Request { key, ..request });
                }
                Kind::Other(kind) => {
                    let what = What::RequestKind(kind.to_owned());
                    folder.others.push((name, what));
                    folder
                        .says
                        .sensitive
                        .extend(items::sensitive_of_other(says));
                }
                Kind::Folder if depth > DEEPEST => {
                    self.reach(n);
                    let what = What::NotRead(name_of(says.get("name")));
                    folder.others.push((name, what));
                }
                Kind::Folder => {
                    let mut left_out = Vec::new();
                    let own = id_of(says).and_then(|id| environments.of_folders.get(id));
                    let own = own.map(|own| variables(own, &mut left_out)).transpose()?;
                    let mut next = items::folder(says, own.unwrap_or_default(), left_out);
                    let given = given.with(says);
                    self.fill(&mut next, Place::Folder(n), environments, &given, depth + 1)?;
                    folder.folders.push(Folder { key, ..next });
                }
            }
        }
        Ok(())
    }

    /// All that is in the folder `n`, and what is in that, is told with it.
    fn reach(&mut self, n: usize) {
        let mut left = vec![n];
        while let Some(n) = left.pop() {
            let inside = self.inside.remove(&Place::Folder(n)).unwrap_or_default();
            self.reached.extend(inside.iter().copied());
            left.extend(inside);
        }
    }

    /// What is in no workspace: the folders that are in each other, with what they have, and the
    /// lists that nobody knows here.
    fn missing(&self, resources: &Value) -> Vec<LeftOut> {
        let lost = self.list.iter().enumerate();
        let lost = lost.filter(|(n, _)| !self.reached.contains(n));
        let lost = lost.map(|(_, one)| What::NotRead(name_of(one.says.get("name"))));
        let is_known = |name: &str| {
            matches!(name, "workspaces" | "environments")
                || LISTS.iter().any(|(known, _)| *known == name)
        };
        let has_any = |own: &Value| own.as_array().is_some_and(|own| !own.is_empty());
        let others = resources.as_object().into_iter().flatten();
        let others = others.filter(|(name, own)| !is_known(name) && has_any(own));
        let others = others.map(|(name, _)| What::Part(for_people(name)));
        let one = |what| LeftOut {
            place: Vec::new(),
            what,
        };
        lost.chain(others).map(one).collect()
    }
}
