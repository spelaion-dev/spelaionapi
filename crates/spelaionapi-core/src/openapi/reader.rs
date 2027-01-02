//! What is known while a document is read: how much more it can say, the variables that its
//! secrets are left to, and what is left out.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::Choices;
use super::documents::{At, Documents, Lost, Passwords};
use super::node::Node;
use super::security::{Schemes, Who};
use super::servers::Server;
use crate::collections::{Request, Row, could_be_a_teams};
use crate::postman::{
    LeftOut, Names, NewVariable, TakenOut, What, Worth, description, for_people, name_of,
};
use crate::secrets::{Said, is_scheme, is_secret_name};

/// It describes more than somebody would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TooMuch;

/// What all of it can take once it is written, in characters more or less. A short document can
/// say the same thing in as many places as it likes.
const LARGEST: usize = 64 * 1024 * 1024;
/// The variables that its secrets can be left to.
const MOST_SECRETS: usize = 5_000;
/// The longest name that something is given.
const LONGEST_NAME: usize = 120;
/// What a name is made of: how what it is called starts, in letters.
pub(super) const LONGEST_START: usize = LONGEST_NAME * 4;

/// The variable that says which server is asked.
pub(super) const BASE_URL: &str = "base_url";

pub(super) struct Reader<'a> {
    pub documents: &'a Documents,
    pub choices: &'a Choices,
    pub names: Names,
    pub taken_out: TakenOut,
    /// The variable of each secret that the document names, by its name in lowercase.
    secrets: BTreeMap<String, String>,
    /// What the document says that is a password. Their names are in `taken_out` too.
    pub passwords: &'a Passwords,
    /// The servers of the whole document, one for each environment.
    pub servers: Vec<Server>,
    /// The other ones that some operations go to, each with its variable.
    pub others: Vec<(Vec<Server>, String)>,
    pub schemes: Schemes,
    /// Who sends what does not say it.
    pub who: Option<Who>,
    pub left_out: Vec<LeftOut>,
    told: HashSet<String>,
    left: usize,
}

impl<'a> Reader<'a> {
    pub fn new(documents: &'a Documents, choices: &'a Choices) -> Self {
        let mut names = Names::default();
        // Before any other can take it.
        names.new_one(BASE_URL);
        let passwords = documents.passwords();
        let mut taken_out = TakenOut::default();
        taken_out.said = passwords.names.clone();
        Self {
            documents,
            choices,
            names,
            taken_out,
            secrets: BTreeMap::new(),
            passwords,
            servers: Vec::new(),
            others: Vec::new(),
            schemes: Schemes::default(),
            who: None,
            left_out: Vec::new(),
            told: HashSet::new(),
            left: LARGEST,
        }
    }

    pub fn spend(&mut self, more: usize) -> Result<(), TooMuch> {
        // Each thing costs, even when it says nothing.
        self.left = self.left.checked_sub(more + 32).ok_or(TooMuch)?;
        if self.documents.looks.is_over() {
            return Err(TooMuch);
        }
        let secrets = self.secrets.len() + self.taken_out.variables.len();
        if secrets > MOST_SECRETS {
            return Err(TooMuch);
        }
        Ok(())
    }

    /// Counts `len` letters of the document that a request keeps, if there are any.
    pub fn keep(&mut self, len: usize) -> Result<(), TooMuch> {
        if len == 0 { Ok(()) } else { self.spend(len) }
    }

    /// Before `letters` are written for a second time, or for a thousandth: once they are, they
    /// are spent as any others.
    pub fn can_write(&self, letters: usize) -> Result<(), TooMuch> {
        let can = self.left >= letters && self.documents.looks.read(letters);
        can.then_some(()).ok_or(TooMuch)
    }

    /// Before the secrets of `text` are looked for.
    pub fn clean(&self, text: &str) -> Result<(), TooMuch> {
        self.documents
            .looks
            .clean(text)
            .then_some(())
            .ok_or(TooMuch)
    }

    /// What an example made of a schema can take: less when there is less left, so that a
    /// document with thousands of them arrives whole, each one shorter.
    pub fn room(&self) -> usize {
        (self.left / 512).clamp(2 * 1024, 128 * 1024)
    }

    /// `text`, which the document has, as it is told: short, and with no secret. The whole of it
    /// is looked at.
    pub fn shown(&self, text: &str) -> String {
        if self.documents.looks.clean(text) {
            short(&for_people(text))
        } else {
            String::new()
        }
    }

    pub fn leave_out(&mut self, place: &[String], what: What) -> Result<(), TooMuch> {
        let one = LeftOut {
            place: place.to_vec(),
            what,
        };
        let told = format!("{one:?}");
        self.spend(told.len())?;
        // Two requests of a folder can have the same name: each one is told.
        if matches!(one.what, What::Refused(_)) || self.told.insert(told) {
            self.left_out.push(one);
        }
        Ok(())
    }

    /// A part of the document that has no place here.
    pub fn leave_part(&mut self, place: &[String], part: &str) -> Result<(), TooMuch> {
        self.leave_out(place, What::Part(self.shown(part)))
    }

    pub fn lose(&mut self, place: &[String], lost: Lost) -> Result<(), TooMuch> {
        match lost {
            Lost::Elsewhere => Ok(()),
            Lost::NotThere(reference) => {
                let reference = self.shown(&reference);
                self.leave_out(place, What::NotThere(reference))
            }
        }
    }

    /// Where `at` ends, or nothing, which is told.
    pub fn follow(&mut self, at: At<'a>, place: &[String]) -> Result<Option<At<'a>>, TooMuch> {
        self.spend(0)?;
        match self.documents.follow(at) {
            Ok(at) => Ok(Some(at)),
            Err(lost) => {
                self.lose(place, lost)?;
                Ok(None)
            }
        }
    }

    /// The variable of the secret that the document calls `called`: the same one each time.
    pub fn secret(&mut self, called: &str) -> String {
        let key = called.trim().to_lowercase();
        if let Some(there) = self.secrets.get(&key) {
            return format!("{{{{{there}}}}}");
        }
        // The whole of a body has no name.
        let called = if key.is_empty() { "secret" } else { called };
        let own = self.names.new_one(called);
        let written = format!("{{{{{own}}}}}");
        self.secrets.insert(key, own);
        written
    }

    /// The variable that `text`, called `name`, is left to when the document says that it is a
    /// secret, or its name does.
    pub fn instead(&mut self, name: &str, text: &str, is_secret: bool) -> Option<String> {
        let is_one = is_worth(text) && (is_secret || self.is_secret(name, text));
        is_one.then(|| self.secret(name))
    }

    /// The same for each text of a body, where those of a list have one name for all of them: it
    /// is looked at once. `secret` are the names that the document says that are of one.
    pub fn instead_in<'s>(
        &'s mut self,
        secret: &'s BTreeSet<String>,
    ) -> impl FnMut(&str, &str) -> Option<String> + 's {
        // The body is there until all of it is written: what is in the same place is the same name.
        // Of its text, all that matters is that it is worth something.
        let mut last: Option<(*const str, Option<String>)> = None;
        move |name, text| {
            if !is_worth(text) {
                return None;
            }
            let at = std::ptr::from_ref(name);
            if let Some((_, known)) = last.as_ref().filter(|(there, _)| std::ptr::eq(*there, at)) {
                return known.clone();
            }
            let own = self.instead(name, text, secret.contains(name));
            last = Some((at, own.clone()));
            own
        }
    }

    /// Whether `text` is a secret by what it is called, `name`.
    pub fn is_secret(&self, name: &str, text: &str) -> bool {
        is_worth(text) && (self.taken_out.said.contains(name) || is_secret_name(name))
    }

    /// From here on, what is called as one of `names` is a secret too. Gives the ones that were
    /// not before, for `no_longer`.
    pub fn also(&mut self, mut names: BTreeSet<String>) -> BTreeSet<String> {
        names.retain(|name| self.taken_out.said.insert(name));
        names
    }

    pub fn no_longer(&mut self, names: &BTreeSet<String>) {
        for name in names {
            self.taken_out.said.remove(name);
        }
    }

    /// Whether there is a secret in `node`, called `name`, by what the document says or,
    /// `by_name`, by what it is called too.
    pub fn has_secret(&self, name: &str, node: &Node, by_name: bool) -> bool {
        has_secret(name, node, &self.taken_out.said, by_name)
    }

    /// All the variables that its secrets are left to. None has a value: what the document said
    /// is only an example.
    pub fn asked(&mut self) -> Vec<NewVariable> {
        let named = std::mem::take(&mut self.secrets).into_values();
        let taken_out = std::mem::take(&mut self.taken_out.variables);
        let names = named.chain(taken_out.into_iter().map(|one| one.name));
        let asked = |name| NewVariable {
            name,
            worth: Worth::Asked,
        };
        names.map(asked).collect()
    }

    /// What the document says of something, for people. `None` when it says nothing. What is
    /// taken out of it is told: an ordinary word can be the name of a password.
    pub fn described(
        &mut self,
        text: Option<&str>,
        place: &[String],
    ) -> Result<Option<String>, TooMuch> {
        let text = text.unwrap_or_default().trim();
        self.spend(text.len())?;
        self.clean(text)?;
        let text = text.replace("\r\n", "\n");
        let shown = description(&text, &self.taken_out.said);
        if shown != text {
            self.leave_out(place, What::DescriptionCut)?;
        }
        let text = shown;
        Ok((!text.is_empty()).then_some(text))
    }

    /// A row of a header, a parameter or a field, with nothing that is secret in its value.
    /// `None` when its name cannot be sent, which is told.
    pub fn row(&mut self, says: Says<'_>, place: &[String]) -> Result<Option<Row>, TooMuch> {
        let Says {
            name,
            value,
            is_secret,
            enabled,
            about,
        } = says;
        self.spend(name.len() + value.len())?;
        self.clean(name)?;
        let name = name.trim();
        if name.is_empty() || name.contains("{{") || for_people(name) != name {
            self.leave_out(place, What::Row(self.shown(name)))?;
            return Ok(None);
        }
        let about = self.described(about, place)?;
        let value = self.value(name, value, is_secret, place)?;
        Ok(Some(Row {
            name: name.to_owned(),
            value: Some(value),
            enabled,
            // In one line, as the table shows it.
            description: about.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")),
        }))
    }

    /// `value`, called `name`, with a variable for what is secret in it.
    pub fn value(
        &mut self,
        name: &str,
        value: &str,
        is_secret: bool,
        place: &[String],
    ) -> Result<String, TooMuch> {
        if let Some(variable) = self.instead(name, value, is_secret) {
            return Ok(variable);
        }
        // It would be a variable of the person's, which nobody said to send.
        if value.contains("{{") {
            self.leave_out(place, What::Braces)?;
            return Ok(String::new());
        }
        self.clean(value)?;
        Ok(self.taken_out.value(&mut self.names, name, value))
    }

    /// The same for a header, whose value cannot have everything.
    pub fn header(&mut self, says: Says<'_>, place: &[String]) -> Result<Option<Row>, TooMuch> {
        let Some(row) = self.row(says, place)? else {
            return Ok(None);
        };
        let mut alone = Request::new("GET", "http://a");
        alone.headers = vec![row.clone()];
        if could_be_a_teams(&alone).is_ok() {
            return Ok(Some(row));
        }
        self.leave_out(place, What::Row(short(&row.name)))?;
        Ok(None)
    }
}

/// Whether `text` can be a secret, and not what is before one.
pub(super) fn is_worth(text: &str) -> bool {
    !text.trim().is_empty() && !is_scheme(text.trim())
}

/// Whether there is a secret in `node`, called `name`: in a field of `passwords` or, `by_name`, in
/// one that is called as one.
pub(super) fn has_secret(name: &str, node: &Node, passwords: &Said, by_name: bool) -> bool {
    // Each name is looked at once: all that is in a list has the same one.
    let is_one = |name: &str| passwords.contains(name) || (by_name && is_secret_name(name));
    let mut left = vec![(is_one(name), node)];
    while let Some((is_secret, node)) = left.pop() {
        match node {
            Node::Null | Node::Bool(_) => {}
            Node::Number(_) | Node::Text(_) => {
                if is_secret && is_worth(&node.plain()) {
                    return true;
                }
            }
            Node::List(list) => left.extend(list.iter().map(|one| (is_secret, one))),
            Node::Fields(fields) => {
                left.extend(fields.iter().map(|(name, one)| (is_one(name), one)));
            }
        }
    }
    false
}

/// What the document says of a row.
#[derive(Clone, Copy)]
pub(super) struct Says<'s> {
    pub name: &'s str,
    pub value: &'s str,
    pub is_secret: bool,
    pub enabled: bool,
    pub about: Option<&'s str>,
}

/// What people see: in one line, never empty and with no secret.
pub(super) fn named(name: &str) -> String {
    let start: String = name.chars().take(LONGEST_START).collect();
    short(&name_of(Some(&start.into())))
}

pub(super) fn short(text: &str) -> String {
    match text.char_indices().nth(LONGEST_NAME) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    }
}
