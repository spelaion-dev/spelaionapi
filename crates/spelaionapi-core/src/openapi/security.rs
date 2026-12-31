//! Who sends each request, as the document says. A `security` is a list of ways that serve, and
//! each one can ask for more than one thing. Nothing of it is a secret: each is a variable with
//! no value.

use std::collections::{BTreeMap, HashSet};

use super::documents::At;
use super::node::Node;
use super::reader::{Reader, Says, TooMuch, short};
use crate::collections::{ApiKeyPlace, Auth, Request, Row, could_be_a_teams};
use crate::postman::{What, for_people};

/// The ones that were looked at, by their names; `None` for one that cannot be sent.
#[derive(Default)]
pub(super) struct Schemes(BTreeMap<String, Option<Auth>>);

/// Who sends a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Who {
    pub auth: Auth,
    /// What is asked for besides that: other keys.
    pub more: Vec<(ApiKeyPlace, Row)>,
}

impl Who {
    /// Nobody: it is sent with none.
    pub const fn nobody() -> Self {
        Self {
            auth: Auth::None,
            more: Vec::new(),
        }
    }

    /// The letters of it that the document chooses.
    pub fn size(&self) -> usize {
        let more = self.more.iter().map(|(_, row)| row.name.len());
        size_of(&self.auth) + more.sum::<usize>()
    }
}

/// The letters of `auth` that the document chooses: the variables have short names.
fn size_of(auth: &Auth) -> usize {
    match auth {
        Auth::ApiKey { name, .. } => name.len(),
        Auth::Aws {
            region, service, ..
        } => region.len() + service.len(),
        Auth::Basic { .. } | Auth::Bearer { .. } | Auth::None => 0,
    }
}

/// The names of what each way of `security` asks for. One that asks for nothing is not here.
fn ways(security: At<'_>, field: &str) -> Vec<Vec<String>> {
    let names = |way: At<'_>| match way.node {
        Node::Fields(fields) => fields.keys().cloned().collect(),
        Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_) => Vec::new(),
    };
    let all = security.list(field).map(names);
    all.filter(|names: &Vec<String>| !names.is_empty())
        .collect()
}

/// The ways that `says` has of its own: `None` when it leaves that to the whole document.
pub(super) fn own_ways(says: At<'_>) -> Option<Vec<Vec<String>>> {
    says.get("security").map(|_| ways(says, "security"))
}

/// What it costs to look at the ways of `says`, in characters more or less. Most of them can be
/// the same one, or ask for nothing, and those are never told.
pub(super) fn cost_of_ways(says: At<'_>) -> usize {
    let cost = |way: At<'_>| match way.node {
        Node::Fields(names) => names.keys().map(|name| 32 + name.len()).sum(),
        Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_) => 0,
    };
    says.list("security").map(|way| 32 + cost(way)).sum()
}

impl<'a> Reader<'a> {
    /// The first of `ways` that can be sent whole, or the first one with what can.
    pub fn who(&mut self, ways: &[Vec<String>], place: &[String]) -> Result<Who, TooMuch> {
        let Some(first) = ways.first() else {
            return Ok(Who::nobody());
        };
        let mut chosen = first;
        for way in ways {
            let mut is_whole = true;
            for name in way {
                is_whole &= self.scheme(name, place)?.is_some();
            }
            if is_whole {
                chosen = way;
                break;
            }
        }
        for way in ways.iter().filter(|way| *way != chosen) {
            let way = way.iter().map(|name| self.shown(name)).collect::<Vec<_>>();
            self.leave_out(place, What::OtherAuth(short(&way.join(" + "))))?;
        }
        let mut found = Vec::new();
        for name in chosen {
            match self.scheme(name, place)? {
                Some(auth) => found.push((name, auth)),
                None => self.leave_out(place, What::Auth(self.shown(name)))?,
            }
        }
        // A key can be sent beside another thing, and not the other way round.
        let is_key = |auth: &Auth| matches!(auth, Auth::ApiKey { .. });
        let main = found
            .iter()
            .position(|(_, auth)| !is_key(auth))
            .unwrap_or(0);
        if found.is_empty() {
            return Ok(Who::nobody());
        }
        let (_, auth) = found.remove(main);
        let mut more = Vec::new();
        for (name, other) in found {
            match other {
                Auth::ApiKey { name, value, place } if !auth.is_said_by(&name) => {
                    more.push((place, Row::new(name, value)));
                }
                Auth::ApiKey { .. }
                | Auth::Basic { .. }
                | Auth::Bearer { .. }
                | Auth::Aws { .. }
                | Auth::None => {
                    let what = What::SecondCredential(self.shown(name));
                    self.leave_out(place, what)?;
                }
            }
        }
        Ok(Who { auth, more })
    }

    fn scheme(&mut self, name: &str, place: &[String]) -> Result<Option<Auth>, TooMuch> {
        // What is known is copied.
        let known = self.schemes.0.get(name).and_then(Option::as_ref);
        self.spend(name.len() + known.map_or(0, size_of))?;
        if let Some(known) = self.schemes.0.get(name) {
            return Ok(known.clone());
        }
        let first = self.documents.first();
        let all = first
            .get("components")
            .and_then(|all| all.get("securitySchemes"));
        let of_a_name = |name: &str| all.and_then(|all| all.get(name));
        let mut called = name;
        let mut says = of_a_name(name);
        // Since 3.2 it can be a reference, which is one only when nothing has that name.
        if says.is_none() && name.contains(['#', '/']) {
            says = self.documents.find(first, name).ok();
            let last = name.rsplit('/').next().unwrap_or(name);
            if let (Some(says), Some(own)) = (says, of_a_name(last))
                && says.is_same(own)
            {
                called = last;
            }
        }
        let says = match says {
            Some(says) => self.follow(says, place)?,
            None => None,
        };
        let auth = match says {
            Some(says) => self.read_scheme(called, says)?,
            None => None,
        };
        self.schemes.0.insert(name.to_owned(), auth.clone());
        Ok(auth)
    }

    fn read_scheme(&mut self, name: &str, says: At<'a>) -> Result<Option<Auth>, TooMuch> {
        let kind = says.text("type").unwrap_or_default();
        Ok(match kind {
            "http" => {
                let scheme = says.text("scheme").unwrap_or_default().to_lowercase();
                match scheme.as_str() {
                    "basic" => Some(Auth::Basic {
                        username: self.secret(&format!("{name}_username")),
                        password: self.secret(&format!("{name}_password")),
                    }),
                    "bearer" => Some(Auth::Bearer {
                        token: self.secret(name),
                    }),
                    _ => None,
                }
            }
            "oauth2" | "openIdConnect" => {
                self.leave_out(&[], What::TokenAsked(self.shown(name)))?;
                Some(Auth::Bearer {
                    token: self.secret(name),
                })
            }
            "apiKey" => {
                let place = match says.text("in") {
                    Some("header") => ApiKeyPlace::Header,
                    Some("query") => ApiKeyPlace::Query,
                    Some(_) | None => return Ok(None),
                };
                let sent = says.text("name").unwrap_or_default().trim();
                self.keep(sent.len())?;
                if !can_be_a_key(sent, place) {
                    return Ok(None);
                }
                Some(Auth::ApiKey {
                    name: sent.to_owned(),
                    value: self.secret(name),
                    place,
                })
            }
            _ => None,
        })
    }

    /// Writes in `request` what is asked for besides who sends it, and takes out what says that
    /// again.
    pub fn one_credential(
        &mut self,
        request: &mut Request,
        who: &Who,
        place: &[String],
    ) -> Result<(), TooMuch> {
        // Capitals do not matter in a header.
        let as_sent = |at: ApiKeyPlace, name: &str| match at {
            ApiKeyPlace::Header => name.to_ascii_lowercase(),
            ApiKeyPlace::Query => name.to_owned(),
        };
        // There can be thousands of keys, and of rows.
        let more = who.more.iter();
        let more: HashSet<_> = more
            .map(|(at, row)| (*at == ApiKeyPlace::Header, as_sent(*at, &row.name)))
            .collect();
        let is_the_key = |at: ApiKeyPlace, name: &str| {
            let is_auth = match &who.auth {
                Auth::ApiKey {
                    name: own,
                    place: ApiKeyPlace::Query,
                    ..
                } => at == ApiKeyPlace::Query && own == name,
                auth => at == ApiKeyPlace::Header && auth.is_said_by(name),
            };
            is_auth || more.contains(&(at == ApiKeyPlace::Header, as_sent(at, name)))
        };
        let mut second = Vec::new();
        for (at, rows) in [
            (ApiKeyPlace::Query, &mut request.query),
            (ApiKeyPlace::Header, &mut request.headers),
        ] {
            rows.retain(|row| {
                let is_second = is_the_key(at, &row.name);
                if is_second {
                    second.push(row.name.clone());
                }
                !is_second
            });
        }
        for name in second {
            self.leave_out(place, What::SecondCredential(short(&name)))?;
        }
        for (at, row) in &who.more {
            let value = row.value.as_deref().unwrap_or_default();
            self.spend(row.name.len() + value.len())?;
            match at {
                ApiKeyPlace::Header => request.headers.push(row.clone()),
                ApiKeyPlace::Query => request.query.push(row.clone()),
            }
        }
        Ok(())
    }

    /// The type of a body, when what the body is does not say it.
    pub fn content_type(
        &mut self,
        request: &mut Request,
        media: &str,
        place: &[String],
    ) -> Result<(), TooMuch> {
        if media.contains('*') {
            return Ok(());
        }
        let says = Says {
            name: "Content-Type",
            value: media,
            is_secret: false,
            enabled: true,
            about: None,
        };
        request.headers.extend(self.header(says, place)?);
        Ok(())
    }
}

/// Whether a key can be sent in `name`: a folder is not written with one that cannot.
fn can_be_a_key(name: &str, place: ApiKeyPlace) -> bool {
    let mut alone = Request::new("GET", "http://a");
    alone.auth = Some(Auth::ApiKey {
        name: name.to_owned(),
        value: "{{key}}".to_owned(),
        place,
    });
    !name.contains("{{") && for_people(name) == name && could_be_a_teams(&alone).is_ok()
}
