//! A request with what its folders give it, for the formats that have no folders, or whose
//! folders give less.

use std::collections::BTreeSet;

use super::{Clean, What};
use crate::collections::{
    Auth, Body, Collections, Content, Defaults, Folder, Origin, Request, RequestEntry,
    ResolveError, ResolvedOptions, ResolvedRequest, Row, around_variables, is_same_server,
    split_address, variable_names,
};
use crate::secrets::is_secret_name;

/// How many requests and folders there are in `folder`.
pub(super) fn count(folder: &Folder) -> (usize, usize) {
    let inside = folder.folders.iter().map(count);
    let start = (folder.requests.len(), folder.folders.len());
    inside.fold(start, |(requests, folders), (more, in_them)| {
        (requests + more, folders + in_them)
    })
}

fn texts_of_auth(auth: Option<&Auth>) -> Vec<&str> {
    match auth {
        Some(Auth::Basic { username, password }) => vec![username, password],
        Some(Auth::Bearer { token }) => vec![token],
        Some(Auth::ApiKey { value, .. }) => vec![value],
        Some(Auth::None) | None => Vec::new(),
    }
}

fn values(rows: &[Row]) -> impl Iterator<Item = &str> {
    rows.iter().filter_map(|row| row.value.as_deref())
}

/// Every text of a request where a variable is one.
fn texts_of(request: &Request) -> Vec<&str> {
    let mut texts = vec![request.url.as_str()];
    texts.extend(request.path.values().map(String::as_str));
    texts.extend(values(&request.query));
    texts.extend(values(&request.headers));
    texts.extend(texts_of_auth(request.auth.as_ref()));
    match &request.body {
        Some(Body::Json(content) | Body::Xml(content) | Body::Text(content)) => match content {
            Content::Text { text, variables } => texts.extend(variables.then_some(text.as_str())),
            Content::File { file } => texts.push(file),
        },
        Some(Body::Form { fields }) => texts.extend(values(fields)),
        Some(Body::Multipart { parts }) => {
            for part in parts {
                let all = [&part.value, &part.file, &part.content_type];
                texts.extend(all.into_iter().filter_map(Option::as_deref));
            }
        }
        Some(Body::File { file }) => texts.push(file),
        None => {}
    }
    texts
}

/// The variables that `folder` uses.
pub(super) fn used_in(folder: &Folder) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        folders.extend(&folder.folders);
        let mut texts = Vec::new();
        if let Defaults::Loaded { says, .. } = &folder.defaults {
            texts.extend(says.base_url.as_deref());
            texts.extend(values(&says.headers));
            texts.extend(texts_of_auth(says.auth.as_ref()));
        }
        let requests = folder
            .requests
            .iter()
            .filter_map(|one| one.content.as_ref().ok());
        texts.extend(requests.flat_map(texts_of));
        for text in texts {
            used.extend(variable_names(text).into_iter().map(str::to_owned));
        }
    }
    used
}

/// The variables that a `base_url` ends with: what they are worth may end with a `/`.
pub(super) fn servers_in(folder: &Folder) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        folders.extend(&folder.folders);
        if let Defaults::Loaded { says, .. } = &folder.defaults
            && let Some(base) = says.base_url.as_deref().filter(|base| base.ends_with("}}"))
        {
            found.extend(variable_names(base).last().map(|name| (*name).to_owned()));
        }
    }
    found
}

/// A request, and the names of what it is in and its own, from the collection in.
pub(super) struct Each {
    pub place: Vec<String>,
    pub id: String,
    pub says: Request,
}

/// Every request of `folder`, in the order of the tree.
pub(super) fn each(folder: &Folder) -> Vec<Each> {
    fn add(folder: &Folder, place: &mut Vec<String>, found: &mut Vec<Each>) {
        place.push(folder.name().to_owned());
        for inside in &folder.folders {
            add(inside, place, found);
        }
        for request in &folder.requests {
            if let Ok(says) = &request.content {
                let mut place = place.clone();
                place.push(request.name().to_owned());
                found.push(Each {
                    place,
                    id: request.id.clone(),
                    says: says.clone(),
                });
            }
        }
        place.pop();
    }
    let mut found = Vec::new();
    add(folder, &mut Vec::new(), &mut found);
    found
}

/// A request with all that is sent of its folders'.
pub(super) struct Whole {
    /// What its path goes after: the `base_url` of its folder, or the start of its own address.
    pub base: String,
    /// The rest of its address, with each `{name}`.
    pub path: String,
    /// The ones of its folders and its own, with those of its own that are turned off.
    pub headers: Vec<Row>,
    pub auth: Auth,
    pub options: ResolvedOptions,
}

/// The start of an address, and its path.
pub(super) fn start_and_path(address: &str) -> (&str, &str) {
    let path = split_address(address).map_or("", |(_, path)| path);
    address.split_at(address.len() - path.len())
}

/// Whether what a folder gives for `base` goes with a request to `address`. Neither has its
/// variables replaced: with one in the server, the two have to be written the same.
fn goes_there(address: &str, own_host: Option<&str>, base: Option<&str>) -> bool {
    let Some(base) = base else {
        return false;
    };
    let (start, _) = start_and_path(base);
    let is_its_host =
        own_host.is_none_or(|host| start.split_once("://").is_some_and(|(_, own)| own == host));
    let is_same = start_and_path(address).0 == start || is_same_server(address, Some(base));
    is_same && is_its_host
}

/// A name or a value of a query, where it is sent nearly as it is written.
pub(super) fn in_query(text: &str) -> String {
    around_variables(text, |text| {
        let mut now = String::with_capacity(text.len());
        for letter in text.chars() {
            if letter.is_ascii_control() || " %&#+=".contains(letter) {
                now.push_str(&format!("%{:02X}", u32::from(letter)));
            } else {
                now.push(letter);
            }
        }
        now
    })
}

/// `text` with `own`, a `{name}`, as `written`. A `{{name}}` stays.
pub(super) fn replace_name(text: &str, own: &str, written: &str) -> String {
    around_variables(text, |text| text.replace(own, written))
}

fn find_mut<'a>(folder: &'a mut Folder, id: &str) -> Option<&'a mut RequestEntry> {
    if let Some(at) = folder.requests.iter().position(|one| one.id == id) {
        return folder.requests.get_mut(at);
    }
    folder.folders.iter_mut().find_map(|one| find_mut(one, id))
}

/// `id` with what its folders give, though it could not be sent as it is: `wrong` says why.
fn resolved(collections: &Collections, id: &str, wrong: &mut Vec<What>) -> Option<ResolvedRequest> {
    let problem = match collections.resolve(id) {
        Ok(resolved) => return Some(resolved),
        Err(problem) => problem,
    };
    // Each is told once: with that changed, it is not wrong again.
    let mut now = collections.clone();
    let folder = now.collections.first_mut()?;
    let request = find_mut(folder, id)?.content.as_mut().ok()?;
    match problem {
        ResolveError::NoBaseUrl { .. } if request.url.starts_with('/') => {
            wrong.push(What::NoBaseUrl);
            request.url = format!("{{{{base_url}}}}{}", request.url);
        }
        ResolveError::TwoCredentials { .. } if request.auth != Some(Auth::None) => {
            wrong.push(What::SecondCredential);
            request.auth = Some(Auth::None);
        }
        ResolveError::NoBaseUrl { .. }
        | ResolveError::TwoCredentials { .. }
        | ResolveError::NoRequest { .. }
        | ResolveError::NoFolder { .. }
        | ResolveError::Request(_)
        | ResolveError::Folder(_) => return None,
    }
    resolved(&now, id, wrong)
}

/// The request `each` whole. What is said of it goes to `clean`. `None`: it has nothing that can
/// be told.
pub(super) fn whole(clean: &mut Clean, each: &Each) -> Option<Whole> {
    let mut wrong = Vec::new();
    let resolved = resolved(&clean.collection, &each.id, &mut wrong);
    let made = resolved.map(|resolved| {
        let url = resolved.request.url.clone();
        let (base, path) = match &resolved.base_url {
            Some(base) if url.starts_with('/') => {
                (base.value.trim_end_matches('/').to_owned(), url)
            }
            Some(_) | None => {
                let (start, path) = start_and_path(&url);
                (start.to_owned(), path.to_owned())
            }
        };
        let is_host = |row: &&Row| row.enabled && row.name.trim().eq_ignore_ascii_case("host");
        let own_host = resolved.request.headers.iter().find(is_host);
        let own_host = own_host.and_then(|row| row.value.as_deref());
        let address = format!("{base}{path}");
        let is_for = |origin: &Origin| match origin {
            Origin::Folder(folder) => goes_there(&address, own_host, folder.base_url.as_deref()),
            Origin::Request { .. } | Origin::Default => true,
        };
        let is_secret = |row: &Row| {
            let value = row.value.as_deref().unwrap_or_default();
            let mut names = variable_names(value).into_iter();
            is_secret_name(&row.name) || names.any(|name| clean.secrets.contains(name))
        };
        let mut headers = Vec::new();
        for header in &resolved.headers {
            match &header.origin {
                Origin::Folder(_) if is_secret(&header.value) && !is_for(&header.origin) => {
                    wrong.push(What::CredentialElsewhere);
                }
                Origin::Folder(_) => headers.push(header.value.clone()),
                Origin::Request { .. } | Origin::Default => {}
            }
        }
        headers.extend(resolved.request.headers.iter().cloned());
        let is_auth_elsewhere = resolved.auth.value != Auth::None && !is_for(&resolved.auth.origin);
        let auth = if is_auth_elsewhere {
            wrong.push(What::CredentialElsewhere);
            Auth::None
        } else {
            resolved.auth.value
        };
        Whole {
            base,
            path,
            headers,
            auth,
            options: resolved.options,
        }
    });
    for what in wrong {
        clean.leave_out(&each.place, what);
    }
    made
}

/// Tells what a request takes of its answer, which only this app does; and how it is sent, for a
/// format that says none of it.
pub(super) fn leave_out_options(clean: &mut Clean, and_how: bool) {
    let mut found = Vec::new();
    let mut tell = |place: &[String], options: &crate::collections::Options| {
        if options.timeout.is_some() || options.connect_timeout.is_some() {
            found.push((place.to_vec(), What::Timeouts));
        }
        if options.follow_redirects.is_some() {
            found.push((place.to_vec(), What::Redirects));
        }
    };
    let mut folders = vec![(Vec::new(), clean.folder())];
    while let Some((mut place, folder)) = folders.pop() {
        place.push(folder.name().to_owned());
        if let Defaults::Loaded { says, .. } = &folder.defaults {
            tell(&place, &says.options);
        }
        folders.extend(folder.folders.iter().rev().map(|one| (place.clone(), one)));
    }
    let requests = each(clean.folder());
    for one in &requests {
        tell(&one.place, &one.says.options);
    }
    if !and_how {
        found.clear();
    }
    for one in requests.iter().filter(|one| !one.says.capture.is_empty()) {
        found.push((one.place.clone(), What::Captures(one.says.capture.len())));
    }
    for (place, what) in found {
        clean.leave_out(&place, what);
    }
}
