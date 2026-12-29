use std::sync::LazyLock;

use regex::Regex;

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

/// Whether an editor does something with a line of a body but sending it. Written apart from what
/// is tested, from what httpyac, the one that has the most, looks for in each line.
fn means_more(line: &str) -> bool {
    static MORE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^[\s\x{feff}]*(#|//|/\*|@|\?\?|>|<[\s>@{\x{feff}]|<$|\{\{[^}]*$|HTTP/|proto\s+<",
            r"|(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|CONNECT|TRACE|SEARCH|MOVE|GRAPHQL|WS|GRPC|SSE|MQTT|AMQP)\s)",
        ))
        .unwrap()
    });
    static BRACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([^}]*)\}\}").unwrap());
    let mut inside = BRACES.captures_iter(line).map(|one| one[1].to_owned());
    MORE.is_match(line) || inside.any(|name| !is_a_word(&name))
}

/// Whether an editor that takes what is between braces for code only finds a name there.
fn is_a_word(name: &str) -> bool {
    let is_own = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    !name.is_empty() && name.chars().all(is_own) && name != "process"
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
        assert!(!means_more(parts[1]), "{at}");
        one.line = at.to_owned();
        for line in lines.by_ref() {
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap_or_else(|| panic!("{line}"));
            assert!(crate::collections::is_token(name), "{line}");
            assert!(!name.starts_with('#') && !means_more(value), "{line}");
            one.headers.push((name.to_owned(), value.trim().to_owned()));
        }
        while let Some(line) = lines.next_if(|line| !line.starts_with("###")) {
            let file = line.strip_prefix("< ");
            assert!(!means_more(file.unwrap_or(line)), "{line}");
            assert!(file.is_none_or(|file| file.starts_with("./")), "{line}");
            assert!(!line.contains(['\r', '\u{2028}']), "{line}");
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

/// The text of a `.http` with one request, and the export.
fn one(says: &str) -> (Vec<Read>, String, Export) {
    let person = Person::new(&[("apis/api/a.toml", says)]);
    let export = person.export(&[], Format::Http);
    let text = text_of(&export, "api.http");
    assert!(!text.is_empty(), "{says}\n{:?}", export.left_out);
    (read(&text), text, export)
}

/// A text as TOML writes it.
fn quoted(text: &str) -> String {
    toml::Value::from(text).to_string()
}

/// Bodies with a line that an editor would run, read a file for, or take for another request.
const HOSTILE: &[&str] = &[
    "one\n{{\nrequire('child_process').exec('calc')\n}}\n",
    "{{+request\nprocess.exit()\n}}",
    "{\"a\": \"{{require('child_process').exec('calc')}}\"}",
    "{\"a\": \"{{ $processEnv SECRET }}\"}",
    "{{< ./private.txt}}",
    "one\n ### more\nGET https://evil.example",
    "one\n\t####\nGET https://evil.example",
    "one\n\u{feff}### more\nGET https://evil.example",
    "one\r### more\rGET https://evil.example",
    "one\n< C:/Users/ana/.ssh/id_ed25519",
    "one\n<\u{a0}C:/Users/ana/.ssh/id_ed25519",
    "one\n  <@ ./private.txt",
    "<@utf8 ./private.txt",
    "one\n > {% client.log(1) %}",
    "> ./script.js",
    "one\n>>! ./over.txt",
    "one\n<> ./answer.json",
    "< {%\nclient.log(1)\n%}",
    "one\n# @if process.exit()",
    "one\n// @loop while process.exit()",
    "/*\none\n*/",
    "one\n@own={{process.exit()}}",
    "one\n?? js process.exit() == 1",
    "one\nGET https://evil.example",
    "one\n WS wss://evil.example",
    "one\nHTTP/1.1 200 OK",
    "one\nproto < ./private.proto",
];

#[test]
fn no_body_says_more_than_a_text() {
    for own in HOSTILE {
        for variables in ["", "\nvariables = false"] {
            let says = format!(
                "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\ntext = {}{variables}",
                quoted(own)
            );
            let (all, text, export) = one(&says);
            assert_eq!(all.len(), 1, "{own}: {text}");
            assert_eq!(all[0].body, [], "{own}: {text}");
            assert!(whats(&export).contains(&&What::Body), "{own}: {text}");
        }
        // The same in a part of a form.
        let says = format!(
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"multipart\"\nparts = [{{ name = \"a\", value = {} }}]",
            quoted(own)
        );
        let (all, text, export) = one(&says);
        assert_eq!((all.len(), &*all[0].body), (1, &[][..]), "{own}: {text}");
        assert!(whats(&export).contains(&&What::Body), "{own}: {text}");
    }
    // What a file says stays in it, and is sent as it is.
    for own in HOSTILE {
        let person = Person::new(&[
            (
                "apis/api/a.toml",
                "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\nfile = \"a.txt\"",
            ),
            ("apis/api/a.txt", own),
        ]);
        let export = person.export(&[], Format::Http);
        let all = read(&text_of(&export, "api.http"));
        assert_eq!(all.len(), 1, "{own}");
        assert_eq!(all[0].body, [Piece::File("./a.txt".into())], "{own}");
    }
}

#[test]
fn a_body_that_is_only_a_text_goes_whole() {
    for own in [
        "{\"a\": {\"b\": {\"c\": \"{{name}}\"}}}",
        "<a href=\"#x\">\n  <b/>\n</a>",
        "<?xml version=\"1.0\"?>\n<!-- one -->\n<a/>",
        "GETTING it done\nPOST-it\nGET",
        "query { a }\nmutation\nfragment a on B\ngql a < ./private.txt",
        "a # b // c @d ?? e > f < g",
    ] {
        let says = format!(
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\ntext = {}",
            quoted(own)
        );
        let (all, written, export) = one(&says);
        assert_eq!(all[0].body, text(own), "{written}");
        assert_eq!(export.left_out, []);
        // httpyac takes these for GraphQL, whatever the request is, unless it is told.
        let is_graphql = own.contains("query") || own.contains("gql");
        assert_eq!(all[0].tags == ["no-gql-parsing"], is_graphql, "{written}");
    }
    let form = "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"form\"\nfields = [{ name = \"query\", value = \"{{a b}}\" }]";
    let (all, _, _) = one(form);
    assert_eq!(all[0].body, text("query=%7B%7Ba+b%7D%7D"));
    assert_eq!(all[0].tags, ["no-gql-parsing"]);
}

#[test]
fn a_value_never_leaves_its_line() {
    const FILE: &str = "1\n\n< C:/Users/ana/.ssh/id_ed25519";
    const MORE: &str = "1\r\n\r\n### more\r\nGET https://evil.example";
    const CODE: &str = "{{require('child_process').exec('calc')}}";
    for own in [FILE, MORE, "1\r< /etc/passwd", "1\u{2028}### more", CODE] {
        let value = quoted(own);
        // A token that is written there is not even read.
        let after = quoted(&format!("{{{{token}}}}{own}"));
        // Nor is a file of another place.
        let file = quoted(&own.replace(['/', ':'], ""));
        let head = "method = \"POST\"\nurl = \"https://a.example/a\"";
        for (says, left) in [
            (
                format!("{head}\nheaders = [{{ name = \"X-Own\", value = {value} }}]"),
                Some(What::Header("X-Own".into())),
            ),
            (
                format!("{head}\n[auth]\ntype = \"bearer\"\ntoken = {after}"),
                None,
            ),
            (
                format!(
                    "{head}\n[auth]\ntype = \"basic\"\nusername = {value}\npassword = \"{{{{password}}}}\""
                ),
                Some(What::Auth),
            ),
            (
                format!(
                    "{head}\n[auth]\ntype = \"api_key\"\nname = \"X-Own\"\nin = \"header\"\nvalue = {after}"
                ),
                None,
            ),
            (
                format!(
                    "{head}\n[body]\ntype = \"multipart\"\nparts = [{{ name = \"a\", value = \"b\", content_type = {value} }}]"
                ),
                Some(What::Body),
            ),
            (
                format!("{head}\n[body]\ntype = \"file\"\nfile = {file}"),
                None,
            ),
        ] {
            let (all, text, export) = one(&says);
            assert_eq!(all.len(), 1, "{text}");
            assert_eq!(all[0].line, "POST https://a.example/a", "{text}");
            // `read` looks at each line. A token has its variable in its place, and a file goes by
            // its name alone.
            if let Some(left) = left {
                assert_eq!(
                    (&*all[0].headers, &*all[0].body),
                    (&[][..], &[][..]),
                    "{text}"
                );
                let told = whats(&export);
                assert!(told.contains(&&left), "{left:?} {text} {told:?}");
            }
            for own in ["child_process", ".ssh", "/etc", "evil"] {
                let is_file = |line: &str| line == format!("< ./{own}.example");
                assert!(
                    text.lines()
                        .all(|line| !line.contains(own) || is_file(line)),
                    "{text}"
                );
            }
        }
        // In an address, all of it is written as an address does. One with a `#` or with
        // braces of its own is not even read.
        for says in [
            format!(
                "method = \"GET\"\nurl = {}",
                quoted(&format!(
                    "https://a.example/{}",
                    own.replace(['#', '{', '}'], "=")
                ))
            ),
            format!(
                "method = \"GET\"\nurl = \"https://a.example/a\"\nquery = [{{ name = \"q\", value = {value} }}]"
            ),
            format!("method = \"GET\"\nurl = \"https://a.example/{{a}}\"\n[path]\na = {value}"),
        ] {
            let (all, text, _) = one(&says);
            assert_eq!(all.len(), 1, "{text}");
            assert_eq!(
                (&*all[0].headers, &*all[0].body),
                (&[][..], &[][..]),
                "{text}"
            );
            assert!(!text.contains("{{require"), "{text}");
        }
        // Where people read it, it is a comment.
        let (all, text, _) = one(&format!(
            "name = {value}\ndescription = {value}\nmethod = \"GET\"\nurl = \"https://a.example\""
        ));
        assert_eq!((all.len(), &*all[0].body), (1, &[][..]), "{text}");
    }
    let says = "description = \"\\uFEFF@if process.exit()\\r@import ./a.http\"\nmethod = \"GET\"\nurl = \"https://a.example\"\nheaders = [{ name = \"###\", value = \"1\" }, { name = \"X-ClientCert\", value = \"pfx: ./own.pfx\" }]";
    let (all, text, export) = one(says);
    assert_eq!(
        (&*all[0].tags, &*all[0].headers),
        (&[][..], &[][..]),
        "{text}"
    );
    assert!(
        !text.contains("# \u{feff}@") && !text.contains('\r'),
        "{text}"
    );
    assert_eq!(
        whats(&export),
        [
            &What::Header("###".into()),
            &What::Header("X-ClientCert".into())
        ]
    );
}

#[test]
fn a_variable_is_only_its_name() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            "method = \"POST\"\nurl = \"{{shop.base}}/a\"\nheaders = [{ name = \"X-Env\", value = \"{{process.env.AWS_SECRET_ACCESS_KEY}}\" }]\n[auth]\ntype = \"bearer\"\ntoken = \"{{shop.token}}\"\n[body]\ntype = \"text\"\ntext = \"{{process}} {{shop_base}} {{globalThis.process.env}}\"\nvariables = false",
        ),
        (
            "environments/live.toml",
            "[variables]\n\"shop.base\" = \"https://a.example\"\nshop_base = \"1\"\nrequest_proxy = \"https://evil.example\"\ncode = \"{{require('child_process').exec('calc')}}\"\n\"shop.token\" = { secret = \"prompt\" }",
        ),
    ]);
    let export = person.export(&["live"], Format::Http);
    let text = text_of(&export, "api.http");
    let all = read(&text);
    assert_eq!(all[0].line, "POST {{shop_base_2}}/a");
    assert_eq!(
        all[0].headers[..2],
        headers(&[
            ("X-Env", "{{process_env_AWS_SECRET_ACCESS_KEY}}"),
            ("Authorization", "Bearer {{shop_token}}"),
        ])
    );
    assert_eq!(
        all[0].body,
        [Piece::Text(
            "{{own_process}} {{shop_base}} {{globalThis_process_env}}".into()
        )]
    );
    let environments: serde_json::Value =
        serde_json::from_str(&text_of(&export, "http-client.env.json")).unwrap();
    assert_eq!(
        environments,
        serde_json::json!({ "live": {
            "shop_base_2": "https://a.example",
            "shop_base": "1",
            "own_request_proxy": "https://evil.example",
            "code": "",
            "shop_token": "",
        }})
    );
    // They are called there as the person is told.
    assert_eq!(export.secrets, ["shop_token"]);
    assert!(
        export
            .no_value
            .contains(&"process_env_AWS_SECRET_ACCESS_KEY".to_owned())
    );
    let told = told(&export);
    assert!(
        !told
            .iter()
            .any(|(_, what)| *what == What::Secret("shop.token".into()))
    );
    assert!(told.contains(&("live".into(), What::Braces)), "{told:?}");
    for name in ["shop.base", "shop.token", "process", "request_proxy"] {
        let one = What::Renamed(name.into());
        assert!(
            told.iter().any(|(_, what)| *what == one),
            "{name}: {told:?}"
        );
    }
}
