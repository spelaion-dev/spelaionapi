//! The secrets of what a browser sent. A HAR has the sessions of whoever saved it, so more is
//! taken for a secret than in a file that somebody wrote, and no value of one is kept: each is a
//! variable that is asked for. What was found in one place is then looked for in all the others.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::LazyLock;

use aho_corasick::{AhoCorasick, MatchKind};
use regex::Regex;
use url::form_urlencoded;

use crate::collections::{Auth, Body, Content, Request, around_variables, split_address};
use crate::postman::{Names, NotPostman, as_variable};
use crate::secrets::{Found, is_scheme, places_in_text};

/// A value that is this long is looked for inside other texts, and a shorter one is only the
/// same as a whole one: it is a word as any other.
const LONG: usize = 8;
const SHORTEST: usize = 4;
/// A longer one is no session: it is what a page sends, which is taken out where it is.
const LONGEST: usize = 4096;
/// How much the values that are looked for have, all together.
const MOST_LETTERS: usize = 16 * 1024 * 1024;

/// The secrets that were found, by the variable that is in their place. What they were is only
/// here, until all has been read. No `Debug`.
#[derive(Default)]
pub(crate) struct Forgotten {
    server: String,
    /// The values that each name has in the request that is being read. The same name with
    /// another value is another variable, and in the next request it is the first one again: a
    /// token that changes each time is asked for once.
    here: HashMap<String, Vec<String>>,
    /// By the server, the name, and which one of that name it is.
    named: BTreeMap<(String, String, usize), String>,
    /// The ones that nothing gives a name to, by the server and their value.
    unnamed: HashMap<(String, String), String>,
    /// The server that each variable is of.
    pub servers: BTreeMap<String, String>,
    /// What is looked for in all the rest, with its variable.
    seen: HashMap<String, String>,
}

impl Forgotten {
    /// What is read from now on was sent to `server`, in another request.
    pub fn starts(&mut self, server: &str) {
        server.clone_into(&mut self.server);
        self.here.clear();
    }

    /// The variable in the place of `secret`, which is called `called`.
    pub fn variable(&mut self, names: &mut Names, called: &str, secret: &str) -> String {
        let variable = self.of(names, called, secret);
        self.look_for(secret, &variable);
        format!("{{{{{variable}}}}}")
    }

    fn of(&mut self, names: &mut Names, called: &str, secret: &str) -> String {
        let called = called.trim();
        let server = self.server.clone();
        let made = |names: &mut Names, called: &str| {
            names.new_one(&as_variable(&format!("{called}_{server}")))
        };
        let name = if called.is_empty() {
            let key = (server.clone(), secret.to_owned());
            let made = || made(names, "secret");
            self.unnamed.entry(key).or_insert_with(made).clone()
        } else {
            let lower = called.to_lowercase();
            let here = self.here.entry(lower.clone()).or_default();
            let at = here.iter().position(|one| one == secret);
            let at = at.unwrap_or_else(|| {
                here.push(secret.to_owned());
                here.len() - 1
            });
            let made = || made(names, called);
            let key = (server.clone(), lower, at);
            self.named.entry(key).or_insert_with(made).clone()
        };
        self.servers.entry(name.clone()).or_insert(server);
        name
    }

    /// A whole `Cookie` as one variable.
    pub fn cookies(&mut self, names: &mut Names, value: &str) -> String {
        if value.trim().is_empty() {
            return String::new();
        }
        let variable = self.of(names, "Cookie", "");
        for pair in value.split(';') {
            let (name, value) = pair.split_once('=').unwrap_or(("", pair));
            self.cookie(names, name, value);
        }
        format!("{{{{{variable}}}}}")
    }

    /// One that is sent, or that a server gives. `dark` is a word as any other.
    pub fn cookie(&mut self, names: &mut Names, name: &str, value: &str) {
        let value = value.trim().trim_matches('"');
        if tells_something(value) {
            let variable = self.of(names, name, value);
            self.look_for(value, &variable);
        }
    }

    /// The user and the password that `Basic` has encoded.
    pub fn basic(&mut self, names: &mut Names, encoded: &str) {
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD.decode(encoded.trim());
        let Some(decoded) = decoded.ok().and_then(|bytes| String::from_utf8(bytes).ok()) else {
            return;
        };
        self.variable(names, "user_and_password", &decoded);
        if let Some((_, password)) = decoded.split_once(':').filter(|(_, own)| !own.is_empty()) {
            self.variable(names, "password", password);
        }
    }

    /// The secrets that a server answered with: what comes after may send them anywhere.
    pub fn answered(&mut self, names: &mut Names, text: &str) {
        for Found {
            name,
            at,
            is_around,
        } in places_in_text(text)
        {
            let secret = said(&text[at]);
            if !is_around && tells_something(&secret) {
                let variable = self.of(names, &name, &secret);
                self.look_for(&secret, &variable);
            }
        }
    }

    fn look_for(&mut self, secret: &str, variable: &str) {
        for one in [secret, secret.trim(), &said(secret)] {
            let is_one = (SHORTEST..=LONGEST).contains(&one.len()) && !is_scheme(one);
            let is_a_word = ["true", "false", "null", "undefined"].contains(&one);
            if is_one && !is_a_word && !self.seen.contains_key(one) {
                self.seen.insert(one.to_owned(), variable.to_owned());
            }
        }
    }

    /// All that was found, to be looked for.
    pub fn everywhere(&self) -> Result<Everywhere, NotPostman> {
        let mut forms: BTreeMap<String, &str> = BTreeMap::new();
        for (value, variable) in &self.seen {
            if value.len() < LONG {
                // Alone in a string of a JSON.
                forms.insert(format!("\"{value}\""), variable);
                continue;
            }
            for form in written_as(value) {
                forms.entry(form).or_insert(variable);
            }
        }
        if forms.keys().map(String::len).sum::<usize>() > MOST_LETTERS {
            return Err(NotPostman::TooManyRequests);
        }
        let finder = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(forms.keys())
            .map_err(|_| NotPostman::TooManyRequests)?;
        let instead = |(form, variable): (&String, &&str)| match form.strip_prefix('"') {
            Some(_) => format!("\"{{{{{variable}}}}}\""),
            None => format!("{{{{{variable}}}}}"),
        };
        Ok(Everywhere {
            instead: forms.iter().map(instead).collect(),
            finder,
            whole: self.seen.clone(),
        })
    }
}

/// The ways in which `value` can be inside something else, that can be inside another: a JSON has
/// texts that are a JSON, a form too, and an address has others.
fn written_as(value: &str) -> BTreeSet<String> {
    let once = written_once(value);
    let twice = once.iter().flat_map(|form| written_once(form)).collect();
    &once | &twice
}

fn written_once(value: &str) -> BTreeSet<String> {
    let as_a_form: String = form_urlencoded::byte_serialize(value.as_bytes()).collect();
    let in_a_json = serde_json::Value::from(value).to_string();
    let in_a_json = in_a_json[1..in_a_json.len() - 1].to_owned();
    BTreeSet::from([
        value.to_owned(),
        as_a_form.replace('+', "%20"),
        in_a_json.replace('/', "\\/"),
        in_a_json,
        lower_escapes(&as_a_form),
        as_a_form,
    ])
}

/// `%2F` as `%2f`.
fn lower_escapes(text: &str) -> String {
    let mut after = 0;
    let one = |letter: char| {
        after = if letter == '%' { 2 } else { after };
        if letter != '%' && after > 0 {
            after -= 1;
            return letter.to_ascii_lowercase();
        }
        letter
    };
    text.chars().map(one).collect()
}

/// What a place of a JSON says, without its quotes and its `\`.
fn said(place: &str) -> String {
    let inside = place.trim_matches(['"', '\'']);
    serde_json::from_str(&format!("\"{inside}\"")).unwrap_or_else(|_| inside.to_owned())
}

/// Whether a value that nothing calls a secret is long and strange enough to be looked for in
/// other places: `consent=accepted` is not.
fn tells_something(value: &str) -> bool {
    let is_long =
        value.len() >= 16 || (value.len() >= LONG && value.contains(|c: char| c.is_ascii_digit()));
    is_long && !is_a_place(value)
}

/// Whether it is only where something is, with nothing made up in it: an address, a path or a
/// server. `"auth": {"audience": "https://api.shop.example"}` has no secret.
fn is_a_place(value: &str) -> bool {
    let is_piece = |piece: &str| {
        let is_one = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        !piece.is_empty() && piece.bytes().all(is_one)
    };
    let is_server = |text: &str| {
        text.rsplit_once('.').is_some_and(|(start, last)| {
            start.split('.').all(is_piece) && last.bytes().all(|b| b.is_ascii_lowercase())
        })
    };
    let starts = ["http://", "https://", "/"];
    let is_one = starts.iter().any(|start| value.starts_with(start))
        // A cookie can be of a server and of all that are under it.
        || is_server(value.strip_prefix('.').unwrap_or(value));
    is_one && !value.contains(['?', '#', '@', '=', '+']) && random_in(value).is_empty()
}

/// The secrets of a HAR, to be taken out of anything of it. No `Debug`.
pub(crate) struct Everywhere {
    finder: AhoCorasick,
    /// By the number of what is found.
    instead: Vec<String>,
    whole: HashMap<String, String>,
}

impl Everywhere {
    fn text(&self, text: &mut String) {
        if self.finder.is_match(text.as_str()) {
            *text = around_variables(text, |text| self.finder.replace_all(text, &self.instead));
        }
    }

    /// A value that is not inside another thing.
    fn value(&self, value: &mut String) {
        match self.whole.get(value.as_str()) {
            Some(variable) => *value = format!("{{{{{variable}}}}}"),
            None => self.text(value),
        }
    }

    /// Whether a name has one: a variable cannot be in it.
    pub fn is_in(&self, name: &str) -> bool {
        self.finder.is_match(name) || self.whole.contains_key(name) || !random_in(name).is_empty()
    }

    /// Takes them out of `says`.
    pub fn take_out_of(&self, says: &mut Request) {
        // Its server is where it goes, and never a secret: with a variable there, no secret could
        // be sent to it. A user before it can have one.
        let path = split_address(&says.url).map_or(0, |(_, path)| says.url.len() - path.len());
        let mut after = says.url.split_off(path);
        let host = says.url.rfind('@').map_or(0, |at| at + 1);
        let host = says.url.split_off(host);
        self.text(&mut says.url);
        self.text(&mut after);
        says.url.push_str(&host);
        says.url.push_str(&after);
        says.path.values_mut().for_each(|value| self.value(value));
        let rows = says.query.iter_mut().chain(&mut says.headers);
        rows.filter_map(|row| row.value.as_mut())
            .for_each(|value| self.value(value));
        match &mut says.auth {
            Some(Auth::Basic { username, password }) => {
                self.value(username);
                self.value(password);
            }
            Some(Auth::Bearer { token: value } | Auth::ApiKey { value, .. }) => self.value(value),
            Some(Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            }) => {
                let all = [access_key, secret_key, region, service].into_iter();
                all.chain(session_token).for_each(|value| self.value(value));
            }
            Some(Auth::None) | None => {}
        }
        match &mut says.body {
            Some(Body::Json(own) | Body::Xml(own) | Body::Text(own)) => match own {
                Content::Text { text, .. } => self.text(text),
                Content::File { .. } => {}
            },
            Some(Body::Form { fields }) => {
                let values = fields.iter_mut().filter_map(|row| row.value.as_mut());
                values.for_each(|value| self.value(value));
            }
            Some(Body::Multipart { parts }) => {
                let values = parts.iter_mut();
                let values = values.flat_map(|part| [&mut part.value, &mut part.content_type]);
                values.flatten().for_each(|value| self.value(value));
            }
            Some(Body::File { .. }) | None => {}
        }
    }
}

/// Names of what is worth something only to whoever has it, when they are sent by a page.
const NAMES: [&str; 12] = [
    "assertion",
    "auth_code",
    "code_challenge",
    "code_verifier",
    "nonce",
    "one_time_code",
    "samlart",
    "samlrequest",
    "samlresponse",
    "ticket",
    "verification_code",
    "wresult",
];

/// The code of a login has a common name: `code=ES` is a country, and `code=481516` is not.
fn is_a_code(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_long = value.len() >= 4 && value.contains(|c: char| c.is_ascii_digit());
    NAMES.contains(&name.as_str()) || (["code", "state"].contains(&name.as_str()) && is_long)
}

/// `"code": "481516"`, in a JSON.
static CODES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""([A-Za-z_]+)"\s*:\s*(?:"([^"\\]+)"|(\d+))"#).expect("a regular expression")
});

/// What is taken for a secret besides what `secrets` finds, of what is called `name`.
pub(crate) fn more_in_value(name: &str, value: &str) -> Vec<Found> {
    if is_a_code(name, value) {
        return vec![found(name, 0..value.len())];
    }
    let mut more: Vec<Found> = more_in_text(value);
    // Where somebody comes from: `https://a/?token=…`.
    if value.contains("://") {
        more.extend(places_in_text(value));
    }
    for one in &mut more {
        if one.name.is_empty() {
            name.clone_into(&mut one.name);
        }
    }
    more
}

/// The same, in a body.
pub(crate) fn more_in_text(text: &str) -> Vec<Found> {
    let codes = CODES.captures_iter(text).filter_map(|pair| {
        let value = pair.get(2).or(pair.get(3))?;
        is_a_code(&pair[1], value.as_str()).then(|| found(&pair[1], value.range()))
    });
    codes.chain(random_in(text)).collect()
}

/// The same, in an address without its query. Its server is never one.
pub(crate) fn more_in_address(address: &str) -> Vec<Found> {
    let path = split_address(address).map_or("", |(_, path)| path);
    let start = address.len() - path.len();
    let mut more = Vec::new();
    let mut from = start;
    for piece in path.split('/') {
        more.extend(random_in(piece).into_iter().map(|one| Found {
            at: one.at.start + from..one.at.end + from,
            ..one
        }));
        from += piece.len() + 1;
    }
    more
}

fn found(name: &str, at: Range<usize>) -> Found {
    Found {
        name: name.to_owned(),
        at,
        is_around: false,
    }
}

/// What nobody would write: the letters and digits that a program makes up. All that goes on
/// from them is with them, so that no piece is left.
fn random_in(text: &str) -> Vec<Found> {
    let goes_on = |c: char| c.is_ascii_alphanumeric() || "-_+/=.~%".contains(c);
    let mut more = Vec::new();
    let mut from = 0;
    while let Some(len) = text[from..].find(goes_on) {
        let start = from + len;
        let len = text[start..].find(|c| !goes_on(c));
        let end = len.map_or(text.len(), |len| start + len);
        from = end;
        let whole = &text[start..end];
        // An address in a text: only the part of its path.
        if whole.contains("//") {
            let mut at = start;
            for piece in whole.split('/') {
                if has_random(piece) {
                    more.push(found("", at..at + piece.len()));
                }
                at += piece.len() + 1;
            }
        } else if has_random(whole) {
            more.push(found("", start..end));
        }
    }
    more
}

fn has_random(text: &str) -> bool {
    let is_apart = |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_';
    // A base64 has its own signs in the middle, and each piece of one can be short. Without
    // them, a date is too short to be one.
    let own: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
    let has_digits = own.bytes().any(|byte| byte.is_ascii_digit());
    let is_whole = !text.contains('.')
        && has_digits
        && own.len() >= LEAST
        && changes_a_lot(&own, 9)
        && without_words(&own).len() >= LEAST_WITHOUT_WORDS;
    is_whole || text.split(is_apart).any(is_random)
}

/// What is made up has no fewer letters: with fewer, it could be anything.
const LEAST: usize = 20;
/// The same, without what could be a word in it.
const LEAST_WITHOUT_WORDS: usize = 12;

/// How many times a digit, a capital or any other thing comes after another of them.
fn changes(word: &str) -> usize {
    let kind = |c: char| (c.is_ascii_digit(), c.is_ascii_uppercase());
    let kinds: Vec<_> = word.chars().map(kind).collect();
    kinds.windows(2).filter(|two| two[0] != two[1]).count()
}

/// Whether it changes in as many places as `of_twenty` out of each twenty. `someLongNameOfAField`
/// changes too, and less.
fn changes_a_lot(word: &str, of_twenty: usize) -> bool {
    changes(word) * 20 >= word.len() * of_twenty
}

fn is_random(run: &str) -> bool {
    if run.len() < LEAST || is_an_id(run) {
        return false;
    }
    run.split(['-', '_']).any(|word| {
        let word = &without_words(word);
        let digits = word.bytes().filter(u8::is_ascii_digit).count();
        let has_both = digits > 0 && digits < word.len();
        let is_mixed = has_both && word.len() >= 8 && changes(word) >= 4;
        is_mixed || (word.len() >= LEAST && changes_a_lot(word, 10))
    })
}

/// `word` without the words that somebody joined in it: of `shippingAddressLine1`, the `1`. A
/// capital and two small letters are one, and so is how it starts when there is another.
fn without_words(word: &str) -> String {
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("[A-Z][a-z]{2,}|^[a-z]{3,}").expect("a regular expression"));
    let is_a_start = |three: &[u8]| {
        three[0].is_ascii_uppercase() && three[1..].iter().all(u8::is_ascii_lowercase)
    };
    if word.as_bytes().windows(3).any(is_a_start) {
        WORDS.replace_all(word, "").into_owned()
    } else {
        word.to_owned()
    }
}

/// An UUID, or what MongoDB calls each thing by. They say which one is asked for, and without
/// them a request asks for nothing. One that is a session is found by its name.
fn is_an_id(run: &str) -> bool {
    let is_hex = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
    let lens: Vec<usize> = run.split('-').map(str::len).collect();
    let is_uuid = lens == [8, 4, 4, 4, 12] && run.split('-').all(is_hex);
    is_uuid || (run.len() == 24 && is_hex(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_makes_up_is_told_from_what_somebody_writes() {
        for one in [
            "9f86d081884c7d659a2feaa0c55ad015",
            "k3Jd92mZqP0sLx8VbN4t",
            "4/0AbCdEf12-GhIjK34_lMnOp56",
            "MTIzNDU2Nzg5MDEyMzQ1Njc4OTA=",
            "QmFzZTY0/3NlY3JldDEyMw+Zz09a1b2",
            "aZbYcXdWeVfUgThSiRjQkPlO",
        ] {
            assert_eq!(random_in(one), [found("", 0..one.len())], "{one}");
        }
        for one in [
            "summer-sale-2026-red-shoes-42",
            "2026-12-29T05-57-00Z",
            "someLongNameOfAFieldThatIsHere",
            "application/vnd.shop.orders+json",
            "550e8400-e29b-41d4-a716-446655440000",
            "507f1f77bcf86cd799439011",
            "1234567890123456789012345",
            "https://api.shop.example/v2/customers/42/orders",
            "shippingAddressLine1",
            "GetCustomerInvoicesV2",
            "/graphql/GetCustomerInvoicesV2",
            "ctl00$MainContentPlaceHolder1$TextBoxAddressLine2",
            "ElectoralCollege2008.svg",
            "getTrackingIdByOther1",
        ] {
            assert_eq!(random_in(one), [], "{one}");
        }
    }

    #[test]
    fn an_address_keeps_its_server_and_loses_what_was_made_up() {
        let address =
            "https://d1a2b3c4e5f6a7b8c9d0.cdn.example/reset/9f86d081884c7d659a2feaa0c55ad015/go";
        let more = more_in_address(address);
        let places: Vec<&str> = more.iter().map(|one| &address[one.at.clone()]).collect();
        assert_eq!(places, ["9f86d081884c7d659a2feaa0c55ad015"]);
    }

    #[test]
    fn where_something_is_is_no_secret_unless_it_has_one() {
        for one in [
            "https://api.shop.example",
            "https://shop.example/callback/v2",
            "tienda2026.myshopify.example",
            ".shop2026.example",
            "/account/orders/2026",
        ] {
            assert!(!tells_something(one), "{one}");
        }
        for one in [
            "https://a.example/go?key=door-9912",
            "https://ana:door-9912@a.example/",
            "https://a.example/k3Jd92mZqP0sLx8VbN4t",
            "k3Jd92mZqP0sLx8VbN4t.example",
            "Summer.door.of.2026",
            "summer.door.2026",
            "/9j4+AbCdEfGhIjKl==",
        ] {
            assert!(tells_something(one), "{one}");
        }
    }

    #[test]
    fn a_code_is_one_by_its_name_and_by_how_it_looks() {
        assert!(is_a_code("code", "481516") && is_a_code("SAMLResponse", "x"));
        assert!(!is_a_code("code", "ES") && !is_a_code("state", "open"));
        let text = r#"{"code": "481516", "country": {"code": "ES"}, "n": 1}"#;
        let more = more_in_text(text);
        assert_eq!(more.len(), 1);
        assert_eq!(&text[more[0].at.clone()], "481516");
    }
}
