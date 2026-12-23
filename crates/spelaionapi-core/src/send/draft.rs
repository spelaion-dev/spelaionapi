//! A request as it is typed in a tab, with no environment behind it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use super::Limits;
use super::content::{self, Written};
use super::outgoing::{Outgoing, OutgoingProblem};
use crate::collections::{
    Auth, Body, BodyFileProblem, Inherited, Options, PathProblem, Row, Together, fill_path,
};

/// What a tab has. It may hold a secret that the person typed: `Debug` shows only its method.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub method: String,
    /// As typed, its query with it: what the address says is what is sent. In a folder, it may
    /// start with `/` and go after the folder's `base_url`.
    pub address: String,
    /// The value of each `{name}` in the address's path. One that is not there is not used.
    pub path: BTreeMap<String, String>,
    /// In order. A row that is turned off is not sent, and neither is one with nothing written.
    pub headers: Vec<Row>,
    /// One with nothing written is none. Its files are named from the folder it is in.
    pub body: Option<Body>,
    /// As its file says; `None`, its folder's.
    pub auth: Option<Auth>,
    pub options: Options,
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// Why a draft cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    #[error(transparent)]
    Outgoing(#[from] OutgoingProblem),
    #[error(transparent)]
    Path(#[from] PathProblem),
    /// `{{name}}` is never sent as text, and here nothing gives it a value.
    #[error("the variable `{name}` has no value")]
    Variable { name: String },
    #[error("a `{{{{` starts no variable")]
    Mistyped,
    #[error("the address starts with `/`, and no folder has a `base_url`")]
    NoBaseUrl,
    #[error("`Authorization` is in a header and in the authentication: only one can say who sends")]
    TwoCredentials,
    #[error("this version cannot send with that authentication")]
    AuthNotYet,
    #[error("the file {file} is not sent: {problem}")]
    BodyFile {
        /// As the request names it.
        file: String,
        problem: BodyFileProblem,
    },
    #[error(
        "with a body in parts, `Content-Type` is written with them: it says what separates them"
    )]
    TypeOfParts,
    /// It is not sent there: an inherited secret stays with its folder's `base_url` (ADR-002).
    #[error("`{name}` is given by {} for its own `base_url`, and the address or its `Host` is of another server", file.display())]
    CredentialElsewhere { name: String, file: PathBuf },
}

/// What the values of `auth` say, in the order they are looked at.
fn texts_of(auth: &Auth) -> Vec<&String> {
    match auth {
        Auth::None => Vec::new(),
        Auth::Basic { username, password } => vec![username, password],
        Auth::Bearer { token } => vec![token],
        Auth::ApiKey { name, value, .. } => vec![name, value],
    }
}

impl Draft {
    /// In no folder. Opens the files of its body, which can take a while.
    pub fn outgoing(&self) -> Result<Outgoing, DraftProblem> {
        self.read(None).map(|(outgoing, _)| outgoing)
    }

    /// With what its folders give, and how long it may take. Opens the files of its body too.
    pub fn outgoing_in(&self, given: Inherited) -> Result<(Outgoing, Limits), DraftProblem> {
        self.read(Some(given))
    }

    /// What goes together: nothing is replaced nor opened yet.
    pub(crate) fn whole(&self, given: Option<Inherited>) -> Result<Whole, DraftProblem> {
        let own: Vec<Row> = self
            .headers
            .iter()
            .map(|row| Row {
                name: row.name.trim().to_owned(),
                ..row.clone()
            })
            .filter(|row| !row.name.is_empty() || row.value.as_ref().is_some_and(|v| !v.is_empty()))
            .collect();
        let in_a_folder = given.is_some();
        let given = given
            .unwrap_or_default()
            .with(&own, self.auth.as_ref(), &self.options);
        let written = self.address.trim();
        let address = match &given.base_url {
            Some(base) if written.starts_with('/') => {
                format!("{}{written}", base.trim_end_matches('/'))
            }
            None if written.starts_with('/') && in_a_folder => return Err(DraftProblem::NoBaseUrl),
            Some(_) | None => written.to_owned(),
        };
        let is_authorization = |row: &Row| row.name.eq_ignore_ascii_case("authorization");
        if given.auth != Auth::None && given.headers.iter().any(is_authorization) {
            return Err(DraftProblem::TwoCredentials);
        }
        Ok(Whole { address, given })
    }

    fn read(&self, given: Option<Inherited>) -> Result<(Outgoing, Limits), DraftProblem> {
        let Whole { address, given } = self.whole(given)?;
        let headers: Vec<(String, String)> = given
            .headers
            .into_iter()
            .map(|row| (row.name, row.value.unwrap_or_default()))
            .collect();

        let texts = [&address]
            .into_iter()
            .chain(self.path.values())
            .chain(headers.iter().map(|(_, value)| value))
            .chain(texts_of(&given.auth))
            .chain(self.body.iter().flat_map(content::values_of));
        content::check_variables(texts)?;

        for credential in given.credentials {
            if !credential.is_for(&address) {
                return Err(DraftProblem::CredentialElsewhere {
                    name: credential.name,
                    file: credential.folder.file.clone(),
                });
            }
        }

        // What it holds is a variable, which has no value here.
        if given.auth != Auth::None {
            return Err(DraftProblem::AuthNotYet);
        }

        // A brace after the path is a character as any other.
        let (path, query) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
        let address = fill_path(path, &self.path)? + &as_it_reads(query);

        let is_type = |name: &str| name.eq_ignore_ascii_case("content-type");
        let given_type = headers.iter().find(|(name, _)| is_type(name));
        let written = match &self.body {
            None => Written::default(),
            Some(body) => {
                let given_type = given_type.map(|(_, value)| value.as_str());
                content::write(body, given.beside.as_ref(), given_type)?
            }
        };
        // A header says what the body is, unless it is in parts: then it lacks what separates
        // them.
        let in_parts = matches!(self.body, Some(Body::Multipart { .. }));
        let own_type = written
            .content_type
            .filter(|_| in_parts || given_type.is_none())
            .map(|own| ("Content-Type".to_owned(), own));
        let instead = own_type.is_some();
        let headers: Vec<_> = own_type
            .into_iter()
            .chain(
                headers
                    .into_iter()
                    .filter(|(name, _)| !(instead && is_type(name))),
            )
            .collect();
        let outgoing = Outgoing::new(&self.method, &address, &headers, written.payload)?;
        let seconds = |given: Option<u32>| given.map(|n| Duration::from_secs(n.into()));
        let usual = Limits::default();
        let limits = Limits {
            connect: seconds(given.connect_timeout).unwrap_or(usual.connect),
            whole: seconds(given.timeout).or(usual.whole),
        };
        Ok((outgoing, limits))
    }
}

/// A tab with what its folders give.
pub(crate) struct Whole {
    /// After the `base_url`, if it goes there.
    pub address: String,
    pub given: Together,
}

/// `query` with what would not arrive as it reads encoded: a `%` that encodes nothing, which a
/// server may refuse, and the characters that whoever reads an address takes out of it.
pub(crate) fn as_it_reads(query: &str) -> String {
    let encodes = |after: &str| {
        let digits = after.as_bytes().get(..2);
        digits.is_some_and(|two| two.iter().all(u8::is_ascii_hexdigit))
    };
    let mut whole = String::with_capacity(query.len());
    for (at, letter) in query.char_indices() {
        match letter {
            '%' if !encodes(&query[at + 1..]) => whole.push_str("%25"),
            '\t' => whole.push_str("%09"),
            '\n' => whole.push_str("%0A"),
            '\r' => whole.push_str("%0D"),
            letter => whole.push(letter),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use spelaion_files::FileOf;

    use super::*;
    use crate::collections::{CollectionsFolder, Content, Part};

    fn draft(address: &str) -> Draft {
        Draft {
            method: "POST".into(),
            address: address.into(),
            ..Draft::default()
        }
    }

    fn with_body(kind: fn(Content) -> Body, text: &str) -> Draft {
        let content = Content::Text {
            text: text.to_owned(),
            variables: true,
        };
        Draft {
            body: Some(kind(content)),
            ..draft("http://a")
        }
    }

    fn off(name: &str, value: &str) -> Row {
        Row {
            enabled: false,
            ..Row::new(name, value)
        }
    }

    fn refused(draft: &Draft) -> DraftProblem {
        draft.outgoing().map(|_| ()).unwrap_err()
    }

    #[test]
    fn a_body_says_what_it_is_unless_a_header_does() {
        for (kind, said) in [
            (Body::Json as fn(Content) -> Body, "application/json"),
            (Body::Xml, "application/xml"),
            (Body::Text, "text/plain; charset=utf-8"),
        ] {
            let sent = with_body(kind, "a\r\nb").outgoing().unwrap();
            assert_eq!(sent.headers["content-type"], said);
            assert_eq!(sent.body.read(), b"a\nb");
            // Nothing written is no body, of any type.
            let sent = with_body(kind, "").outgoing().unwrap();
            assert!(!sent.headers.contains_key("content-type"));
        }
        let mut own = with_body(Body::Json, "{}");
        own.headers = vec![Row::new("content-TYPE", "application/vnd.a+json")];
        let sent = own.outgoing().unwrap();
        let types = sent.headers.get_all("content-type");
        assert_eq!(
            types.iter().collect::<Vec<_>>(),
            ["application/vnd.a+json"],
            "one, and the person's"
        );
        own.headers = vec![off("Content-Type", "text/csv")];
        let sent = own.outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
    }

    #[test]
    fn a_row_that_is_turned_off_is_not_sent_nor_read() {
        let mut draft = draft("http://a");
        draft.headers = vec![
            Row::new("X-A", "1"),
            off("X-A", "2"),
            Row::new(" X-A ", "3"),
            Row::new("", ""),
            off("not a name", "{{token}}"),
        ];
        let sent = draft.outgoing().unwrap();
        let values = sent.headers.get_all("x-a");
        assert_eq!(values.iter().collect::<Vec<_>>(), ["1", "3"]);

        draft.headers.push(Row::new("", "a value for nobody"));
        let name = String::new();
        let problem = OutgoingProblem::NotHeaderName { name };
        assert_eq!(refused(&draft), DraftProblem::Outgoing(problem));
    }

    #[test]
    fn a_variable_is_never_sent_as_text() {
        let variable = |name: &str| DraftProblem::Variable { name: name.into() };
        for (address, expected) in [
            ("https://{{host}}/a", variable("host")),
            ("https://a/{{id}}?k={{key}}", variable("id")),
            ("https://a/{id}?k={{key}}", variable("key")),
            ("https://a/{{ id }}", DraftProblem::Mistyped),
            (
                "localhost:3000",
                DraftProblem::Outgoing(OutgoingProblem::NotAddress),
            ),
        ] {
            assert_eq!(refused(&draft(address)), expected);
        }
        let body = with_body(Body::Text, "{\"token\": \"{{token}}\"}");
        assert_eq!(refused(&body), variable("token"));
        let mut header = draft("https://a");
        header.headers = vec![Row::new("Authorization", "Bearer {{token}}")];
        assert_eq!(refused(&header), variable("token"));
        let mut path = draft("https://a/{id}");
        path.path = BTreeMap::from([("id".into(), "{{id}}".into())]);
        assert_eq!(refused(&path), variable("id"));
    }

    /// What the folders `c` and `c/d` give, from these `_folder.toml`.
    fn given(outer: &str, inner: &str) -> Inherited {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("apis/c/d");
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in [("../_folder.toml", outer), ("_folder.toml", inner)] {
            let text = format!("schema_version = 1\n{text}");
            std::fs::write(folder.join(file), text).unwrap();
        }
        CollectionsFolder::new(dir.path(), FileOf::Person)
            .given_in("c/d")
            .unwrap()
    }

    #[test]
    fn what_the_folders_give_goes_with_it() {
        let outer = r#"base_url = "http://a/v1/"
            headers = [{ name = "X-A", value = "outer" }, { name = "X-B", value = "outer" }]
            options = { timeout = 9, connect_timeout = 3 }"#;
        let inner = r#"headers = [{ name = "x-a", value = "inner" }]
            options = { timeout = 5 }"#;
        let mut draft = draft("/users/{id}?q=1");
        draft.path = BTreeMap::from([("id".into(), "7".into())]);
        draft.headers = vec![off("X-B", ""), Row::new("X-C", "own")];
        let (sent, limits) = draft.outgoing_in(given(outer, inner)).unwrap();
        assert_eq!(sent.target, "/v1/users/7?q=1");
        assert_eq!(sent.headers["x-a"], "inner");
        assert_eq!(sent.headers["x-c"], "own");
        assert!(!sent.headers.contains_key("x-b"), "a row turned it off");
        assert_eq!(limits.connect, Duration::from_secs(3));
        assert_eq!(limits.whole, Some(Duration::from_secs(5)));

        draft.options.timeout = Some(1);
        draft.address = "http://b/whole".into();
        draft.path.clear();
        let (sent, limits) = draft.outgoing_in(given(outer, inner)).unwrap();
        assert_eq!(
            (sent.server.name(), sent.target.as_str()),
            ("b".into(), "/whole")
        );
        assert_eq!(limits.whole, Some(Duration::from_secs(1)));
    }

    #[test]
    fn a_folder_cannot_have_it_sent_without_what_it_asks_for() {
        let refused = |draft: &Draft, outer: &str| {
            let sent = draft.outgoing_in(given(outer, ""));
            sent.map(|_| ()).unwrap_err()
        };
        let variable = |name: &str| DraftProblem::Variable { name: name.into() };
        let auth = "auth = { type = \"bearer\", token = \"{{token}}\" }";
        assert_eq!(refused(&draft("/x"), ""), DraftProblem::NoBaseUrl);
        assert_eq!(
            refused(&draft("/x"), "base_url = \"{{base}}/v1\""),
            variable("base")
        );
        assert_eq!(refused(&draft("http://a"), auth), variable("token"));
        let header = "headers = [{ name = \"X-A\", value = \"{{a}}\" }]";
        assert_eq!(refused(&draft("http://a"), header), variable("a"));

        let mut own = draft("http://a");
        own.headers = vec![Row::new("authorization", "x")];
        assert_eq!(refused(&own, auth), DraftProblem::TwoCredentials);
        own.auth = Some(Auth::None);
        let (sent, _) = own.outgoing_in(given(auth, "")).unwrap();
        assert_eq!(sent.headers["authorization"], "x");
        own.headers.clear();
        own.auth = Some(Auth::Bearer {
            token: "literal".into(),
        });
        assert_eq!(refused(&own, ""), DraftProblem::AuthNotYet);
    }

    #[test]
    fn what_may_be_secret_in_a_folder_goes_only_to_its_server() {
        let gives = |base: &str, header: &str| {
            format!("{base}\nheaders = [{{ name = \"{header}\", value = \"hunter2\" }}]")
        };
        let base = "base_url = \"https://api.test/v1\"";
        let is_stopped = |address: &str, outer: &str, inner: &str| {
            let sent = draft(address).outgoing_in(given(outer, inner));
            match sent.map(|_| ()) {
                Err(DraftProblem::CredentialElsewhere { name, file }) => {
                    assert!(file.ends_with("_folder.toml"));
                    assert!(!name.is_empty());
                    true
                }
                Ok(()) => false,
                other => panic!("{other:?}"),
            }
        };
        for header in ["Authorization", "Cookie", "X-Api-Key", "X-Auth"] {
            let outer = gives(base, header);
            for address in [
                "/x",
                "https://api.test/other",
                "HTTPS://API.test:443/",
                // A `\\` ends the server's name, as a `/` does.
                "https://api.test\\@other.test/",
            ] {
                assert!(!is_stopped(address, &outer, ""), "{header}, {address}");
            }
            for address in [
                "http://api.test/v1/x",
                "https://api.test:8443/v1/x",
                "https://api.test.evil.example/v1/x",
                "https://other.test/?https://api.test/v1",
            ] {
                assert!(is_stopped(address, &outer, ""), "{header}, {address}");
            }
            // A folder in it that is of another server does not take it there.
            let elsewhere = "base_url = \"https://other.test\"";
            assert!(is_stopped("/x", &outer, elsewhere), "{header}");
            assert!(!is_stopped("https://api.test/x", &outer, elsewhere));
            // One that does not say where it may go.
            assert!(is_stopped("https://api.test/x", &gives("", header), ""));
        }
        // The `Host` says which of the servers that are there it is for.
        let to_host = |host: &str, outer: &str, inner: &str| {
            let mut sent = draft("https://api.test/x");
            sent.headers = vec![Row::new("host", host)];
            sent.headers.retain(|_| !host.is_empty());
            let sent = sent.outgoing_in(given(outer, inner));
            match sent.map(|_| ()) {
                Err(DraftProblem::CredentialElsewhere { .. }) => true,
                Ok(()) => false,
                other => panic!("{other:?}"),
            }
        };
        let outer = gives(base, "X-Api-Key");
        for host in ["api.test", "API.test", "api.test:443"] {
            assert!(!to_host(host, &outer, ""), "{host}");
        }
        for host in [
            "other.test",
            "api.test:8443",
            "api.test@other.test",
            "api.test.",
        ] {
            assert!(to_host(host, &outer, ""), "{host}");
        }
        let host = "{ name = \"Host\", value = \"other.test\" }";
        let inner = format!("headers = [{host}]");
        assert!(to_host("", &outer, &inner), "another folder's");
        assert!(!to_host("api.test", &outer, &inner));
        // Who gives the credential can say that it is for another one of the same place.
        let own = outer.replace("headers = [", &format!("headers = [{host}, "));
        assert!(!to_host("", &own, ""));
        assert!(to_host("third.test", &own, ""));

        let plain = gives(base, "X-Team");
        assert!(!to_host("other.test", &plain, ""));
        assert!(!is_stopped("https://other.test/", &plain, ""));

        // The request's own goes where the person says, and takes the place of the folder's.
        let mut own = draft("https://other.test/");
        own.headers = vec![Row::new("authorization", "mine")];
        let (sent, _) = own
            .outgoing_in(given(&gives(base, "Authorization"), ""))
            .unwrap();
        assert_eq!(sent.headers["authorization"], "mine");
        own.headers = vec![off("Authorization", "")];
        assert!(
            own.outgoing_in(given(&gives(base, "Authorization"), ""))
                .is_ok()
        );
    }

    #[test]
    fn a_body_can_say_that_it_has_no_variables() {
        let mut draft = with_body(Body::Text, "{{ this }}");
        assert_eq!(refused(&draft), DraftProblem::Mistyped);
        if let Some(Body::Text(Content::Text { variables, .. })) = &mut draft.body {
            *variables = false;
        }
        assert_eq!(draft.outgoing().unwrap().body.read(), b"{{ this }}");
    }

    #[test]
    fn a_file_that_is_not_there_is_named_before_anything_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("there.bin").display().to_string();
        let gone = dir.path().join("gone.bin").display().to_string();
        std::fs::write(&there, [0, 1, 2]).unwrap();
        let part = |file: &str| Part {
            name: "f".into(),
            value: None,
            file: Some(file.into()),
            content_type: None,
            enabled: true,
            description: None,
        };
        let of = |file: &str| {
            let file = || file.to_owned();
            [
                Body::File { file: file() },
                Body::Json(Content::File { file: file() }),
                Body::Multipart {
                    parts: vec![part(&there), part(&file())],
                },
            ]
            .map(|body| Draft {
                body: Some(body),
                ..draft("http://a")
            })
        };
        for (sent, said) in of(&there).iter().zip([None, Some("application/json")]) {
            let sent = sent.outgoing().unwrap();
            assert_eq!(sent.body.read(), [0, 1, 2]);
            let says = sent
                .headers
                .get("content-type")
                .map(|v| v.to_str().unwrap());
            assert_eq!(says, said);
        }
        for (name, problem) in [
            (gone.as_str(), BodyFileProblem::NotThere),
            ("there.bin", BodyFileProblem::NotWhole),
            ("", BodyFileProblem::NoName),
        ] {
            for draft in of(name) {
                let file = name.to_owned();
                let problem = problem.clone();
                assert_eq!(refused(&draft), DraftProblem::BodyFile { file, problem });
            }
        }
        // What is looked at first is what says nothing of the disk.
        let mut elsewhere = of(&gone);
        elsewhere[0].address = "http://{{host}}".into();
        let name = "host".to_owned();
        assert_eq!(refused(&elsewhere[0]), DraftProblem::Variable { name });
        for draft in of("{{file}}") {
            let name = "file".to_owned();
            assert_eq!(refused(&draft), DraftProblem::Variable { name });
        }
    }

    #[test]
    fn a_body_in_parts_says_what_separates_them_once() {
        let part = Part {
            name: "a".into(),
            value: Some("1".into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        };
        let mut draft = draft("http://a");
        draft.body = Some(Body::Multipart { parts: vec![part] });
        for headers in [
            vec![],
            vec![Row::new("content-type", "multipart/form-data")],
        ] {
            draft.headers = headers;
            let sent = draft.outgoing().unwrap();
            let types: Vec<_> = sent.headers.get_all("content-type").iter().collect();
            assert_eq!(types.len(), 1);
            let boundary = types[0]
                .to_str()
                .unwrap()
                .split_once("; boundary=")
                .unwrap();
            let body = String::from_utf8(sent.body.read()).unwrap();
            assert!(body.starts_with(&format!("--{}\r\n", boundary.1)), "{body}");
        }
        draft.headers = vec![Row::new("Content-Type", "application/json")];
        assert_eq!(refused(&draft), DraftProblem::TypeOfParts);
        draft.body = Some(Body::Multipart { parts: vec![] });
        let sent = draft.outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
    }

    #[test]
    fn what_a_draft_holds_is_not_shown_to_debug() {
        let mut draft = draft("http://a/hunter2");
        draft.headers = vec![Row::new("Authorization", "hunter2")];
        assert!(!format!("{draft:?}").contains("hunter2"));
    }

    /// The page reads the same file, and shows these rows for these addresses
    /// (`apps/desktop/scripts/address.test.mjs`).
    #[test]
    fn what_is_sent_is_what_the_rows_of_the_address_say() {
        #[derive(serde::Deserialize)]
        struct Case {
            typed: String,
            query: Vec<(String, Option<String>)>,
            #[serde(default)]
            path: BTreeMap<String, String>,
            /// The address as the page writes it when every row is written again.
            written: String,
            /// The path and the query, as they go.
            sent: String,
        }
        let cases = include_str!("../../tests/fixtures/addresses.json");
        let cases: Vec<Case> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() > 15);
        for case in cases {
            for (address, exact) in [(&case.typed, true), (&case.written, false)] {
                let mut draft = draft(address);
                draft.path = case.path.clone();
                let sent = draft.outgoing().unwrap().target;
                if exact {
                    assert_eq!(sent, case.sent.as_str(), "{address}");
                }
                // Read as servers do, which take `name` for `name=`.
                let query = sent.query().unwrap_or_default();
                let read: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
                let rows: Vec<(String, String)> = case
                    .query
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone().unwrap_or_default()))
                    .collect();
                assert_eq!(read, rows, "{address}");
            }
        }
    }
}
