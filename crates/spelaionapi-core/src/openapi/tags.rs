//! The folder of each tag. Since OpenAPI 3.2 a tag can say which other one it is in.

use std::collections::{BTreeMap, HashMap, HashSet};

use indexmap::IndexMap;

use super::documents::At;
use super::operations::{DEEPEST, Inside};
use super::reader::{Reader, TooMuch, named};

/// The kinds of a tag that say something of an operation, and not where it is.
const NOT_A_PLACE: [&str; 2] = ["audience", "badge"];

#[derive(Default)]
pub(super) struct Tags<'a> {
    folders: HashMap<&'a str, Inside>,
    /// What the document says of each folder.
    pub about: BTreeMap<Inside, Option<String>>,
    /// The ones that are no place.
    marks: HashSet<&'a str>,
}

impl Tags<'_> {
    pub fn folder(&self, tag: &str) -> Inside {
        let known = self.folders.get(tag).cloned();
        known.unwrap_or_else(|| vec![named(tag)])
    }

    /// The one of `tags` whose folder the operation goes to.
    pub fn place_of<'t>(&self, tags: &[&'t str]) -> Option<&'t str> {
        let place = tags.iter().find(|tag| !self.marks.contains(**tag));
        place.or(tags.first()).copied()
    }
}

impl<'a> Reader<'a> {
    pub fn tags(&mut self, place: &[String]) -> Result<Tags<'a>, TooMuch> {
        let mut said: IndexMap<&'a str, At<'a>> = IndexMap::new();
        let mut tags = Tags::default();
        for tag in self.documents.first().list("tags") {
            let Some(name) = tag.text("name") else {
                continue;
            };
            self.spend(name.len())?;
            said.entry(name).or_insert(tag);
            if let Some(kind) = tag.text("kind").filter(|kind| *kind != "nav") {
                self.leave_part(place, &format!("kind: {kind}"))?;
                if NOT_A_PLACE.contains(&kind) {
                    tags.marks.insert(name);
                }
            }
        }
        let mut seen = HashSet::new();
        for first in said.keys() {
            // From it to the one that is in no other, or to one whose folder is known.
            let mut way = Vec::new();
            let mut now = *first;
            let mut inside = loop {
                if let Some(known) = tags.folders.get(now) {
                    break known.clone();
                }
                if !seen.insert(now) {
                    // It is in itself: the document cannot say that.
                    self.leave_part(place, &format!("parent: {now}"))?;
                    break Inside::new();
                }
                way.push(now);
                let parent = said.get(now).and_then(|tag| tag.text("parent"));
                match parent.filter(|parent| !parent.trim().is_empty()) {
                    Some(parent) => now = parent,
                    None => break Inside::new(),
                }
            };
            for name in way.into_iter().rev() {
                let says = said.get(name);
                // What is deeper is in the last one.
                if inside.len() < DEEPEST {
                    let shown = says.and_then(|tag| tag.text("summary"));
                    let shown = shown.filter(|shown| !shown.trim().is_empty());
                    inside.push(named(shown.unwrap_or(name)));
                    let about = says.and_then(|tag| tag.text("description"));
                    let about = self.described(about, place)?;
                    let there = tags.about.entry(inside.clone()).or_default();
                    *there = there.take().or(about);
                }
                self.spend(inside.iter().map(String::len).sum())?;
                tags.folders.insert(name, inside.clone());
            }
        }
        Ok(tags)
    }
}
