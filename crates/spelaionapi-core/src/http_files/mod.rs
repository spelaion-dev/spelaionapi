//! The files of requests that people write in an editor, `.http` and `.rest`: those of the REST
//! Client of VS Code and those of JetBrains, which differ in what is around a request. They are
//! said as Postman says them and read there (`postman`). A script is never run, and no file that
//! one names is opened.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::{Value, json};

use crate::collections::{Body, Part};
use crate::curl::{InAText, Pasted, Whose, commands_in, sent};
use crate::importing::{MOST, item_of, not_in_it, title_of};
use crate::made_up;
use crate::postman::{Import, LeftOut, NotPostman, What, for_people, put_together};

#[cfg(test)]
mod tests;

/// `@name = value`.
static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*@([^\s=]+)\s*=\s*(.*?)\s*$").expect("a regular expression"));

/// `# @name login`, and any other thing that is said so.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:#+|//+)\s*@([\w-]+)[ \t=]*(.*?)\s*$").expect("a regular expression")
});

/// `GET https://… HTTP/1.1`, where only the address has to be.
static REQUEST_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:([A-Za-z]+)[ \t]+)?(\S.*?)(?:[ \t]+HTTP/[\d.]+)?$")
        .expect("a regular expression")
});

/// `< ./file`, `<@ ./file` and `<@latin1 ./file`.
static OF_A_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^<(?:@\S*)?[ \t]+([^{\s].*?)\s*$").expect("a regular expression")
});

/// `{{%name}}` is the same variable, which is sent encoded: here all of an address is.
static ENCODED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*%").expect("a regular expression"));

/// `{{$timestamp -3 h}}`, and all that an editor makes up or takes from the system.
static OF_THE_EDITOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*(\$[^{}]*?)\s*\}\}").expect("a regular expression"));

/// `line` with what an editor makes up as it is called here, where it is the same. Any other stays,
/// and is told as a variable that has no value.
fn with_ours(line: &str) -> String {
    // What a variable is worth is never made up here (ADR-008).
    let can_be = !VARIABLE.is_match(line);
    let one = |says: &Captures<'_>| {
        let ours = ours_of(&says[1]).filter(|ours| can_be && made_up::is_one(ours));
        // With a `"` in its name it would be a text, and nobody would know.
        let called = ours.unwrap_or_else(|| says[1].replace('"', "'"));
        format!("{{{{{called}}}}}")
    };
    OF_THE_EDITOR.replace_all(line, one).into_owned()
}

/// What `theirs` is called here, if it is another name: `$randomInt 5 200` of VS Code and
/// `$random.integer(5, 200)` of JetBrains are `$randomInt:5:199`. It may be wrong.
fn ours_of(theirs: &str) -> Option<String> {
    let is_apart = [' ', '\t', '(', ')', ','];
    let mut words = theirs.split(is_apart).filter(|word| !word.is_empty());
    let name = words.next()?;
    let given: Vec<&str> = words.collect();
    let moved = |ours: &str, by: &[&str]| match by {
        [] => Some(ours.to_owned()),
        [many, unit] => {
            let sign = if many.starts_with('-') { "" } else { "+" };
            Some(format!("{ours}:{sign}{many}{unit}"))
        }
        _ => None,
    };
    match (name, given.as_slice()) {
        ("$uuid" | "$random.uuid", []) => Some("$guid".to_owned()),
        ("$timestamp", by) => moved("$timestamp", by),
        ("$datetime", ["iso8601", by @ ..]) => moved("$isoTimestamp", by),
        ("$datetime", ["'YYYY-MM-DD'" | "\"YYYY-MM-DD\"", by @ ..]) => moved("$date", by),
        ("$random.integer", []) => Some("$randomInt".to_owned()),
        // Their last one is never made up, and ours is.
        ("$randomInt" | "$random.integer", [least, past]) => {
            let most = past.parse::<i64>().ok()?.checked_sub(1)?;
            Some(format!("$randomInt:{least}:{most}"))
        }
        ("$random.alphanumeric", [len]) => Some(format!("$randomString:{len}")),
        ("$random.email", []) => Some("$randomEmail".to_owned()),
        _ => None,
    }
}

/// What a file has, as Postman would say it.
struct File {
    name: String,
    variables: Vec<Value>,
    items: Vec<Value>,
    left_out: Vec<LeftOut>,
}

/// Reads the text of the file `name`.
pub(crate) fn read(name: &str, text: &str) -> Result<Import, NotPostman> {
    let text = ENCODED.replace_all(text, "{{");
    let text: Vec<String> = text.lines().map(with_ours).collect();
    let mut file = File {
        name: for_people(name),
        variables: Vec::new(),
        items: Vec::new(),
        left_out: Vec::new(),
    };
    let mut lines: Vec<&str> = Vec::new();
    let mut title = "";
    for line in &text {
        match line.strip_prefix("###") {
            Some(next) => {
                file.request(title, &lines);
                lines.clear();
                title = next.trim_matches(['#', ' ', '\t']);
            }
            None => lines.push(line),
        }
        if file.items.len() > MOST {
            return Err(NotPostman::TooManyRequests);
        }
    }
    file.request(title, &lines);
    if file.items.is_empty() {
        return Err(NotPostman::Neither);
    }
    let collection = json!({
        "info": { "name": name },
        "variable": file.variables,
        "item": file.items,
    });
    let mut import = put_together(&[collection], &[])?;
    import.left_out.extend(file.left_out);
    Ok(import)
}

/// What is around a request, and is not it.
#[derive(Default)]
struct Around {
    name: String,
    what: Vec<What>,
    follows: Option<bool>,
}

impl File {
    /// What is between two `###`.
    fn request(&mut self, title: &str, lines: &[&str]) {
        let mut around = Around {
            name: title.to_owned(),
            ..Around::default()
        };
        let lines = without_scripts(lines, &mut around.what);
        let mut left = lines.iter().copied().peekable();
        // What is before it: variables, comments and what is said of it.
        while let Some(line) = left.next_if(|line| !starts_a_request(line)) {
            self.before(line, &mut around);
        }
        let Some(first) = left.next() else {
            return self.told(title, around.what);
        };
        let rest: Vec<&str> = left.collect();
        let read = if first.trim_start().starts_with("curl ") {
            self.command(first, &rest, &mut around)
        } else {
            self.written(first, &rest, &mut around)
        };
        let Some((pasted, more)) = read else {
            return self.told(&around.name, around.what);
        };
        let title = if around.name.is_empty() {
            title_of(&pasted.address)
        } else {
            around.name
        };
        let mut item = item_of(&title, &pasted);
        if let Some(follows) = around.follows {
            item["protocolProfileBehavior"]["followRedirects"] = json!(follows);
        }
        for (field, value) in more {
            item["request"][field] = value;
        }
        self.left_out.extend(not_in_it(&self.name, &title, &pasted));
        self.told(&title, around.what);
        self.items.push(item);
    }

    fn told(&mut self, title: &str, what: Vec<What>) {
        let mut place = vec![self.name.clone()];
        place.extend(Some(for_people(title)).filter(|title| !title.is_empty()));
        for what in what {
            let place = place.clone();
            self.left_out.push(LeftOut { place, what });
        }
    }

    fn before(&mut self, line: &str, around: &mut Around) {
        if let Some(says) = VARIABLE.captures(line) {
            self.variables
                .push(json!({ "key": says[1], "value": says[2] }));
        } else if let Some(says) = TAG.captures(line) {
            match &says[1] {
                "name" if around.name.is_empty() => says[2].clone_into(&mut around.name),
                "name" | "note" | "no-log" => {}
                "no-redirect" => around.follows = Some(false),
                tag => around
                    .what
                    .push(What::Setting(format!("@{}", for_people(tag)))),
            }
        } else {
            let first = line.split_whitespace().next().unwrap_or_default();
            if ["import", "run"].contains(&first) {
                around.what.push(What::RequestKind(first.to_owned()));
            }
        }
    }

    /// A cURL command, as VS Code takes one too.
    fn command(&mut self, first: &str, rest: &[&str], around: &mut Around) -> Option<Read> {
        let text = [&[first], rest].concat().join("\n");
        let (found, has_more) = commands_in(&text, Whose::Unknown, 1);
        if has_more {
            around.what.push(What::OtherCommand("curl".to_owned()));
        }
        match found.into_iter().next() {
            Some(InAText::Command(pasted)) => Some((*pasted, Vec::new())),
            Some(InAText::NotUnderstood { .. }) => {
                around.what.push(What::NotUnderstood(None));
                None
            }
            Some(InAText::NoAddress | InAText::Other(_)) | None => {
                around.what.push(What::OtherCommand("curl".to_owned()));
                None
            }
        }
    }

    fn written(&mut self, first: &str, rest: &[&str], around: &mut Around) -> Option<Read> {
        let line = REQUEST_LINE.captures(first.trim())?;
        let mut method = line
            .get(1)
            .map_or("GET", |method| method.as_str())
            .to_owned();
        let mut address = line[2].to_owned();
        let mut headers: Vec<(String, String)> = Vec::new();
        let mut lines = rest.iter();
        for line in lines.by_ref() {
            let own = line.trim();
            if own.is_empty() {
                break;
            }
            let goes_on = line.starts_with([' ', '\t']) || own.starts_with(['?', '&']);
            if own.starts_with('#') || own.starts_with("//") {
                continue;
            }
            match headers.last_mut() {
                None if goes_on => address.push_str(own),
                Some((_, value)) if goes_on => {
                    value.push(' ');
                    value.push_str(own);
                }
                Some(_) | None => match own.split_once(':') {
                    Some((name, value)) => {
                        headers.push((name.trim().to_owned(), value.trim().to_owned()));
                    }
                    // What comes after its first word could be a password.
                    None => {
                        let first = own.split_whitespace().next().unwrap_or_default();
                        around.what.push(What::Row(for_people(first)));
                    }
                },
            }
        }
        let is_graphql = method.eq_ignore_ascii_case("graphql")
            || take(&mut headers, "x-request-type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("graphql"));
        if is_graphql && method.eq_ignore_ascii_case("graphql") {
            "POST".clone_into(&mut method);
        }
        if ["WEBSOCKET", "WS", "GRPC", "RSOCKET"].contains(&method.to_uppercase().as_str()) {
            around.what.push(What::RequestKind(method));
            return None;
        }
        // `GET /path`, whose server is in a header.
        if address.starts_with('/')
            && let Some(host) = take(&mut headers, "host")
        {
            address = format!("http://{host}{address}");
        }
        let mut more = Vec::new();
        if let Some(auth) = who(&headers) {
            take(&mut headers, "authorization");
            more.push(("auth", auth));
        }
        let body: Vec<&str> = lines.copied().collect();
        let body = body_of(&body, &headers, &mut around.what);
        let (text, file) = match body {
            Written::Nothing => (None, None),
            Written::Text(text) if is_graphql => {
                more.push(("body", graphql(&text)));
                (None, None)
            }
            Written::Text(text) => (Some(text), None),
            Written::OfAFile(file) => (None, Some(file)),
        };
        let Ok(mut pasted) = sent(&method, &address, headers, text) else {
            around.what.push(What::RequestKind(method));
            return None;
        };
        pasted.body = pasted.body.map(with_its_files);
        if let Some(file) = file {
            pasted.body = Some(Body::File { file });
        }
        Some((pasted, more))
    }
}

/// A request, and what of it Postman says in another way.
type Read = (Pasted, Vec<(&'static str, Value)>);

/// Whether `line` is where a request starts, and not what is before it.
fn starts_a_request(line: &str) -> bool {
    let own = line.trim();
    let first = own.split_whitespace().next().unwrap_or_default();
    !(own.is_empty()
        || own.starts_with(['#', '@', '<', '>'])
        || own.starts_with("//")
        || ["import", "run"].contains(&first))
}

/// The lines that are not of a script, nor say where an answer goes.
fn without_scripts<'a>(lines: &[&'a str], what: &mut Vec<What>) -> Vec<&'a str> {
    let mut kept = Vec::new();
    let mut in_script = false;
    for line in lines {
        let own = line.trim();
        let starts = ["> {%", "< {%", ">{%", "<{%"]
            .iter()
            .any(|sign| own.starts_with(sign));
        if in_script || starts {
            if starts && !in_script {
                what.push(What::Script);
            }
            in_script = !own.ends_with("%}");
        } else if own.starts_with(">>") {
            what.push(What::Setting(">>".to_owned()));
        } else if own.starts_with("> ") && own.ends_with(".js") {
            what.push(What::Script);
        } else if !own.starts_with("<> ") {
            // The last ones are the answers that it had.
            kept.push(*line);
        }
    }
    kept
}

/// Takes out the header `name`.
fn take(headers: &mut Vec<(String, String)>, name: &str) -> Option<String> {
    let at = headers
        .iter()
        .position(|(own, _)| own.eq_ignore_ascii_case(name))?;
    Some(headers.remove(at).1)
}

/// Who sends it, when it is not written as it is sent: `Basic user password`, which the editor
/// encodes, and the ways that work something out.
fn who(headers: &[(String, String)]) -> Option<Value> {
    let is_it = |(name, _): &&(String, String)| name.eq_ignore_ascii_case("authorization");
    let (_, value) = headers.iter().find(is_it)?;
    let (scheme, own) = value.split_once(char::is_whitespace)?;
    let own = own.trim();
    match scheme.to_lowercase().as_str() {
        "basic" => {
            let both = own.split_once(char::is_whitespace);
            let (user, password) = both.or_else(|| own.split_once(':'))?;
            let row = |key: &str, value: &str| json!({ "key": key, "value": value.trim() });
            let rows = [row("username", user), row("password", password)];
            Some(json!({ "type": "basic", "basic": rows }))
        }
        // One that is whole has a name for each thing.
        "digest" if !own.contains('=') => Some(json!({ "type": "digest" })),
        "aws" | "cognito" => Some(json!({ "type": scheme.to_lowercase() })),
        _ => None,
    }
}

enum Written {
    Nothing,
    Text(String),
    OfAFile(String),
}

fn body_of(lines: &[&str], headers: &[(String, String)], what: &mut Vec<What>) -> Written {
    let start = lines.iter().position(|line| !line.trim().is_empty());
    let end = lines.iter().rposition(|line| !line.trim().is_empty());
    let (Some(start), Some(end)) = (start, end) else {
        return Written::Nothing;
    };
    let lines = &lines[start..=end];
    if let [only] = lines
        && let Some(file) = OF_A_FILE.captures(only)
    {
        return Written::OfAFile(file[1].to_owned());
    }
    let is_type = |(name, _): &&(String, String)| name.eq_ignore_ascii_case("content-type");
    let kind = headers
        .iter()
        .find(is_type)
        .map(|(_, kind)| kind.to_lowercase());
    let is_of = |media: &str| kind.as_deref().is_some_and(|kind| kind.starts_with(media));
    if is_of("application/x-www-form-urlencoded") {
        return Written::Text(lines.iter().map(|line| line.trim()).collect());
    }
    if is_of("multipart/") {
        return Written::Text(lines.join("\n"));
    }
    let mut text = Vec::new();
    for line in lines {
        match OF_A_FILE.captures(line) {
            // Between two texts: a body here is one or the other.
            Some(file) => what.push(What::File(for_people(&file[1]))),
            None => text.push(*line),
        }
    }
    Written::Text(text.join("\n"))
}

/// The parts that are a `< file`.
fn with_its_files(body: Body) -> Body {
    let one = |part: Part| {
        let file = part
            .value
            .as_deref()
            .and_then(|value| OF_A_FILE.captures(value));
        let file = file.map(|file| file[1].to_owned());
        match file {
            Some(file) => Part {
                value: None,
                file: Some(file),
                ..part
            },
            None => part,
        }
    };
    match body {
        Body::Multipart { parts } => Body::Multipart {
            parts: parts.into_iter().map(one).collect(),
        },
        body @ (Body::Json(_)
        | Body::Xml(_)
        | Body::Text(_)
        | Body::Form { .. }
        | Body::File { .. }) => body,
    }
}

/// A document, and its variables after an empty line.
fn graphql(text: &str) -> Value {
    let lines: Vec<&str> = text.lines().collect();
    let starts = (1..lines.len())
        .rev()
        .find(|at| lines[at - 1].trim().is_empty() && lines[*at].trim_start().starts_with('{'));
    let (query, variables) = match starts {
        Some(at) => (lines[..at].join("\n"), lines[at..].join("\n")),
        None => (text.to_owned(), String::new()),
    };
    json!({
        "mode": "graphql",
        "graphql": { "query": query.trim(), "variables": variables },
    })
}
