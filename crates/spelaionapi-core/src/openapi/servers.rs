//! An environment for each server of the document, with its address and all that the requests
//! have to be told.

use std::ops::Range;

use super::documents::At;
use super::reader::{BASE_URL, Reader, TooMuch, named};
use crate::postman::{NewEnvironment, NewVariable, What, Worth, for_people};
use crate::secrets::{Kind, in_address, places_in_variable_with, replaced, user_read_in};

/// More than these are no servers that somebody wrote.
const MOST: usize = 50;

/// The address of a server, with nothing after it that a path cannot go after.
#[derive(Clone)]
pub(super) struct Server {
    url: String,
    /// What it is called: its name, what the document says of it, or its host. For one of the
    /// whole document, the name of its environment.
    name: String,
    /// There is a secret in the address: it is asked for.
    is_secret: bool,
}

impl<'a> Reader<'a> {
    /// The servers that the whole document says, each with the name of its environment.
    pub fn of_the_document(&mut self, title: &str) -> Result<Vec<Server>, TooMuch> {
        let servers: Vec<At<'a>> = self.documents.first().list("servers").collect();
        let place = [title.to_owned()];
        let mut found: Vec<Server> = Vec::new();
        for (at, says) in servers.iter().enumerate() {
            if at >= MOST {
                self.leave_part(&place, says.text("url").unwrap_or_default())?;
                continue;
            }
            let Some(mut server) = self.server(*says, BASE_URL, &place)? else {
                continue;
            };
            if found.iter().any(|there| there.url == server.url) {
                continue;
            }
            // Environments are of all the collections: it says which one it is of.
            server.name = match servers.len() {
                1 if called(*says).is_none() => title.to_owned(),
                _ => format!("{title} ({})", server.name),
            };
            found.push(server);
        }
        if found.is_empty() {
            self.leave_out(&place, What::NoHost("/".to_owned()))?;
            found.push(Server {
                url: String::new(),
                name: title.to_owned(),
                is_secret: false,
            });
        }
        Ok(found)
    }

    fn server(
        &mut self,
        says: At<'a>,
        variable: &str,
        place: &[String],
    ) -> Result<Option<Server>, TooMuch> {
        let written = says.text("url").unwrap_or_default().trim();
        self.spend(written.len())?;
        self.clean(written)?;
        let mut url = String::new();
        // The same, as people can see it.
        let mut shown = String::new();
        let mut rest = written;
        while let Some((before, after)) = rest.split_once('{') {
            url.push_str(before);
            shown.push_str(before);
            let Some((name, after)) = after.split_once('}') else {
                break;
            };
            let own = says.get("variables").and_then(|all| all.get(name));
            let first = || own?.list("enum").next()?.node.as_text().map(str::to_owned);
            let worth = own.and_then(|own| own.get("default"));
            let worth = worth.map(|worth| worth.node.plain()).or_else(first);
            let worth = worth.unwrap_or_default();
            self.spend(worth.len())?;
            self.clean(&worth)?;
            url.push_str(&worth);
            let is_secret = self.is_secret(name, &worth)
                || !places_in_variable_with(name, &worth, &self.taken_out.said).is_empty();
            if is_secret {
                shown.push('…');
            } else {
                shown.push_str(&worth);
                self.leave_out(place, What::ServerVariable(self.shown(name)))?;
            }
            rest = after;
        }
        let mut has_user = false;
        for (address, more) in [(&mut url, rest), (&mut shown, rest)] {
            address.push_str(more);
            // A path goes after it.
            if let Some(at) = address.find(['?', '#']) {
                address.truncate(at);
            }
            if address.starts_with("//") {
                address.insert_str(0, "https:");
            }
            // Here a request says who sends it, and never its address.
            if let Some(user) = user_of(address) {
                address.replace_range(user.start..=user.end, "");
                has_user = true;
            }
            if let Some((scheme, after)) = address.split_once("://") {
                let host = after.split('/').next().unwrap_or_default();
                if let Some(at) = host.rfind('@') {
                    let start = scheme.len() + 3;
                    address.replace_range(start..=start + at, "");
                    has_user = true;
                }
            }
            address.truncate(address.trim_end_matches('/').len());
        }
        shown = replaced(&shown, &in_address(&shown), "…");
        match url.split_once("://") {
            Some((scheme, _))
                if !scheme.eq_ignore_ascii_case("http")
                    && !scheme.eq_ignore_ascii_case("https") =>
            {
                self.leave_part(place, &shown)?;
                return Ok(None);
            }
            Some(_) => {}
            None => {
                let told = if has_user { &shown } else { written };
                self.leave_out(place, What::NoHost(self.shown(told)))?;
            }
        }
        if has_user {
            self.leave_out(place, What::UserOfServer(variable.to_owned()))?;
        }
        let host = shown
            .split_once("://")
            .map_or(shown.as_str(), |(_, after)| after);
        let host = if host.is_empty() { "/" } else { host };
        // It is a description too, where somebody writes who to log in as.
        let name = self.described(called(says), place)?;
        let name = named(name.as_deref().unwrap_or(host));
        let is_secret = url != shown || for_people(&url) != url;
        Ok(Some(Server {
            url,
            name,
            is_secret,
        }))
    }

    /// The variable of the server that `says`, an operation or a path, has of its own. `None`:
    /// in every environment, it goes to the same one as the rest.
    pub fn other_server(
        &mut self,
        says: [At<'a>; 2],
        place: &[String],
    ) -> Result<Option<String>, TooMuch> {
        // Those of the operation are instead of the ones of its path.
        let own = says
            .iter()
            .find(|says| says.list("servers").next().is_some());
        let mut found: Vec<Server> = Vec::new();
        for says in own
            .into_iter()
            .flat_map(|says| says.list("servers"))
            .take(MOST)
        {
            found.extend(self.server(says, "base_url_2", place)?);
        }
        let is_one = |all: &[Server], url: &str| all.iter().any(|one| one.url == url);
        // The address of the rest is another one in each environment: it goes to that only when
        // it says all of them. What is only of the tests would be sent to what is live.
        if found.is_empty() || self.servers.iter().all(|one| is_one(&found, &one.url)) {
            return Ok(None);
        }
        let is_it = |there: &[Server]| {
            let urls = there.iter().map(|one| &one.url);
            urls.eq(found.iter().map(|one| &one.url))
        };
        if let Some((_, there)) = self.others.iter().find(|(there, _)| is_it(there)) {
            return Ok(Some(there.clone()));
        }
        // Each request looks at all of them.
        if self.others.len() >= 1_000 {
            return Err(TooMuch);
        }
        let variable = self.names.new_one(BASE_URL);
        self.others.push((found, variable.clone()));
        Ok(Some(variable))
    }

    /// Once the rest is read: only then is it known what has to be asked for.
    pub fn environments(&mut self) -> Result<Vec<NewEnvironment>, TooMuch> {
        let all = std::mem::take(&mut self.servers);
        let asked = self.asked();
        let others = std::mem::take(&mut self.others);
        let mut made = Vec::new();
        for server in all {
            let mut variables = vec![address(BASE_URL, &server)];
            for (own, variable) in &others {
                // The one of this environment, when it is one of them.
                let same = own.iter().find(|one| one.url == server.url);
                if let Some(one) = same.or_else(|| own.first()) {
                    self.spend(one.url.len())?;
                    variables.push(address(variable, one));
                }
            }
            for one in &asked {
                self.spend(one.name.len())?;
                variables.push(NewVariable {
                    name: one.name.clone(),
                    worth: one.worth.clone(),
                });
            }
            made.push(NewEnvironment {
                name: server.name,
                variables,
            });
        }
        Ok(made)
    }
}

/// Where who sends is in `address`, before its `@`, as whoever sends to it reads it: with one bar,
/// with none or with no scheme too. A path has nobody.
fn user_of(address: &str) -> Option<Range<usize>> {
    if address.starts_with('/') {
        return None;
    }
    let mut kinds = [Kind::Address, Kind::Server].into_iter();
    kinds.find_map(|kind| user_read_in(address, kind))
}

/// What the document calls a server.
fn called(says: At<'_>) -> Option<&str> {
    let own = ["name", "description"].into_iter();
    let mut own = own.filter_map(|field| says.text(field).map(str::trim));
    own.find(|own| !own.is_empty())
}

/// The variable `name` with the address of `server`, unless there is a secret in it.
fn address(name: &str, server: &Server) -> NewVariable {
    let worth = if server.is_secret {
        Worth::Asked
    } else {
        Worth::Text(server.url.clone())
    };
    NewVariable {
        name: name.to_owned(),
        worth,
    }
}
