//! A tab as a cURL command: what would be sent, with its variables as they are written.

use std::collections::BTreeMap;

use url::{Url, form_urlencoded};

use super::Shell;
use super::words::write;
use crate::collections::{
    ApiKeyPlace, Auth, Beside, Body, Content, Inherited, Part, Row, around_variables, fill_path,
    is_same_server, variables_in,
};
use crate::secrets::Hiding;
use crate::send::{Draft, DraftProblem, as_it_reads, sent_parts, written_form};

/// Whether a copy has what may be secret in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secrets {
    Hidden,
    /// The person asked for them.
    Shown,
}

/// A command to be copied. It may have a secret, if it was asked for: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// What is not in it, by its name: `HIDDEN` is in its place.
    pub hidden: Vec<String>,
}

/// In the place of a secret. It means nothing to a shell, to an address nor to a JSON.
const HIDDEN: &str = "HIDDEN";

/// `draft` as a command for `shell`, with what its folders give. It opens nothing and sends
/// nothing. A variable that is left is `{{name}}` in it.
pub fn copy_as_curl(
    draft: &Draft,
    given: Option<Inherited>,
    shell: Shell,
    secrets: Secrets,
) -> Result<Copied, DraftProblem> {
    let whole = draft.whole(given, |_| false)?;
    let address = whole.address();
    let given = whole.given;
    if secrets == Secrets::Shown {
        // The one that a send would stop is not written to go there either.
        for credential in &given.credentials {
            let own = credential.folder.base_url.as_deref();
            let goes_after_it =
                draft.address.trim().starts_with('/') && own == given.base_url.as_deref();
            if !(goes_after_it || is_same_server(&address, own)) || !credential.is_for_its_host() {
                return Err(DraftProblem::CredentialElsewhere {
                    name: credential.name.clone(),
                    file: credential.folder.file.clone(),
                });
            }
        }
    }

    let mut hiding = Hiding::new(HIDDEN);
    let mut headers = given.headers;
    let mut path = draft.path.clone();
    if secrets == Secrets::Hidden {
        // By its name: once it is in the address it has none.
        path.retain(|name, _| address.contains(&format!("{{{name}}}")));
        for (name, value) in &mut path {
            *value = hiding.value(name, value);
        }
    }
    let mut address = with_path(&address, &path)?;
    let mut user = None;
    match given.auth {
        Auth::None => {}
        Auth::Basic { username, password } => user = Some((username, password)),
        Auth::Bearer { token } => {
            headers.push(Row::new("Authorization", format!("Bearer {token}")))
        }
        Auth::ApiKey { name, value, place } => {
            // Whatever it is called, it is a secret.
            let value = match secrets {
                Secrets::Hidden => hiding.key(&name, &value),
                Secrets::Shown => value,
            };
            match place {
                ApiKeyPlace::Header => headers.push(Row::new(name, value)),
                ApiKeyPlace::Query => {
                    let sign = if address.contains('?') { '&' } else { '?' };
                    address = format!("{address}{sign}{}={}", encoded(&name), encoded(&value));
                }
            }
        }
    }
    let mut body = draft.body.clone();
    if secrets == Secrets::Hidden {
        address = hiding.address(&address);
        hiding.rows(&mut headers);
        user = user.map(|(name, password)| {
            // Some services have their key as the user.
            let name = hiding.name(&name, &name);
            (name, hiding.value("password", &password))
        });
        if let Some(body) = &mut body {
            hiding.body(body);
        }
    }

    let word = |text: &str| text.to_owned();
    let program = match shell {
        // In Windows PowerShell `curl` is another command.
        Shell::PowerShell => "curl.exe",
        Shell::Bash | Shell::Cmd => "curl",
    };
    let mut groups = vec![vec![word(program), address.clone()]];
    // Its signs for several addresses: here they are letters.
    if address.contains(['[', ']', '{', '}']) {
        groups[0].insert(1, word("--globoff"));
    }
    let body = body
        .as_ref()
        .map(|body| with_body(body, given.beside.as_ref()));
    let (own_type, body) = body.unwrap_or_default();
    let usual = if body.is_empty() { "GET" } else { "POST" };
    match draft.method.as_str() {
        "HEAD" if body.is_empty() => groups.push(vec![word("--head")]),
        method if method == usual => {}
        method => groups.push(vec![word("--request"), word(method)]),
    }
    if let Some((name, password)) = user {
        groups.push(vec![word("--user"), format!("{name}:{password}")]);
    }
    let is_type = |row: &Row| row.name.eq_ignore_ascii_case("content-type");
    if !headers.iter().any(is_type)
        && let Some(own) = own_type
    {
        groups.push(vec![word("--header"), format!("Content-Type:{own}")]);
    }
    for row in headers {
        let is_said_by_curl = is_type(&row)
            && matches!(draft.body, Some(Body::Multipart { .. }))
            && row.value.as_deref().unwrap_or_default().trim() == "multipart/form-data";
        if is_said_by_curl {
            continue;
        }
        // With nothing after the colon, cURL would not send it.
        let written = match row.value.as_deref().unwrap_or_default() {
            "" => format!("{};", row.name),
            value => format!("{}: {value}", row.name),
        };
        groups.push(vec![word("--header"), written]);
    }
    groups.extend(body);
    Ok(Copied {
        text: write(&groups, shell),
        hidden: hiding.hidden,
    })
}

/// A value as a query or a form has it. A variable is encoded once it is replaced.
fn encoded(value: &str) -> String {
    around_variables(value, |text| {
        form_urlencoded::byte_serialize(text.as_bytes()).collect()
    })
}

/// `address` as it is sent, with the values that its path has. One that is not there yet stays
/// as `{name}`.
fn with_path(address: &str, values: &BTreeMap<String, String>) -> Result<String, DraftProblem> {
    let address = &address[..address.find('#').unwrap_or(address.len())];
    let (path, query) = address.split_at(address.find('?').unwrap_or(address.len()));
    let mut path = path.to_owned();
    let is_known = |value: &String| !value.is_empty() && variables_in(value).0 == 0;
    if variables_in(&path).0 == 0 && values.values().all(is_known) {
        path = fill_path(&path, values).or_else(|problem| match problem {
            crate::collections::PathProblem::NoValue { .. } => Ok(path),
            problem => Err(problem),
        })?;
    } else {
        for (name, value) in values.iter().filter(|(_, value)| !value.is_empty()) {
            // One of the path is not one of the environment: `{id}` is in `{{id}}` too.
            let (from, marked) = (format!("{{{name}}}"), format!("\0{name}\0"));
            path = path
                .replace(&format!("{{{from}}}"), &marked)
                .replace(&from, value)
                .replace(&marked, &format!("{{{from}}}"));
        }
    }
    let whole = path + &as_it_reads(query);
    Ok(match Url::parse(&whole) {
        // `{` would be encoded in a path.
        Ok(url) if !whole.contains(['{', '}']) => url.into(),
        Ok(_) | Err(_) => whole.replace(' ', "%20"),
    })
}

/// A file of a body, by its whole path: who runs the command may be anywhere.
fn whole_path(file: &str, beside: Option<&Beside>) -> String {
    beside.map_or_else(|| file.to_owned(), |b| b.at(file).display().to_string())
}

/// What `body` says it is, as a header has it after its colon, and its options.
fn with_body(body: &Body, beside: Option<&Beside>) -> (Option<&'static str>, Vec<Vec<String>>) {
    let option = |name: &str, value: String| vec![vec![name.to_owned(), value]];
    let of_a_file = |file: &str| option("--data-binary", format!("@{}", whole_path(file, beside)));
    let of_content = |content: &Content, own: &'static str| match content {
        Content::Text { text, .. } if text.is_empty() => (None, Vec::new()),
        Content::Text { text, .. } => {
            let text = text.replace("\r\n", "\n");
            (Some(own), option("--data-raw", text))
        }
        Content::File { file } => (Some(own), of_a_file(file)),
    };
    match body {
        Body::Json(content) => of_content(content, " application/json"),
        Body::Xml(content) => of_content(content, " application/xml"),
        Body::Text(content) => of_content(content, " text/plain; charset=utf-8"),
        // What cURL says a body is, unless it is told.
        Body::Form { fields } => {
            let form = written_form(fields, encoded);
            let form = form.map(|form| option("--data-raw", form));
            (None, form.unwrap_or_default())
        }
        Body::Multipart { parts } => {
            let parts = sent_parts(parts).map(|part| of_a_part(part, beside));
            (None, parts.collect())
        }
        // With nothing after its colon it is not sent.
        Body::File { file } => (Some(""), of_a_file(file)),
    }
}

fn of_a_part(part: &Part, beside: Option<&Beside>) -> Vec<String> {
    let Part {
        name,
        value,
        file,
        content_type,
        ..
    } = part;
    let quoted = |text: &str| {
        let text = text.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{text}\"")
    };
    let value = value.as_deref().unwrap_or_default();
    let content_type = content_type.as_deref().filter(|says| !says.is_empty());
    match (file, content_type) {
        (Some(file), says) => {
            let says = says.unwrap_or("application/octet-stream");
            let path = quoted(&whole_path(file, beside));
            vec!["--form".to_owned(), format!("{name}=@{path};type={says}")]
        }
        (None, Some(says)) => {
            let written = format!("{name}={};type={says}", quoted(value));
            vec!["--form".to_owned(), written]
        }
        (None, None) => vec!["--form-string".to_owned(), format!("{name}={value}")],
    }
}

#[cfg(test)]
mod tests {
    use spelaion_files::FileOf;

    use super::*;
    use crate::collections::CollectionsFolder;
    use crate::curl::{Pasted, read_curl};

    fn draft(method: &str, address: &str) -> Draft {
        Draft {
            method: method.into(),
            address: address.into(),
            ..Draft::default()
        }
    }

    fn copied(draft: &Draft, shell: Shell, secrets: Secrets) -> Copied {
        let copied = copy_as_curl(draft, None, shell, secrets);
        copied.unwrap_or_else(|error| panic!("{error}"))
    }

    /// What the command says, read again.
    fn again(copied: &Copied) -> Pasted {
        let pasted = read_curl(&copied.text, None).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(pasted.left_out, [], "{}", copied.text);
        pasted
    }

    fn text(text: &str) -> Content {
        Content::Text {
            text: text.into(),
            variables: true,
        }
    }

    fn part(name: &str, value: Option<&str>, file: Option<&str>, says: Option<&str>) -> Part {
        Part {
            name: name.into(),
            value: value.map(str::to_owned),
            file: file.map(str::to_owned),
            content_type: says.map(str::to_owned),
            enabled: true,
            description: None,
        }
    }

    #[test]
    fn a_command_is_read_as_the_request_it_was_in_every_shell() {
        let nasty = "it's \"a\" \\ $x `y` %z% ^ & | <ñ>\n{{v}}";
        let json = format!("{{\"a\": \"{}\"}}", nasty.replace('"', "\\\""));
        let bodies = [
            None,
            Some(Body::Json(text(&json))),
            Some(Body::Xml(text("<a b='c'>\"d\"</a>"))),
            Some(Body::Form {
                fields: vec![Row::new("a b", "1&2=3%"), Row::new("c", "ñ \"{}\"")],
            }),
            Some(Body::Multipart {
                parts: vec![
                    part("a", Some("@x;y=\"z\"\\"), None, None),
                    part(
                        "b",
                        Some("<x;\"y\"\\"),
                        None,
                        Some("text/plain; charset=utf-8"),
                    ),
                    part("c", None, Some("/a b/\"c\";d,e.png"), Some("image/png")),
                ],
            }),
            Some(Body::Json(Content::File {
                file: "/a b/c.json".into(),
            })),
            Some(Body::File {
                file: "/a b/c.bin".into(),
            }),
        ];
        for body in bodies {
            for (method, shell) in ["GET", "POST", "PURGE"]
                .into_iter()
                .flat_map(|method| Shell::ALL.map(|shell| (method, shell)))
            {
                let mut draft = draft(method, "https://a.test/b c?q={{q}}&r=%C3%B1#top");
                draft.headers = vec![Row::new("X-A", "it's \"1\"; %PATH%"), Row::new("X-B", "")];
                draft.body.clone_from(&body);
                let copied = copied(&draft, shell, Secrets::Shown);
                let pasted = again(&copied);
                assert_eq!(pasted.shell, shell, "{}", copied.text);
                assert_eq!(pasted.method, method, "{}", copied.text);
                assert_eq!(pasted.address, "https://a.test/b%20c?q={{q}}&r=%C3%B1");
                let is_of_the_body = |row: &&Row| row.name.eq_ignore_ascii_case("content-type");
                let of_the_body = pasted.headers.iter().find(is_of_the_body);
                assert!(pasted.headers.ends_with(&draft.headers), "{}", copied.text);
                let content = |file: &str| Content::File { file: file.into() };
                match (&body, &pasted.body) {
                    // cURL has files, and not what is in them.
                    (Some(Body::Json(Content::File { file })), Some(now)) => {
                        assert_eq!(*now, Body::File { file: file.clone() });
                        assert_eq!(content(file), content("/a b/c.json"));
                        let said = of_the_body.and_then(|row| row.value.as_deref());
                        assert_eq!(said, Some("application/json"));
                    }
                    (was, now) => assert!(was == now, "{}", copied.text),
                }
            }
        }
    }

    #[test]
    fn secrets_are_hidden_unless_they_are_asked_for() {
        let mut draft = draft("POST", "https://a.test/?token=hunter2&page=1");
        draft.headers = vec![
            Row::new("Authorization", "Bearer hunter2"),
            Row::new("Cookie", "sid=hunter2"),
            Row::new("X-Page", "{{page}}"),
        ];
        draft.body = Some(Body::Json(text(
            r#"{"password": "hunter2", "user": "ana"}"#,
        )));
        for shell in Shell::ALL {
            let hidden = copied(&draft, shell, Secrets::Hidden);
            assert!(!hidden.text.contains("hunter2"), "{}", hidden.text);
            assert_eq!(
                hidden.hidden,
                ["token", "Authorization", "Cookie", "password"]
            );
            let pasted = again(&hidden);
            assert_eq!(pasted.address, "https://a.test/?token=HIDDEN&page=1");
            let body = Body::Json(text(r#"{"password": "HIDDEN", "user": "ana"}"#));
            assert!(pasted.body == Some(body));
            let shown = copied(&draft, shell, Secrets::Shown);
            assert_eq!(shown.text.matches("hunter2").count(), 4);
            assert_eq!(shown.hidden, [""; 0]);
        }
    }

    #[test]
    fn a_secret_is_hidden_wherever_it_is() {
        const TOKEN: &str = "ghp_hunter20123456789abcd";
        let with = |change: &dyn Fn(&mut Draft)| {
            let mut draft = draft("POST", "https://a.test/x");
            change(&mut draft);
            for shell in Shell::ALL {
                let hidden = copied(&draft, shell, Secrets::Hidden);
                assert!(!hidden.text.contains("hunter2"), "{}", hidden.text);
                assert!(!hidden.hidden.is_empty(), "{}", hidden.text);
                let told = hidden.hidden.concat();
                assert!(!told.contains("hunter2"), "{told}");
            }
            copied(&draft, Shell::Bash, Secrets::Hidden)
        };
        let body = |text: &str| Some(Body::Text(self::text(text)));
        let path = |address: &str, value: &str| {
            with(&|draft| {
                draft.address = address.into();
                draft.path = [("token".to_owned(), value.to_owned())].into();
            })
        };
        let reset = path("https://a.test/reset/{token}/x", "hunter2");
        assert_eq!(again(&reset).address, "https://a.test/reset/HIDDEN/x");
        let reset = path("https://a.test/{token}/{{a}}", "{{a}}hunter2");
        assert_eq!(again(&reset).address, "https://a.test/HIDDEN/{{a}}");
        for text in [
            "Authorization: Bearer hunter2",
            "user=ana&password=a,hunter2",
            "password: correct horse hunter2",
            r#"{"query":"mutation { login(password: \"hunter2\") { id } }"}"#,
            r#"{"payload":"{\"password\":\"hunter2\"}"}"#,
            r#"{password: "hunter2"}"#,
            "<credentials><value>hunter2</value></credentials>",
            "[default]\naws_secret_access_key = hunter2",
            "[INFO] GET https://b.test/?token=hunter2 200",
            "{user=ana, password=hunter2}",
        ] {
            with(&|draft| draft.body = body(text));
        }
        with(&|draft| draft.headers = vec![Row::new(TOKEN, "1")]);
        with(&|draft| draft.address = format!("https://a.test/?{TOKEN}"));
        with(&|draft| {
            draft.auth = Some(Auth::Basic {
                username: TOKEN.into(),
                password: String::new(),
            });
        });
        // An API key, whatever the name that its server gives it.
        for place in [ApiKeyPlace::Header, ApiKeyPlace::Query] {
            let copied = with(&|draft| {
                draft.auth = Some(Auth::ApiKey {
                    name: "X-Team".into(),
                    value: "hunter2".into(),
                    place,
                });
            });
            assert_eq!(copied.hidden, ["X-Team"]);
        }
        // Its variables are what a person has to fill, and stay.
        let mut draft = draft("GET", "https://a.test/{token}");
        draft.path = [("token".to_owned(), "{{token}}".to_owned())].into();
        let copied = copied(&draft, Shell::Bash, Secrets::Hidden);
        assert_eq!(again(&copied).address, "https://a.test/{{token}}");
        assert_eq!(copied.hidden, [""; 0]);
    }

    #[test]
    fn a_field_with_a_variable_is_encoded_around_it() {
        let mut draft = draft("POST", "https://a.test/");
        let fields = vec![
            Row::new("note", "R&D {{year}} 100%=x"),
            Row::new("b", "{{ no"),
        ];
        draft.body = Some(Body::Form { fields });
        let copied = copied(&draft, Shell::Bash, Secrets::Shown);
        let written = "'note=R%26D+{{year}}+100%25%3Dx&b=%7B%7B+no'";
        assert!(copied.text.contains(written), "{}", copied.text);
        assert!(again(&copied).body == draft.body);
    }

    #[test]
    fn what_is_written_is_easy_to_read() {
        let copied = |draft: &Draft, shell| copied(draft, shell, Secrets::Hidden).text;
        let mut get = draft("GET", "https://a.test/users/{id}?page=2");
        assert_eq!(
            copied(&get, Shell::Bash),
            "curl --globoff 'https://a.test/users/{id}?page=2'"
        );
        get.path = [("id".to_owned(), "a/b".to_owned())].into();
        assert_eq!(
            copied(&get, Shell::PowerShell),
            "curl.exe 'https://a.test/users/a%2Fb?page=2'"
        );
        get.path = [("id".to_owned(), "{{id}}".to_owned())].into();
        get.address = "https://a.test/{id}/{{id}}".into();
        let written = copied(&get, Shell::Bash);
        assert_eq!(written, "curl --globoff 'https://a.test/{{id}}/{{id}}'");
        let mut put = draft("PUT", "https://a.test/a");
        put.headers = vec![Row::new("Accept", "text/csv")];
        put.body = Some(Body::Json(text("{\"a\": 1}")));
        assert_eq!(
            copied(&put, Shell::Bash),
            "curl https://a.test/a \\\n  --request PUT \\\n  --header 'Content-Type: application/json' \\\n  --header 'Accept: text/csv' \\\n  --data-raw '{\"a\": 1}'"
        );
        assert_eq!(
            copied(&put, Shell::PowerShell),
            "& { $PSNativeCommandArgumentPassing = 'Legacy'\ncurl.exe https://a.test/a `\n  --request PUT `\n  --header 'Content-Type: application/json' `\n  --header 'Accept: text/csv' `\n  --data-raw '{\\\"a\\\": 1}'\n}"
        );
        assert_eq!(
            copied(&put, Shell::Cmd),
            "curl https://a.test/a ^\n  --request PUT ^\n  --header ^\"Content-Type: application/json^\" ^\n  --header ^\"Accept: text/csv^\" ^\n  --data-raw ^\"{^\\^\"a^\\^\": 1}^\""
        );
        assert_eq!(
            copied(&draft("HEAD", "https://a.test"), Shell::Cmd),
            "curl https://a.test/ ^\n  --head"
        );
    }

    #[test]
    fn what_the_folders_give_is_copied_and_a_credential_goes_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("apis/c")).unwrap();
        let gives = "schema_version = 1\nbase_url = \"{{base}}/v1\"\nheaders = [{ name = \"X-Api-Key\", value = \"hunter2\" }]\n[auth]\ntype = \"basic\"\nusername = \"ana\"\npassword = \"{{password}}\"\n";
        std::fs::write(dir.path().join("apis/c/_folder.toml"), gives).unwrap();
        let folder = CollectionsFolder::new(dir.path(), FileOf::Person);
        let copied = |draft: &Draft, secrets| {
            let given = folder.given_in("c").unwrap();
            copy_as_curl(draft, Some(given), Shell::Bash, secrets).map(|copied| copied.text)
        };
        let mut own = draft("POST", "/users");
        own.body = Some(Body::File {
            file: "../a.bin".into(),
        });
        let said = copied(&own, Secrets::Shown).unwrap_or_default();
        assert!(
            said.starts_with("curl --globoff '{{base}}/v1/users' \\\n  --user 'ana:{{password}}'")
        );
        assert!(said.contains("'X-Api-Key: hunter2'") && said.contains(" Content-Type: "));
        let file = dir.path().join("apis").join("c").join("..").join("a.bin");
        assert!(said.contains(&format!("@{}", file.display())), "{said}");

        let elsewhere = |refused| matches!(refused, Err(DraftProblem::CredentialElsewhere { .. }));
        own.headers = vec![Row::new("Host", "other.test")];
        assert!(elsewhere(copied(&own, Secrets::Shown)));
        own.headers.clear();
        own.address = "https://other.test/".into();
        assert!(elsewhere(copied(&own, Secrets::Shown)));
        let said = copied(&own, Secrets::Hidden).unwrap_or_default();
        assert!(said.contains("'X-Api-Key: HIDDEN'"));
    }
}
