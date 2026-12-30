//! A tab as a cURL command: what would be sent, with its variables as they are written.

use super::Shell;
use super::words::write;
use crate::collections::{Beside, Body, Content, Inherited, Part, Row};
use crate::copied::{Copied, Resolved, Secrets, encoded, resolve, whole_path};
use crate::send::{Draft, DraftProblem, sent_parts, written_form};

/// `draft` as a command for `shell`, with what its folders give. It opens nothing and sends
/// nothing. A variable that is left is `{{name}}` in it.
pub fn copy_as_curl(
    draft: &Draft,
    given: Option<Inherited>,
    shell: Shell,
    secrets: Secrets,
) -> Result<Copied, DraftProblem> {
    let Resolved {
        address,
        user,
        headers,
        body,
        beside,
        hidden,
    } = resolve(draft, given, secrets)?;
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
    let body = body.as_ref().map(|body| with_body(body, beside.as_ref()));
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
        hidden,
    })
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
        // `resolve` gives it as the JSON or the address that it is sent as.
        Body::Graphql(_) => (None, Vec::new()),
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
    use crate::collections::{ApiKeyPlace, Auth, CollectionsFolder, GraphQl, GraphQlDocument};
    use crate::curl::{Pasted, read_curl};
    use crate::graphql::GraphQlProblem;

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

    /// A signature is made when it is sent: neither it nor what makes it is copied.
    #[test]
    fn what_signs_a_request_is_never_copied() {
        let mut draft = draft("GET", "https://a.test/?page=1");
        draft.auth = Some(Auth::Aws {
            access_key: "hunter2-access".into(),
            secret_key: "hunter2-secret".into(),
            session_token: Some("hunter2-token".into()),
            region: "eu-west-1".into(),
            service: "s3".into(),
        });
        for shell in Shell::ALL {
            for secrets in [Secrets::Hidden, Secrets::Shown] {
                let copied = copied(&draft, shell, secrets);
                assert!(!copied.text.contains("hunter2"), "{}", copied.text);
                assert_eq!(copied.hidden, ["Authorization"]);
                let row = Row::new("Authorization", "AWS4-HMAC-SHA256 HIDDEN");
                assert!(again(&copied).headers == [row], "{}", copied.text);
            }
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
        // Whatever it looks like, when it goes with no password.
        let key = with(&|draft| {
            draft.auth = Some(Auth::Basic {
                username: "hunter2".into(),
                password: String::new(),
            });
        });
        assert_eq!(key.hidden, ["username"]);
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
    fn what_a_graphql_server_is_asked_is_copied_as_it_is_sent() {
        let query = "query A($a: Int) { a(b: \"it's {{b}} &\", c: $a) }";
        let variables = "{\"a\": {{a}}, \"password\": \"hunter2\", \"pin\": 9071}";
        let asked = |method: &str, document: GraphQlDocument| Draft {
            body: Some(Body::Graphql(GraphQl {
                document,
                query_variables: Some(variables.into()),
                operation: Some("A".into()),
                variables: true,
            })),
            ..draft(method, "https://a.test/g?x=1")
        };
        let here = || GraphQlDocument::Query {
            query: query.into(),
        };
        for shell in Shell::ALL {
            let shown = copied(&asked("POST", here()), shell, Secrets::Shown);
            let sent = format!(
                "{{\"query\":{},\"variables\":{variables},\"operationName\":\"A\"}}",
                serde_json::Value::from(query)
            );
            assert!(again(&shown).body == Some(Body::Json(text(&sent))));

            let shown = copied(&asked("GET", here()), shell, Secrets::Shown);
            let pasted = again(&shown);
            assert!(pasted.body.is_none());
            let start = "https://a.test/g?x=1&query=query%20A%28%24a";
            assert!(pasted.address.starts_with(start), "{}", pasted.address);
            for left in ["{{b}}", "{{a}}", "&variables=", "&operationName=A"] {
                assert!(pasted.address.contains(left), "{}", pasted.address);
            }
            for method in ["GET", "POST"] {
                let hidden = copied(&asked(method, here()), shell, Secrets::Hidden);
                for secret in ["hunter2", "9071"] {
                    assert!(!hidden.text.contains(secret), "{}", hidden.text);
                }
                assert_eq!(hidden.hidden, ["password", "pin"]);
            }
        }
        // A variable can have a fragment.
        let query = "{{fields}}\nquery One { a { ...F } }".to_owned();
        let mut draft = asked("POST", GraphQlDocument::Query { query });
        if let Some(Body::Graphql(says)) = &mut draft.body {
            says.operation = None;
        }
        let shown = copied(&draft, Shell::Bash, Secrets::Shown);
        assert!(shown.text.contains("{{fields}}"), "{}", shown.text);
        // What is no variable there is none in the command.
        let mut draft = asked("GET", here());
        if let Some(Body::Graphql(says)) = &mut draft.body {
            says.variables = false;
            says.query_variables = None;
        }
        let shown = copied(&draft, Shell::Bash, Secrets::Shown);
        assert!(shown.text.contains("%7B%7Bb%7D%7D"), "{}", shown.text);
        // What a file has is not in a command.
        let file = || "a.graphql".to_owned();
        let draft = asked("POST", GraphQlDocument::File { file: file() });
        let refused = copy_as_curl(&draft, None, Shell::Bash, Secrets::Hidden);
        assert_eq!(
            refused.map(|_| ()).unwrap_err(),
            DraftProblem::GraphQl(GraphQlProblem::CopiedFromFile { file: file() })
        );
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
