//! Yaak's environments: the one that all the others are made on, those that people choose, and
//! the ones that a folder has of its own.

use std::collections::BTreeMap;

use serde_json::Value;

use super::items::text;
use super::templates::is_kept;
use crate::importing::{Flat, INSIDE, Named, Variables};
use crate::postman::{NotPostman, What, for_people, list, name_of};

/// What the variables of an environment are of.
enum Of<'a> {
    /// All that there is.
    Everybody,
    /// What is sent while it is the one that is chosen.
    Chosen,
    Folder(&'a str),
}

/// Older files say the same in other ways: the ones that Yaak goes on reading.
fn of(says: &Value, has_older: bool) -> Of<'_> {
    let parent = |field: &str| says.get(field).and_then(Value::as_str);
    match parent("parentModel") {
        Some("workspace") => return Of::Everybody,
        Some("folder") => return Of::Folder(parent("parentId").unwrap_or_default()),
        Some(_) => return Of::Chosen,
        None => {}
    }
    let is_of_all = match says.get("environmentId") {
        // Then the workspace is what has the ones of everybody.
        _ if has_older => false,
        Some(other) => other.is_null(),
        None => says.get("base").and_then(Value::as_bool) == Some(true),
    };
    if is_of_all { Of::Everybody } else { Of::Chosen }
}

/// The environments of a workspace.
#[derive(Default)]
pub(super) struct Environments<'a> {
    pub base: Variables,
    pub chosen: Named<Variables>,
    /// The one of each folder, by its id.
    pub of_folders: BTreeMap<&'a str, &'a Value>,
}

impl<'a> Environments<'a> {
    pub fn read(
        workspace: &'a Value,
        all: &[&'a Value],
        left_out: &mut Vec<What>,
    ) -> Result<Self, NotPostman> {
        let mut found = Self {
            base: variables(workspace, left_out)?,
            ..Self::default()
        };
        let has_older = workspace.get("variables").is_some();
        for says in all {
            match of(says, has_older) {
                Of::Everybody => found.base.extend(variables(says, left_out)?),
                Of::Chosen => {
                    let own = variables(says, left_out)?;
                    found.chosen.push((text(says, "name"), own));
                }
                Of::Folder(id) => {
                    // With two, the one that somebody changed last.
                    let changed = |one: &Value| text(one, "updatedAt");
                    let is_older = |there: &&Value| changed(there) > changed(says);
                    if !found.of_folders.get(id).is_some_and(is_older) {
                        found.of_folders.insert(id, says);
                    }
                }
            }
        }
        Ok(found)
    }

    /// Those of a folder that is not there, with their names.
    pub fn of_no_folder(&self, is_there: impl Fn(&str) -> bool) -> Vec<What> {
        let all = self.of_folders.iter().filter(|(id, _)| !is_there(id));
        all.map(|(_, says)| What::NotRead(name_of(says.get("name"))))
            .collect()
    }
}

/// The variables that `says` has.
pub(super) fn variables(says: &Value, left_out: &mut Vec<What>) -> Result<Variables, NotPostman> {
    let mut found = Flat::new(INSIDE, str::to_owned, false);
    for one in list(says, "variables") {
        let name = text(one, "name");
        if name.is_empty() {
            continue;
        }
        if one.get("enabled").and_then(Value::as_bool) == Some(false) {
            left_out.push(What::VariableOff(for_people(&name)));
            continue;
        }
        let value = text(one, "value");
        if is_kept(&value) {
            // It is encrypted, or in another place: this one is what is asked for.
            found.keep_secret(name.clone())?;
            found.add(name, String::new())?;
        } else {
            found.add(name, value)?;
        }
    }
    Ok(found.variables)
}
