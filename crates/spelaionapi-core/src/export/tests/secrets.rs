use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::*;

/// One in each place that a secret can be written in.
const WRITTEN: [&str; 24] = [
    "in-a-header-1111",
    "in-a-turned-off-header-2222",
    "in-a-folders-header-3333",
    "in-the-query-4444",
    "in-the-path-5555",
    "in-a-json-6666",
    "in-an-xml-7777",
    "in-a-form-8888",
    "in-a-part-9999",
    "in-a-text-1010",
    "in-an-environment-1212",
    "in-a-referer-1313",
    "in-a-description-1414",
    "in-a-comment-1515",
    "in-a-cookie-1616",
    "beside-a-variable-1717",
    "in-a-file-1818",
    "in-a-json-of-a-json-1919",
    "in-an-address-of-a-json-2020",
    "in-a-row-description-2121",
    "in-another-environment-2323",
    "in-a-base-address-2424",
    "in-a-field-of-no-variables-2525",
    "in-a-folder-description-2626",
];

/// With the shape of one, wherever they are.
const SHAPED: [&str; 3] = [
    "ghp_abcdefghijklmnop0123456789",
    "sk_live_abcdefghijklmnop",
    "AKIAABCDEFGHIJKLMNOP",
];

pub(super) fn person() -> Person {
    Person::new(&[
        (
            "apis/api/_folder.toml",
            r##"
name = "Shop ghp_abcdefghijklmnop0123456789"
description = "Password: in-a-folder-description-2626"
base_url = "{{base}}"
headers = [{ name = "X-Api-Key", value = "in-a-folders-header-3333" }]
[auth]
type = "basic"
username = "ana"
password = "beside-a-variable-1717{{suffix}}"
"##,
        ),
        (
            "apis/api/json.toml",
            r#"
# password: in-a-comment-1515
name = "Json"
description = """
Log in with **password**: in-a-description-1414
or with in-the-query-4444."""
method = "POST"
url = "/a/in-the-query-4444/{password}"
query = [
    { name = "api_key", value = "in-the-query-4444" },
    { name = "q", value = "sk_live_abcdefghijklmnop" },
]
headers = [
    { name = "Authorization", value = "Bearer in-a-header-1111" },
    { name = "X-Token", value = "in-a-turned-off-header-2222", enabled = false },
    { name = "Referer", value = "https://a.example/?token=in-a-referer-1313&b=1" },
    { name = "Cookie", value = "session=in-a-cookie-1616; theme=dark" },
    { name = "X-Note", value = "1", description = "token: in-a-row-description-2121" },
]
[path]
password = "in-the-path-5555"
[auth]
type = "none"
[body]
type = "json"
text = '''
{
  "password": "in-a-json-6666",
  "inside": "{\"token\": \"in-a-json-of-a-json-1919\"}",
  "back": "https://a.example/?access_token=in-an-address-of-a-json-2020",
  "user": "ana",
  "again": "in-a-header-1111"
}'''
"#,
        ),
        (
            "apis/api/xml.toml",
            r#"
method = "POST"
url = "/xml"
[body]
type = "xml"
text = "<a><password>in-an-xml-7777</password></a>"
"#,
        ),
        (
            "apis/api/form.toml",
            r#"
method = "POST"
url = "/form"
[body]
type = "form"
fields = [
    { name = "user", value = "ana" },
    { name = "password", value = "in-a-form-8888" },
]
"#,
        ),
        (
            "apis/api/parts.toml",
            r#"
method = "POST"
url = "/parts"
[body]
type = "multipart"
parts = [
    { name = "client_secret", value = "in-a-part-9999" },
    { name = "file", file = "key.pem" },
]
"#,
        ),
        ("apis/api/key.pem", "password=in-a-file-1818"),
        (
            "apis/api/text.toml",
            r#"
method = "POST"
url = "/text"
[body]
type = "text"
text = "token = in-a-text-1010"
"#,
        ),
        (
            "apis/api/template.toml",
            r#"
method = "POST"
url = "/template"
[body]
type = "text"
text = "{{#if}} password=in-a-field-of-no-variables-2525"
variables = false
"#,
        ),
        (
            "apis/api/from-a-file.toml",
            r#"
method = "POST"
url = "/file"
[body]
type = "json"
file = "body.json"
"#,
        ),
        (
            "apis/api/body.json",
            r#"{"a": 1, "password": "in-a-file-1818"}"#,
        ),
        (
            "environments/live.toml",
            r#"
description = "The key is AKIAABCDEFGHIJKLMNOP"
[variables]
base = "https://ana:in-a-base-address-2424@api.example"
password = "in-an-environment-1212"
session = "in-another-environment-2323"
user = "ana"
suffix = "1"
"#,
        ),
        (
            "environments/test.toml",
            r#"
[variables]
base = "https://test.example"
session = { secret = "prompt" }
"#,
        ),
    ])
}

/// Each way that `secret` could be read in a file.
fn forms(secret: &str) -> Vec<String> {
    let encoded = STANDARD.encode(secret);
    // Whatever is before it moves what base64 says.
    vec![
        secret.to_owned(),
        encoded.trim_end_matches('=').to_owned(),
        STANDARD.encode(format!("ana:{secret}")),
        secret.replace('-', "%2D"),
    ]
}

#[test]
fn no_secret_goes_out_in_any_format() {
    let person = person();
    for format in ALL {
        for chosen in [&[][..], &["live"], &["live", "test"]] {
            let export = person.export(chosen, format);
            let report = format!("{:?} {:?}", export.left_out, export.secrets);
            for secret in WRITTEN.iter().chain(&SHAPED) {
                for form in forms(secret) {
                    for (name, bytes) in files_of(&export) {
                        let text = String::from_utf8_lossy(&bytes);
                        assert!(!text.contains(&form), "{format:?} {name}: {form}\n{text}");
                        assert!(!name.contains(&form), "{format:?} {name}");
                    }
                    assert!(!report.contains(&form), "{format:?}: {form}\n{report}");
                }
            }
        }
    }
}

#[test]
fn where_a_secret_was_its_variable_is_and_the_person_is_told() {
    let person = person();
    for format in ALL {
        let export = person.export(&["live"], format);
        let texts: Vec<_> = files_of(&export).into_values().collect();
        let texts: Vec<_> = texts
            .iter()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        let all = texts.join("\n");
        let variables: Vec<&String> = export
            .left_out
            .iter()
            .filter_map(|one| match &one.what {
                What::Secret(name) => Some(name),
                _ => None,
            })
            .collect();
        assert!(!variables.is_empty());
        for name in variables {
            assert!(
                export.secrets.contains(name) || format == Format::OpenApi,
                "{name}"
            );
        }
        for name in &export.secrets {
            assert!(all.contains(name.as_str()), "{format:?}: {name}\n{all}");
        }
        // What is no secret stays.
        for own in ["theme", "\"user\"", "/template"] {
            assert!(all.contains(own), "{format:?}: {own}\n{all}");
        }
    }
}

#[test]
fn a_secret_has_one_variable_wherever_it_is() {
    let export = person().export(&[], Format::Postman);
    let text = text_of(&export, &export.files()[0]);
    // The one of the header is in the body too, and the one of the query in the path.
    assert!(text.contains("\"Bearer {{Authorization}}\""), "{text}");
    assert!(
        text.contains(r#"\"again\": \"{{Authorization}}\""#),
        "{text}"
    );
    assert!(text.contains("/a/{{api_key}}/"), "{text}");
    assert!(text.contains("api_key={{api_key}}"), "{text}");
    assert!(
        text.contains("session={{session_2}}; theme={{theme}}"),
        "{text}"
    );
}

#[test]
fn a_file_that_the_request_does_not_have_beside_it_is_not_read() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"file\"\nfile = \"big.bin\"",
        ),
        (
            "apis/api/b.toml",
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"file\"\nfile = \"none.bin\"",
        ),
        (
            "personal/apis/own/c.toml",
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"file\"\nfile = \"C:/Users/ana/.ssh/id_ed25519\"",
        ),
        (
            "personal/apis/own/d.toml",
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\nfile = \"../other/e.txt\"",
        ),
        ("personal/apis/other/e.txt", "of another collection"),
    ]);
    person.write_bytes("apis/api/big.bin", &vec![b'a'; 16 * 1024 * 1024 + 1]);
    let export = person.export(&[], Format::Files);
    assert_eq!(files_of(&export).len(), 2, "{:?}", files_of(&export).keys());
    assert_eq!(
        whats(&export),
        [
            &What::FileNotRead("big.bin".into()),
            &What::FileNotRead("none.bin".into())
        ]
    );
    for format in ALL {
        let export = person.folders().export("own", &[], format).unwrap();
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            for own in ["Users", "ana", ".ssh", "of another collection"] {
                assert!(!text.contains(own), "{format:?} {name}: {text}");
            }
        }
        let told = What::FileNotRead("id_ed25519".into());
        assert!(whats(&export).contains(&&told), "{:?}", export.left_out);
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_of_the_persons_is_not_followed() {
    let person = Person::new(&[(
        "apis/api/a.toml",
        "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\nfile = \"link.txt\"",
    )]);
    std::fs::write(person.at("private.txt"), "of the person").unwrap();
    let link = person.at("shop/.spelaion/apis/api/link.txt");
    std::os::unix::fs::symlink(person.at("private.txt"), link).unwrap();
    for format in ALL {
        let export = person.export(&[], format);
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("of the person"), "{name}: {text}");
        }
    }
}

#[test]
fn a_value_that_is_secret_in_one_environment_is_so_in_all() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            "method = \"GET\"\nurl = \"https://a.example\"\nquery = [{ name = \"q\", value = \"{{word}}\" }]\n[auth]\ntype = \"bearer\"\ntoken = \"{{pass}}\"",
        ),
        (
            "environments/one.toml",
            "[variables]\nword = \"plain-value-1\"\npass = \"only-the-use-says-it\"\nrepeated = \"only-the-use-says-it\"",
        ),
        (
            "environments/two.toml",
            "[variables]\nword = { secret = \"prompt\" }",
        ),
    ]);
    for format in ALL {
        let export = person.export(&["one"], format);
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("plain-value-1"), "{name}: {text}");
            assert!(!text.contains("only-the-use-says-it"), "{name}: {text}");
        }
    }
}

#[test]
fn what_would_still_have_a_secret_is_not_written() {
    // A method is not looked at: nothing can be in its place.
    let person = Person::new(&[(
        "apis/api/a.toml",
        "method = \"ghp_abcdefghijklmnop0123456789\"\nurl = \"https://a.example/a\"",
    )]);
    // An OpenAPI has no such method: neither it nor what is told of it have the secret.
    let export = person.export(&[], Format::OpenApi);
    for (name, bytes) in files_of(&export) {
        assert!(!String::from_utf8_lossy(&bytes).contains("ghp_"), "{name}");
    }
    assert!(
        whats(&export)
            .iter()
            .any(|one| matches!(one, What::Method(_)))
    );
    assert!(!format!("{:?}", export.left_out).contains("ghp_"));
    for format in [Format::Postman, Format::Files] {
        let done = person.folders().export(&person.id("api"), &[], format);
        assert!(
            matches!(done, Err(NotExported::StillSecret { .. })),
            "{format:?}"
        );
    }
}

#[test]
fn a_secret_that_is_the_name_of_something_goes_out_in_none() {
    const TOKEN: &str = "ghp_abcdefghijklmnop0123456789";
    let request = format!(
        r#"
method = "GET"
url = "https://a.example/{{{{{TOKEN}}}}}/{{{TOKEN}}}"
query = [{{ name = "{TOKEN}", value = "1" }}]
headers = [{{ name = "{TOKEN}", value = "1" }}]
[path]
{TOKEN} = "{{{{{TOKEN}}}}}"
[capture]
{TOKEN} = {{ on = "status" }}
"#
    );
    let environment = format!("[variables]\n{TOKEN} = \"1\"");
    let person = Person::new(&[
        (&*format!("apis/api/{TOKEN}/{TOKEN}.toml"), &*request),
        ("environments/live.toml", &*environment),
        (&*format!("environments/{TOKEN}.toml"), &*environment),
    ]);
    for format in ALL {
        let export = person.export(&["live", TOKEN], format);
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("ghp_"), "{format:?} {name}: {text}");
            assert!(!text.contains("{{{{"), "{format:?} {name}: {text}");
            assert!(!name.contains("ghp_"), "{format:?} {name}");
        }
        assert!(!format!("{:?}", export.left_out).contains("ghp_"));
        assert!(!format!("{:?}", (&export.secrets, &export.no_value)).contains("ghp_"));
    }
}

#[test]
fn a_secret_of_a_request_is_one_in_an_environment_too() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"json\"\ntext = '{\"password\": \"Summer2024!\", \"client_secret\": \"sesame\"}'",
        ),
        (
            "apis/api/b.toml",
            "method = \"GET\"\nurl = \"https://a.example\"\nheaders = [{ name = \"X-Both\", value = \"ana/Summer2024!/9\" }, { name = \"X-Also\", value = \"{{both}}\" }]",
        ),
        (
            "environments/live.toml",
            "[variables]\nadmin = \"Summer2024!\"\nboth = \"ana/Summer2024!/9\"\nplace = \"Madrid\"\nword = \"sesame\"",
        ),
        (
            "environments/test.toml",
            "[variables]\nboth = \"of-the-test-1\"",
        ),
    ]);
    for format in ALL {
        let export = person.export(&["live", "test"], format);
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("Summer2024!"), "{format:?} {name}: {text}");
            assert!(!text.contains("of-the-test-1"), "{format:?} {name}: {text}");
            assert!(!text.contains("sesame"), "{format:?} {name}: {text}");
        }
        if format != Format::OpenApi {
            let told = told(&export);
            let admin = ("live".to_owned(), What::Secret("admin".into()));
            assert!(told.contains(&admin), "{format:?}: {told:?}");
            assert!(export.secrets.contains(&"admin".to_owned()), "{format:?}");
            let texts: String = files_of(&export)
                .values()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                .collect();
            assert!(texts.contains("Madrid"), "{format:?}");
        }
    }
}

/// What a request has written, how an environment has the same, and what neither may have.
const WRITTEN_ANOTHER_WAY: [(&str, &str, &str); 14] = [
    ("user=ana&password=Summer%212024", "Summer!2024", "2024"),
    (
        "user=ana&password=Summer+of%212024",
        "Summer of!2024",
        "2024",
    ),
    ("user=ana&password=Summer%2521 2024", "Summer!", "Summer"),
    (
        r#"{"password": "Sum\"mer\\2024"}"#,
        r#"Sum"mer\2024"#,
        "2024",
    ),
    (r#"{"password": "Summer\u00212024"}"#, "Summer!2024", "2024"),
    (
        r#"{"a": "{\"password\": \"Sum\\\"mer2024\"}"}"#,
        r#"Sum"mer2024"#,
        "2024",
    ),
    (
        "<a><password>Sum&amp;mer2024</password></a>",
        "Sum&mer2024",
        "2024",
    ),
    (
        "<a><password>Sum&#x26;mer2024</password></a>",
        "Sum&mer2024",
        "2024",
    ),
    (
        "<a><password><![CDATA[Sum&mer2024]]></password></a>",
        "Sum&mer2024",
        "2024",
    ),
    (
        "see https://a.example/?token=Summer%212024",
        "Summer!2024",
        "2024",
    ),
    (
        "see https://ana:Summer%212024@a.example/",
        "Summer!2024",
        "2024",
    ),
    // `ana:Summer!2024`, whole and as the environment has it.
    ("password=YW5hOlN1bW1lciEyMDI0", "Summer!2024", "2024"),
    ("password=Summer!2024", "YW5hOlN1bW1lciEyMDI0", "YW5hOl"),
    // One that is too short to be looked for in any text.
    ("password=s%21m3", "s!m3", "s!m3"),
];

#[test]
fn a_secret_is_one_in_an_environment_however_each_has_it_written() {
    for (written, plain, part) in WRITTEN_ANOTHER_WAY {
        let mut cases = vec![(written.to_owned(), plain)];
        // The other way round: the request has it plain, and the environment has the other.
        if let Some((_, value)) = written.rsplit_once("password=") {
            cases.push((format!(r#"{{"password": "{plain}"}}"#), value));
        }
        for (written, value) in cases {
            let request = format!(
                "method = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"text\"\ntext = '{written}'"
            );
            let environment = format!("[variables]\nadmin = '{value}'\nplace = \"Madrid\"");
            let person = Person::new(&[
                ("apis/api/a.toml", &*request),
                ("environments/live.toml", &*environment),
            ]);
            for format in ALL {
                let export = person.export(&["live"], format);
                let about = format!("{format:?}: {written} and {value}");
                assert_eq!(export.requests, 1, "{about}");
                for (name, bytes) in files_of(&export) {
                    let text = String::from_utf8_lossy(&bytes);
                    assert!(!text.contains(part), "{about}, {name}: {text}");
                }
                if format != Format::OpenApi {
                    assert!(export.secrets.contains(&"admin".to_owned()), "{about}");
                    assert!(!export.secrets.contains(&"place".to_owned()), "{about}");
                }
            }
        }
    }
}

#[test]
fn a_variable_never_says_which_file_is_sent() {
    // An environment would choose any file of whoever sends it.
    let request =
        |body: &str| format!("method = \"POST\"\nurl = \"https://a.example\"\n[body]\n{body}");
    let (whole, json) = (
        request("type = \"file\"\nfile = \"{{which}}\""),
        request("type = \"json\"\nfile = \"a/{{which}}.json\""),
    );
    let part = request(
        "type = \"multipart\"\nparts = [{ name = \"a\", file = \"{{which}}\" }, { name = \"b\", file = \"{{no name}}\" }]",
    );
    let person = Person::new(&[
        ("apis/api/a.toml", &*whole),
        ("apis/api/b.toml", &*json),
        ("apis/api/c.toml", &*part),
        (
            "environments/live.toml",
            "[variables]\nwhich = \"../../../../Users/ana/.ssh/id_ed25519\"",
        ),
    ]);
    for format in ALL {
        let export = person.export(&["live"], format);
        assert_eq!(export.requests, 3, "{format:?}: {:?}", export.left_out);
        for (name, bytes) in files_of(&export) {
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("{{"), "{format:?} {name}: {text}");
        }
        assert!(whats(&export).contains(&&What::FileNotRead("{{which}}".into())));
    }
}

/// A place where a secret is hidden, or that does not go, with the files that have it.
type Hidden = (&'static str, &'static [(&'static str, &'static str)]);

const POST: &str = "method = \"POST\"\nurl = \"https://a.example\"\n";

/// Where no variable can be, so that nothing says it but a `…`, or a file that stays.
const HIDDEN: [Hidden; 23] = [
    (
        "a body of no variables",
        &[(
            "b",
            "[body]\ntype = \"text\"\ntext = \"{{#if}} password=Summer2024!\"\nvariables = false",
        )],
    ),
    (
        "the same, with more after it",
        &[(
            "b",
            "[body]\ntype = \"text\"\ntext = \"{{#if}} password=Summer2024! and more\"\nvariables = false",
        )],
    ),
    (
        "a description",
        &[("b", "description = \"Password: Summer2024!\"")],
    ),
    (
        "a description that goes on",
        &[(
            "b",
            "description = \"Password: Summer2024!, for the admin.\"",
        )],
    ),
    (
        "a description with marks",
        &[("b", "description = \"**Password**: **Summer2024!**\"")],
    ),
    (
        "a description that has an address",
        &[(
            "b",
            "description = \"See https://a.example/?token=Summer2024%21\"",
        )],
    ),
    (
        "a name that has an address",
        &[("b", "name = \"https://a.example/?token=Summer2024!\"")],
    ),
    (
        "a description of a row",
        &[(
            "b",
            "headers = [{ name = \"X-A\", value = \"1\", description = \"token: Summer2024!\" }]",
        )],
    ),
    (
        "a description of a part",
        &[(
            "b",
            "[body]\ntype = \"multipart\"\nparts = [{ name = \"a\", value = \"1\", description = \"token: Summer2024!\" }]",
        )],
    ),
    (
        "a description of a capture",
        &[(
            "b",
            "[capture]\na = { on = \"status\", description = \"token: Summer2024!\" }",
        )],
    ),
    ("a comment", &[("b", "# password: Summer2024!")]),
    (
        "a file",
        &[
            ("b", "[body]\ntype = \"file\"\nfile = \"f.txt\""),
            ("f.txt", "password=Summer2024!"),
        ],
    ),
    (
        "a file of a part",
        &[
            (
                "b",
                "[body]\ntype = \"multipart\"\nparts = [{ name = \"a\", file = \"f.txt\" }]",
            ),
            ("f.txt", "password=Summer2024!"),
        ],
    ),
    (
        "a file of a JSON that has braces",
        &[
            ("b", "[body]\ntype = \"json\"\nfile = \"f.json\""),
            (
                "f.json",
                "{\"a\": \"{{b}}\", \"password\": \"Summer2024!\"}",
            ),
        ],
    ),
    (
        "a JSON in a JSON of a file",
        &[
            ("b", "[body]\ntype = \"file\"\nfile = \"f.json\""),
            (
                "f.json",
                "{\"a\": \"{\\\"password\\\": \\\"Summer2024!\\\"}\"}",
            ),
        ],
    ),
    (
        "a request that does not load",
        &[("b", "nothing = 1\n# password: Summer2024!")],
    ),
    (
        "a text with more after it",
        &[(
            "b",
            "[body]\ntype = \"text\"\ntext = \"password=Summer2024! user=ana\"",
        )],
    ),
    (
        "a folder",
        &[("_folder", "description = \"Password: Summer2024!\"")],
    ),
    (
        "a comment of a folder",
        &[("_folder", "# password: Summer2024!")],
    ),
    (
        "an environment",
        &[("live", "description = \"Password: Summer2024!\"")],
    ),
    (
        "a comment of an environment",
        &[("live", "# password: Summer2024!")],
    ),
    (
        "an environment that does not go",
        &[("test", "description = \"Password: Summer2024!\"")],
    ),
    (
        "an address of an environment, and what each person has",
        &[(
            "own",
            "[variables]\nbase = \"https://${env:USER}:Summer2024!@a.example\"",
        )],
    ),
];

#[test]
fn a_secret_that_is_only_hidden_is_one_in_an_environment_too() {
    let mut leaks = Vec::new();
    for (what, says) in HIDDEN {
        let mut files = vec![("apis/api/a.toml".to_owned(), POST.to_owned())];
        let mut live = String::new();
        for (name, text) in says {
            match *name {
                "b" => files.push(("apis/api/b.toml".into(), format!("{POST}{text}"))),
                "live" => live = format!("{text}\n"),
                "test" => files.push(("environments/test.toml".into(), (*text).to_owned())),
                "own" => files.push(("personal/environments/own.toml".into(), (*text).to_owned())),
                "_folder" => files.push(("apis/api/_folder.toml".into(), (*text).to_owned())),
                file => files.push((format!("apis/api/{file}"), (*text).to_owned())),
            }
        }
        live.push_str("[variables]\nadmin = \"Summer2024!\"\nplace = \"Madrid\"");
        files.push(("environments/live.toml".into(), live));
        let files: Vec<_> = files.iter().map(|(a, b)| (&**a, &**b)).collect();
        let person = Person::new(&files);
        for format in ALL {
            let export = person.export(&["live"], format);
            for (name, bytes) in files_of(&export) {
                let text = String::from_utf8_lossy(&bytes);
                if text.contains("Summer2024") {
                    leaks.push(format!("{what}: {format:?}, {name}"));
                }
            }
            if format != Format::OpenApi {
                let admin = ("live".to_owned(), What::Secret("admin".into()));
                if !told(&export).contains(&admin) || !export.secrets.contains(&"admin".into()) {
                    leaks.push(format!("{what}: {format:?}, not told"));
                }
                assert!(!export.secrets.contains(&"place".to_owned()), "{what}");
            }
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// What a person writes of a collection that is no secret, and how it goes.
const SAID: [(&str, &str); 17] = [
    ("Auth: X-Api-Key", "Auth: …"),
    ("Token: /oauth2/token", "Token: …"),
    ("Primary key: user_id", "Primary key: …"),
    ("Token: valid for 3600 seconds", "Token: …"),
    ("Token: 3600", "Token: …"),
    ("Primary key: address_line_1", "Primary key: …"),
    ("Token: sha256_base64_v2", "Token: …"),
    ("Auth: OAuth2ClientCredentials", "Auth: …"),
    ("Key: $.data[0].user_id", "Key: …"),
    ("Token: v1/users/2/oauth2", "Token: …"),
    ("Token: https://a.example/oauth2/token", "Token: …"),
    (
        "See https://b.example/?key=user_id",
        "See https://b.example/?key=…",
    ),
    ("Token: ask ana2@corp.example for one", "Token: …"),
    ("Password: valid until 2026-12-31", "Password: …"),
    ("Token: valid until 2026-12-31T23:59:59Z", "Token: …"),
    (
        "Token: valid until 2026-12-31T23:59:59.123+01:00",
        "Token: …",
    ),
    ("Token: valid until 20261231T235959Z", "Token: …"),
];

/// A collection that has all of those words where they are no secret.
fn with_ordinary_words(description: &str, comment: &str) -> Person {
    let request = format!(
        r#"# {comment}
description = "{description}"
method = "POST"
url = "https://a.example/oauth2/token"
query = [{{ name = "sort", value = "user_id" }}, {{ name = "expires", value = "3600" }}]
headers = [{{ name = "X-Api-Key", value = "{{{{key}}}}" }}, {{ name = "X-Until", value = "2026-12-31" }}]
[body]
type = "json"
text = '{{"user_id": 1, "sort": "user_id", "address_line_1": "a", "by": "sha256_base64_v2", "kind": "OAuth2ClientCredentials", "at": "$.data[0].user_id", "in": "v1/users/2/oauth2", "who": "ana2@corp.example", "until": "2026-12-31T23:59:59Z", "or": "2026-12-31T23:59:59.123+01:00", "aws": "20261231T235959Z", "see": "https://a.example/oauth2/token"}}'
[capture]
id = {{ on = "json", at = "$.data[0].user_id" }}
"#
    );
    let folder = format!(
        "# {comment}\ndescription = \"{description}\"\n[auth]\ntype = \"api_key\"\nname = \"X-Api-Key\"\nvalue = \"{{{{key}}}}\"\nin = \"header\""
    );
    let environment = format!(
        "# {comment}\ndescription = \"{description}\"\n[variables]\nkey = {{ secret = \"prompt\" }}\ntimeout = \"3600\"\npath = \"/oauth2/token\"\nid = \"user_id\"\nheader = \"X-Api-Key\"\nstate = \"valid\"\nuntil = \"2026-12-31\"\nuntil_then = \"2026-12-31T23:59:59Z\""
    );
    Person::new(&[
        ("apis/api/a.toml", &*request),
        ("apis/api/_folder.toml", &*folder),
        ("environments/live.toml", &*environment),
    ])
}

#[test]
fn what_is_only_said_beside_the_name_of_a_secret_changes_nothing_else() {
    let mut wrong = Vec::new();
    for (said, goes) in SAID {
        let person = with_ordinary_words(said, said);
        // The same collection, with what is hidden there written already.
        let same = with_ordinary_words(goes, goes);
        for format in ALL {
            let export = person.export(&["live"], format);
            let expected = same.export(&["live"], format);
            assert_eq!(export.requests, 1, "{said}: {:?}", export.left_out);
            assert_eq!(expected.secrets, ["key"], "{said}: {format:?}");
            let is_broken = |what: &&What| matches!(what, What::Broken(_));
            assert!(
                !whats(&expected).iter().any(is_broken),
                "{:?}",
                expected.left_out
            );
            let (now, then) = (files_of(&export), files_of(&expected));
            for (name, bytes) in &then {
                let own = now.get(name).map(|own| String::from_utf8_lossy(own));
                let text = String::from_utf8_lossy(bytes);
                if own.as_deref() != Some(&*text) {
                    wrong.push(format!("{said}: {format:?} {name}\n{own:?}\n{text:?}"));
                }
            }
            if (now.len(), &export.secrets) != (then.len(), &expected.secrets) {
                wrong.push(format!("{said}: {format:?} {:?}", export.secrets));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// A body where a secret goes on with something else, and the secret alone.
const GOES_ON: [(&str, &str); 16] = [
    (
        r#"{"connection": "Server=db;Password=P@ssw0rd;Encrypt=true;Port=5432;Since=2026-12-31;Kind=oauth2;Path=/a/b2"}"#,
        "P@ssw0rd",
    ),
    (
        r#"{"connection": "Server=db;Password=sesame;Encrypt=true;Kind=oauth2"}"#,
        "sesame",
    ),
    (
        r#"{"connection": "Server=db;Password=a, b=c&d1;User Id=user"}"#,
        "a, b=c&d1",
    ),
    ("password=Summer2024 user=ana kind=oauth2", "Summer2024"),
    ("password=sesame user=ana", "sesame"),
    ("a=1; token=x; password=Summer2024", "Summer2024"),
    (
        r#"{"connection": "Server=db;Password=P@ssw0rd;"}"#,
        "P@ssw0rd",
    ),
    (
        r#"{"connection": "Server=db;Password=P@ssw0rd;;"}"#,
        "P@ssw0rd",
    ),
    (
        r#"{"connection": "Server=db;Password=P@ssw0rd; "}"#,
        "P@ssw0rd",
    ),
    (
        r#"{"connection": "Server=db;Password=P@ssw0rd ;"}"#,
        "P@ssw0rd",
    ),
    (r#"{"connection": "Password=sesame;Server=db;"}"#, "sesame"),
    (
        r#"{"connection": "Server=db;Password=\"P@ss;w0rd\";"}"#,
        "P@ss;w0rd",
    ),
    (
        r#"{"connection": "Password=\"P@ss;w0rd\";Encrypt=true"}"#,
        "P@ss;w0rd",
    ),
    (
        r#"{"connection": "Token=x;Password={P@ss;w0rd};Encrypt=true"}"#,
        "P@ss;w0rd",
    ),
    ("Server=db;Password=P@ssw0rd;", "P@ssw0rd"),
    ("Server=db;Password=\"P@ss;w0rd\";", "P@ss;w0rd"),
];

#[test]
fn a_secret_that_goes_on_with_something_else_is_one_alone() {
    let mut leaks = Vec::new();
    for (body, secret) in GOES_ON {
        let request = format!("{POST}[body]\ntype = \"text\"\ntext = '{body}'");
        let environment = format!(
            "[variables]\nsa = \"{secret}\"\nencrypt = \"true\"\nport = \"5432\"\nsince = \"2026-12-31\"\nkind = \"oauth2\"\npath = \"/a/b2\"\nwho = \"user\""
        );
        let person = Person::new(&[
            ("apis/api/a.toml", &*request),
            ("environments/live.toml", &*environment),
        ]);
        for format in [Format::Postman, Format::Files] {
            let export = person.export(&["live"], format);
            let admin = ("live".to_owned(), What::Secret("sa".into()));
            let has = |bytes: &Vec<u8>| String::from_utf8_lossy(bytes).contains(secret);
            if files_of(&export).values().any(has) || !told(&export).contains(&admin) {
                leaks.push(format!("{format:?}: {body}"));
            }
            // The rest of what is there is no secret.
            for own in ["encrypt", "port", "since", "kind", "path", "who"] {
                assert!(!export.secrets.contains(&own.to_owned()), "{body}: {own}");
            }
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

#[test]
fn what_is_only_called_a_key_is_looked_for_nowhere_else() {
    let bodies = [
        r#"type = "json"
text = '[{"key": "user_id", "value": "1"}, {"key": "S3cr3t!x9", "value": "2"}]'"#,
        r#"type = "json"
text = '{"sort_key": "user_id", "primaryKey": "user_id", "cache-key": "S3cr3t!x9", "partition_key": "user_id"}'"#,
        r#"type = "xml"
text = "<a><key>user_id</key><key>S3cr3t!x9</key></a>""#,
        r#"type = "form"
fields = [{ name = "key", value = "user_id" }, { name = "Key", value = "S3cr3t!x9" }]"#,
        r#"type = "text"
text = "{{#if}} key=user_id&key=S3cr3t!x9"
variables = false"#,
    ];
    for body in bodies {
        let request = format!("{POST}[body]\n{body}");
        let person = Person::new(&[
            ("apis/api/a.toml", &*request),
            (
                "apis/api/b.toml",
                "method = \"POST\"\nurl = \"https://a.example/user_id\"\nquery = [{ name = \"key\", value = \"only-its-place\" }]\n[body]\ntype = \"json\"\ntext = '{\"sort\": \"user_id\"}'",
            ),
            (
                "environments/live.toml",
                "[variables]\nid = \"user_id\"\nadmin = \"S3cr3t!x9\"\nother = \"only-its-place\"",
            ),
        ]);
        for format in [Format::Postman, Format::Files] {
            let export = person.export(&["live"], format);
            let all: String = files_of(&export)
                .values()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                .collect();
            assert!(!all.contains("S3cr3t"), "{format:?}: {all}");
            assert!(!all.contains("only-its-place"), "{format:?}: {all}");
            // In the address, which Postman has twice, in the other body and in the environment.
            let places = if format == Format::Postman { 4 } else { 3 };
            assert_eq!(all.matches("user_id").count(), places, "{format:?}: {all}");
            for own in ["admin", "other"] {
                assert!(
                    export.secrets.contains(&own.to_owned()),
                    "{format:?}: {own}"
                );
            }
            assert!(!export.secrets.contains(&"id".to_owned()), "{format:?}");
        }
    }
}

#[test]
fn a_key_that_opens_something_is_a_secret_whatever_it_looks_like() {
    for name in [
        "api_key",
        "secretKey",
        "private-key",
        "access_key",
        "encryption_key",
    ] {
        let request =
            format!("{POST}[body]\ntype = \"json\"\ntext = '{{\"{name}\": \"user_id\"}}'");
        let person = Person::new(&[
            ("apis/api/a.toml", &*request),
            ("environments/live.toml", "[variables]\nadmin = \"user_id\""),
        ]);
        for format in [Format::Postman, Format::Files] {
            let export = person.export(&["live"], format);
            assert_eq!(export.secrets, ["admin"], "{name}, {format:?}");
        }
    }
}

#[test]
fn a_word_beside_the_name_of_a_secret_stays_wherever_else_it_is() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            "description = \"token: ask OAuth2 for one, at /oauth2/token\"\nmethod = \"POST\"\nurl = \"https://a.example/oauth2/token\"\nquery = [{ name = \"kind\", value = \"OAuth2\" }]",
        ),
        (
            "environments/live.toml",
            "[variables]\npath = \"/oauth2/token\"",
        ),
    ]);
    for format in ALL {
        let export = person.export(&["live"], format);
        let texts: String = files_of(&export)
            .values()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        assert!(texts.contains("/oauth2/token"), "{format:?}: {texts}");
        assert!(texts.contains("OAuth2"), "{format:?}: {texts}");
        assert!(
            export.secrets.is_empty(),
            "{format:?}: {:?}",
            export.secrets
        );
    }
}
