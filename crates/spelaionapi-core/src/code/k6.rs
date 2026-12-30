//! A collection as a script for k6, which sends it as many times as the person says. Each request
//! passes all that a send does, and is written as it would go: what would not be sent is not in
//! the script, and is told. What is secret is read by k6 from its environment
//! (`secret_words`).

use std::collections::BTreeMap;

use spelaion_files::secret_reading::SecretSources;

use super::saved_secrets::Saved;
use super::secret_words::{Kind, SecretWords, known_in_all, used_as_secrets};
use super::text::{Quotes, quoted};
use super::wanted::{Sent, Stretch, Value, Wanted, is, stretches_with};
use crate::collections::{Auth, Folder, RequestEntry, ResolveError, TreeItem};
use crate::copied::Resolved;
use crate::environments::{
    NotSent, OpenEnvironment, RequestOf, SavedRequest, Unsent, WithWords, texts_in,
};
use crate::folders::{Folders, Placed};
use crate::made_up::{RANDOM_INT, RANDOM_STRING, has_label, in_javascript};
use crate::problem::FileProblem;
use crate::proxy::PersonsProxy;
use crate::send::{Draft, DraftProblem, Parts, boundary};
use crate::trust::{TrustedFolders, visible};

/// How much it sends: all of it, one request after another, so many times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runs {
    pub times: u32,
    /// Then it stops, wherever it is.
    pub seconds: u32,
}

/// One request of the script.
pub struct OfScript {
    /// `Orders / Search`: where it is, for whoever reads what k6 says of it.
    pub name: String,
    /// Or why it is not known what it sends.
    pub unsent: Result<Unsent, FileProblem>,
}

/// The requests of a folder, and what is saved around them.
pub struct OfFolder {
    pub requests: Vec<OfScript>,
    pub saved: Saved,
}

/// Why a request is not in the script.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotWritten {
    #[error("{0}")]
    DoesNotLoad(FileProblem),
    #[error("{0}")]
    NotSent(NotSent),
    /// It is not known how to take it out.
    #[error("{} may be a secret, and cannot be left to the environment", names.join(", "))]
    Secret { names: Vec<String> },
    /// The app makes it up in each send, and the script would always send the same one. With its
    /// `$`.
    #[error("each send makes up `{{{{{name}}}}}`, and the script cannot")]
    MadeUp { name: String },
    /// Also each time, with the moment in it: an old one is worth nothing.
    #[error("each send signs it for AWS, and k6 does not")]
    SignedForAws,
    #[error("each send makes its JWT, and the script cannot")]
    HasJwt,
}

impl From<NotSent> for NotWritten {
    fn from(problem: NotSent) -> Self {
        Self::NotSent(problem)
    }
}

impl From<DraftProblem> for NotWritten {
    fn from(problem: DraftProblem) -> Self {
        Self::NotSent(problem.into())
    }
}

/// Something of the environment that k6 does not send with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotInScript {
    /// Its network profile: k6 goes straight to the server.
    Tunnel,
    /// Its certificates, and whether the server is verified.
    Tls,
}

/// The script, without what was found to be secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// Empty when no request can be in it.
    pub text: String,
    /// How many requests each time sends.
    pub requests: usize,
    /// Who they go to, once each: `https://api.test`.
    pub servers: Vec<String>,
    /// What k6 reads from its environment, by its name there.
    pub asked: Vec<String>,
    /// The requests that are not in it.
    pub left_out: Vec<(String, NotWritten)>,
    pub not_in_it: Vec<NotInScript>,
}

/// The requests of the folder `id`, and of all that is in it, in the order of the tree. `None`:
/// it is not there.
pub fn requests_in(
    folders: &Folders,
    id: &str,
    environment: Option<&OpenEnvironment>,
    trusted: &TrustedFolders,
) -> Option<OfFolder> {
    let placed = Placed::read(id);
    let all = folders.load_requests();
    let collections = match &placed.folder {
        None => &all.own,
        Some(_) => {
            let team = folders.team(id)?;
            &all.teams.iter().find(|(one, _)| *one == team)?.1
        }
    };
    let folder = folder_in(&collections.collections, &placed.id)?;
    let mut found = Vec::new();
    walk(folder, "", &mut |name, folder, entry| {
        let in_all = Placed {
            folder: placed.folder.clone(),
            id: folder.id.clone(),
        };
        let given = match folders.given_in(&in_all.to_string()) {
            Ok(given) => Ok(given),
            Err(ResolveError::Folder(problem) | ResolveError::Request(problem)) => Err(problem),
            // It is not there any more.
            Err(
                ResolveError::NoRequest { .. }
                | ResolveError::NoFolder { .. }
                | ResolveError::NoBaseUrl { .. }
                | ResolveError::TwoCredentials { .. },
            ) => return,
        };
        let unsent = given.and_then(|given| {
            let says = entry.content.clone()?;
            Ok(Unsent {
                draft: Draft::of(&says),
                given: Some(given),
                environment: environment.cloned(),
                request: RequestOf::Saved(Box::new(SavedRequest {
                    id: entry.id.clone(),
                    says,
                })),
                trusted: Some(trusted.clone()),
                // It is for a send from here: k6 goes its own way.
                proxy: PersonsProxy::directly(),
            })
        });
        found.push(OfScript { name, unsent });
    });
    let environments = folders.load_environments();
    let teams = environments.teams.iter().map(|(_, one)| one);
    let environments = std::iter::once(&environments.own).chain(teams);
    Some(OfFolder {
        requests: found,
        saved: Saved::new(collections, environments),
    })
}

fn folder_in<'a>(folders: &'a [Folder], id: &str) -> Option<&'a Folder> {
    let folder = folders.iter().find(|folder| {
        let rest = id.strip_prefix(folder.id.as_str());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })?;
    if folder.id == id {
        Some(folder)
    } else {
        folder_in(&folder.folders, id)
    }
}

/// Each request below `folder` with its name from there, in the order of the tree.
fn walk(folder: &Folder, above: &str, each: &mut impl FnMut(String, &Folder, &RequestEntry)) {
    let folders = folder.folders.iter().map(|one| (one.id.as_str(), one));
    let folders: BTreeMap<&str, &Folder> = folders.collect();
    let requests = folder.requests.iter().map(|one| (one.id.as_str(), one));
    let requests: BTreeMap<&str, &RequestEntry> = requests.collect();
    for item in folder.in_order() {
        match item {
            TreeItem::Folder(id) => {
                if let Some(inner) = folders.get(id.as_str()) {
                    walk(inner, &format!("{above}{} / ", inner.name()), each);
                }
            }
            TreeItem::Request(id) => {
                if let Some(entry) = requests.get(id.as_str()) {
                    each(format!("{above}{}", entry.name()), folder, entry);
                }
            }
        }
    }
}

/// `requests` as a script that sends them in order, `runs` times. Their files are opened, to know
/// that they are there, and no secret is read.
pub fn copy_as_k6(folder: OfFolder, runs: Runs, sources: &SecretSources) -> Script {
    let OfFolder { requests, saved } = folder;
    let environment = requests
        .iter()
        .find_map(|one| one.unsent.as_ref().ok()?.environment.clone());
    let texts = environment.as_ref().map(|one| texts_in(one, sources));
    let all = requests.iter().filter_map(|one| one.unsent.as_ref().ok());
    // Of all of them, before any is written.
    let known = known_in_all(
        all.map(parts_of).collect(),
        &saved,
        &texts.unwrap_or_default(),
    );
    let mut words = SecretWords::new(known);
    let mut files = Files::default();
    let mut sends = String::new();
    let mut script = Script {
        text: String::new(),
        requests: 0,
        servers: Vec::new(),
        asked: Vec::new(),
        left_out: Vec::new(),
        not_in_it: environment.as_ref().map(not_in_it).unwrap_or_default(),
    };
    for OfScript { name, unsent } in requests {
        // One that is not in it asks for nothing.
        let mut own = words.clone();
        let written = unsent.map_err(NotWritten::DoesNotLoad).and_then(|unsent| {
            let making = Making::new(script.requests + 1);
            wanted(unsent, making, &mut own, sources)
        });
        match written {
            Err(why) => script.left_out.push((name, why)),
            Ok((to, wanted, making)) => {
                words = own;
                sends.push_str(&making.lines);
                sends.push_str(&send(&name, &wanted, &mut words, &mut files));
                script.requests += 1;
                if !script.servers.contains(&to) {
                    script.servers.push(to);
                }
            }
        }
    }
    if script.requests == 0 {
        return script;
    }
    script.asked = words.names();
    let environment = environment.as_ref().map(OpenEnvironment::name);
    let environment = environment.map(|name| words.known().out_of(name));
    script.text = whole(&script, environment.as_deref(), runs, &files, &sends);
    script
}

fn not_in_it(environment: &OpenEnvironment) -> Vec<NotInScript> {
    let tunnel = environment.says.tunnel.is_some();
    let tls = environment.says.tls.is_some();
    let all = [(tunnel, NotInScript::Tunnel), (tls, NotInScript::Tls)];
    let there = all.into_iter().filter(|(is_there, _)| *is_there);
    there.map(|(_, what)| what).collect()
}

/// What `unsent` has where something may be secret, with what its folders give if it is known.
fn parts_of(unsent: &Unsent) -> Parts {
    let draft = &unsent.draft;
    let (address, headers, auth) = match draft.whole(unsent.given.clone(), |_| false) {
        Ok(whole) => (whole.address(), whole.given.headers, whole.given.auth),
        Err(_) => (
            draft.address.clone(),
            draft.headers.clone(),
            draft.auth.clone().unwrap_or(Auth::None),
        ),
    };
    Parts {
        address,
        path: draft.path.clone(),
        headers,
        auth,
        body: draft.body.clone(),
    }
}

/// What one request of the script makes up each time that it is sent.
struct Making {
    /// Of all of them.
    number: usize,
    /// What goes before it is sent: when it is, and what is the same in all of it.
    lines: String,
    has_moment: bool,
    /// By what is written.
    labelled: BTreeMap<String, String>,
}

impl Making {
    fn new(number: usize) -> Self {
        Self {
            number,
            lines: String::new(),
            has_moment: false,
            labelled: BTreeMap::new(),
        }
    }

    /// A text in JavaScript that is what `written` is worth.
    fn one(&mut self, written: &str) -> Option<String> {
        if let Some(name) = self.labelled.get(written) {
            return Some(name.clone());
        }
        let now = format!("now{}", self.number);
        let made = in_javascript(written, &now)?;
        // The time is read once for each send.
        if !self.has_moment && made.contains(&now) {
            self.has_moment = true;
            self.lines
                .push_str(&format!("  const {now} = Date.now();\n"));
        }
        if !has_label(written) {
            return Some(made);
        }
        let name = format!("made{}_{}", self.number, self.labelled.len() + 1);
        self.lines.push_str(&format!("  const {name} = {made};\n"));
        self.labelled.insert(written.to_owned(), name.clone());
        Some(name)
    }
}

/// What `unsent` sends and who to, with a word in the place of each secret.
fn wanted(
    unsent: Unsent,
    mut making: Making,
    words: &mut SecretWords,
    sources: &SecretSources,
) -> Result<(String, Wanted, Making), NotWritten> {
    // Before anything is signed with a word that is no key.
    match parts_of(&unsent).auth {
        Auth::Aws { .. } => return Err(NotWritten::SignedForAws),
        Auth::Jwt { .. } => return Err(NotWritten::HasJwt),
        Auth::None | Auth::Basic { .. } | Auth::Bearer { .. } | Auth::ApiKey { .. } => {}
    }
    let WithWords {
        to,
        draft,
        given,
        values,
        made_up,
    } = unsent.with_words(|name| words.variable(name), sources)?;
    let mut variables = BTreeMap::new();
    for name in made_up {
        let Some(made) = making.one(&name) else {
            return Err(NotWritten::MadeUp { name });
        };
        variables.insert(name, words.made_up(made));
    }
    let whole = draft.whole(given, |value| values.has_secret_in(value))?;
    let mut parts = Parts {
        address: whole.address(),
        path: draft.path.clone(),
        headers: whole.given.headers,
        auth: whole.given.auth,
        body: draft.body.clone(),
    };
    parts.made_up(|name| {
        let variable = variables.get(name).cloned();
        variable.unwrap_or_else(|| format!("{{{{{name}}}}}"))
    });
    words.take_out(&mut parts);
    let used = used_as_secrets(&parts, |name| values.told(name), &words.known().variables)?;
    let used: BTreeMap<String, String> = used
        .into_iter()
        .map(|name| (name.clone(), words.variable(&name)))
        .collect();
    if let Some(body) = &mut parts.body {
        words.put_in(body);
    }
    let own = |name: &str| words.worth(name).or_else(|| used.get(name).cloned());
    let filled = parts.filled(|name| own(name).or_else(|| values.get(name)))?;
    // As whoever reads an address leaves it: k6 would send it as it is written.
    let address = url::Url::parse(&filled.address).map_or(filled.address, |mut address| {
        address.set_fragment(None);
        address.into()
    });
    // Its server is told: there is no secret in it.
    if !address
        .strip_prefix(&to)
        .is_some_and(|rest| rest.starts_with('/'))
    {
        let names = used.into_keys().collect();
        return Err(NotWritten::Secret { names });
    }
    let names = words.known().in_server(&to);
    if !names.is_empty() {
        return Err(NotWritten::Secret { names });
    }
    let resolved = Resolved {
        address,
        user: filled.user,
        headers: filled.headers,
        body: filled.body,
        beside: whole.given.beside,
        hidden: Vec::new(),
    };
    Ok((to, Wanted::new(&draft.method, &resolved)?, making))
}

/// The files that the script opens, once each: k6 only opens them before it starts.
#[derive(Default)]
struct Files {
    /// Each path, as JavaScript writes it.
    paths: Vec<String>,
}

impl Files {
    /// What `path` is called in the script.
    fn name(&mut self, path: String) -> String {
        let at = self.paths.iter().position(|own| *own == path);
        let at = at.unwrap_or_else(|| {
            self.paths.push(path);
            self.paths.len() - 1
        });
        format!("file{}", at + 1)
    }
}

fn send(name: &str, wanted: &Wanted, words: &mut SecretWords, files: &mut Files) -> String {
    let mut text = |text: &str| words.in_javascript(text, Kind::Text);
    let mut headers = String::new();
    for (name, value) in wanted.joined_headers() {
        let written = text(&name);
        // One that is not only a text, or that would say what the object is made from.
        let is_plain = written == quoted(&name, Quotes::JavaScript) && name != "__proto__";
        let name = if is_plain {
            written
        } else {
            format!("[{written}]")
        };
        headers.push_str(&format!("      {name}: {},\n", text(&value)));
    }
    if let Some(credentials) = wanted.credentials() {
        headers.push_str(&format!(
            "      \"Authorization\": \"Basic \" + b64encode({}),\n",
            text(&credentials)
        ));
    }
    let body = match &wanted.body {
        Sent::Nothing => "null".to_owned(),
        Sent::Text(body) => lines(body, words, kind_of(wanted)),
        Sent::File(path) => files.name(words.in_javascript(path, Kind::Text)),
        Sent::Parts(pieces) => {
            let boundary = boundary();
            headers.push_str(&format!(
                "      \"Content-Type\": \"multipart/form-data; boundary={boundary}\",\n"
            ));
            let has_files = pieces
                .iter()
                .any(|piece| matches!(piece.what, Value::File { .. }));
            let all: Vec<String> = stretches_with(pieces, &boundary)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(one) => lines(&one, words, Kind::Text),
                    Stretch::File(path) => files.name(words.in_javascript(&path, Kind::Text)),
                    Stretch::Boundary => quoted(&boundary, Quotes::JavaScript),
                })
                .collect();
            if has_files {
                format!("bytes({})", all.join(", "))
            } else {
                all.join(" + ")
            }
        }
    };
    let mut options = String::new();
    if !headers.is_empty() {
        options.push_str(&format!("    headers: {{\n{headers}    }},\n"));
    }
    // Without it, k6 would tell each request by its address, with its secrets.
    let name = visible(&words.known().out_of(name), false);
    options.push_str(&format!(
        "    tags: {{ name: {} }},\n",
        quoted(&name, Quotes::JavaScript)
    ));
    format!(
        "  http.request({}, {}, {body}, {{\n{options}  }});\n",
        quoted(&wanted.method, Quotes::JavaScript),
        words.in_javascript(&wanted.address, Kind::Address)
    )
}

/// What the body of `wanted` is, by what it is said to be.
fn kind_of(wanted: &Wanted) -> Kind {
    let mut headers = wanted.headers.iter();
    let said = headers.find(|(name, _)| is(name, "content-type"));
    let said = said
        .map(|(_, value)| value.to_lowercase())
        .unwrap_or_default();
    if said.contains("json") {
        Kind::Json
    } else if said.contains("x-www-form-urlencoded") {
        Kind::Form
    } else {
        Kind::Text
    }
}

/// `text` in its lines, so that a body can be read.
fn lines(text: &str, words: &mut SecretWords, kind: Kind) -> String {
    if !text.contains('\n') || words.has_one_of_lines(text) {
        return words.in_javascript(text, kind);
    }
    let all: Vec<&str> = text.split('\n').collect();
    let one = |line: &&str| format!("    {},\n", words.in_javascript(line, kind));
    let all: String = all.iter().map(one).collect();
    format!("[\n{all}  ].join(\"\\n\")")
}

const GIVEN: &str = r#"
// What was found to be secret is not here: k6 reads it from its environment, or from
// `k6 run -e NAME=value`.
function given(name) {
  if (!__ENV[name]) {
    throw new Error(`${name} has no value`);
  }
  return __ENV[name];
}
"#;

const BYTES: &str = r"
// Texts and files, one after another.
function bytes(...pieces) {
  const all = pieces.map((piece) => {
    return new Uint8Array(typeof piece === 'string' ? b64decode(b64encode(piece)) : piece);
  });
  const whole = new Uint8Array(all.reduce((size, piece) => size + piece.length, 0));
  let at = 0;
  for (const piece of all) {
    whole.set(piece, at);
    at += piece.length;
  }
  return whole.buffer;
}
";

fn whole(
    script: &Script,
    environment: Option<&str>,
    Runs { times, seconds }: Runs,
    files: &Files,
    sends: &str,
) -> String {
    let mut code = "import http from \"k6/http\";\n".to_owned();
    let has_bytes = sends.contains("bytes(");
    if has_bytes {
        code.push_str("import { b64decode, b64encode } from \"k6/encoding\";\n");
    } else if sends.contains("b64encode(") {
        code.push_str("import { b64encode } from \"k6/encoding\";\n");
    }
    code.push('\n');
    if let Some(name) = environment {
        code.push_str(&format!("// Environment: {}\n", visible(name, false)));
    }
    let servers = script.servers.iter().map(|to| visible(to, false));
    let servers: Vec<String> = servers.collect();
    code.push_str(&format!("// It sends to: {}\n", servers.join(", ")));
    code.push_str(&format!(
        "export const options = {{\n  vus: 1,\n  iterations: {times},\n  \
         // It stops then, wherever it is.\n  duration: \"{seconds}s\",\n  \
         // Where an answer points to is not followed.\n  maxRedirects: 0,\n}};\n"
    ));
    if !script.asked.is_empty() {
        code.push_str(GIVEN);
        for name in &script.asked {
            code.push_str(&format!("const {name} = given(\"{name}\");\n"));
        }
    }
    if !files.paths.is_empty() {
        code.push('\n');
    }
    for (at, path) in files.paths.iter().enumerate() {
        code.push_str(&format!("const file{} = open({path}, \"b\");\n", at + 1));
    }
    if has_bytes {
        code.push_str(BYTES);
    }
    for (call, function) in [("randomInt(", RANDOM_INT), ("randomString(", RANDOM_STRING)] {
        if sends.contains(call) {
            code.push_str(function);
        }
    }
    code.push_str(&format!("\nexport default function () {{\n{sends}}}\n"));
    code
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use std::path::Path;

    use super::*;
    use crate::collections::{ApiKeyPlace, Auth, Body, Content, Part, Row};
    use crate::environments::EnvironmentsFolder;
    use crate::real_folder::real_folder;

    const RUNS: Runs = Runs {
        times: 5,
        seconds: 60,
    };

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
    }

    fn of_draft(draft: Draft) -> OfScript {
        OfScript {
            name: "One".into(),
            unsent: Ok(Unsent {
                draft,
                given: None,
                environment: None,
                request: RequestOf::New,
                trusted: None,
                proxy: PersonsProxy::directly(),
            }),
        }
    }

    fn alone(requests: Vec<OfScript>) -> OfFolder {
        OfFolder {
            requests,
            saved: Saved::default(),
        }
    }

    /// What it writes of all of `id`, of the person's folder `personal`.
    fn script(personal: &Path, id: &str, environment: Option<&str>) -> Script {
        let folders = Folders::new(personal);
        let environment = environment.map(|id| folders.open_environment(id).unwrap());
        let trusted = TrustedFolders::new(personal);
        let requests = requests_in(&folders, id, environment.as_ref(), &trusted).unwrap();
        copy_as_k6(requests, RUNS, &SecretSources::system())
    }

    const SHOP: &[(&str, &str)] = &[
        (
            "apis/shop/_folder.toml",
            "schema_version = 1\nname = \"Shop\"\nbase_url = \"{{base}}\"\n\
             headers = [{ name = \"X-Team\", value = \"shop\" }]\n\
             [auth]\ntype = \"bearer\"\ntoken = \"{{token}}\"\n",
        ),
        (
            "apis/shop/orders/new.toml",
            "schema_version = 1\nname = \"New\"\nmethod = \"POST\"\nurl = \"/orders/{id}\"\n\
             query = [{ name = \"q\", value = \"{{text}}\" }]\npath = { id = \"a/b\" }\n\
             [body]\ntype = \"json\"\ntext = \"{\\n  \\\"password\\\": \\\"hunter2\\\"\\n}\"\n",
        ),
        (
            "apis/shop/photo.toml",
            "schema_version = 1\nmethod = \"PUT\"\nurl = \"/photo\"\n\
             [body]\ntype = \"file\"\nfile = \"photo.png\"\n",
        ),
        ("apis/shop/photo.png", "png"),
        (
            "environments/live.toml",
            "schema_version = 1\nname = \"Live\"\nenv = \"prod\"\n[variables]\n\
             base = \"https://shop.test/v1/\"\ntext = \"a b&c\"\ntoken = { secret = \"prompt\" }\n",
        ),
    ];

    #[test]
    fn a_collection_is_written_with_its_folders_and_without_its_secrets() {
        let personal = tempfile::tempdir().unwrap();
        write(personal.path(), SHOP);
        let script = script(personal.path(), "shop", Some("live"));
        assert_eq!(script.left_out, []);
        assert_eq!(script.requests, 2);
        assert_eq!(script.servers, ["https://shop.test"]);
        assert_eq!(script.asked, ["API_TOKEN", "API_PASSWORD"]);
        let path = quoted(
            &personal
                .path()
                .join("apis")
                .join("shop")
                .join("photo.png")
                .display()
                .to_string(),
            Quotes::JavaScript,
        );
        let expected = r#"import http from "k6/http";

// Environment: Live
// It sends to: https://shop.test
export const options = {
  vus: 1,
  iterations: 5,
  // It stops then, wherever it is.
  duration: "60s",
  // Where an answer points to is not followed.
  maxRedirects: 0,
};

// What was found to be secret is not here: k6 reads it from its environment, or from
// `k6 run -e NAME=value`.
function given(name) {
  if (!__ENV[name]) {
    throw new Error(`${name} has no value`);
  }
  return __ENV[name];
}
const API_TOKEN = given("API_TOKEN");
const API_PASSWORD = given("API_PASSWORD");

const file1 = open(PATH, "b");

export default function () {
  http.request("POST", "https://shop.test/v1/orders/a%2Fb?q=a%20b%26c", [
    "{",
    '  "password": "' + JSON.stringify(API_PASSWORD).slice(1, -1) + '"',
    "}",
  ].join("\n"), {
    headers: {
      "Content-Type": "application/json",
      "X-Team": "shop",
      "Authorization": "Bearer " + API_TOKEN,
    },
    tags: { name: "orders / New" },
  });
  http.request("PUT", "https://shop.test/v1/photo", file1, {
    headers: {
      "X-Team": "shop",
      "Authorization": "Bearer " + API_TOKEN,
    },
    tags: { name: "photo" },
  });
}
"#;
        assert_eq!(script.text, expected.replace("PATH", &path));
        let only = super::tests::script(personal.path(), "shop/orders", Some("live"));
        assert_eq!(only.requests, 1);
        assert!(only.text.contains("name: \"New\""), "{}", only.text);
    }

    /// The script would send an old signature each time. Its keys are a secret in the others, also
    /// with a name that does not say it.
    #[test]
    fn what_each_send_signs_is_left_out_and_its_keys_are_in_no_other() {
        let keys = [
            "AKIDOFTHETEST",
            "wJalrXUtnFEMI/bPxRfiCY",
            "FwoGZXIvYXdzEBYa",
        ];
        let signed = |[access, secret, session]: [&str; 3]| {
            format!(
                "[auth]\ntype = \"aws\"\naccess_key = \"{access}\"\nsecret_key = \"{secret}\"\n\
                 session_token = \"{session}\"\nregion = \"eu-west-1\"\nservice = \"s3\"\n"
            )
        };
        let request = |more: &str| {
            format!("schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.test/x\"\n{more}")
        };
        let body = |[one, two, three]: [&str; 3]| {
            request(&format!(
                "[body]\ntype = \"text\"\ntext = \"it was {one} {two} {three}\"\n"
            ))
        };
        let of_files = |files: &[(&str, &str)], environment| {
            let personal = tempfile::tempdir().unwrap();
            write(personal.path(), files);
            script(personal.path(), "a", environment)
        };
        let left_out = [("signed".to_owned(), NotWritten::SignedForAws)];
        let environment = format!(
            "schema_version = 1\nname = \"E\"\n[variables]\none = \"{}\"\ntwo = \"{}\"\n\
             three = \"{}\"\n",
            keys[0], keys[1], keys[2]
        );
        let names = ["{{one}}", "{{two}}", "{{three}}"];
        let of_an_environment = of_files(
            &[
                ("apis/a/signed.toml", &request(&signed(names))),
                ("apis/a/used.toml", &body(names)),
                ("apis/a/written.toml", &body(keys)),
                ("environments/e.toml", &environment),
            ],
            Some("e"),
        );
        assert_eq!(of_an_environment.left_out, left_out);
        assert_eq!(of_an_environment.requests, 2);
        let asked = ["API_ONE", "API_THREE", "API_TWO"];
        assert_eq!(of_an_environment.asked, asked);
        for key in keys {
            let text = &of_an_environment.text;
            assert!(!text.contains(key), "{key}: {text}");
        }

        let of_the_folder = of_files(
            &[
                (
                    "apis/a/_folder.toml",
                    &format!("schema_version = 1\n{}", signed(names)),
                ),
                ("apis/a/signed.toml", &request("")),
                ("environments/e.toml", &environment),
            ],
            Some("e"),
        );
        assert_eq!(of_the_folder.left_out, left_out);
        assert_eq!(of_the_folder.text, "");

        let token = |key: &str, more: &str| {
            request(&format!(
                "[auth]\ntype = \"jwt\"\nalgorithm = \"HS256\"\nkey = \"{key}\"\nclaims = '{{}}'\n{more}"
            ))
        };
        // A variable that is the file of a key somewhere is a secret here too.
        let of_the_other =
            "schema_version = 1\n[variables]\ntwo = { secret_file = \"C:/two.pem\" }\n";
        let of_a_token = of_files(
            &[
                ("apis/a/signed.toml", &token("{{one}}", "")),
                ("apis/a/used.toml", &body(["{{one}}", "{{two}}", "-"])),
                ("apis/a/written.toml", &body([keys[0], keys[1], "-"])),
                ("environments/e.toml", &environment),
                ("environments/other.toml", of_the_other),
            ],
            Some("e"),
        );
        let left_out = [("signed".to_owned(), NotWritten::HasJwt)];
        assert_eq!(of_a_token.left_out, left_out);
        assert_eq!(of_a_token.requests, 2);
        for key in &keys[..2] {
            assert!(!of_a_token.text.contains(key), "{}", of_a_token.text);
        }
        // It only signs: a request that would send it is not in it, and its file is not looked for.
        let of_a_file = of_files(
            &[
                ("apis/a/signed.toml", &token("{{two}}", "")),
                ("apis/a/used.toml", &body(["{{two}}", "-", "-"])),
                ("environments/e.toml", of_the_other),
            ],
            Some("e"),
        );
        assert_eq!(of_a_file.left_out[0], left_out[0]);
        let refused = of_a_file.left_out[1].1.to_string();
        assert!(refused.contains("can only sign"), "{refused}");
        assert_eq!((of_a_file.left_out.len(), &*of_a_file.text), (2, ""));

        // One that does not load, as no key is written: what can be nothing else.
        let keys = ["AKIAIOSFODNN7EXAMPLE", "hunter2xyz", "hunter3xyz"];
        let of_a_wrong_one = of_files(
            &[
                ("apis/a/signed.toml", &request(&signed(keys))),
                ("apis/a/written.toml", &body(keys)),
            ],
            None,
        );
        assert_eq!(of_a_wrong_one.requests, 1);
        for key in keys {
            let text = &of_a_wrong_one.text;
            assert!(!text.contains(key), "{key}: {text}");
        }
    }

    /// Folders and requests are in one sequence, as people see them.
    #[test]
    fn requests_are_sent_in_the_order_that_somebody_chose() {
        let personal = tempfile::tempdir().unwrap();
        let request = |name: &str, order: &str| {
            format!(
                "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.test/{name}\"\n{order}"
            )
        };
        let files = [
            ("apis/a/z.toml", request("first", "order = 1")),
            (
                "apis/a/in/_folder.toml",
                "schema_version = 1\norder = 2".into(),
            ),
            ("apis/a/in/b.toml", request("second", "")),
            ("apis/a/a.toml", request("third", "order = 3")),
            ("apis/a/other/c.toml", request("fourth", "")),
            ("apis/a/b.toml", request("fifth", "")),
        ];
        write(
            personal.path(),
            &files.each_ref().map(|(file, says)| (*file, says.as_str())),
        );
        let text = script(personal.path(), "a", None).text;
        let names = ["first", "second", "third", "fourth", "fifth"];
        let places = names.map(|name| text.find(&format!("a.test/{name}")).unwrap());
        assert!(places.is_sorted(), "{text}");
    }

    fn header(name: &str, value: &str) -> Draft {
        Draft {
            method: "GET".into(),
            address: "https://a.test/x".into(),
            headers: vec![Row::new(name, value)],
            ..Draft::default()
        }
    }

    fn of(drafts: Vec<Draft>) -> Script {
        let requests = drafts.into_iter().map(of_draft).collect();
        copy_as_k6(alone(requests), RUNS, &SecretSources::system())
    }

    /// One written in the script would be the same in all that it sends.
    #[test]
    fn what_is_made_up_is_made_up_each_time() {
        let text =
            "{\n \"id\": \"{{$guid.a}}\", \"n\": {{$randomInt:1:6}},\n \"at\": \"{{$date:+2d}}\"}";
        let post = Draft {
            method: "POST".into(),
            address: "https://a.test/{{$guid.a}}/{id}?at={{$isoTimestamp}}&token={{$date:+2d}}"
                .into(),
            path: [("id".to_owned(), "a/{{$randomString:3}}".to_owned())].into(),
            headers: vec![Row::new("X-Id", "a {{$guid}} {{$guid.a}}")],
            auth: Some(Auth::Basic {
                username: "ana".into(),
                password: "{{$guid.b}}".into(),
            }),
            body: Some(Body::Json(Content::Text {
                text: text.into(),
                variables: true,
            })),
            ..Draft::default()
        };
        let form = Draft {
            headers: vec![],
            body: Some(Body::Form {
                fields: vec![Row::new("at", "{{$isoTimestamp}} {{$guid.a}}")],
            }),
            ..header("a", "")
        };
        // As it is written: it has no variables.
        let as_it_is = Draft {
            body: Some(Body::Text(Content::Text {
                text: "{{$guid}}".into(),
                variables: false,
            })),
            ..form.clone()
        };
        let script = of(vec![post, form, as_it_is]);
        assert_eq!(script.left_out, []);
        assert_eq!(script.asked, Vec::<String>::new());
        let (_, sends) = script.text.split_once("export default ").unwrap();
        let expected = r#"function () {
  const now1 = Date.now();
  const made1_1 = crypto.randomUUID();
  const made1_2 = crypto.randomUUID();
  http.request("POST", "https://a.test/" + encodeURIComponent(made1_1) + "/a%2F" + encodeURIComponent(randomString(3)) + "?at=" + encodeURIComponent(new Date(now1).toISOString()) + "&token=" + encodeURIComponent(new Date(now1 + 172800000).toISOString().slice(0, 10)), [
    "{",
    ' "id": "' + made1_1 + '", "n": ' + randomInt(1, 6) + ",",
    ' "at": "' + new Date(now1 + 172800000).toISOString().slice(0, 10) + '"}',
  ].join("\n"), {
    headers: {
      "Content-Type": "application/json",
      "X-Id": "a " + crypto.randomUUID() + " " + made1_1,
      "Authorization": "Basic " + b64encode("ana:" + made1_2),
    },
    tags: { name: "One" },
  });
  const made2_1 = crypto.randomUUID();
  const now2 = Date.now();
  http.request("GET", "https://a.test/x", "at=" + encodeURIComponent(new Date(now2).toISOString()).replace(/%20/g, "+").replace(/[!'()~]/g, escape) + "+" + encodeURIComponent(made2_1).replace(/%20/g, "+").replace(/[!'()~]/g, escape), {
    headers: {
      "Content-Type": "application/x-www-form-urlencoded",
    },
    tags: { name: "One" },
  });
  http.request("GET", "https://a.test/x", "{{$guid}}", {
    headers: {
      "Content-Type": "text/plain; charset=utf-8",
    },
    tags: { name: "One" },
  });
}
"#;
        assert_eq!(sends, expected, "{sends}");
        assert!(script.text.contains(RANDOM_INT) && script.text.contains(RANDOM_STRING));
    }

    #[test]
    fn what_the_script_cannot_make_up_is_left_out_and_told() {
        for (value, name) in [
            ("a {{$randomEmail}}", "$randomEmail"),
            ("{{$guid}} {{$randomCity.sent}}", "$randomCity.sent"),
            (
                "{{$randomInt:0:9007199254740992}}",
                "$randomInt:0:9007199254740992",
            ),
        ] {
            let script = of(vec![header("X-A", value)]);
            let expected = NotWritten::MadeUp { name: name.into() };
            assert_eq!(script.left_out, [("One".to_owned(), expected)], "{value}");
            assert_eq!(script.text, "");
        }
        // What no send makes up is told as a send does, and one that is turned off is not sent.
        let left_out = of(vec![header("X-A", "{{$randomCity}} {{$nothing}}")]).left_out;
        assert!(
            matches!(&left_out[..], [(_, NotWritten::NotSent(_))]),
            "{left_out:?}"
        );
        let mut off = header("X-A", "{{$randomCity}}");
        off.headers[0].enabled = false;
        assert_eq!(of(vec![off]).left_out, []);
    }

    /// Whether the script can make it up or not, and in what is only saved too.
    #[test]
    fn a_secret_beside_what_is_made_up_is_taken_out_of_the_others() {
        let personal = tempfile::tempdir().unwrap();
        for made_up in ["$guid", "$randomCity", "$nothing"] {
            let request = |name: &str, value: &str| {
                format!(
                    "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.test/x\"\n\
                     headers = [{{ name = \"{name}\", value = \"{value}\" }}]\n"
                )
            };
            let secret = request("X-Api-Key", &format!("{{{{plain}}}} {{{{{made_up}}}}}"));
            let environment = "schema_version = 1\n[variables]\nplain = \"hunter2xyz\"\n";
            write(
                personal.path(),
                &[
                    ("apis/a/b.toml", &secret),
                    ("apis/a/c.toml", &request("X-Other", "a-{{plain}}")),
                    ("apis/a/d.toml", &request("X-Written", "a-hunter2xyz")),
                    ("environments/live.toml", environment),
                ],
            );
            let script = script(personal.path(), "a", Some("live"));
            assert!(script.requests >= 2, "{made_up}: {:?}", script.left_out);
            assert!(
                !script.text.contains("hunter2xyz"),
                "{made_up}: {}",
                script.text
            );
        }
    }

    #[test]
    fn what_a_send_refuses_is_left_out_and_told() {
        let personal = tempfile::tempdir().unwrap();
        write(personal.path(), SHOP);
        write(
            personal.path(),
            &[
                (
                    "apis/shop/a.toml",
                    "schema_version = 1\nmethod = \"GET\"\nurl = \"/{{nothing}}\"\n",
                ),
                (
                    "apis/shop/b.toml",
                    "schema_version = 1\nmethod = \"GET\"\nurl = \"https://other.test/\"\n",
                ),
                ("apis/shop/c.toml", "schema_version = 1\n"),
                (
                    "apis/shop/d.toml",
                    "schema_version = 1\nmethod = \"PUT\"\nurl = \"/d\"\n\
                     [body]\ntype = \"file\"\nfile = \"gone.png\"\n",
                ),
                (
                    "environments/kept.toml",
                    "schema_version = 1\nhosts = [\"else.test\"]\n[variables]\n\
                     base = \"https://shop.test\"\ntext = \"\"\ntoken = { secret = \"prompt\" }\n",
                ),
            ],
        );
        let script = script(personal.path(), "shop", Some("live"));
        let left_out: Vec<(&str, String)> = script
            .left_out
            .iter()
            .map(|(name, why)| (name.as_str(), why.to_string()))
            .collect();
        let names: Vec<&str> = left_out.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["a", "b", "c", "d"], "{left_out:?}");
        assert!(left_out[0].1.contains("`nothing` has no value"));
        assert!(left_out[1].1.contains("another server"), "{left_out:?}");
        assert!(matches!(script.left_out[2].1, NotWritten::DoesNotLoad(_)));
        assert!(left_out[3].1.contains("gone.png"), "{left_out:?}");
        assert_eq!(script.requests, 2);
        assert!(!script.text.contains("other.test"));
        // The environment says where its secrets go.
        let kept = super::tests::script(personal.path(), "shop", Some("kept"));
        assert_eq!((kept.requests, kept.text.as_str()), (0, ""));
        let elsewhere = |(_, why): &&(String, NotWritten)| {
            matches!(why, NotWritten::NotSent(NotSent::SecretElsewhere { .. }))
        };
        assert_eq!(kept.left_out.iter().filter(elsewhere).count(), 2);
        // Without one, nothing says which server it is.
        let none = super::tests::script(personal.path(), "shop", None);
        assert_eq!(none.requests, 0);
        assert_eq!(none.asked, [""; 0]);
    }

    #[test]
    fn nothing_of_a_team_is_written_before_it_is_trusted() {
        let (personal, repository) = (tempfile::tempdir().unwrap(), real_folder());
        write(&repository.path().join(".spelaion"), &SHOP[..4]);
        write(personal.path(), &SHOP[4..]);
        let folders = Folders::new(personal.path());
        let team = folders.open(repository.path()).unwrap();
        let live = folders.open_environment("live").unwrap();
        let trusted = TrustedFolders::new(personal.path());
        let id = team.id_of("shop");
        let requests = requests_in(&folders, &id, Some(&live), &trusted).unwrap();
        assert_eq!(requests.requests.len(), 2);
        let script = copy_as_k6(requests, RUNS, &SecretSources::system());
        assert_eq!(script.text, "");
        for (name, why) in &script.left_out {
            let is_it = matches!(why, NotWritten::NotSent(NotSent::NotTrusted(_)));
            assert!(is_it, "{name}: {why}");
        }
    }

    /// Links a folder: on Windows with a junction, which needs no permission.
    fn link_folder(link: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).unwrap();
        #[cfg(windows)]
        {
            let mut made = std::process::Command::new("cmd");
            let made = made.args(["/C", "mklink", "/J"]);
            let made = made.args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")));
            assert!(made.output().unwrap().status.success());
        }
    }

    /// A pull can put a link in a team's folder. All is still there, as it was trusted: whatever
    /// goes through the link finds it.
    #[test]
    fn nothing_that_is_behind_a_link_of_a_team_is_written() {
        let (personal, all) = (tempfile::tempdir().unwrap(), real_folder());
        let repository = all.path().join("repo");
        let team = repository.join(".spelaion");
        write(&team, &SHOP[..2]);
        let photo = SHOP[2].1.replace("photo.png", "inside/photo.png");
        write(&team, &[("apis/shop/photo.toml", &photo)]);
        write(&team, &[("apis/shop/inside/photo.png", "png")]);
        write(personal.path(), &SHOP[4..]);
        let folders = Folders::new(personal.path());
        let id = folders.open(&repository).unwrap().id_of("shop");
        let live = folders.open_environment("live").unwrap();
        let trusted = TrustedFolders::new(personal.path());
        trusted.trust(&trusted.review(&team).unwrap()).unwrap();
        let written = || {
            let found = requests_in(&folders, &id, Some(&live), &trusted)?;
            Some(copy_as_k6(found, RUNS, &SecretSources::system()).requests)
        };
        assert_eq!(written(), Some(2));
        let away = all.path().join("away");
        for (linked, expected) in [
            (team.join("apis/shop/inside"), Some(1)),
            (team.join("apis/shop"), None),
            (team.join("apis"), None),
            (team.clone(), None),
            (repository.clone(), None),
        ] {
            std::fs::rename(&linked, &away).unwrap();
            link_folder(&linked, &away);
            assert_eq!(written(), expected, "{}", linked.display());
            #[cfg(unix)]
            std::fs::remove_file(&linked).unwrap();
            #[cfg(windows)]
            std::fs::remove_dir(&linked).unwrap();
            std::fs::rename(&away, &linked).unwrap();
        }
        assert_eq!(written(), Some(2));
    }

    /// What a variable gives to the server of an address, with who sends in it.
    #[test]
    fn who_sends_to_the_server_of_a_variable_is_not_in_it() {
        let personal = tempfile::tempdir().unwrap();
        let environment = "schema_version = 1\n[variables]\nhost = \"ana:hunter2@a.test\"\n";
        let request = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.test/x\"\n\
                       headers = [{ name = \"X-A\", value = \"{{host}}\" }]\n";
        write(
            personal.path(),
            &[
                ("environments/e.toml", environment),
                ("apis/one/a.toml", request),
            ],
        );
        let script = script(personal.path(), "one", Some("e"));
        assert_eq!(script.requests, 1, "{:?}", script.left_out);
        assert!(!format!("{script:?}").contains("hunter"), "{}", script.text);
        assert_eq!(script.asked, ["API_HOST"]);
    }

    #[test]
    fn no_secret_is_in_it_wherever_it_was_written() {
        let part = |name: &str, value: &str| Part {
            name: name.into(),
            value: Some(value.into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        };
        let text = |text: &str, variables| Content::Text {
            text: text.into(),
            variables,
        };
        let key = |place| Auth::ApiKey {
            name: "X-Team".into(),
            value: "hunter2".into(),
            place,
        };
        let auths = [
            Auth::Basic {
                username: "ana".into(),
                password: "hunter2".into(),
            },
            Auth::Basic {
                username: "hunter2".into(),
                password: String::new(),
            },
            Auth::Bearer {
                token: "hunter2".into(),
            },
            // As if the word before it was one.
            Auth::Bearer {
                token: "basic".into(),
            },
            key(ApiKeyPlace::Header),
            key(ApiKeyPlace::Query),
        ];
        let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
        let around = r#"{"in": "{\"password\": \"hunter2\"}", "pin": 1234567}"#;
        let bodies = [
            Body::Json(text(r#"{"password": "hunter2", "user": "ana"}"#, true)),
            Body::Json(text(r#"{"password": "hunter2", "x": "{{y}}"}"#, false)),
            Body::Json(text(around, false)),
            Body::Text(text("password=hunter2\nx", false)),
            Body::Xml(text("<a><password>hunter2</password></a>", false)),
            Body::Form {
                fields: vec![
                    Row::new("password", "hunter2"),
                    Row::new("json", r#"{"token": "hunter2"}"#),
                    Row::new(token, "1"),
                ],
            },
            Body::Multipart {
                parts: vec![part("password", "hunter2"), part("x", token)],
            },
        ];
        for auth in &auths {
            for body in &bodies {
                let draft = Draft {
                    method: "POST".into(),
                    address: format!(
                        "https://a.test/{{secret}}/{token}?token=hunter2&page=2&{token}=1&u=https://b?sig=hunter2"
                    ),
                    path: [("secret".to_owned(), "hunter2".to_owned())].into(),
                    headers: vec![
                        Row::new("X-Api-Key", "hunter2"),
                        Row::new("Cookie", "a=hunter2; b=hunter3"),
                        Row::new("Referer", "https://c.test/?token=hunter2"),
                        Row::new("X-Note", token),
                    ],
                    body: Some(body.clone()),
                    auth: Some(auth.clone()),
                    ..Draft::default()
                };
                let mut one = of_draft(draft);
                one.name = format!("Pay {token}\n; evil()");
                let script = copy_as_k6(alone(vec![one]), RUNS, &SecretSources::system());
                assert_eq!(script.left_out, [], "{auth:?}");
                let encoded = ["aHVudGVyMg", "YW5hOmh1bnRlcjI", "aHVudGVyMjo"];
                for secret in ["hunter", "ghp_", "1234567", "k6x"].iter().chain(&encoded) {
                    assert!(!script.text.contains(secret), "{}", script.text);
                }
                assert!(script.text.contains("page=2"), "{}", script.text);
            }
        }
    }

    /// Nothing says that `plain` is a secret, but for where it goes.
    #[test]
    fn a_text_of_the_environment_that_is_used_as_a_secret_is_not_in_it() {
        let personal = tempfile::tempdir().unwrap();
        let request = |more: &str| {
            format!("schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.test/x\"\n{more}")
        };
        let environment = "schema_version = 1\n[variables]\nplain = \"hunter2\"\nend = \"0123456789abcdefghijABCDEFGHIJ012345\"\n\
             user = \"ana\"\npage = \"twelve\"\nbase = \"https://me:hunter2@a.test\"\n";
        write(personal.path(), &[("environments/e.toml", environment)]);
        for more in [
            "headers = [{ name = \"X-Api-Key\", value = \"{{plain}}\" }]\n",
            "headers = [{ name = \"Authorization\", value = \"Bearer {{plain}}\" }]\n",
            "headers = [{ name = \"Cookie\", value = \"a={{plain}}; b={{page}}\" }]\n",
            "headers = [{ name = \"X-A\", value = \"ghp_{{end}}\" }]\n",
            "headers = [{ name = \"Referer\", value = \"https://b.test/?token={{plain}}\" }]\n",
            "query = [{ name = \"api_key\", value = \"{{plain}}\" }]\n",
            "[auth]\ntype = \"basic\"\nusername = \"{{user}}\"\npassword = \"{{plain}}\"\n",
            "[auth]\ntype = \"bearer\"\ntoken = \"{{plain}}\"\n",
            "[auth]\ntype = \"api_key\"\nname = \"X-A\"\nvalue = \"{{plain}}\"\nin = \"query\"\n",
            "[body]\ntype = \"json\"\ntext = '{\"password\": \"{{plain}}\", \"page\": \"{{page}}\"}'\n",
            "[body]\ntype = \"text\"\ntext = 'password={{plain}}'\n",
            "[body]\ntype = \"form\"\nfields = [{ name = \"password\", value = \"{{plain}}\" }]\n",
        ] {
            write(personal.path(), &[("apis/one/a.toml", &request(more))]);
            let script = script(personal.path(), "one", Some("e"));
            assert_eq!(script.left_out, [], "{more}");
            for secret in [
                "hunter",
                "0123456789",
                "marked",
                "k6x",
                "aHVudGVyMg",
                "YW5hO",
            ] {
                assert!(!script.text.contains(secret), "{more}{}", script.text);
            }
            assert!(!script.asked.is_empty(), "{more}");
            let is_form = more.contains("fields");
            let as_form = "\"password=\" + encodeURIComponent(API_PLAIN).replace(/%20/g, \"+\")";
            assert_eq!(script.text.contains(as_form), is_form, "{}", script.text);
            assert!(!more.contains("\"page\"") || script.text.contains("twelve"));
        }
        // Not in who it is sent to either.
        let in_server = request("").replace("https://a.test", "{{base}}");
        write(personal.path(), &[("apis/one/a.toml", &in_server)]);
        let script = script(personal.path(), "one", Some("e"));
        assert_eq!((script.requests, &*script.text), (0, ""));
        assert!(!format!("{script:?}").contains("hunter"));
    }

    /// Where it is not known to be secret, in the request before or after the one that says so.
    #[test]
    fn what_one_request_uses_as_a_secret_is_in_none() {
        let request = |more: &str| {
            format!("schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.test/x\"\n{more}")
        };
        let key = "headers = [{ name = \"X-Api-Key\", value = \"{{client}}\" }]\n";
        let environment = "schema_version = 1\n[variables]\nclient = \"hunter2xyz\"\n\
             other = \"hunter2xyz\"\npage = \"twelve\"\nend = \"0123456789abcdefghijABCDEFGHIJ012345\"\n";
        for (says, is_written) in [
            (request(key), true),
            // It cannot be sent, for something else that it has.
            (
                request(&format!(
                    "{key}query = [{{ name = \"a\", value = \"{{{{gone}}}}\" }}]\n"
                )),
                false,
            ),
            (
                request(&format!(
                    "{key}[body]\ntype = \"text\"\ntext = \"{{{{ a\"\n"
                )),
                false,
            ),
            (request(key).replace("https://a.test", ""), false),
            // What it makes with the rest of a text.
            (
                request(
                    "headers = [{ name = \"X-A\", value = \"{{client}}\" }, { name = \"X-B\", value = \"ghp_{{end}}\" }]\n\
                 [auth]\ntype = \"bearer\"\ntoken = \"{{other}}\"\n",
                ),
                true,
            ),
        ] {
            for (one, other) in [("a", "b"), ("b", "a")] {
                let personal = tempfile::tempdir().unwrap();
                let shown = request(
                    "query = [{ name = \"client\", value = \"{{client}}\" }, { name = \"o\", value = \"{{other}}\" },\
                     { name = \"e\", value = \"{{end}}\" }, { name = \"page\", value = \"{{page}}\" }]\n",
                );
                write(
                    personal.path(),
                    &[
                        ("environments/e.toml", environment),
                        (&format!("apis/one/{one}.toml"), &says),
                        (&format!("apis/one/{other}.toml"), &shown),
                    ],
                );
                let script = script(personal.path(), "one", Some("e"));
                assert_eq!(
                    script.requests,
                    1 + usize::from(is_written),
                    "{says}{script:?}"
                );
                assert!(!script.text.contains("hunter"), "{says}{}", script.text);
                assert!(
                    script
                        .text
                        .contains("client=\" + encodeURIComponent(API_CLIENT)")
                );
                // The others are still easy to read, and none is asked for if it is not used.
                assert!(script.text.contains("page=twelve"), "{}", script.text);
                let is_asked = script.asked.contains(&"API_END".to_owned());
                assert_eq!(is_asked, says.contains("ghp_"), "{:?}", script.asked);
            }
        }
        // One that uses none asks for none.
        let personal = tempfile::tempdir().unwrap();
        write(
            personal.path(),
            &[
                ("environments/e.toml", environment),
                ("apis/one/a.toml", &request("")),
                (
                    "apis/one/b.toml",
                    &request(key).replace("https://a.test/x", "nowhere"),
                ),
            ],
        );
        let script = script(personal.path(), "one", Some("e"));
        assert_eq!((script.requests, script.asked), (1, Vec::new()));
    }

    /// The script of a request that has `secret` where it is known to be one, and of `shown`, in
    /// each order and with the environment `variables`. What nobody may read in it is not there.
    fn beside_a_secret(secret: &str, shown: &str, variables: &str, never: &[&str]) -> Script {
        let environment = format!("schema_version = 1\n[variables]\n{variables}");
        let whole = |more: &str| {
            let start = "schema_version = 1\nmethod = \"POST\"\n";
            let address = if more.starts_with("url") {
                ""
            } else {
                "url = \"https://a.test/x\"\n"
            };
            format!("{start}{address}{more}")
        };
        let mut last = None;
        for (one, other) in [("b", "a"), ("a", "b")] {
            let personal = tempfile::tempdir().unwrap();
            write(
                personal.path(),
                &[
                    ("environments/e.toml", &environment),
                    (&format!("apis/one/{one}.toml"), &whole(secret)),
                    (&format!("apis/one/{other}.toml"), &whole(shown)),
                ],
            );
            let script = script(personal.path(), "one", Some("e"));
            for never in never {
                let text = &script.text;
                assert!(!text.contains(never), "{secret}{variables}{shown}{text}");
            }
            last = Some(script);
        }
        last.unwrap()
    }

    const KEY: &str = "headers = [{ name = \"X-Api-Key\", value = \"hunter2xyz\" }]\n";

    /// A variable of another request is worth the same.
    #[test]
    fn a_secret_that_is_written_in_one_request_is_not_told_by_a_variable_of_another() {
        for (shown, variables) in [
            ("{{client}}", "client = \"hunter2xyz\""),
            // As a piece of it.
            ("{{client}}", "client = \"id hunter2xyz, 3\""),
            ("a{{client}}b", "client = \"unter2xy\""),
        ] {
            let shown = shown.replace("a{{client}}b", "h{{client}}z");
            let shown = format!(
                "query = [{{ name = \"client\", value = \"{shown}\" }}]\n\
                 [body]\ntype = \"text\"\ntext = \"is {shown}\"\n"
            );
            let script = beside_a_secret(KEY, &shown, variables, &["hunter", "unter2"]);
            assert_eq!(script.requests, 2, "{script:?}");
            assert!(
                script.text.contains("encodeURIComponent(API_"),
                "{}",
                script.text
            );
        }
    }

    /// Nor is it told where it is written again, whatever is said that it is there.
    #[test]
    fn a_secret_that_is_written_in_one_request_is_not_in_another() {
        for (shown, written) in [
            (
                "query = [{ name = \"client\", value = \"hunter2xyz\" }, { name = \"page\", value = \"2\" }]\n",
                "encodeURIComponent(API_X_API_KEY) + \"&page=2\"",
            ),
            (
                "url = \"https://a.test/hunter2xyz/x\"\n",
                "/\" + encodeURIComponent(API_X_API_KEY) + \"/x\"",
            ),
            (
                "url = \"https://a.test/{a}\"\npath = { a = \"hunter2xyz\" }\n",
                "a.test/\" + encodeURIComponent(API_X_API_KEY)",
            ),
            (
                "headers = [{ name = \"X-Note\", value = \"of hunter2xyz\" }]\n",
                "\"of \" + API_X_API_KEY",
            ),
            (
                "[auth]\ntype = \"basic\"\nusername = \"hunter2xyz\"\npassword = \"{{other}}\"\n",
                "b64encode(API_X_API_KEY + \":\"",
            ),
            (
                "[body]\ntype = \"json\"\ntext = '{\"note\": \"hunter2xyz\"}'\n",
                "JSON.stringify(API_X_API_KEY)",
            ),
            (
                "[body]\ntype = \"form\"\nfields = [{ name = \"note\", value = \"hunter2xyz\" }]\n",
                "encodeURIComponent(API_X_API_KEY).replace",
            ),
            (
                "[body]\ntype = \"multipart\"\nparts = [{ name = \"note\", value = \"hunter2xyz\" }]\n",
                "API_X_API_KEY + \"",
            ),
            ("name = \"Of hunter2xyz\"\n", "name: \"Of …\""),
        ] {
            let shown = shown.to_owned();
            let script =
                beside_a_secret(KEY, &shown, "other = \"pass\"", &["hunter", "aHVudGVyMnh5"]);
            assert_eq!(script.requests, 2, "{shown}{script:?}");
            assert!(script.text.contains(written), "{shown}{}", script.text);
            let others = script.asked.iter().filter(|name| *name != "API_X_API_KEY");
            assert!(
                others.count() <= usize::from(shown.contains("{{other}}")),
                "{:?}",
                script.asked
            );
        }
        // In base64 it is another text, which is asked for too.
        let encoded = "headers = [{ name = \"X-Note\", value = \"aHVudGVyMnh5eg==\" }]\n";
        let script = beside_a_secret(KEY, encoded, "", &["aHVu"]);
        assert_eq!(script.asked, ["API_X_API_KEY", "API_X_API_KEY_2"]);
        // And in hexadecimal.
        let encoded =
            "headers = [{ name = \"X-Note\", value = \"68:75:6E:74:65:72:32:78:79:7A\" }]\n";
        let script = beside_a_secret(KEY, encoded, "", &["68:75"]);
        assert_eq!(script.asked, ["API_X_API_KEY", "API_X_API_KEY_2"]);
        // One that is in the name of the server cannot be left to anything.
        let server = "url = \"https://hunter2xyz.test/\"\n";
        let script = beside_a_secret(KEY, server, "", &["hunter"]);
        assert_eq!((script.requests, script.left_out.len()), (1, 1));
        assert!(!format!("{script:?}").contains("hunter"));
        // A short word of it can be there by chance.
        let short = KEY.replace("hunter2xyz", "test");
        let script = beside_a_secret(&short, "", "", &[]);
        assert_eq!(script.requests, 2);
        assert!(
            script.text.contains("\"https://a.test/x\""),
            "{}",
            script.text
        );
    }

    /// What says that it is one is what it is called in the environment, and nobody uses it.
    #[test]
    fn what_the_environment_has_as_a_secret_is_not_in_a_request_that_has_it_written() {
        let shown = "query = [{ name = \"client\", value = \"hunter2xyz\" }, { name = \"of\", value = \"{{of}}\" }]\n";
        let variables = "password = \"hunter2xyz\"\nof = \"hunter2xyz\"";
        let script = beside_a_secret("", shown, variables, &["hunter"]);
        assert_eq!(script.asked, ["API_OF", "API_PASSWORD"], "{}", script.text);
    }

    /// `hunter!2"x&` is written in another way in each place.
    #[test]
    fn a_secret_is_known_however_it_is_written() {
        let ways = [
            "headers = [{ name = \"X-Api-Key\", value = 'hunter!2\"x&' }]\n",
            "query = [{ name = \"api_key\", value = 'hunter!2\"x&' }]\n",
            "[body]\ntype = \"json\"\ntext = '{\"password\": \"hunter!2\\\"x&\"}'\n",
            "[body]\ntype = \"json\"\ntext = '{\"password\": \"hunter\\u00212\\\"x\\u0026\"}'\n",
            "[body]\ntype = \"form\"\nfields = [{ name = \"password\", value = 'hunter!2\"x&' }]\n",
            // `ana:hunter!2"x&`, as somebody writes it by hand.
            "headers = [{ name = \"Authorization\", value = \"Basic YW5hOmh1bnRlciEyIngm\" }]\n",
            "headers = [{ name = \"X-Api-Key\", value = 'hunter%212%22x%26' }]\n",
        ];
        let places = [
            "url = 'https://a.test/hunter%212%22x%26/x'\n",
            "url = 'https://a.test/hunter!2%22x&/x'\n",
            "query = [{ name = \"client\", value = 'hunter!2\"x&' }]\n",
            "query = [{ name = \"client\", value = \"{{client}}\" }]\n",
            "headers = [{ name = \"X-Note\", value = 'of hunter!2\"x&' }]\n",
            "[body]\ntype = \"json\"\ntext = '{\"note\": \"hunter!2\\\"x&\"}'\n",
            "[body]\ntype = \"json\"\ntext = '{\"note\": \"hunter\\u00212\\\"x\\u0026\"}'\n",
            "[body]\ntype = \"form\"\nfields = [{ name = \"note\", value = 'hunter!2\"x&' }]\n",
            "[body]\ntype = \"xml\"\ntext = '<a>hunter!2&quot;x&amp;</a>'\n",
        ];
        for way in ways {
            for place in places {
                let variables = "client = 'hunter!2\"x&'";
                let script = beside_a_secret(way, place, variables, &["hunter", "YW5hOmh1"]);
                assert_eq!(script.requests, 2, "{way}{place}{script:?}");
            }
        }
        // One of several lines, as a private key is.
        let key = "headers = [{ name = \"X-Api-Key\", value = \"{{key}}\" }]\n";
        let shown = "[body]\ntype = \"text\"\ntext = \"of\\nfirst line\\nsecond line\\nend\"\n";
        let variables = "key = \"first line\\nsecond line\"";
        let key_in_body = key.replace(
            "headers = [{ name = \"X-Api-Key\", value = \"{{key}}\" }]",
            "[auth]\ntype = \"basic\"\nusername = \"ana\"\npassword = \"{{key}}\"",
        );
        let script = beside_a_secret(&key_in_body, shown, variables, &["first", "second"]);
        assert_eq!(script.requests, 2, "{script:?}");
        assert!(
            script.text.contains("\"of\\n\" + API_KEY + \"\\nend\""),
            "{}",
            script.text
        );
    }

    /// As it is written in what is shown: in an address, in a header, in a body and by a variable.
    const SHOWN: [&str; 4] = [
        "query = [{ name = \"client\", value = \"hunter2xyz\" }]\n",
        "query = [{ name = \"client\", value = \"{{client}}\" }]\n",
        "headers = [{ name = \"X-Note\", value = \"of hunter2xyz\" }]\n",
        "[body]\ntype = \"json\"\ntext = '{\"note\": \"hunter2xyz\"}'\n",
    ];

    #[test]
    fn a_secret_that_is_a_part_of_another_text_is_known_alone() {
        let nothing = "";
        for (secret, variables) in [
            (nothing, "auth_header = \"Bearer hunter2xyz\""),
            (nothing, "auth_header = \"id hunter2xyz, 3\""),
            (nothing, "db_url = \"https://ana:hunter2xyz@b.test/\""),
            (
                nothing,
                "hook = \"https://b.test/?token=hunter2xyz&page=2\"",
            ),
            (nothing, "session_cookie = \"a=hunter2xyz; theme=dark\""),
            (
                "headers = [{ name = \"X-Api-Key\", value = \"ana:hunter2xyz\" }]\n",
                "",
            ),
            (
                "headers = [{ name = \"Cookie\", value = \"a=b:hunter2xyz\" }]\n",
                "",
            ),
        ] {
            for shown in SHOWN {
                let variables = format!("client = \"hunter2xyz\"\n{variables}\n");
                let script = beside_a_secret(secret, shown, &variables, &["hunter"]);
                assert_eq!(script.requests, 2, "{secret}{variables}{script:?}");
                // What is beside it is still easy to read.
                let page = "query = [{ name = \"t\", value = \"dark page\" }]\n";
                let script = beside_a_secret(secret, page, &variables, &["hunter"]);
                assert!(script.text.contains("t=dark%20page"), "{}", script.text);
            }
        }
    }

    #[test]
    fn a_secret_that_is_written_in_another_way_is_known_as_it_is() {
        let json = "[body]\ntype = \"json\"\ntext = '{\"password\": \"aHVudGVyMnh5eg==\"}'\n";
        for shown in SHOWN {
            let script = beside_a_secret(json, shown, "client = \"hunter2xyz\"", &["hunter"]);
            assert_eq!(script.requests, 2, "{script:?}");
        }
        let xml = |text: &str| {
            format!("[body]\ntype = \"xml\"\ntext = '<a><password>{text}</password></a>'\n")
        };
        for written in [
            "hunter2x&amp;y7z",
            "hunter2x&#38;y7z",
            "<![CDATA[hunter2x&y7z]]>",
            "aHVudGVyMngmeTd6",
        ] {
            for shown in [
                "query = [{ name = \"client\", value = \"hunter2x&y7z\" }]\n",
                "headers = [{ name = \"X-Note\", value = \"of hunter2x&y7z\" }]\n",
                "[body]\ntype = \"json\"\ntext = '{\"note\": \"hunter2x&y7z\"}'\n",
                "[body]\ntype = \"xml\"\ntext = '<note>hunter2x&amp;y7z</note>'\n",
            ] {
                let script = beside_a_secret(&xml(written), shown, "", &["hunter", "y7z"]);
                assert_eq!(script.requests, 2, "{written}{shown}{script:?}");
            }
        }
    }

    /// Nobody sends what says that it is a secret.
    #[test]
    fn a_secret_that_is_only_saved_is_known_too() {
        let request = |more: &str| {
            format!("schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.test/x\"\n{more}")
        };
        let of_folder = |more: &str| format!("schema_version = 1\n{more}");
        let none = "[auth]\ntype = \"none\"\n";
        for (file, says) in [
            (
                "apis/one/z.toml",
                request(
                    "headers = [{ name = \"X-Api-Key\", value = \"hunter2xyz\", enabled = false }]\n",
                ),
            ),
            (
                "apis/one/z.toml",
                request(
                    "query = [{ name = \"token\", value = \"hunter2xyz\", enabled = false }]\n",
                ),
            ),
            (
                "apis/one/z.toml",
                request(
                    "headers = [{ name = \"X-Api-Key\", value = \"{{client}}\", enabled = false }]\n",
                ),
            ),
            (
                "apis/one/z.toml",
                request(
                    "[body]\ntype = \"form\"\nfields = [{ name = \"password\", value = \"hunter2xyz\", enabled = false }]\n",
                ),
            ),
            (
                "apis/one/z.toml",
                request(
                    "[body]\ntype = \"multipart\"\nparts = [{ name = \"password\", value = \"hunter2xyz\", enabled = false }]\n",
                ),
            ),
            (
                "apis/one/z.toml",
                request("description = \"Ask Ana.\\npassword: hunter2xyz\"\n"),
            ),
            (
                "apis/one/z.toml",
                request(
                    "headers = [{ name = \"X-A\", value = \"1\", description = \"password: hunter2xyz\" }]\n",
                ),
            ),
            (
                "apis/one/_folder.toml",
                of_folder("[auth]\ntype = \"bearer\"\ntoken = \"{{client}}\"\n"),
            ),
            (
                "apis/one/_folder.toml",
                of_folder("description = \"password: hunter2xyz\"\n"),
            ),
            // In another collection.
            ("apis/two/z.toml", request(KEY)),
            // In another environment.
            (
                "environments/other.toml",
                of_folder("[variables]\npassword = \"hunter2xyz\"\n"),
            ),
            (
                "environments/other.toml",
                of_folder("description = \"password: hunter2xyz\"\n"),
            ),
        ] {
            for shown in SHOWN {
                let personal = tempfile::tempdir().unwrap();
                let shown = format!("{shown}{none}");
                write(
                    personal.path(),
                    &[
                        (
                            "environments/e.toml",
                            "schema_version = 1\n[variables]\nclient = \"hunter2xyz\"\n",
                        ),
                        ("apis/one/a.toml", &request(&shown)),
                        (file, &says),
                    ],
                );
                let script = script(personal.path(), "one", Some("e"));
                assert_eq!(script.left_out, [], "{says}");
                assert!(!script.text.contains("hunter"), "{says}{}", script.text);
            }
        }
        // In one that does not load: the app takes no password that is written so.
        for (file, says) in [
            (
                "apis/one/z.toml",
                request("[auth]\ntype = \"bearer\"\ntoken = \"hunter2xyz\"\n"),
            ),
            (
                "apis/one/z.toml",
                request("").replace("a.test", "ana:hunter2xyz@a.test"),
            ),
            (
                "apis/one/z.toml",
                request("[auth]\ntype = \"api_key\"\nname = \"X-A\"\nvalue = \"hunter2xyz\"\n"),
            ),
            ("apis/one/z.toml", "password = \"hunter2xyz\"\n[".to_owned()),
            (
                "environments/other.toml",
                "nothing = 1\n[variables]\npassword = \"hunter2xyz\"\n".to_owned(),
            ),
        ] {
            let personal = tempfile::tempdir().unwrap();
            write(
                personal.path(),
                &[
                    ("environments/e.toml", "schema_version = 1\n"),
                    ("apis/one/a.toml", &request(SHOWN[0])),
                    (file, &says),
                ],
            );
            let script = script(personal.path(), "one", Some("e"));
            assert_eq!(script.requests, 1, "{says}{script:?}");
            assert!(!script.text.contains("hunter"), "{says}{}", script.text);
        }
        // One that is a secret in another environment is not told in this one.
        let personal = tempfile::tempdir().unwrap();
        let other = of_folder("[variables]\nclient = { secret = \"prompt\" }\n");
        write(
            personal.path(),
            &[
                (
                    "environments/e.toml",
                    "schema_version = 1\n[variables]\nclient = \"hunter2xyz\"\n",
                ),
                ("environments/other.toml", &other),
                ("apis/one/a.toml", &request(SHOWN[1])),
            ],
        );
        let script = script(personal.path(), "one", Some("e"));
        assert_eq!(script.asked, ["API_CLIENT"], "{}", script.text);
        // One that is worth nothing here is not asked for: k6 would not start without it.
        let empty = "schema_version = 1\n[variables]\nclient = \"\"\nnone = \"\"\n";
        let shown = SHOWN[1].replace("}]", "}, { name = \"n\", value = \"{{none}}\" }]");
        write(
            personal.path(),
            &[
                ("environments/e.toml", empty),
                ("apis/one/a.toml", &request(&shown)),
            ],
        );
        let script = super::tests::script(personal.path(), "one", Some("e"));
        assert_eq!(script.requests, 1, "{script:?}");
        assert_eq!(script.asked, [""; 0], "{}", script.text);
    }

    /// What a person writes of a collection beside the name of a secret, and is none.
    #[test]
    fn what_is_only_said_beside_the_name_of_a_secret_changes_nothing() {
        let request = |more: &str| {
            format!(
                "schema_version = 1\nmethod = \"POST\"\nurl = \"{{{{base_url}}}}/oauth2/token\"\n{more}"
            )
        };
        let shown = "query = [{ name = \"sort\", value = \"user_id\" }, { name = \"for\", value = \"3600\" }]\n\
             headers = [{ name = \"X-Api-Key\", value = \"{{key}}\" }, { name = \"X-Until\", value = \"2026-12-31\" }]\n\
             [body]\ntype = \"json\"\ntext = '{\"user_id\": 1, \"sort\": \"address_line_1\", \"by\": \"sha256_base64_v2\", \"kind\": \"OAuth2ClientCredentials\", \"at\": \"$.data[0].user_id\", \"in\": \"v1/users/2/oauth2\", \"for\": \"86400s\", \"until\": \"2026-12-31T23:59:59Z\", \"or\": \"20261231T235959Z\", \"see\": \"https://a.test/oauth2/token\", \"set\": \"$API_KEY_2\"}'\n";
        let environment = "schema_version = 1\n[variables]\nbase_url = \"https://a.test\"\nkey = \"hunter2xyz\"\n";
        let with = |file: &str, says: &str| {
            let personal = tempfile::tempdir().unwrap();
            let files = [
                ("environments/e.toml", environment),
                ("apis/one/a.toml", &request(shown)),
                (file, says),
            ];
            write(personal.path(), &files);
            script(personal.path(), "one", Some("e"))
        };
        let expected = with("apis/two/z.toml", &request(""));
        assert_eq!(
            (expected.requests, &*expected.asked),
            (1, &["API_KEY".to_owned()][..])
        );
        for said in [
            "Token: /oauth2/token",
            "Token: {{base_url}}/oauth2/token",
            "Token: {{base_url}}",
            "Auth: X-Api-Key",
            "Primary key: user_id",
            "Primary key: address_line_1",
            "Token: valid for 3600 seconds",
            "Token: 3600",
            "Token: 86400s",
            "Token: sha256_base64_v2",
            "Auth: OAuth2ClientCredentials",
            "Key: $.data[0].user_id",
            "Key: $API_KEY_2",
            "Token: v1/users/2/oauth2",
            "Token: https://a.test/oauth2/token",
            "Password: valid until 2026-12-31",
            "Token: valid until 2026-12-31T23:59:59Z",
            "Token: until=2026-12-31T23:59:59.123+01:00",
            "Token: valid until 20261231T235959Z",
        ] {
            let described = format!("description = \"{said}\"\n");
            let of_folder = format!("schema_version = 1\n{described}");
            let row = format!(
                "headers = [{{ name = \"X-A\", value = \"1\", description = \"{said}\" }}]\n"
            );
            for (file, says) in [
                ("apis/two/z.toml", request(&described)),
                ("apis/two/z.toml", request(&row)),
                ("apis/two/z.toml", request(&format!("name = \"{said}\"\n"))),
                ("apis/two/_folder.toml", of_folder.clone()),
                ("environments/other.toml", of_folder),
                // They do not load.
                (
                    "apis/two/z.toml",
                    request(&format!("nothing = 1\n{described}")),
                ),
                ("apis/two/z.toml", request(&format!("{described}["))),
            ] {
                let script = with(file, &says);
                assert_eq!(script.text, expected.text, "{file} {says}");
                assert_eq!(script.asked, expected.asked, "{file} {says}");
            }
        }
    }

    /// In a list, `key` is the name of a field: `{"key": "status", "value": "open"}`.
    #[test]
    fn what_is_only_called_a_key_in_a_body_is_looked_for_nowhere_else() {
        let request = |more: &str| {
            format!("schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.test/x\"\n{more}")
        };
        let environment = |more: &str| {
            format!(
                "schema_version = 1\n[variables]\nfield = \"status\"\nadmin = \"hunter2xyz\"\n{more}"
            )
        };
        let shown = request(
            "query = [{ name = \"status\", value = \"open\" }, { name = \"by\", value = \"{{field}}\" }]\n\
             [body]\ntype = \"json\"\ntext = '{\"sort\": \"status\", \"by\": \"{{field}}\"}'\n",
        );
        let with = |file: &str, says: &str, more: &str| {
            let personal = tempfile::tempdir().unwrap();
            let files = [
                ("environments/e.toml", &*environment(more)),
                ("apis/one/m.toml", &shown),
                (file, says),
            ];
            write(personal.path(), &files);
            let script = script(personal.path(), "one", Some("e"));
            assert_eq!(script.left_out, [], "{says}");
            script.text
        };
        let sent = |text: &str| {
            let mut all = text.split("  http.request(");
            let own = all.find(|one| one.contains("tags: { name: \"m\" }"));
            own.expect(text).split("});").next().unwrap().to_owned()
        };
        let expected = sent(&with("apis/two/z.toml", &request(""), ""));
        assert!(expected.contains("x?status=open&by=status"), "{expected}");
        let json = |text: &str| format!("[body]\ntype = \"json\"\ntext = '{text}'\n");
        let form = |name: &str, value: &str| {
            format!(
                "[body]\ntype = \"form\"\nfields = [{{ name = \"{name}\", value = \"{value}\" }}]\n"
            )
        };
        for says in [
            json("{\"key\": \"status\", \"value\": \"open\"}"),
            json("[{\"Key\": \"status\"}, {\"key\": \"by\"}]"),
            json("{\"key\": \"{{field}}\", \"password\": \"{{admin}}\"}"),
            json("{\"sort_key\": \"status\", \"primaryKey\": \"status\"}"),
            json("{\"api_key\": \"status\", \"private_key\": \"{{field}}\"}"),
            json("{\"partition-key\": \"{{field}}\", \"cache_key\": \"status\"}"),
            form("key", "status"),
            form("key", "{{field}}"),
            "[body]\ntype = \"multipart\"\nparts = [{ name = \"key\", value = \"status\" }]\n"
                .to_owned(),
            "[body]\ntype = \"xml\"\ntext = '<a><key>status</key></a>'\n".to_owned(),
            "[body]\ntype = \"text\"\ntext = 'key=status&a=1'\n".to_owned(),
            "query = [{ name = \"sort_key\", value = \"status\" }]\n".to_owned(),
        ] {
            // Before it, after it and in another collection.
            for file in ["apis/one/a.toml", "apis/one/z.toml", "apis/two/z.toml"] {
                let text = with(file, &request(&says), "");
                assert_eq!(sent(&text), expected, "{file} {says}");
            }
        }
        let text = with("apis/two/z.toml", &request(""), "sort_key = \"status\"\n");
        assert_eq!(sent(&text), expected);

        // It is still known when it can be nothing else, and where a key is a key.
        let query = |name: &str, value: &str| {
            format!("query = [{{ name = \"{name}\", value = \"{value}\" }}]\n")
        };
        for (says, never) in [
            (json("{\"key\": \"hunter2xyz\"}"), "hunter2xyz"),
            (json("{\"key\": \"{{admin}}\"}"), "hunter2xyz"),
            (form("sort_key", "hunter2xyz"), "hunter2xyz"),
            (query("key", "hunter22"), "hunter22"),
            (query("key", "{{word}}"), "hunter22"),
            (
                query("key", "hunter22").replace("query", "headers"),
                "hunter22",
            ),
            (json("{\"api_key\": \"hunter2xyz\"}"), "hunter2xyz"),
            (
                "[auth]\ntype = \"api_key\"\nname = \"key\"\nvalue = \"{{word}}\"\nin = \"header\"\n".to_owned(),
                "hunter22",
            ),
        ] {
            for file in ["apis/one/a.toml", "apis/one/z.toml", "apis/two/z.toml"] {
                let personal = tempfile::tempdir().unwrap();
                let shown = query("client", never);
                let files = [
                    (
                        "environments/e.toml",
                        &*environment("word = \"hunter22\"\n"),
                    ),
                    ("apis/one/m.toml", &request(&shown)),
                    (file, &request(&says)),
                ];
                write(personal.path(), &files);
                let script = script(personal.path(), "one", Some("e"));
                assert_eq!(script.left_out, [], "{says}");
                assert!(!script.text.contains(never), "{file} {says}{}", script.text);
            }
        }
    }

    /// The request `m`, which sends `worth` in all of its places, beside one that says
    /// `says`: before it, after it and in another collection.
    fn beside(says: &str, worth: &str) -> [String; 3] {
        let shown = request_with(&format!(
            "query = [{{ name = \"by\", value = \"{worth}\" }}, {{ name = \"at\", value = \"2026-07-01T00:00:00Z\" }}, {{ name = \"of\", value = \"{{{{other}}}}\" }}]\n\
             headers = [{{ name = \"X-By\", value = \"{worth}\" }}]\n\
             [body]\ntype = \"json\"\ntext = '{{\"by\": \"{worth}\", \"at\": \"2026-07-01T10:00:00Z\", \"more\": \"a {worth} b\"}}'\n"
        ));
        let sent = |file: &str| {
            let personal = tempfile::tempdir().unwrap();
            let environment = format!(
                "schema_version = 1\n[variables]\nword = \"{worth}\"\nother = \"{worth}\"\n"
            );
            let files = [
                ("environments/e.toml", &*environment),
                ("apis/one/m.toml", &shown),
                (file, &request_with(says)),
            ];
            write(personal.path(), &files);
            let script = script(personal.path(), "one", Some("e"));
            // One whose `token_type` is `Bearer` is not written: the word is where a secret goes.
            let loads = |(_, why): &(String, NotWritten)| matches!(why, NotWritten::Secret { .. });
            assert!(script.left_out.iter().all(loads), "{:?}", script.left_out);
            let mut all = script.text.split("  http.request(");
            let own = all.find(|one| one.contains("tags: { name: \"m\" }"));
            let own = own.expect(&script.text).split("});").next().unwrap();
            own.to_owned()
        };
        ["apis/one/a.toml", "apis/one/z.toml", "apis/two/z.toml"].map(sent)
    }

    fn request_with(more: &str) -> String {
        let url = match more.starts_with("url") {
            true => "",
            false => "url = \"https://a.test/x\"\n",
        };
        format!("schema_version = 1\nmethod = \"POST\"\n{url}{more}")
    }

    fn of_files(files: &[(&str, &str)]) -> Script {
        let personal = tempfile::tempdir().unwrap();
        write(personal.path(), files);
        script(personal.path(), "one", None)
    }

    fn in_a_body(name: &str, value: &str) -> [String; 4] {
        [
            format!("[body]\ntype = \"json\"\ntext = '{{\"{name}\": \"{value}\"}}'\n"),
            format!(
                "[body]\ntype = \"form\"\nfields = [{{ name = \"{name}\", value = \"{value}\" }}]\n"
            ),
            format!(
                "[body]\ntype = \"multipart\"\nparts = [{{ name = \"{name}\", value = \"{value}\" }}]\n"
            ),
            format!("[path]\n{name} = \"{value}\"\n").replace(
                "[path]",
                &format!("url = \"https://a.test/{{{name}}}\"\n[path]"),
            ),
        ]
    }

    /// Fields that are a secret, that say something of one, and that are neither.
    const FIELDS: [&str; 14] = [
        "password",
        "access_token",
        "clientSecret",
        "session_id",
        "pin",
        "api_key",
        "authorization_code",
        "password_confirmation",
        "session_start",
        "tokenType",
        "password_hint",
        "max_tokens",
        "sort_key",
        "key",
    ];

    /// The name of a field says what is in it, and not that the same is a secret in another place:
    /// it can be there by chance, and what the person gives to k6 would go there.
    #[test]
    fn what_only_the_name_of_a_field_says_is_looked_for_nowhere_else() {
        for worth in ["1024", "status", "administrator", "hunter22", "482913"] {
            let [alone, ..] = beside("", worth);
            for name in FIELDS {
                // The other places are read in the same way.
                let places = if name == "password" { 4 } else { 1 };
                for says in in_a_body(name, worth).into_iter().take(places) {
                    for beside in beside(&says, worth) {
                        assert_eq!(beside, alone, "{says}");
                    }
                    // It is taken out of its own.
                    let own = of_files(&[("apis/one/a.toml", &request_with(&says))]);
                    assert!(!own.text.contains(worth), "{says}{}", own.text);
                    assert_eq!(own.asked.len(), 1, "{says}");
                }
                let [by_variable, ..] = in_a_body(name, "{{word}}");
                for beside in beside(&by_variable, worth) {
                    assert_eq!(beside, alone, "{by_variable}");
                }
            }
        }
        // Nor in the rest of its request.
        let says =
            "[body]\ntype = \"json\"\ntext = '{\"password\": \"admin\", \"role\": \"admin\"}'\n";
        let own = of_files(&[("apis/one/a.toml", &request_with(says))]).text;
        assert!(own.contains("\", \"role\": \"admin\"}'"), "{own}");
        // Who sends an address says it by its place, and not by a name.
        let says = in_a_body("url", "https://ana:hunter22@b.test/");
        for beside in beside(&says[0], "hunter22") {
            assert!(!beside.contains("hunter22"), "{beside}");
        }
        // What can be nothing else is one wherever it is.
        for name in ["password", "password_hint", "key"] {
            for says in in_a_body(name, "hunter2xyz") {
                for beside in beside(&says, "hunter2xyz") {
                    assert!(!beside.contains("hunter2xyz"), "{says}{beside}");
                }
            }
        }
    }

    /// Also a number, and what is in an object that is called as a secret is.
    #[test]
    fn a_common_value_of_a_body_is_not_changed_in_another_request() {
        let json =
            |text: &str| request_with(&format!("[body]\ntype = \"json\"\ntext = '{text}'\n"));
        let limit = request_with("query = [{ name = \"limit\", value = \"1000\" }]\n");
        for (says, other, written, asked) in [
            (
                json("{\"max_tokens\": 1024}"),
                json("{\"size\": \"1024x1024\"}"),
                "'{\"size\": \"1024x1024\"}'",
                "API_MAX_TOKENS",
            ),
            (
                json("{\"max_tokens\": 1000}"),
                limit,
                "\"https://a.test/x?limit=1000\"",
                "API_MAX_TOKENS",
            ),
            (
                json("{\"credentials\": {\"username\": \"admin\"}}"),
                json("{\"role\": \"admin\"}"),
                "'{\"role\": \"admin\"}'",
                "API_CREDENTIALS",
            ),
            (
                json("{\"session\": {\"start\": \"10:00\", \"year\": 2026}}"),
                json("{\"at\": \"2026-05-01T10:00:00Z\"}"),
                "'{\"at\": \"2026-05-01T10:00:00Z\"}'",
                "API_SESSION",
            ),
            (
                json("{\"pin\": 2026}"),
                json("{\"at\": \"2026-05-01T10:00:00Z\"}"),
                "'{\"at\": \"2026-05-01T10:00:00Z\"}'",
                "API_PIN",
            ),
            (
                json("{\"password\": \"admin\"}"),
                json("{\"role\": \"admin\"}"),
                "'{\"role\": \"admin\"}'",
                "API_PASSWORD",
            ),
        ] {
            for (one, another) in [("a", "b"), ("b", "a")] {
                let script = of_files(&[
                    (&format!("apis/one/{one}.toml"), &says),
                    (&format!("apis/one/{another}.toml"), &other),
                ]);
                assert_eq!((script.requests, script.left_out.len()), (2, 0), "{says}");
                assert!(script.text.contains(written), "{says}{}", script.text);
                assert_eq!(script.asked[0], asked, "{says}");
            }
        }
    }

    /// By chance they are anywhere, also when what has them is a secret.
    #[test]
    fn an_ordinary_value_is_looked_for_nowhere_else() {
        for worth in [
            "true",
            "false",
            "null",
            "Bearer",
            "7",
            "42",
            "128",
            "2026-05-01",
            "2026-05-01T10:00:00Z",
        ] {
            let [alone, ..] = beside("", worth);
            let mut credential = in_a_body("password", worth).to_vec();
            credential.push("[auth]\ntype = \"bearer\"\ntoken = \"{{word}}\"\n".to_owned());
            credential.push(format!(
                "headers = [{{ name = \"X-Token\", value = \"{worth}\" }}]\n"
            ));
            for says in credential {
                for beside in beside(&says, worth) {
                    assert_eq!(beside, alone, "{says}");
                }
            }
        }
    }

    /// Whatever its field is called, whole or in parts, and however it is written.
    #[test]
    fn a_date_is_looked_for_nowhere_else() {
        for date in [
            "2026-05-01T10:00:00Z",
            "2026-05-01T10:00:00.123Z",
            "2026-05-01T10:00:00+02:00",
            "2026-05-01T10:00:00.123-0500",
            "2026-05-01 10:00:00",
            "2026-05-01T10:00",
            "2026-05-01",
            "2026/05/01",
            "20260501",
            "20260501T100000Z",
            "01/05/2026",
            "1.5.2026 10:00",
            "05/01/2026, 10:00:00 AM",
            "Fri, 01 May 2026 10:00:00 GMT",
            "1 May 2026",
        ] {
            let [alone, ..] = beside("", date);
            for name in ["password", "session_start"] {
                let mut all = in_a_body(name, date).to_vec();
                all.push(format!(
                    "query = [{{ name = \"{name}\", value = \"{date}\" }}]\n"
                ));
                all.push(format!(
                    "headers = [{{ name = \"X-{name}\", value = \"{date}\" }}]\n"
                ));
                all.push(format!(
                    "headers = [{{ name = \"Cookie\", value = \"{name}={date}\" }}]\n"
                ));
                all.push(format!(
                    "headers = [{{ name = \"X-{name}\", value = \"a=1;by={date};c=2\" }}]\n"
                ));
                all.push(String::from(
                    "[auth]\ntype = \"bearer\"\ntoken = \"{{word}}\"\n",
                ));
                all.push(format!("description = \"{name}: {date}\"\n"));
                for (space, sign) in [("%20", "%2B"), ("+", "%2B")] {
                    let written = date.replace('+', sign).replace(' ', space);
                    let written = written.replace(':', "%3A").replace('/', "%2F");
                    all.push(in_a_body(name, &written)[1].clone());
                }
                all.push(in_a_body(name, &format!("start={date}"))[1].clone());
                // Who logs in can go before it.
                all.push(in_a_body(name, &format!("ana:{date}"))[1].clone());
                all.push(in_a_body(name, &STANDARD.encode(date))[1].clone());
                for says in all {
                    let all = beside(&says, date);
                    for beside in all {
                        assert_eq!(beside, alone, "{says}");
                    }
                }
            }
        }
        // One in a secret is no reason to leave the secret.
        for secret in [
            "2026-05-01-hunter2",
            "hunter2:2026-05-01T10:00:00Z",
            "x2026-05-01",
        ] {
            for says in [
                format!("headers = [{{ name = \"X-Token\", value = \"{secret}\" }}]\n"),
                "[auth]\ntype = \"bearer\"\ntoken = \"{{word}}\"\n".to_owned(),
            ] {
                let all = beside(&says, secret);
                for beside in all {
                    assert!(!beside.contains(secret), "{says}{beside}");
                }
            }
        }
    }

    /// Wherever it comes from: with `abc` in its place it would go to `https://a.testabc`.
    #[test]
    fn a_secret_never_takes_the_place_of_the_slash_after_a_server() {
        for secret in ["/hunter2/xyz", "/hunter2", "test/hunter2", "/"] {
            let key = KEY.replace("hunter2xyz", secret);
            for query in ["", "query = [{ name = \"a\", value = \"1\" }]\n"] {
                let shown = format!("url = \"https://a.test/hunter2/xyz\"\n{query}");
                let script = beside_a_secret(&key, &shown, "", &[]);
                assert_eq!(script.servers, ["https://a.test"], "{secret}");
                let is_whole = |line: &str| line.contains("\"https://a.test/");
                let sent = script
                    .text
                    .lines()
                    .filter(|line| line.contains("http.request("));
                assert_eq!(sent.clone().count(), 2, "{secret} {script:?}");
                assert!(sent.clone().all(is_whole), "{secret} {}", script.text);
            }
        }
        // It is still taken out.
        let key = KEY.replace("hunter2xyz", "/hunter2/xyz");
        let shown = "url = \"https://a.test/hunter2/xyz\"\n";
        beside_a_secret(&key, shown, "", &["hunter"]);
    }

    #[test]
    fn a_secret_of_an_address_goes_on_after_a_question_mark() {
        let draft = Draft {
            method: "GET".into(),
            address: "https://a.test/?b=who?&token=hunt?er2".into(),
            ..Draft::default()
        };
        let requests = alone(vec![of_draft(draft)]);
        let script = copy_as_k6(requests, RUNS, &SecretSources::system());
        assert_eq!(script.left_out, []);
        assert_eq!(script.asked, ["API_TOKEN"]);
        let written = "\"https://a.test/?b=who?&token=\" + encodeURIComponent(API_TOKEN)";
        assert!(script.text.contains(written), "{}", script.text);
        assert!(!script.text.contains("er2"), "{}", script.text);
    }

    /// Another password would make it go to another place.
    #[test]
    fn a_secret_does_not_change_where_an_address_goes() {
        let key = |secret: &str| KEY.replace("hunter2xyz", secret);
        for (secret, path, written) in [
            ("admin", "admin/x", "\"https://a.test/admin/x\""),
            (
                "hunter2/xyz",
                "a/hunter2/xyz/b",
                "encodeURIComponent(API_X_API_KEY).replace(/%2F/g, \"/\") + \"/b\"",
            ),
            (
                "hunter2/xyz",
                "a/hunter2%2Fxyz/b",
                "encodeURIComponent(API_X_API_KEY) + \"/b\"",
            ),
            // Nothing writes the two ways again: it is asked for as it is there.
            (
                "hunter/2/xyz",
                "a/hunter/2%2Fxyz/b",
                "\"https://a.test/a/\" + API_X_API_KEY_2 + \"/b\"",
            ),
        ] {
            let shown = format!("url = \"https://a.test/{path}\"\n");
            let script = beside_a_secret(&key(secret), &shown, "", &["hunter"]);
            assert!(script.text.contains(written), "{path}{}", script.text);
        }
        // Where it is all that there is, it is one.
        let shown = "query = [{ name = \"client\", value = \"admin\" }]\n";
        let script = beside_a_secret(&key("admin"), shown, "", &["admin"]);
        assert_eq!(script.requests, 2);
    }

    #[test]
    fn each_secret_has_a_name_that_a_system_can_give() {
        let draft = Draft {
            method: "GET".into(),
            address: "https://a.test".into(),
            headers: vec![
                Row::new("X-Api-Key", "one"),
                Row::new("x_api key", "ignored"),
                Row::new("api-token", "two"),
                Row::new("Authorization", "Bearer two"),
                Row::new("contraseña", "three"),
            ]
            .into_iter()
            .filter(|row| !row.name.contains(' ') && row.name.is_ascii())
            .collect(),
            ..Draft::default()
        };
        let mut other = draft.clone();
        other.headers = vec![Row::new("X-Api-Key", "another")];
        let requests = vec![of_draft(draft), of_draft(other)];
        let script = copy_as_k6(alone(requests), RUNS, &SecretSources::system());
        assert_eq!(
            script.asked,
            ["API_X_API_KEY", "API_TOKEN", "API_X_API_KEY_2"]
        );
    }

    #[test]
    fn what_k6_does_not_send_with_is_told() {
        let personal = tempfile::tempdir().unwrap();
        write(personal.path(), &SHOP[..4]);
        let environment = "schema_version = 1\ntunnel = \"office\"\n[tls]\nverify = false\n\
             [variables]\nbase = \"https://a.test\"\ntext = \"\"\ntoken = \"x\"\n";
        write(personal.path(), &[("environments/live.toml", environment)]);
        assert_eq!(
            EnvironmentsFolder::personal(personal.path())
                .load()
                .problems,
            []
        );
        let script = script(personal.path(), "shop", Some("live"));
        assert_eq!(script.not_in_it, [NotInScript::Tunnel, NotInScript::Tls]);
        assert_eq!(script.requests, 2, "{:?}", script.left_out);
    }
}
