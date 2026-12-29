use super::*;

/// A request as the grammar of the format reads it: <https://github.com/JetBrains/http-request-in-editor-spec>.
#[derive(Debug, Default, PartialEq)]
struct Read {
    name: String,
    comments: Vec<String>,
    /// What is after a `# @`.
    tags: Vec<String>,
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<Piece>,
}

/// A line of a body: what it says, or the file whose bytes go there.
#[derive(Debug, PartialEq, Clone)]
enum Piece {
    Text(String),
    File(String),
}

/// Reads the whole of a file: anything that the grammar has no place for is an error.
fn read(text: &str) -> Vec<Read> {
    let mut found: Vec<Read> = Vec::new();
    let mut lines = text.lines().peekable();
    assert!(text.starts_with("###"), "{text}");
    while let Some(line) = lines.next() {
        let name = line.strip_prefix("###").unwrap_or_else(|| panic!("{line}"));
        let mut one = Read {
            name: name.trim().to_owned(),
            ..Read::default()
        };
        let mut at = lines.next().unwrap();
        while let Some(comment) = at.strip_prefix('#') {
            assert!(!comment.starts_with('#'), "{at}");
            match comment.trim_start().strip_prefix('@') {
                Some(tag) => one.tags.push(tag.to_owned()),
                None => one.comments.push(comment.trim_start().to_owned()),
            }
            at = lines.next().unwrap();
        }
        let parts: Vec<&str> = at.split(' ').collect();
        assert_eq!(parts.len(), 2, "{at}");
        let methods = "GET HEAD POST PUT DELETE CONNECT PATCH OPTIONS TRACE";
        assert!(methods.split(' ').any(|one| one == parts[0]), "{at}");
        one.line = at.to_owned();
        for line in lines.by_ref() {
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap_or_else(|| panic!("{line}"));
            assert!(crate::collections::is_token(name), "{line}");
            one.headers.push((name.to_owned(), value.trim().to_owned()));
        }
        while let Some(line) = lines.next_if(|line| !line.starts_with("###")) {
            assert!(!line.starts_with('>') && !line.starts_with("<>"), "{line}");
            assert!(!line.starts_with("<@"), "{line}");
            let file = line.strip_prefix("< ");
            one.body.push(file.map_or_else(
                || Piece::Text(line.to_owned()),
                |file| Piece::File(file.to_owned()),
            ));
        }
        while one.body.last() == Some(&Piece::Text(String::new())) {
            one.body.pop();
        }
        found.push(one);
    }
    found
}

fn text(says: &str) -> Vec<Piece> {
    says.lines().map(|line| Piece::Text(line.into())).collect()
}

fn headers(says: &[(&str, &str)]) -> Vec<(String, String)> {
    let one = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    says.iter().map(one).collect()
}

#[test]
fn each_request_has_all_that_it_is_sent_with() {
    let person = Person::new(SHOP);
    let export = person.export(&["live"], Format::Http);
    assert_eq!(export.files(), ["shop.http", "http-client.env.json"]);
    let all = read(&text_of(&export, "shop.http"));
    let one = |name: &str| all.iter().find(|one| one.name == name).unwrap();
    assert_eq!(all.len(), 5);

    let search = one("Orders / Search");
    assert_eq!(search.comments, ["With *all* of it:", "", "- one", "- two"]);
    assert_eq!(search.tags, ["no-redirect"]);
    assert_eq!(
        search.line,
        "GET {{base}}/v2/customers/{{customer}}/orders/{{kind}}?status=open%20%26%20paid&note=a%2Bb%3D100%25%20%231&name%20of%20it=ñandú&expand&empty="
    );
    assert_eq!(
        search.headers,
        headers(&[("Accept", "application/json"), ("X-Api-Key", "{{api_key}}")])
    );
    assert_eq!(search.body, []);

    let create = one("Orders / Create an order");
    assert_eq!(create.tags, [""; 0]);
    assert_eq!(
        create.headers,
        headers(&[
            ("Authorization", "Basic ana {{password}}"),
            ("Content-Type", "application/json"),
        ])
    );
    assert_eq!(
        create.body,
        text("{\n  \"z\": 1.10,\n  \"a\": [\"{{customer}}\", {\"b\": null}]\n}")
    );

    let login = one("Log in");
    assert_eq!(
        login.line,
        "POST https://login.shop.example/token?key={{api_key}}"
    );
    assert_eq!(login.body, text("user=a%26b%3Dc+d&scope={{scope}}"));

    let upload = one("Upload");
    let mut parts = text(
        "--boundary\nContent-Disposition: form-data; name=\"note\"\nContent-Type: text/markdown\n\n{{note}}\n--boundary\nContent-Disposition: form-data; name=\"photo\"; filename=\"photo.png\"\nContent-Type: image/png\n",
    );
    parts.push(Piece::Text(String::new()));
    parts.push(Piece::File("./photo.png".into()));
    parts.push(Piece::Text("--boundary--".into()));
    assert_eq!(upload.body, parts);
    assert_eq!(
        upload.headers[1],
        (
            "Content-Type".into(),
            "multipart/form-data; boundary=boundary".into()
        )
    );

    let purge = What::Method("PURGE".into());
    assert!(told(&export).contains(&("Shop / A template".into(), purge)));

    let environments: serde_json::Value =
        serde_json::from_str(&text_of(&export, "http-client.env.json")).unwrap();
    assert_eq!(
        environments,
        serde_json::json!({
            "Live": {
                "base": "https://api.shop.example",
                "customer": "42",
                "password": "",
                "price": "5 $",
                "token": "",
            }
        })
    );
}

#[test]
fn a_text_is_never_read_as_something_else() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            r####"
name = "A name\n### GET https://evil.example"
description = "@no-log\n### GET https://evil.example\n < /etc/passwd"
method = "POST"
url = "https://a.example/a b"
[body]
type = "text"
text = "one\n### GET https://evil.example\n"
[options]
timeout = 30
connect_timeout = 5
"####,
        ),
        (
            "apis/api/b.toml",
            r#"
method = "POST"
url = "https://a.example/b"
[body]
type = "text"
text = "< /etc/passwd"
"#,
        ),
        (
            "apis/api/c.toml",
            r#"
method = "POST"
url = "https://a.example/c"
[body]
type = "multipart"
parts = [{ name = "a\"\r\nb", value = "> {% client.log(1) %}" }]
"#,
        ),
        (
            "apis/api/d.toml",
            r#"
method = "POST"
url = "https://a.example/d"
[body]
type = "multipart"
parts = [{ name = "a\"b", value = "--boundary--" }]
"#,
        ),
        (
            "apis/api/e.toml",
            r#"
method = "POST"
url = "https://a.example/e"
[auth]
type = "basic"
username = "ana maria"
password = "{{password}}"
[body]
type = "json"
file = "e.json"
"#,
        ),
        ("apis/api/e.json", "[1,\n2]"),
    ]);
    let export = person.export(&[], Format::Http);
    let all = read(&text_of(&export, "api.http"));
    assert_eq!(all.len(), 5, "{all:#?}");
    let evil = all
        .iter()
        .find(|one| one.name.starts_with("A name"))
        .unwrap();
    assert_eq!(evil.tags, ["timeout 30", "connection-timeout 5"]);
    assert_eq!(evil.line, "POST https://a.example/a%20b");
    assert_eq!(evil.body, []);
    assert_eq!(all[1].body, []);
    assert_eq!(all[2].body, []);
    let parts = text(
        "--boundary-boundary\nContent-Disposition: form-data; name=\"a%22b\"\n\n--boundary--\n--boundary-boundary--",
    );
    assert_eq!(all[3].body, parts);
    assert_eq!(all[4].body, text("[1,\n2]"));
    let whats = whats(&export);
    assert_eq!(
        whats,
        [&What::Body, &What::Body, &What::Body, &What::Auth],
        "{:#?}",
        export.left_out
    );
}

#[test]
fn one_with_secrets_is_read_too() {
    let export = super::secrets::person().export(&["live", "test"], Format::Http);
    assert_eq!(read(&text_of(&export, &export.files()[0])).len(), 7);
}
