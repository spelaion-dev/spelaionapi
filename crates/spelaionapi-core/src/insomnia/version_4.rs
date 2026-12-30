//! The format 4: a list of all there is, in any order, each with the name of what it is in.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::environments::variables;
use super::{Workspace, items};
use crate::importing::{DEEPEST, Folder};
use crate::postman::{NotPostman, What, list, name_of, text_of};

pub(super) fn is_one(says: &Value) -> bool {
    says.get("_type").and_then(Value::as_str) == Some("export")
        && says.get("resources").is_some_and(Value::is_array)
}

/// All there is, each by its place in the list.
struct All<'a> {
    list: &'a [Value],
    /// What is in each one. Nothing is in two, whatever the file says.
    inside: BTreeMap<usize, Vec<usize>>,
}

fn kind(says: &Value) -> &str {
    says.get("_type")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(super) fn read(says: &Value) -> Result<Vec<Workspace>, NotPostman> {
    let version = says.get("__export_format").and_then(Value::as_u64);
    // The ones before say other things with the same names.
    if version.is_some_and(|version| version < 4) {
        return Err(NotPostman::OldFormat);
    }
    let list = list(says, "resources");
    let mut by_id: BTreeMap<&str, usize> = BTreeMap::new();
    for (n, one) in list.iter().enumerate() {
        if let Some(id) = one.get("_id").and_then(Value::as_str) {
            by_id.entry(id).or_insert(n);
        }
    }
    let mut workspaces: Vec<usize> = Vec::new();
    let mut inside: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut lost = Vec::new();
    for (n, one) in list.iter().enumerate() {
        if kind(one) == "workspace" {
            workspaces.push(n);
            continue;
        }
        let parent = one.get("parentId").and_then(Value::as_str);
        match parent.and_then(|id| by_id.get(id)) {
            Some(parent) => inside.entry(*parent).or_default().push(n),
            None => lost.push(n),
        }
    }
    // What is in nothing that is here is of the first one.
    let no_workspace = Value::Null;
    let first = workspaces.first().copied();
    let all = All { list, inside };
    let mut reached = BTreeSet::new();
    let mut found = Vec::new();
    for n in &workspaces {
        let mut own = all.inside.get(n).cloned().unwrap_or_default();
        if Some(*n) == first {
            own.append(&mut lost);
        }
        found.push(all.workspace(&list[*n], &own, &mut reached)?);
    }
    if first.is_none() {
        found.push(all.workspace(&no_workspace, &lost, &mut reached)?);
    }
    // Those that are in each other, and in nothing else.
    let is_missing =
        |(n, one): &(usize, &Value)| !reached.contains(n) && kind(one).starts_with("request");
    let missing: Vec<What> = list
        .iter()
        .enumerate()
        .filter(is_missing)
        .filter(|(_, one)| matches!(kind(one), "request" | "request_group"))
        .map(|(_, one)| What::NotRead(name_of(one.get("name"))))
        .collect();
    if let Some(first) = found.first_mut() {
        first.collection.says.left_out.extend(missing);
    }
    Ok(found)
}

impl All<'_> {
    fn workspace(
        &self,
        says: &Value,
        own: &[usize],
        reached: &mut BTreeSet<usize>,
    ) -> Result<Workspace, NotPostman> {
        let mut found = Workspace {
            collection: items::folder(says)?,
            is_of_all: says.get("scope").and_then(Value::as_str) == Some("environment"),
            ..Workspace::default()
        };
        self.fill(&mut found.collection, own, reached, 1)?;
        let mut left_out = Vec::new();
        let mut parts = BTreeSet::new();
        for n in own {
            let one = &self.list[*n];
            let inside = self.inside.get(n).map_or(&[][..], Vec::as_slice);
            match kind(one) {
                "environment" => {
                    found.base.extend(variables(one, &mut left_out)?);
                    for n in inside {
                        let sub = &self.list[*n];
                        if kind(sub) == "environment" {
                            let own = variables(sub, &mut left_out)?;
                            found.environments.push((items::name(sub), own));
                        }
                    }
                }
                "cookie_jar" if list(one, "cookies").is_empty() => {}
                "api_spec"
                    if one
                        .get("contents")
                        .is_none_or(|own| text_of(own).trim().is_empty()) => {}
                "unit_test_suite" => {
                    let is_a_test = |n: &&usize| kind(&self.list[**n]) == "unit_test";
                    let tests = inside.iter().filter(is_a_test).count();
                    if tests > 0 {
                        left_out.push(What::Checks(tests));
                    }
                }
                "client_certificate" | "ca_certificate" => left_out.push(What::Certificate),
                "request" | "request_group" => {}
                other if items::other_kind(other).is_some() => {}
                other => {
                    if parts.insert(other) {
                        left_out.push(items::part(other));
                    }
                }
            }
        }
        found.collection.says.left_out.extend(left_out);
        Ok(found)
    }

    /// Puts in `folder`, which is so deep, what the list says that is in it.
    fn fill(
        &self,
        folder: &mut Folder,
        own: &[usize],
        reached: &mut BTreeSet<usize>,
        depth: usize,
    ) -> Result<(), NotPostman> {
        for n in own {
            let one = &self.list[*n];
            reached.insert(*n);
            match kind(one) {
                "request" => folder.requests.push(items::request(one)),
                "request_group" => {
                    let inside = self.inside.get(n).map_or(&[][..], Vec::as_slice);
                    if depth > DEEPEST {
                        self.reach(inside, reached);
                        let name = items::name(one);
                        folder
                            .others
                            .push((name.clone(), What::NotRead(name_of(Some(&name.into())))));
                        continue;
                    }
                    let mut next = items::folder(one)?;
                    self.fill(&mut next, inside, reached, depth + 1)?;
                    folder.folders.push(next);
                }
                other => {
                    if let Some(what) = items::other_kind(other) {
                        folder.others.push((items::name(one), what));
                        folder.says.sensitive.extend(items::sensitive_of_other(one));
                    }
                }
            }
        }
        Ok(())
    }

    /// All that is in `own`, and what is in that, is told with what it is in.
    fn reach(&self, own: &[usize], reached: &mut BTreeSet<usize>) {
        let mut left = own.to_vec();
        while let Some(n) = left.pop() {
            if reached.insert(n) {
                left.extend(self.inside.get(&n).into_iter().flatten());
            }
        }
    }
}
