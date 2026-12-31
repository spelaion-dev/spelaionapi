//! What a tab has, without what may be secret: that is never written. Where it is the same that
//! the request's own file says, it is taken from there again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Written;
use crate::collections::{Auth, Body, Edited, HowSent, Parameter, Request, Row};
use crate::secrets::Hiding;

/// A part of a request that is written in one piece.
#[derive(Serialize, Deserialize)]
struct Whole<T> {
    says: T,
    /// What is hidden in it, by its names, when the file says the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    in_file: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct KeptRow<R> {
    row: R,
    /// The file's row that has what is hidden here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    in_file: Option<usize>,
    /// What that is, by its names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct KeptAuth {
    /// `None`: its folder's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<Whole<Auth>>,
}

/// A header or a parameter: something with a name and a value that may be secret.
trait Named: Clone {
    fn hide(&mut self, hiding: &mut Hiding);
    /// Whether both say the same, whatever is said about them.
    fn says_as(&self, other: &Self) -> bool;
    /// What `other` says, with what is said about this one.
    fn say_as(&mut self, other: &Self);
}

impl Named for Row {
    fn hide(&mut self, hiding: &mut Hiding) {
        hiding.rows(std::slice::from_mut(self));
    }

    fn says_as(&self, other: &Self) -> bool {
        self.name == other.name && self.value == other.value
    }

    fn say_as(&mut self, other: &Self) {
        self.name.clone_from(&other.name);
        self.value.clone_from(&other.value);
    }
}

impl Named for Parameter {
    fn hide(&mut self, hiding: &mut Hiding) {
        hiding.parameters(std::slice::from_mut(self));
    }

    fn says_as(&self, other: &Self) -> bool {
        let of = |one: &Self| (one.encoded, one.name.clone(), one.value.clone());
        of(self) == of(other)
    }

    fn say_as(&mut self, other: &Self) {
        self.name.clone_from(&other.name);
        self.value.clone_from(&other.value);
        self.encoded = other.encoded;
    }
}

/// What a tab has, as it is written.
#[derive(Serialize, Deserialize)]
pub(super) struct Kept {
    method: String,
    url: Whole<String>,
    #[serde(default)]
    query: Vec<KeptRow<Parameter>>,
    #[serde(default)]
    path: BTreeMap<String, Whole<String>>,
    #[serde(default)]
    headers: Vec<KeptRow<Row>>,
    /// `None`: it was kept by a version that did not show it, and is the file's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auth: Option<KeptAuth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<Whole<Body>>,
    /// `None`: as `auth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<HowSent>,
    #[serde(default)]
    others: Vec<Body>,
}

/// `says` without its secrets. What the file does not have either goes to `missing`.
fn whole<T: Clone + PartialEq>(
    says: &T,
    file: Option<&T>,
    missing: &mut Vec<String>,
    hide: impl FnOnce(&mut Hiding, &mut T),
) -> Whole<T> {
    let mut hiding = Hiding::new("");
    let mut hidden = says.clone();
    hide(&mut hiding, &mut hidden);
    let mut in_file = hiding.hidden;
    if file != Some(says) {
        missing.append(&mut in_file);
    }
    Whole {
        says: hidden,
        in_file,
    }
}

fn rows<R: Named>(rows: &[R], file: &[R], missing: &mut Vec<String>) -> Vec<KeptRow<R>> {
    let one = |row: &R| {
        let mut hiding = Hiding::new("");
        let mut hidden = row.clone();
        hidden.hide(&mut hiding);
        let in_file = match hiding.hidden.is_empty() {
            true => None,
            false => file.iter().position(|one| one.says_as(row)),
        };
        if in_file.is_none() {
            missing.append(&mut hiding.hidden);
        }
        KeptRow {
            row: hidden,
            in_file,
            hidden: hiding.hidden,
        }
    };
    rows.iter().map(one).collect()
}

impl Kept {
    /// Its address, without its secrets.
    pub fn address(&self) -> &str {
        &self.url.says
    }

    /// What is kept of `written`, and the names of what is not. `file` is what the file of its
    /// request says, when that is what the tab has seen: what it has can be read there again.
    pub fn of(written: &Written, file: Option<&Request>) -> (Self, Vec<String>) {
        let Written { edited, others } = written;
        let Edited {
            method,
            url,
            query,
            path,
            headers,
            auth,
            body,
            how,
        } = edited;
        let mut missing = Vec::new();
        let kept = Self {
            method: method.clone(),
            url: whole(url, file.map(|f| &f.url), &mut missing, |hiding, url| {
                *url = hiding.address(url);
            }),
            query: rows(query, file.map_or(&[], |f| &f.query), &mut missing),
            path: path
                .iter()
                .filter(|(name, _)| {
                    let mut hiding = Hiding::new("");
                    let is_kept = hiding.name(name, name) == **name;
                    missing.append(&mut hiding.hidden);
                    is_kept
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|(name, value)| {
                    let own = file.and_then(|f| f.path.get(name));
                    let hide = |hiding: &mut Hiding, value: &mut String| {
                        *value = hiding.value(name, value)
                    };
                    (name.clone(), whole(value, own, &mut missing, hide))
                })
                .collect(),
            headers: rows(headers, file.map_or(&[], |f| &f.headers), &mut missing),
            auth: Some(KeptAuth {
                own: auth.as_ref().map(|auth| {
                    let own = file.and_then(|f| f.auth.as_ref());
                    whole(auth, own, &mut missing, |hiding, auth| hiding.auth(auth))
                }),
            }),
            body: body.as_ref().map(|body| {
                let own = file.and_then(|f| f.body.as_ref());
                whole(body, own, &mut missing, |hiding, body| hiding.body(body))
            }),
            options: Some(*how),
            others: others
                .iter()
                .map(|body| whole(body, None, &mut missing, |h, body| h.body(body)).says)
                .collect(),
        };
        missing.dedup();
        (kept, missing)
    }

    /// What the tab had, and the names of what it has no more. `file` is the one that it was
    /// kept with: with another one, what was in it is missing too.
    pub fn read(self, file: Option<&Request>) -> (Written, Vec<String>) {
        fn whole<T: Clone>(kept: Whole<T>, file: Option<&T>, missing: &mut Vec<String>) -> T {
            match file {
                Some(own) if !kept.in_file.is_empty() => own.clone(),
                _ => {
                    missing.extend(kept.in_file);
                    kept.says
                }
            }
        }
        fn rows<R: Named>(
            kept: Vec<KeptRow<R>>,
            file: Option<&[R]>,
            missing: &mut Vec<String>,
        ) -> Vec<R> {
            let one = |kept: KeptRow<R>| {
                let mut row = kept.row;
                if let Some(at) = kept.in_file {
                    match file.and_then(|rows| rows.get(at)) {
                        Some(own) => row.say_as(own),
                        None => missing.extend(kept.hidden),
                    }
                }
                row
            };
            kept.into_iter().map(one).collect()
        }
        let mut missing = Vec::new();
        let edited = Edited {
            method: self.method,
            url: whole(self.url, file.map(|f| &f.url), &mut missing),
            query: rows(self.query, file.map(|f| &*f.query), &mut missing),
            path: self
                .path
                .into_iter()
                .map(|(name, kept)| {
                    let own = file.and_then(|f| f.path.get(&name));
                    let value = whole(kept, own, &mut missing);
                    (name, value)
                })
                .collect(),
            headers: rows(self.headers, file.map(|f| &*f.headers), &mut missing),
            auth: match self.auth {
                Some(KeptAuth { own }) => {
                    own.map(|kept| whole(kept, file.and_then(|f| f.auth.as_ref()), &mut missing))
                }
                None => file.and_then(|f| f.auth.clone()),
            },
            body: self
                .body
                .map(|kept| whole(kept, file.and_then(|f| f.body.as_ref()), &mut missing)),
            how: match self.options {
                Some(how) => how,
                None => file.map_or_else(HowSent::default, |f| HowSent::of(&f.options)),
            },
        };
        let others = self.others;
        (Written { edited, others }, missing)
    }
}

/// What the file of a request says, without its secrets: to know it again. One whose secret is
/// another, or its place in the tree, is still the same.
pub(super) fn seen(request: &Request) -> Option<String> {
    let mut hiding = Hiding::new("");
    let mut request = request.clone();
    request.order = None;
    request.url = hiding.address(&request.url);
    hiding.parameters(&mut request.query);
    hiding.rows(&mut request.headers);
    let path = std::mem::take(&mut request.path).into_iter();
    request.path = path
        .map(|(name, value)| (hiding.name(&name, &name), hiding.value(&name, &value)))
        .collect();
    if let Some(auth) = &mut request.auth {
        hiding.auth(auth);
    }
    if let Some(body) = &mut request.body {
        hiding.body(body);
    }
    toml::to_string(&request).ok()
}
