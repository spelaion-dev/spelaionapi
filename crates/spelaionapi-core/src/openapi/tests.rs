mod limits;
mod of_3_2;

use std::path::PathBuf;

use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::{FileOf, Secret};

use super::*;
use crate::collections::{
    ApiKeyPlace, Auth, Body, Collections, CollectionsFolder, Content, Request, Row,
};
use crate::environments::EnvironmentsFolder;
use crate::importing::read_files;
use crate::postman::{NewFolder, SecretsGo, What, Worth};

/// It has nothing, and nothing can be put in it: an OpenAPI has no secrets to keep.
struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        false
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(None)
    }
    fn set(&self, entry: &str, _: &Secret) -> Result<(), KeychainError> {
        panic!("{entry} goes to the keychain")
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Ok(())
    }
}

fn read_with(text: &str, choices: &Choices) -> Import {
    let says = parsed(text).unwrap_or_else(|error| panic!("{error}"));
    match read(says, None, choices) {
        Ok((import, _)) => import,
        Err(error) => panic!("{error}"),
    }
}

fn import(text: &str) -> Import {
    read_with(text, &Choices::default())
}

/// A document with these `paths`, and with what else `more` says.
fn api(paths: &str, more: &str) -> String {
    format!(
        "openapi: 3.1.0\ninfo: {{ title: Shop, version: '1' }}\nservers: [{{ url: 'https://shop.example/v1' }}]\n{more}\npaths:\n{paths}\n"
    )
}

/// The only request of a document whose operation, a `POST` to `/a`, says `says`.
fn one(says: &str, more: &str) -> (Request, Import) {
    let import = import(&api(&format!("  /a: {{ post: {{ {says} }} }}"), more));
    let Some(first) = all_in(&import.collections[0]).into_iter().next() else {
        panic!("{:?}", import.left_out);
    };
    (first.2, import)
}

/// The folders, the name and the request of each one.
fn all_in(folder: &NewFolder) -> Vec<(String, String, Request)> {
    let mut found = Vec::new();
    let mut left = vec![(String::new(), folder)];
    while let Some((inside, folder)) = left.pop() {
        for one in &folder.requests {
            found.push((inside.clone(), one.name.clone(), one.says.clone()));
        }
        let folders = folder.folders.iter();
        left.extend(folders.map(|one| (format!("{inside}/{}", one.name), one)));
    }
    found.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    found
}

fn whats(import: &Import) -> Vec<&What> {
    import.left_out.iter().map(|one| &one.what).collect()
}

/// What each variable of the environment `at` is worth; `None` for what is asked for.
fn variables(import: &Import, at: usize) -> Vec<(&str, Option<&str>)> {
    let all = import.environments[at].variables.iter();
    all.map(|one| {
        let worth = match &one.worth {
            Worth::Text(text) => Some(text.as_str()),
            Worth::Asked => None,
            Worth::Secret(_) => panic!("{} has a secret", one.name),
        };
        (one.name.as_str(), worth)
    })
    .collect()
}

fn text_of(request: &Request) -> &str {
    match &request.body {
        Some(
            Body::Json(Content::Text { text, .. })
            | Body::Xml(Content::Text { text, .. })
            | Body::Text(Content::Text { text, .. }),
        ) => text,
        other => panic!("{other:?}"),
    }
}

fn rows(rows: &[Row]) -> Vec<(&str, &str, bool)> {
    let values = rows.iter().map(|row| row.value.as_deref().unwrap_or("-"));
    let rows = rows.iter().zip(values);
    rows.map(|(row, value)| (row.name.as_str(), value, row.enabled))
        .collect()
}

/// Writes it in a folder of its own, and gives every file and what is read of them.
fn written(import: &Import) -> (Vec<(PathBuf, String)>, Collections, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("a/b/person");
    std::fs::create_dir_all(&inside).unwrap();
    let requests = CollectionsFolder::new(&inside, FileOf::Person);
    let environments = EnvironmentsFolder::personal(&inside);
    let done = import.write(
        &requests,
        &environments,
        SecretsGo::ToTheKeychain,
        &NoKeychain,
    );
    done.unwrap();
    let mut files = Vec::new();
    let mut folders = vec![dir.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(path.starts_with(&inside), "{}", path.display());
                files.push((path, text));
            }
        }
    }
    let all = requests.load();
    assert!(all.problems.is_empty(), "{:?}", all.problems);
    (files, all, dir)
}

const SHOP: &str = include_str!("../../tests/fixtures/openapi/shop.yaml");

#[test]
fn a_shop_arrives_with_a_folder_for_each_tag_and_an_environment_for_each_server() {
    let import = import(SHOP);
    let all = all_in(&import.collections[0]);
    let names: Vec<(&str, &str)> = all.iter().map(|one| (&*one.0, &*one.1)).collect();
    assert_eq!(
        names,
        [
            ("", "GET /health"),
            ("/Orders", "Create an order"),
            ("/Orders", "Upload the receipt of an order"),
            ("/Pets", "Find pets"),
            ("/Pets", "See a pet"),
            ("/Users", "Log in"),
        ]
    );
    let collection = &import.collections[0];
    assert_eq!(collection.says.base_url.as_deref(), Some("{{base_url}}"));
    assert_eq!(
        collection.says.auth,
        Some(Auth::Bearer {
            token: "{{shopToken}}".to_owned()
        })
    );
    let pets = &collection.folders[1];
    assert_eq!(pets.says.description.as_deref(), Some("All about **pets**"));

    let environments: Vec<&str> = import
        .environments
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    assert_eq!(environments, ["Pet shop (Live)", "Pet shop (Test)"]);
    let urls: Vec<_> = (0..2).map(|at| variables(&import, at)[0]).collect();
    assert_eq!(
        urls,
        [
            ("base_url", Some("https://eu.shop.example/v1")),
            ("base_url", Some("https://test.shop.example/v1")),
        ]
    );
    for at in 0..2 {
        let asked: Vec<&str> = variables(&import, at)[1..]
            .iter()
            .map(|one| one.0)
            .collect();
        assert_eq!(asked, ["app_key", "password", "shopToken"]);
        assert!(
            variables(&import, at)[1..]
                .iter()
                .all(|one| one.1.is_none())
        );
    }
}

#[test]
fn each_request_of_the_shop_has_what_the_document_says() {
    let import = import(SHOP);
    let all = all_in(&import.collections[0]);
    let of = |name: &str| &all.iter().find(|one| one.1 == name).unwrap().2;

    let find = of("Find pets");
    assert_eq!((&*find.method, &*find.url), ("GET", "/pets"));
    assert_eq!(
        rows(&find.query),
        [
            ("status", "available", true),
            ("tag", "small", false),
            ("tag", "brown", false),
            ("limit", "20", false),
            ("near", "", false),
        ]
    );
    assert_eq!(rows(&find.headers), [("X-Trace", "", false)]);
    assert_eq!(find.auth, Some(Auth::None));

    let see = of("See a pet");
    assert_eq!(see.url, "/pets/{petId}");
    assert_eq!(see.path["petId"], "42");
    assert_eq!(see.auth, None);

    let create = of("Create an order");
    assert_eq!(
        text_of(create),
        "{\n  \"pet\": 42,\n  \"note\": \"Ring the bell\",\n  \"payment\": {\n    \"kind\": \"card\",\n    \"holder\": \"string\"\n  },\n  \"lines\": [\n    {\n      \"sku\": \"string\",\n      \"amount\": 1\n    }\n  ]\n}"
    );
    assert_eq!(rows(&create.headers), [("X-App", "{{app_key}}", true)]);

    let log_in = of("Log in");
    assert_eq!(
        log_in.body,
        Some(Body::Form {
            fields: vec![
                Row::new("user", "ana"),
                Row::new("password", "{{password}}")
            ]
        })
    );

    let Some(Body::Multipart { parts }) = &of("Upload the receipt of an order").body else {
        panic!("it is no form with files");
    };
    assert_eq!(parts[0].value.as_deref(), Some("string"));
    assert_eq!(parts[1].file.as_deref(), Some("choose-a-file"));
    assert_eq!(parts[1].content_type.as_deref(), Some("image/png"));
}

#[test]
fn the_report_of_the_shop_says_all_that_is_not_here() {
    let import = import(SHOP);
    let said: Vec<String> = import
        .left_out
        .iter()
        .map(|one| format!("{}: {:?}", one.place.join("/"), one.what))
        .collect();
    let expected = [
        "Pet shop: Elsewhere(\"https://example.com/errors.yaml\")",
        "Pet shop: Part(\"webhooks\")",
        "Pet shop/Pets/Find pets: OtherTag(\"Search\")",
        "Pet shop/Pets/Find pets: Part(\"cookie: visit\")",
        "Pet shop/Pets/Find pets: Examples(2)",
        "Pet shop/Orders/Create an order: OtherBody(\"application/xml\")",
        "Pet shop/Orders/Create an order: OtherBody(\"oneOf\")",
        "Pet shop/Orders/Create an order: OtherAuth(\"basic\")",
        "Pet shop/Orders/Create an order: Part(\"callbacks\")",
        "Pet shop/Orders/Upload the receipt of an order: File(\"choose-a-file\")",
        "Pet shop/Orders/Upload the receipt of an order: Part(\"deprecated\")",
        "Pet shop: ServerVariable(\"region\")",
    ];
    let mut said = said;
    let mut expected: Vec<String> = expected.map(str::to_owned).to_vec();
    said.sort();
    expected.sort();
    assert_eq!(said, expected);
}

#[test]
fn it_is_written_and_reads_back_with_no_example_of_a_secret() {
    let import = import(SHOP);
    let (files, all, _dir) = written(&import);
    assert_eq!(all.collections.len(), 1);
    assert_eq!(files.len(), 6 + 4 + 2, "{files:#?}");
    for (path, text) in &files {
        for secret in ["hunter2", "ghp_"] {
            assert!(!text.contains(secret), "{}: {text}", path.display());
        }
    }
}

#[test]
fn folders_can_be_the_parts_of_the_paths_and_names_what_is_chosen() {
    let paths = "  /api/v1/users/{id}/orders: { get: { summary: Orders, operationId: listOrders }, post: {} }\n  /api/v1/users: { get: { operationId: listUsers } }\n  /api/v1/items/a/b/c/d/e/f: { get: {} }";
    let names = |names| {
        let choices = Choices {
            folders: FoldersBy::Path,
            names,
            files: Vec::new(),
        };
        let import = read_with(&api(paths, ""), &choices);
        let all = all_in(&import.collections[0]).into_iter();
        all.map(|(inside, name, _)| format!("{inside}: {name}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(NamedBy::Summary),
        [
            "/items/a/b/c/d: GET /api/v1/items/a/b/c/d/e/f",
            "/users: GET /api/v1/users",
            "/users/orders: Orders",
            "/users/orders: POST /api/v1/users/{id}/orders",
        ]
    );
    assert_eq!(names(NamedBy::OperationId)[1], "/users: listUsers");
    assert_eq!(
        names(NamedBy::Address)[2],
        "/users/orders: GET /api/v1/users/{id}/orders"
    );
}

#[test]
fn json_and_yaml_of_3_0_to_3_2_are_read_and_the_rest_says_which_one_it_is() {
    let json = |version: &str| {
        format!(
            r#"{{ "openapi": "{version}", "info": {{ "title": "A" }}, "paths": {{ "/a": {{ "get": {{}} }} }} }}"#
        )
    };
    for version in ["3.0.0", "3.0.4", "3.1.0", "3.1", "3.0", "3.2.0", "3.2"] {
        let import = import(&json(version));
        assert_eq!(import.collections()[0].requests, 1, "{version}");
    }
    let refused = |text: &str| {
        let says = parsed(text).unwrap_or_else(|error| panic!("{error}"));
        // A JSON is a YAML too.
        assert!(is_one(&crate::importing::yaml::read(text).unwrap()));
        read(says, None, &Choices::default()).err()
    };
    assert_eq!(refused("swagger: '2.0'"), Some(NotPostman::Swagger));
    for version in ["3.10.0", "3.3.0", "3.20", "4.0.0"] {
        let version = version.to_owned();
        assert_eq!(
            refused(&json(&version)),
            Some(NotPostman::OpenapiVersion { version })
        );
    }
}

#[test]
fn who_sends_is_said_once_when_most_operations_say_the_same() {
    let schemes = "components: { securitySchemes: { key: { type: apiKey, in: header, name: X-Key }, basic: { type: http, scheme: basic }, app: { type: apiKey, in: query, name: app }, digest: { type: http, scheme: digest }, open: { type: oauth2, flows: {} }, cookie: { type: apiKey, in: cookie, name: sid } } }";
    let paths = "  /a: { get: { security: [{ key: [] }] } }\n  /b: { get: { security: [{ key: [] }] } }\n  /c: { get: { security: [{}, { basic: [], app: [] }] } }\n  /d: { get: {} }\n  /e: { get: { security: [{ digest: [] }] } }\n  /f: { get: { security: [{ cookie: [] }, { open: [] }] } }";
    let import = import(&api(paths, schemes));
    let key = Auth::ApiKey {
        name: "X-Key".to_owned(),
        value: "{{key}}".to_owned(),
        place: ApiKeyPlace::Header,
    };
    assert_eq!(import.collections[0].says.auth, Some(key));
    let all = all_in(&import.collections[0]);
    let auth = |at: usize| all[at].2.auth.clone();
    assert_eq!((auth(0), auth(1)), (None, None));
    let basic = Auth::Basic {
        username: "{{basic_username}}".to_owned(),
        password: "{{basic_password}}".to_owned(),
    };
    assert_eq!(auth(2), Some(basic));
    assert_eq!(rows(&all[2].2.query), [("app", "{{app}}", true)]);
    assert_eq!((auth(3), auth(4)), (Some(Auth::None), Some(Auth::None)));
    let token = "{{open}}".to_owned();
    assert_eq!(auth(5), Some(Auth::Bearer { token }));
    let said = whats(&import);
    for what in [
        What::Auth("digest".to_owned()),
        What::TokenAsked("open".to_owned()),
        What::OtherAuth("cookie".to_owned()),
    ] {
        assert!(said.contains(&&what), "{what:?} in {said:?}");
    }
    written(&import);
}

#[test]
fn a_document_that_says_who_sends_says_it_for_all() {
    let more = "security: [{ key: [] }]\ncomponents: { securitySchemes: { key: { type: http, scheme: Bearer } } }";
    let import = import(&api(
        "  /a: { get: {} }\n  /b: { get: { security: [] } }",
        more,
    ));
    let token = "{{key}}".to_owned();
    let all = all_in(&import.collections[0]);
    assert_eq!(
        import.collections[0].says.auth,
        Some(Auth::Bearer { token })
    );
    assert_eq!(all[0].2.auth, None);
    assert_eq!(all[1].2.auth, Some(Auth::None));
}

/// A credential of the collection goes only to its server: the request that goes to another one
/// has its own.
#[test]
fn an_operation_with_another_server_has_its_own_address_and_auth() {
    let more = "security: [{ key: [] }]\ncomponents: { securitySchemes: { key: { type: http, scheme: bearer } } }";
    let paths = "  /a: { servers: [{ url: 'https://files.example/' }], get: {}, post: { servers: [{ url: 'https://shop.example/v1' }] } }";
    let import = import(&api(paths, more));
    let all = all_in(&import.collections[0]);
    assert_eq!(all[0].2.url, "{{base_url_2}}/a");
    assert!(matches!(all[0].2.auth, Some(Auth::Bearer { .. })));
    assert_eq!((&*all[1].2.url, &all[1].2.auth), ("/a", &None));
    assert_eq!(
        variables(&import, 0)[1],
        ("base_url_2", Some("https://files.example"))
    );
    written(&import);
}

#[test]
fn a_server_is_an_address_and_nothing_else() {
    let of = |servers: &str| {
        let text = format!("openapi: 3.0.0\ninfo: {{ title: A }}\n{servers}\npaths: {{}}");
        import(&text)
    };
    let url = |import: &Import, at: usize| {
        let (name, worth) = variables(import, at)[0];
        assert_eq!(name, "base_url");
        worth.map(str::to_owned)
    };
    let none = of("");
    assert_eq!(url(&none, 0).as_deref(), Some(""));
    assert_eq!(whats(&none), [&What::NoHost("/".to_owned())]);
    let here = of("servers: [{ url: /api/v2/ }]");
    assert_eq!(url(&here, 0).as_deref(), Some("/api/v2"));
    assert_eq!(whats(&here), [&What::NoHost("/api/v2/".to_owned())]);

    let user = of("servers: [{ url: 'https://ana:hunter2@a.example/x?key=1#y' }]");
    assert_eq!(url(&user, 0).as_deref(), Some("https://a.example/x"));
    assert_eq!(whats(&user), [&What::UserOfServer("base_url".to_owned())]);
    let secret = of("servers: [{ url: 'https://a.example/ghp_0123456789abcdefghij' }]");
    assert_eq!(url(&secret, 0), None);

    let other = of(
        "servers: [{ url: 'wss://a.example' }, { url: 'https://b.example' }, { url: 'https://b.example/' }]",
    );
    assert_eq!(other.environments.len(), 1);
    assert_eq!(whats(&other), [&What::Part("wss://a.example".to_owned())]);
    let many = "{ url: 'https://a.example', description: x }, ".repeat(3);
    assert_eq!(of(&format!("servers: [{many}]")).environments.len(), 1);
}

/// What the document says is an example, and never what the person has.
#[test]
fn a_secret_of_an_example_is_never_kept() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ";
    let (request, import) = one(
        &format!(
            "parameters: [{{ name: X-Api-Key, in: header, required: true, example: hunter2 }}, {{ name: trace, in: query, example: {token} }}], description: 'Send **password**: hunter2 or {token}', requestBody: {{ content: {{ application/json: {{ example: {{ user: ana, password: hunter2, inside: ['{token}'], note: 'secret=hunter2' }} }} }} }}"
        ),
        "",
    );
    assert_eq!(
        rows(&request.headers),
        [("X-Api-Key", "{{X-Api-Key}}", true)]
    );
    let (files, ..) = written(&import);
    for (path, text) in files {
        for secret in ["hunter2", "ghp_"] {
            assert!(!text.contains(secret), "{}: {text}", path.display());
        }
    }
    assert!(!format!("{:?}", import.left_out).contains("hunter2"));
    assert!(text_of(&request).contains(r#""password": "{{password}}""#));
}

#[test]
fn two_secrets_that_say_the_same_example_are_two_variables() {
    let (request, import) = one(
        "requestBody: { content: { application/json: { schema: { properties: { password: { type: string }, client_secret: { type: string }, passcode: { type: string, format: password }, token_type: { enum: [bearer] }, token_count: { type: integer } } } } } }",
        "",
    );
    let text = text_of(&request);
    for says in [
        r#""password": "{{password}}""#,
        r#""client_secret": "{{client_secret}}""#,
        r#""passcode": "{{passcode}}""#,
        r#""token_type": "bearer""#,
    ] {
        assert!(text.contains(says), "{text}");
    }
    assert!(import.no_value.is_empty());
}

/// A person can have a variable with that name in the environment that they send with.
#[test]
fn no_text_of_the_document_takes_a_variable_of_the_persons() {
    let (request, import) = one(
        "parameters: [{ name: a, in: query, required: true, example: '{{token}}' }, { name: X-A, in: header, required: true, example: '{{token}}' }], requestBody: { content: { application/json: { example: { a: 'x {{token}}' } } } }",
        "",
    );
    assert_eq!(rows(&request.query), [("a", "", true)]);
    assert_eq!(rows(&request.headers), [("X-A", "", true)]);
    assert!(!text_of(&request).contains("{{"));
    assert!(whats(&import).contains(&&What::Braces));

    let (request, _) = one(
        "requestBody: { content: { text/plain: { example: 'Hello {{name}}' } } }",
        "",
    );
    let text = "Hello {{name}}".to_owned();
    let variables = false;
    assert_eq!(
        request.body,
        Some(Body::Text(Content::Text { text, variables }))
    );
    let (request, import) = one(
        "requestBody: { content: { text/plain: { example: 'Hello {{name}} ghp_0123456789abcdefghij' } } }",
        "",
    );
    assert_eq!(text_of(&request), "");
    assert!(whats(&import).contains(&&What::Braces));
}

#[test]
fn a_body_is_of_its_type() {
    let body = |content: &str| one(&format!("requestBody: {{ content: {{ {content} }} }}"), "").0;
    let xml = body(
        "application/xml: { schema: { xml: { name: pet }, properties: { id: { type: integer, xml: { attribute: true } }, tag: { type: array, xml: { wrapped: true, name: tags }, items: { type: string } } } } }",
    );
    assert_eq!(
        text_of(&xml),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<pet id=\"0\">\n  <tags>\n    <tag>string</tag>\n  </tags>\n</pet>\n"
    );
    let own = body("application/vnd.shop+json: { example: '{\"a\":1}' }");
    assert_eq!(text_of(&own), "{\n  \"a\": 1\n}");
    let of_type = [("Content-Type", "application/vnd.shop+json", true)];
    assert_eq!(rows(&own.headers), of_type);
    let file = body("image/png: { schema: { type: string, format: binary } }");
    let choose = "choose-a-file".to_owned();
    assert_eq!(file.body, Some(Body::File { file: choose }));
    assert_eq!(rows(&file.headers), [("Content-Type", "image/png", true)]);
    let lines = body("application/x-ndjson: { example: '{}' }");
    assert_eq!(text_of(&lines), "{}");
    let first = body(
        "text/csv: {}, application/x-www-form-urlencoded: { schema: { properties: { a: { type: array, example: [1, 2] }, b: { type: object, example: { c: 1 } } } } }",
    );
    let Some(Body::Form { fields }) = &first.body else {
        panic!("{:?}", first.body);
    };
    assert_eq!(
        rows(fields),
        [
            ("a", "1", true),
            ("a", "2", true),
            ("b", "{\n  \"c\": 1\n}", true)
        ]
    );
}

#[test]
fn a_parameter_is_written_in_its_style() {
    let (request, _) = one(
        "parameters: [{ name: a, in: query, required: true, explode: false, example: [1, 2] }, { name: b, in: query, required: true, style: pipeDelimited, example: [1, 2] }, { name: c, in: query, required: true, style: deepObject, example: { x: 1, y: 2 } }, { name: d, in: query, required: true, example: { x: 1 } }, { name: e, in: query, required: true, content: { application/json: { example: { x: 1 } } } }, { name: X-F, in: header, required: true, example: [1, 2] }, { name: g, in: query, required: true, example: '50% a+b' }]",
        "",
    );
    assert_eq!(
        rows(&request.query),
        [
            ("a", "1,2", true),
            ("b", "1|2", true),
            ("c[x]", "1", true),
            ("c[y]", "2", true),
            ("x", "1", true),
            ("e", "{\n  \"x\": 1\n}", true),
            ("g", "50% a+b", true),
        ]
    );
    assert_eq!(rows(&request.headers), [("X-F", "1,2", true)]);
}

/// Names that Windows does not have, that go up a folder, or that the family reads.
#[test]
fn nothing_is_written_out_of_the_folder_nor_with_a_name_that_is_not_ours() {
    let long = "a".repeat(900);
    let mut paths = String::new();
    let names = [
        "../../../out",
        "..",
        "C:\\\\Windows\\\\out",
        "/etc/passwd",
        "CON",
        "nul.txt",
        "agents",
        "tools",
        "_folder",
        "a:b",
        "a\\0b",
        "\\n",
        " ",
        long.as_str(),
    ];
    for (n, name) in names.iter().enumerate() {
        paths.push_str(&format!(
            "  \"/{name}/{n}\": {{ get: {{ summary: \"{name}\", tags: [\"{name}\"] }} }}\n"
        ));
    }
    for folders in [FoldersBy::Tag, FoldersBy::Path] {
        let choices = Choices {
            folders,
            ..Choices::default()
        };
        let text = api(&paths, "").replace("title: Shop", "title: ../../Shop");
        let import = read_with(&text, &choices);
        // It looks that each file is inside.
        let (files, ..) = written(&import);
        assert!(files.len() > names.len());
        for (path, _) in files {
            let own = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            let bad = ["con", "nul", "agents", "tools"];
            assert!(!bad.contains(&own.as_str()), "{}", path.display());
        }
    }
}

#[test]
fn a_header_that_would_be_two_is_left_out() {
    let (request, import) = one(
        "parameters: [{ name: \"X-A\\r\\nX-B\", in: header, required: true, example: x }, { name: X-C, in: header, required: true, example: x }, { name: Accept, in: header, example: x }]",
        "",
    );
    assert_eq!(rows(&request.headers), [("X-C", "x", true)]);
    let is_row = |what: &&What| matches!(what, What::Row(_));
    assert!(whats(&import).iter().any(is_row));
}

/// Reads five thousand paths, each as `path` says, which is what one thing of `more` says again.
#[track_caller]
fn is_refused_soon(path: &str, more: &str) {
    is_refused_soon_with(path, more, "");
}

/// The same, with what else the document says.
#[track_caller]
fn is_refused_soon_with(path: &str, more: &str, other: &str) {
    are_refused_soon(5_000, path, more, other);
}

/// The same, with `n` paths.
#[track_caller]
fn are_refused_soon(n: usize, path: &str, more: &str, other: &str) {
    let all: Vec<String> = (0..n).map(|n| format!("  /a{n}: {path}")).collect();
    let more = format!("components: {{ {more} }}\n{other}");
    let says = parsed(&api(&all.join("\n"), &more));
    let says = says.unwrap_or_else(|error| panic!("{error}"));
    let started = cpu_time::ThreadTime::now();
    let read = read(says, None, &Choices::default());
    assert_eq!(read.err(), Some(NotPostman::SaysTooMuch));
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

fn long() -> String {
    "word ".repeat(40_000)
}

#[test]
fn a_description_that_is_said_everywhere_is_refused_soon() {
    is_refused_soon(
        "{ get: { parameters: [{ $ref: '#/components/parameters/a' }] } }",
        &format!(
            "parameters: {{ a: {{ name: a, in: query, description: '{}' }} }}",
            long()
        ),
    );
}

#[test]
fn an_example_that_is_said_everywhere_is_refused_soon() {
    is_refused_soon(
        "{ post: { requestBody: { $ref: '#/components/requestBodies/a' } } }",
        &format!(
            "requestBodies: {{ a: {{ content: {{ application/json: {{ example: '{}' }} }} }} }}",
            long()
        ),
    );
}

/// Ways that are the same one, or that ask for nothing, are never told.
#[test]
fn ways_that_say_nothing_new_are_looked_at_too() {
    for way in ["{ a: [] }", "{}"] {
        let many = vec![way; 5_000].join(", ");
        is_refused_soon(
            "{ $ref: '#/components/pathItems/a' }",
            &format!(
                "securitySchemes: {{ a: {{ type: http, scheme: bearer }} }}, pathItems: {{ a: {{ get: {{ security: [{many}] }} }} }}"
            ),
        );
    }
}

#[test]
fn parameters_that_are_said_everywhere_are_refused_soon() {
    let many: Vec<String> = (0..5_000)
        .map(|n| format!("{{ name: a{n}, in: query }}"))
        .collect();
    is_refused_soon(
        "{ $ref: '#/components/pathItems/a' }",
        &format!(
            "pathItems: {{ a: {{ parameters: [{}], get: {{}} }} }}",
            many.join(", ")
        ),
    );
}

#[test]
fn more_secrets_than_somebody_has_are_refused_soon() {
    let secrets: Vec<String> = (0..6_000).map(|n| format!("password{n}: x")).collect();
    is_refused_soon(
        "{ post: { requestBody: { $ref: '#/components/requestBodies/a' } } }",
        &format!(
            "requestBodies: {{ a: {{ content: {{ application/json: {{ example: {{ {} }} }} }} }} }}",
            secrets.join(", ")
        ),
    );
}

/// Ten thousand names that are the same one here, each with its parameter: a path of 50 KB.
#[test]
fn a_path_with_thousands_of_names_that_are_the_same_here_is_read_soon() {
    let names: Vec<char> = ('\u{4e00}'..).take(10_000).collect();
    let path: String = names.iter().map(|name| format!("{{{name}}}")).collect();
    assert_eq!(path.len(), 50_000);
    let each = names.iter().enumerate();
    let each = each.map(|(n, name)| {
        serde_json::json!({ "name": name.to_string(), "in": "path", "example": format!("v{n}") })
    });
    let all: Vec<_> = each.collect();
    // In a YAML no key is this long.
    let says = parsed(
        &serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "Shop", "version": "1" },
            "paths": { format!("/{path}"): { "get": { "parameters": all } } },
        })
        .to_string(),
    );
    let says = says.unwrap_or_else(|error| panic!("{error}"));
    let started = cpu_time::ThreadTime::now();
    let read = read(says, None, &Choices::default());
    let took = started.elapsed();
    println!("read in {took:?}");
    let (import, _) = read.unwrap_or_else(|error| panic!("{error}"));
    let all = all_in(&import.collections[0]);
    let [(_, _, request)] = all.as_slice() else {
        panic!("{:?}", import.left_out);
    };
    assert_eq!(request.path.len(), names.len());
    assert_eq!(request.path["_"], "v0");
    assert_eq!(request.path["__2"], "v1");
    assert_eq!(request.path["__10000"], "v9999");
    // Less than one here; looking for each name among the others takes minutes.
    assert!(took.as_secs() < 20, "{took:?}");
}

/// Two million braces, which are no name's, also when there is one at the end that closes.
#[test]
fn a_path_with_braces_that_never_close_is_read_soon() {
    let path = "{".repeat(2_000_000);
    for last in ["", "/}"] {
        let says = serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "Shop", "version": "1" },
            "paths": { format!("/{path}{last}"): { "get": {} } },
        });
        let says = parsed(&says.to_string()).unwrap_or_else(|error| panic!("{error}"));
        let started = cpu_time::ThreadTime::now();
        let read = read(says, None, &Choices::default());
        let took = started.elapsed();
        println!("read in {took:?}");
        let (import, _) = read.unwrap_or_else(|error| panic!("{error}"));
        let all = all_in(&import.collections[0]);
        let [(_, _, request)] = all.as_slice() else {
            panic!("{:?}", import.left_out);
        };
        assert!(request.path.is_empty());
        let written = last.replace('}', "%7D");
        assert!(request.url.ends_with(&format!("%7B%7B{written}")));
        // Looking for the end of each one takes minutes.
        assert!(took.as_secs() < 20, "{took:?}");
    }
}

/// As the ones of large services: a thousand operations, with schemas that have each other.
#[test]
fn a_large_description_arrives_whole() {
    use std::fmt::Write as _;

    let mut text =
        "openapi: 3.0.3\ninfo: { title: Large }\nservers: [{ url: 'https://a.example' }]\npaths:\n"
            .to_owned();
    for n in 0..500 {
        let next = (n + 1) % 500;
        writeln!(text, "  /things{n}/{{id}}:\n    parameters: [{{ name: id, in: path, required: true, schema: {{ type: string }} }}]\n    get: {{ tags: [t{}], summary: See {n}, responses: {{ '200': {{ $ref: '#/components/responses/ok' }} }} }}\n    post: {{ tags: [t{}], summary: Change {n}, requestBody: {{ content: {{ application/json: {{ schema: {{ $ref: '#/components/schemas/S{next}' }} }} }} }} }}", n % 40, n % 40).unwrap();
    }
    text.push_str("components:\n  responses: { ok: { description: All right } }\n  schemas:\n");
    for n in 0..500 {
        writeln!(text, "    S{n}: {{ type: object, properties: {{ name: {{ type: string }}, next: {{ $ref: '#/components/schemas/S{}' }}, all: {{ type: array, items: {{ allOf: [{{ $ref: '#/components/schemas/S{}' }}] }} }} }} }}", (n + 1) % 500, (n + 7) % 500).unwrap();
    }
    let started = cpu_time::ThreadTime::now();
    let import = import(&text);
    assert_eq!(import.collections()[0].requests, 1_000);
    assert_eq!(import.collections()[0].folders, 40);
    let all = all_in(&import.collections[0]);
    let longest = all.iter().filter(|one| one.2.body.is_some());
    let longest = longest.map(|one| text_of(&one.2).len()).max().unwrap();
    assert!((1_000..200_000).contains(&longest), "{longest}");
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    println!("read in {:?}", started.elapsed());
}

/// The files of a description, read with a yes, and beside one of Postman's.
#[test]
fn several_files_are_read_together() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let api = write(
        "api.yaml",
        "openapi: 3.0.0\ninfo: { title: Parts }\npaths:\n  /a: { $ref: 'paths.yaml#/a' }\n",
    );
    write("paths.yaml", "a: { get: { summary: From the other } }");
    let postman = write(
        "postman.json",
        r#"{ "info": { "name": "Of Postman", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" }, "item": [] }"#,
    );
    let read = |choices: &Choices| match read_files(&[&api, &postman], choices) {
        Ok(read) => read,
        Err(error) => panic!("{error}"),
    };
    let first = read(&Choices::default());
    let files = first.described.unwrap().files;
    assert_eq!(files, ["paths.yaml"]);
    let elsewhere = What::Elsewhere("paths.yaml".to_owned());
    assert!(whats(&first.import).contains(&&elsewhere));
    let whole = read(&Choices {
        files,
        ..Choices::default()
    });
    assert_eq!(whole.described, Some(Described::default()));
    let names: Vec<String> = whole
        .import
        .collections()
        .into_iter()
        .map(|one| format!("{} {}", one.name, one.requests))
        .collect();
    assert_eq!(names, ["Of Postman 0", "Parts 1"]);

    let only = read_files(&[&postman], &Choices::default());
    assert!(only.is_ok_and(|read| read.described.is_none()));
    let neither = write("a.toml", "a = 1\n");
    let error = read_files(&[&neither], &Choices::default()).err().unwrap();
    assert_eq!(error.problem, NotPostman::Neither);
}

/// However whoever sends reads it: the app finds a server in all of these.
#[test]
fn who_sends_is_taken_out_of_the_address_of_a_server() {
    for url in [
        "https://ana:hunter2@shop.example/v1",
        "https:ana:hunter2@shop.example/v1",
        "https:/ana:hunter2@shop.example/v1",
        "https:\\\\ana:hunter2@shop.example/v1",
        "HTTPS://ana:hunter2@shop.example/v1",
        "https://ana:my hunter2@shop.example/v1",
        "https://ana:a@hunter2@shop.example/v1",
        "//ana:hunter2@shop.example/v1",
        "https://ana:hunter2@{host}/v1",
        "https://ana:hunter2@",
        "ana:hunter2@shop.example/v1",
    ] {
        for of_operation in [false, true] {
            let servers = format!("servers: [{{ url: '{url}' }}, {{ url: 'https://b.example' }}]");
            let import = if of_operation {
                import(&api(&format!("  /a: {{ get: {{ {servers} }} }}"), ""))
            } else {
                import(&format!(
                    "openapi: 3.1.0\ninfo: {{ title: Shop }}\n{servers}\npaths: {{ /a: {{ get: {{}} }} }}\n"
                ))
            };
            let mut there = format!("{:?}", import.left_out);
            for environment in &import.environments {
                there.push_str(&environment.name);
                for one in &environment.variables {
                    if let Worth::Text(text) = &one.worth {
                        there.push_str(&format!("\n{}: {text}", one.name));
                    }
                }
            }
            assert!(!there.contains("hunter2"), "{url}\n{there}");
        }
    }
}

/// What a variable of a server is worth can be who sends and where to.
#[test]
fn who_sends_is_taken_out_of_a_variable_of_a_server() {
    for url in ["https://{host}/v1", "https://a.example/{host}", "{host}"] {
        let import = import(&format!(
            "openapi: 3.1.0\ninfo: {{ title: Shop }}\nservers: [{{ url: '{url}', variables: {{ host: {{ default: 'ana:hunter2@a.test' }} }} }}]\npaths: {{ /a: {{ get: {{}} }} }}\n"
        ));
        assert_eq!(variables(&import, 0), [("base_url", None)], "{url}");
        let there = format!("{} {:?}", import.environments[0].name, import.left_out);
        assert!(!there.contains("hunter2"), "{url}\n{there}");
        assert!(!there.contains("ana"), "{url}\n{there}");
    }
}

/// Somebody writes there who to log in as, and it is the name of an environment.
#[test]
fn a_secret_of_the_description_of_a_server_is_in_no_name() {
    for (says, name) in [
        ("Sandbox, password: hunter2", "Shop (Sandbox, password: …)"),
        (
            "Sandbox. **Password**: hunter2",
            "Shop (Sandbox. **Password**: …)",
        ),
        ("Sandbox", "Shop (Sandbox)"),
    ] {
        let import = import(&format!(
            "openapi: 3.1.0\ninfo: {{ title: Shop }}\nservers: [{{ url: 'https://a.example', description: '{says}' }}]\npaths: {{ /a: {{ get: {{}} }} }}\n"
        ));
        assert_eq!(import.environments[0].name, name);
    }
}

/// `user:ana@example.com` says whose email it is: only in a variable would it be who sends.
#[test]
fn an_email_with_what_it_is_of_is_no_secret_in_an_example() {
    let (request, import) = one(
        "parameters: [{ name: X-User, in: header, required: true, example: 'user:ana@example.com' }], requestBody: { content: { application/json: { example: { members: ['user:ana@example.com'] } } } }",
        "",
    );
    assert!(text_of(&request).contains("user:ana@example.com"));
    assert!(rows(&request.headers).contains(&("X-User", "user:ana@example.com", true)));
    // Nothing else is asked for: only the address of a server is there.
    let names: Vec<&str> = variables(&import, 0)
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(names, ["base_url"]);
}

/// What the body says that is a secret is one in the value of a parameter with a plain name, and
/// all the rest of that value stays.
#[test]
fn only_the_secret_of_a_value_is_taken_out_of_it() {
    for (example, left) in [
        ("Server=x;mine=hunter2", "Server=x;mine={{mine}}"),
        (
            "https://a.test/?mine=hunter2&b=1",
            "https://a.test/?mine={{mine}}&b=1",
        ),
        (
            "https://a.test/?q=%7B%22mine%22%3A%22hunter2%22%7D&b=1",
            "https://a.test/?q={{q}}&b=1",
        ),
    ] {
        for at in ["query", "header"] {
            let (request, _) = one(
                &format!(
                    "parameters: [{{ name: note, in: {at}, required: true, example: '{example}' }}], requestBody: {{ content: {{ application/json: {{ schema: {{ properties: {{ mine: {{ type: string, format: password }} }} }} }} }} }}"
                ),
                "",
            );
            let there = if at == "query" {
                &request.query
            } else {
                &request.headers
            };
            assert!(rows(there).contains(&("note", left, true)), "{there:?}");
        }
    }
}

/// `mine` looks like nothing: a description has it as a secret because a schema says so.
#[test]
fn a_name_that_a_schema_says_is_in_no_description() {
    let own = "requestBody: { content: { application/json: { schema: { properties: { mine: { type: string, format: password } } } } } }";
    for says in [
        "Send mine: 7712034 and then wait",
        "Send **mine**: 7712034",
        "curl https://a.test/?mine=7712034",
        "| mine | user |\n|---|---|\n| hunter2 | ana |",
        "| mine | hunter2 |",
    ] {
        let of_operation = format!("description: \"{says}\", {own}");
        let of_parameter =
            format!("parameters: [{{ name: note, in: query, description: \"{says}\" }}], {own}");
        for all in [of_operation, of_parameter] {
            let there = format!("{:?}", one(&all, "").0);
            assert!(!there.contains("7712034"), "{there}");
            assert!(!there.contains("hunter2"), "{there}");
        }
        // With nobody to say it, it is a word as any other.
        let there = format!("{:?}", one(&format!("description: \"{says}\""), "").0);
        assert!(
            there.contains("7712034") || there.contains("hunter2"),
            "{there}"
        );
    }
}

/// An ordinary word can be the name of a password in a schema, and what is after it is taken out.
#[test]
fn a_description_that_is_cut_is_told() {
    let own = "requestBody: { content: { application/json: { schema: { properties: { code: { type: string, format: password } } } } } }";
    let says = "Status code: 401 when it is not you";
    let parameter = format!("parameters: [{{ name: note, in: query, description: '{says}' }}]");
    for says in [format!("description: '{says}'"), parameter] {
        let (_, import) = one(&format!("{says}, {own}"), "");
        assert_eq!(whats(&import), [&What::DescriptionCut], "{says}");
        assert_eq!(import.left_out[0].place.first().unwrap(), "Shop");
        let (_, import) = one(&says, "");
        assert!(import.left_out.is_empty(), "{:?}", import.left_out);
    }
    // In the middle of a text, a tag that lays it out names nothing.
    let text = format!("description: 'It says <code>401</code>, and stops', {own}");
    let (request, import) = one(&text, "");
    let left = "It says <code>401</code>, and stops";
    assert_eq!(request.description.as_deref(), Some(left));
    assert!(import.left_out.is_empty(), "{:?}", import.left_out);
}

/// As a service of payments has it: a field that can have anything inside, and has nothing.
#[test]
fn a_field_of_a_form_with_nothing_inside_is_there() {
    let form = |media: &str, says: &str| {
        let says = format!("requestBody: {{ content: {{ {media}: {{ {says} }} }} }}");
        let (request, import) = one(&says, "");
        assert!(import.left_out.is_empty(), "{:?}", import.left_out);
        match request.body {
            Some(Body::Form { fields }) => {
                let all = fields.into_iter();
                all.map(|row| (row.name, row.value.unwrap(), row.enabled))
                    .collect::<Vec<_>>()
            }
            Some(Body::Multipart { parts }) => {
                let all = parts.into_iter();
                all.map(|part| (part.name, part.value.unwrap(), part.enabled))
                    .collect()
            }
            other => panic!("{other:?}"),
        }
    };
    let urlencoded = "application/x-www-form-urlencoded";
    let deep = "encoding: { metadata: { style: deepObject, explode: true } }";
    let schema = "schema: { properties: { metadata: { type: object, additionalProperties: { type: string } } } }";
    let row = |name: &str, value: &str, enabled| (name.to_owned(), value.to_owned(), enabled);
    for (media, says, expected) in [
        (
            urlencoded,
            format!("example: {{ a: 1, metadata: {{}} }}, {deep}"),
            vec![row("a", "1", true), row("metadata", "", false)],
        ),
        (
            urlencoded,
            format!("{schema}, example: {{ metadata: {{}} }}, {deep}"),
            vec![row("metadata", "", false)],
        ),
        (
            urlencoded,
            "example: { metadata: {} }, encoding: { metadata: { explode: true } }".to_owned(),
            vec![row("metadata", "", false)],
        ),
        (
            urlencoded,
            "example: { metadata: {}, expand: [] }".to_owned(),
            vec![row("metadata", "{}", true), row("expand", "", false)],
        ),
        (
            "multipart/form-data",
            "example: { expand: [] }".to_owned(),
            vec![row("expand", "", false)],
        ),
    ] {
        assert_eq!(form(media, &says), expected, "{says}");
    }
    assert!(!form(urlencoded, &format!("{schema}, {deep}")).is_empty());
}

/// `mine,x`: the fields of an object and their values, one after another in a text.
#[test]
fn a_password_in_a_text_with_the_fields_together_is_found() {
    let own = "properties: { mine: { type: string, format: password }, a: { type: string } }";
    let object = format!("schema: {{ type: object, {own} }}");
    let row = |at: &str, says: &str| {
        let says = format!(
            "parameters: [{{ in: {at}, name: filter, required: true, explode: false, {says} }}]"
        );
        let request = one(&says, "").0;
        let there = if at == "query" {
            request.query
        } else {
            request.headers
        };
        there[0].value.clone().unwrap()
    };
    let form = |says: &str| {
        let says = format!(
            "requestBody: {{ content: {{ application/x-www-form-urlencoded: {{ encoding: {{ filter: {{ explode: false }} }}, {says} }} }} }}"
        );
        match one(&says, "").0.body {
            Some(Body::Form { fields }) => fields[0].value.clone().unwrap(),
            other => panic!("{other:?}"),
        }
    };
    for says in [
        format!("{object}, example: 'mine,hunter2'"),
        format!("{object}, example: 'a,1,mine,hunter2'"),
        format!("{object}, examples: {{ one: {{ value: 'mine,hunter2' }} }}"),
        format!("schema: {{ {own}, example: 'mine,hunter2' }}"),
        format!("schema: {{ allOf: [{{ {own} }}] }}, example: 'mine,hunter2'"),
        "schema: { type: object }, example: 'password,hunter2'".to_owned(),
        "schema: { additionalProperties: { format: password } }, example: 'one,hunter2'".to_owned(),
    ] {
        for at in ["query", "header"] {
            assert_eq!(row(at, &says), "{{filter}}", "{at} {says}");
        }
    }
    let pipes = format!("style: pipeDelimited, {object}, example: 'mine|hunter2'");
    assert_eq!(row("query", &pipes), "{{filter}}");
    let in_form = format!(
        "schema: {{ properties: {{ filter: {{ {own} }} }} }}, example: {{ filter: 'mine,hunter2' }}"
    );
    assert_eq!(form(&in_form), "{{filter}}");
    // A list of names has no values, even when one of them is a password somewhere else.
    for says in [
        "example: 'password,name'",
        "schema: { type: string }, example: 'password,name'",
        "schema: { type: array, items: { type: string } }, example: 'password,name'",
        "schema: { type: object }, example: 'a,1'",
    ] {
        let text = if says.contains("a,1") {
            "a,1"
        } else {
            "password,name"
        };
        assert_eq!(row("query", says), text, "{says}");
        assert_eq!(row("header", says), text, "{says}");
    }
    let list = "schema: { properties: { filter: { type: string } } }, example: { filter: 'password,name' }";
    assert_eq!(form(list), "password,name");
}

/// Wherever an example has one, and however it is written.
#[test]
fn a_secret_is_found_however_it_is_written() {
    let in_a = |at: &str, says: &str| {
        format!("parameters: [{{ in: {at}, name: filter, required: true, {says} }}]")
    };
    let body = |says: &str| format!("requestBody: {{ content: {{ {says} }} }}");
    let form = "application/x-www-form-urlencoded";
    let json = "content: { application/json: {";
    let own = "schema: { properties: { mine: { type: string, format: password } } }";
    let deep = "schema: { properties: { a: { properties: { mine: { type: string, format: password } } } } }";
    let mut kept = Vec::new();
    for says in [
        in_a("query", "example: { password: hunter2 }"),
        in_a(
            "query",
            "explode: false, example: { a: 1, password: hunter2 }",
        ),
        in_a(
            "query",
            "style: pipeDelimited, example: { password: hunter2 }",
        ),
        in_a("query", "style: deepObject, example: { password: hunter2 }"),
        in_a(
            "query",
            "style: deepObject, example: { a: { password: hunter2 } }",
        ),
        in_a("query", "example: [{ password: hunter2 }]"),
        in_a("query", "explode: false, example: [{ password: hunter2 }]"),
        in_a("header", "example: { password: hunter2 }"),
        in_a("query", &format!("example: {{ mine: hunter2 }}, {own}")),
        in_a(
            "query",
            &format!("style: deepObject, example: {{ mine: hunter2 }}, {own}"),
        ),
        in_a(
            "query",
            &format!("explode: false, example: {{ mine: hunter2 }}, {own}"),
        ),
        in_a("header", &format!("example: {{ mine: hunter2 }}, {own}")),
        in_a(
            "query",
            &format!("example: {{ a: {{ mine: hunter2 }} }}, {deep}"),
        ),
        in_a(
            "query",
            &format!("{json} example: {{ password: hunter2 }} }} }}"),
        ),
        in_a(
            "query",
            &format!("{json} example: {{ a: {{ mine: hunter2 }} }}, {deep} }} }}"),
        ),
        in_a(
            "query",
            "schema: { example: { password: hunter2 }, type: object }, explode: false",
        ),
        body(&format!(
            "application/json: {{ example: {{ a: {{ mine: hunter2 }} }}, {deep} }}"
        )),
        body(&format!(
            "{form}: {{ example: {{ a: {{ password: hunter2 }} }} }}"
        )),
        body(&format!(
            "{form}: {{ example: {{ a: {{ mine: hunter2 }} }}, {deep} }}"
        )),
        body(&format!(
            "{form}: {{ example: {{ a: [{{ password: hunter2 }}] }} }}"
        )),
        body(&format!(
            "multipart/form-data: {{ example: {{ a: {{ mine: hunter2 }} }}, {deep} }}"
        )),
        body(&format!(
            "application/json: {{ schema: {{ example: {{ mine: hunter2 }}, {} }} }}",
            &own["schema: { ".len()..own.len() - 2]
        )),
        body("application/json: { example: { password: 7712034 } }"),
        body(&format!(
            "application/json: {{ example: {{ mine: 7712034 }}, {own} }}"
        )),
        body(&format!(
            "{form}: {{ example: {{ mine: 7712034 }}, {own} }}"
        )),
        in_a(
            "query",
            &format!("explode: false, example: {{ mine: 7712034 }}, {own}"),
        ),
        body("application/xml: { example: '<a><password>hunter2</password></a>' }"),
        body("text/plain: { example: '{\"password\": \"hunter2\"}' }"),
    ] {
        let text = api(&format!("  /a: {{ post: {{ {says} }} }}"), "");
        let (files, ..) = written(&import(&text));
        let has =
            |(_, text): &(PathBuf, String)| text.contains("hunter2") || text.contains("7712034");
        if files.iter().any(has) {
            kept.push(says);
        }
    }
    assert!(kept.is_empty(), "{kept:#?}");
}

/// The ones of `all`, each what an operation says, that leave its example of a secret in a file.
fn that_keep_it(all: &[&str]) -> Vec<String> {
    let mut kept = Vec::new();
    for says in all {
        let text = api(&format!("  /a: {{ post: {{ {says} }} }}"), SECRETS);
        let import = import(&text);
        let (files, ..) = written(&import);
        let has = |text: &str| text.contains("hunter2") || text.contains("7712034");
        if files.iter().any(|(_, text)| has(text)) || has(&format!("{:?}", import.left_out)) {
            kept.push((*says).to_owned());
        }
    }
    kept
}

const SECRETS: &str = "components: { schemas: { Secret: { type: string, format: password }, Called: { type: string, format: password, xml: { name: Code } }, Map: { type: object, additionalProperties: { $ref: '#/components/schemas/Secret' } } } }";

#[test]
fn a_secret_that_an_xml_calls_in_another_way_is_one() {
    let kept = that_keep_it(&[
        "requestBody: { content: { application/xml: { schema: { properties: { code: { type: string, format: password, example: hunter2, xml: { name: Code } } } } } } }",
        "requestBody: { content: { application/xml: { schema: { properties: { code: { type: string, format: password, example: hunter2, xml: { name: Code, attribute: true } } } } } } }",
        "requestBody: { content: { application/xml: { schema: { properties: { code: { type: string, format: password, example: hunter2, xml: { name: Code, prefix: s } } } } } } }",
        "requestBody: { content: { application/xml: { schema: { properties: { codes: { type: array, xml: { wrapped: true, name: All }, items: { type: string, format: password, example: hunter2, xml: { name: Code } } } } } } } }",
        "requestBody: { content: { application/xml: { schema: { properties: { code: { $ref: '#/components/schemas/Called' } } }, example: '<a><Code>hunter2</Code></a>' } } }",
        "requestBody: { content: { application/xml: { schema: { properties: { code: { $ref: '#/components/schemas/Called' } } }, example: { Code: 7712034 } } } }",
        "requestBody: { content: { application/xml: { schema: { $ref: '#/components/schemas/Called' }, example: hunter2 } } }",
        "requestBody: { content: { application/xml: { schema: { $ref: '#/components/schemas/Called' }, example: '<Code>hunter2</Code>' } } }",
    ]);
    assert!(kept.is_empty(), "{kept:#?}");
}

#[test]
fn a_parameter_is_a_secret_when_what_it_is_made_of_is() {
    let kept = that_keep_it(&[
        "parameters: [{ in: query, name: mine, schema: { type: array, items: { type: string, format: password, example: hunter2 } } }]",
        "parameters: [{ in: query, name: mine, example: [hunter2, 7712034], schema: { type: array, items: { $ref: '#/components/schemas/Secret' } } }]",
        "parameters: [{ in: query, name: mine, schema: { allOf: [{ $ref: '#/components/schemas/Secret' }], example: hunter2 } }]",
        "parameters: [{ in: header, name: X-Mine, schema: { oneOf: [{ type: integer }, { allOf: [{ $ref: '#/components/schemas/Secret' }] }], default: hunter2 } }]",
        "parameters: [{ in: query, name: mine, schema: { $ref: '#/components/schemas/Secret', example: hunter2 } }]",
        "parameters: [{ in: query, name: mine, example: hunter2, schema: { type: string, $ref: '#/components/schemas/Map/additionalProperties' } }]",
        "parameters: [{ in: query, name: mine, example: hunter2, content: { text/plain: { schema: { anyOf: [{ $ref: '#/components/schemas/Secret' }] } } } }]",
    ]);
    assert!(kept.is_empty(), "{kept:#?}");
    let import = import(&api(
        "  '/a/{mine}': { get: { parameters: [{ in: path, name: mine, required: true, schema: { type: array, items: { format: password, example: hunter2 } } }] } }",
        "",
    ));
    let all = all_in(&import.collections[0]);
    assert_eq!(all[0].2.path["mine"], "{{mine}}");
}

#[test]
fn a_secret_in_a_body_of_any_type_is_one() {
    let schema = "schema: { properties: { mine: { $ref: '#/components/schemas/Secret' }, keys: { $ref: '#/components/schemas/Map' } } }";
    let bodies = [
        "application/yaml: { example: { mine: hunter2 }, SCHEMA }",
        "application/yaml: { example: \"mine: hunter2\\nother: 1\\n\", SCHEMA }",
        "application/yaml: { example: \"mine: |\\n  hunter2\\n\", SCHEMA }",
        "application/yaml: { example: \"mine:\\n  - 7712034\\n\", SCHEMA }",
        "text/x-yaml: { example: \"keys:\\n  one: hunter2\\n\", SCHEMA }",
        "application/x-ndjson: { example: \"{\\\"mine\\\": \\\"hunter2\\\"}\\n{\\\"mine\\\": 7712034}\\n\", SCHEMA }",
        "text/plain: { example: 'mine=hunter2', SCHEMA }",
        "text/plain: { example: '{\"mine\": \"hunter2\"}', SCHEMA }",
        "text/plain: { example: { mine: hunter2 }, SCHEMA }",
        "text/plain: { example: hunter2, schema: { $ref: '#/components/schemas/Secret' } }",
        "text/plain: { schema: { type: string, format: password, example: 7712034 } }",
        "application/octet-stream: { example: hunter2, schema: { allOf: [{ $ref: '#/components/schemas/Secret' }] } }",
        "application/json: { example: hunter2, schema: { $ref: '#/components/schemas/Secret' } }",
        "application/json: { example: [hunter2], schema: { type: array, items: { $ref: '#/components/schemas/Secret' } } }",
        "application/json: { example: { note: '{\"mine\": \"hunter2\"}' }, SCHEMA }",
        "application/x-www-form-urlencoded: { example: { note: '{\"mine\": \"hunter2\"}' }, SCHEMA }",
    ];
    let bodies = bodies.map(|body| {
        let body = body.replace("SCHEMA", schema);
        format!("requestBody: {{ content: {{ {body} }} }}")
    });
    let kept = that_keep_it(&bodies.each_ref().map(String::as_str));
    assert!(kept.is_empty(), "{kept:#?}");
}

#[test]
fn a_secret_with_any_name_is_one() {
    let map = "schema: { $ref: '#/components/schemas/Map' }";
    let all = [
        "requestBody: { content: { application/json: { example: { one: hunter2 }, MAP } } }",
        "requestBody: { content: { application/json: { example: '{\"one\": 7712034}', MAP } } }",
        "requestBody: { content: { application/json: { schema: { properties: { keys: { $ref: '#/components/schemas/Map', example: { one: hunter2 } } } } } } }",
        "requestBody: { content: { application/json: { schema: { type: array, items: { allOf: [{ $ref: '#/components/schemas/Map' }] }, example: [{ one: hunter2 }] } } } }",
        "requestBody: { content: { application/json: { example: { one: { two: [hunter2] } }, schema: { additionalProperties: { additionalProperties: { type: array, items: { format: password } } } } } } }",
        "requestBody: { content: { application/json: { example: { x-one: hunter2 }, schema: { patternProperties: { '^x-': { format: password } } } } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { example: { one: hunter2 }, MAP } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { example: 'one=hunter2', MAP } } }",
        "requestBody: { content: { multipart/form-data: { example: { one: hunter2 }, MAP } } }",
        "requestBody: { content: { application/xml: { example: { one: hunter2 }, MAP } } }",
        "requestBody: { content: { text/plain: { example: '{\"one\": \"hunter2\"}', MAP } } }",
        "requestBody: { content: { application/x-ndjson: { example: \"{\\\"a\\\": \\\"hunter2\\\"}\\n{\\\"b\\\": 7712034}\\n\", MAP } } }",
        "requestBody: { content: { application/x-ndjson: { example: \"{\\\"a\\\": \\\"hunter2\\\"}\\n{\\\"b\\\": 7712034}\\n\", schema: { type: array, items: { $ref: '#/components/schemas/Map' } } } } }",
        "parameters: [{ in: query, name: a, example: { one: hunter2 }, MAP }]",
        "parameters: [{ in: query, name: a, explode: false, example: { one: hunter2 }, MAP }]",
        "parameters: [{ in: query, name: a, style: deepObject, example: { one: hunter2 }, MAP }]",
        "parameters: [{ in: query, name: a, content: { application/json: { example: { one: hunter2 }, MAP } } }]",
        "parameters: [{ in: header, name: a, example: { one: hunter2 }, MAP }]",
    ];
    let all = all.map(|says| says.replace("MAP", map));
    let kept = that_keep_it(&all.each_ref().map(String::as_str));
    assert!(kept.is_empty(), "{kept:#?}");
    // Only there: the same name is an example as any other somewhere else.
    let import = import(&api(
        "  /a: { post: { requestBody: { content: { application/json: { example: { one: hunter2 }, schema: { $ref: '#/components/schemas/Map' } } } } } }\n  /b: { post: { requestBody: { content: { application/json: { example: { one: x } } } } } }",
        SECRETS,
    ));
    let all = all_in(&import.collections[0]);
    assert_eq!(text_of(&all[0].2), "{\n  \"one\": \"{{one}}\"\n}");
    assert_eq!(text_of(&all[1].2), "{\n  \"one\": \"x\"\n}");
}

/// A request with no name is called by its address, which some documents write with its query.
#[test]
fn a_secret_of_an_address_is_in_no_name() {
    let paths = "  /users?api_key=hunter2&page=1: { get: { tags: [A, B] } }\n  /orders?mine=hunter2: { get: { parameters: [{ in: query, name: mine, schema: { type: string, format: password } }] } }\n  /a#access_token=hunter2: { get: {} }";
    let names = |choices: &Choices| {
        let import = read_with(&api(paths, ""), choices);
        let (files, ..) = written(&import);
        for (path, text) in files {
            let text = format!("{}: {text}", path.display());
            assert!(!text.contains("hunter2"), "{text}");
        }
        assert!(!format!("{:?}", import.left_out).contains("hunter2"));
        let all = all_in(&import.collections[0]).into_iter();
        all.map(|one| one.1).collect::<Vec<_>>()
    };
    let mut found = names(&Choices::default());
    found.sort();
    let expected = [
        "GET /a#access_token=…",
        "GET /orders?mine=…",
        "GET /users?api_key=…&page=1",
    ];
    assert_eq!(found, expected);
    names(&Choices {
        folders: FoldersBy::Path,
        names: NamedBy::Address,
        ..Choices::default()
    });
}

#[test]
fn a_secret_of_the_address_of_a_server_is_asked_for() {
    let servers = "servers: [{ url: 'https://api.example/bot{token}/', variables: { token: { default: hunter2 } } }, { url: 'https://{region}.example/{key}', variables: { region: { default: eu }, key: { enum: [hunter2] } } }, { url: 'ws://a.example/{token}', variables: { token: { default: hunter2 } } }]";
    let own = "  /a: { get: { servers: [{ url: 'https://b.example/{password}', variables: { password: { default: hunter2 } } }] } }";
    let text = format!("openapi: 3.0.0\ninfo: {{ title: A }}\n{servers}\npaths:\n{own}");
    let import = import(&text);
    let names: Vec<&str> = import.environments.iter().map(|one| &*one.name).collect();
    assert_eq!(names, ["A (api.example/bot…)", "A (eu.example/…)"]);
    for at in 0..2 {
        assert_eq!(
            variables(&import, at),
            [("base_url", None), ("base_url_2", None)]
        );
    }
    let (files, ..) = written(&import);
    assert!(files.iter().all(|(_, text)| !text.contains("hunter2")));
    assert!(!format!("{:?}", import.left_out).contains("hunter2"));
}

/// What a document says that is only in its tests is never sent to the one that is live.
#[test]
fn an_operation_goes_only_to_the_servers_that_it_says() {
    let live = "{ url: 'https://live.example' }";
    let test = "{ url: 'https://test.example/' }";
    let more = "{ url: 'https://more.example' }";
    let of = |own: &str| {
        let text = format!(
            "openapi: 3.0.0\ninfo: {{ title: A }}\nservers: [{live}, {test}]\npaths:\n  /a: {{ {own} }}"
        );
        let import = import(&text);
        let url = all_in(&import.collections[0]).remove(0).2.url;
        let other = |at: usize| {
            let all = variables(&import, at);
            all.get(1).and_then(|one| one.1).map(str::to_owned)
        };
        (url, other(0), other(1))
    };
    let own = |live: &str, test: &str| {
        let address = |host: &str| Some(format!("https://{host}.example"));
        ("{{base_url_2}}/a".to_owned(), address(live), address(test))
    };
    let same = ("/a".to_owned(), None, None);
    assert_eq!(
        of(&format!("get: {{ servers: [{test}] }}")),
        own("test", "test")
    );
    assert_eq!(
        of(&format!("get: {{ servers: [{live}] }}")),
        own("live", "live")
    );
    assert_eq!(
        of(&format!("servers: [{test}], get: {{}}")),
        own("test", "test")
    );
    assert_eq!(of("get: {}"), same);
    assert_eq!(of(&format!("get: {{ servers: [{test}, {live}] }}")), same);
    // Those of the path are not the ones of an operation that says its own.
    let both = format!("servers: [{live}], get: {{ servers: [{test}] }}");
    assert_eq!(of(&both), own("test", "test"));
    // In each environment its own one, when it is one of them.
    let some = format!("get: {{ servers: [{more}, {test}] }}");
    assert_eq!(of(&some), own("more", "test"));
}

#[test]
fn a_form_is_read_as_it_is_written() {
    let form = |media: &str, says: &str| {
        let (request, import) = one(
            &format!("requestBody: {{ content: {{ {media}: {{ {says} }} }} }}"),
            "",
        );
        let fields = match request.body {
            Some(Body::Form { fields }) => fields,
            Some(Body::Multipart { parts }) => parts
                .into_iter()
                .map(|part| Row::new(part.name, part.value.unwrap_or_default()))
                .collect(),
            other => panic!("{other:?}"),
        };
        let fields = fields.into_iter();
        let fields = fields.map(|row| format!("{}={}", row.name, row.value.unwrap_or_default()));
        let is_told = whats(&import).contains(&&What::Part("example".to_owned()));
        (fields.collect::<Vec<_>>().join("&"), is_told)
    };
    let written = "application/x-www-form-urlencoded";
    let parts = "multipart/form-data";
    for (media, says, expected, is_told) in [
        (
            written,
            "example: 'a=1&b=x+y&a=2&password=hunter2'",
            "a=1&a=2&b=x y&password={{password}}",
            false,
        ),
        (written, "example: '{\"a\": 1}'", "a=1", false),
        (written, "example: 'only words'", "", true),
        (written, "example: [1]", "", true),
        (
            written,
            "example: 'only words', schema: { properties: { a: { example: 1 } } }",
            "a=1",
            true,
        ),
        (parts, "example: '{\"a\": 1}'", "a=1", false),
        (parts, "example: '--x'", "", true),
    ] {
        let expected = (expected.to_owned(), is_told);
        assert_eq!(form(media, says), expected, "{media}: {says}");
    }
}

/// Looking for a secret costs too, and what was not looked at is not written.
#[test]
fn an_example_that_takes_too_long_to_look_at_is_left_out() {
    let patterns: Vec<String> = (0..2_000).map(|n| format!("'^{n}': {{}}")).collect();
    let started = cpu_time::ThreadTime::now();
    let (request, import) = one(
        &format!(
            "requestBody: {{ content: {{ application/json: {{ example: {{ one: hunter2 }}, schema: {{ patternProperties: {{ {}, 'on(?=e)': {{ format: password }} }} }} }} }} }}",
            patterns.join(", ")
        ),
        "",
    );
    assert!(!text_of(&request).contains("hunter2"));
    assert!(whats(&import).contains(&&What::BodyCut));
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    // A pattern that is not read here is of any name.
    let (request, _) = one(
        "requestBody: { content: { application/json: { example: { one: hunter2 }, schema: { patternProperties: { 'on(?=e)': { format: password } } } } } }",
        "",
    );
    assert_eq!(text_of(&request), "{\n  \"one\": \"{{one}}\"\n}");
}

/// The example can be the one of the schema, and be written as a text there too.
#[test]
fn the_example_of_a_schema_is_read_as_the_one_of_the_body() {
    let body = |content: &str| {
        let says = format!("requestBody: {{ content: {{ {content} }} }}");
        one(&says, SECRETS).0
    };
    let json = body("application/json: { schema: { type: object, example: '{\"a\": 1}' } }");
    assert_eq!(text_of(&json), "{\n  \"a\": 1\n}");
    let secret = body(
        "application/json: { schema: { type: object, additionalProperties: { type: string, format: password }, example: '{\"one\": \"hunter2\"}' } }",
    );
    assert_eq!(text_of(&secret), "{\n  \"one\": \"{{one}}\"\n}");
    let form = body("application/x-www-form-urlencoded: { schema: { example: 'a=1&b=2' } }");
    let Some(Body::Form { fields }) = &form.body else {
        panic!("{:?}", form.body);
    };
    assert_eq!(rows(fields), [("a", "1", true), ("b", "2", true)]);
    // What may be one text or an object with a secret is a text as any other.
    let text = body(
        "application/json: { schema: { properties: { owner: { oneOf: [{ type: string }, { properties: { mine: { format: password } } }], example: 'ana: 1' } } } }",
    );
    assert_eq!(text_of(&text), "{\n  \"owner\": \"ana: 1\"\n}");
}

#[test]
fn a_secret_that_is_in_a_text_is_one() {
    let map = "schema: { $ref: '#/components/schemas/Map' }";
    let own = "schema: { properties: { mine: { $ref: '#/components/schemas/Secret' } } }";
    let all = [
        // In a text of the schema, or of a field.
        "requestBody: { content: { application/json: { schema: { $ref: '#/components/schemas/Map', example: '{\"one\": \"hunter2\"}' } } } }",
        "requestBody: { content: { application/json: { schema: { properties: { keys: { allOf: [{ $ref: '#/components/schemas/Map' }], example: '{\"one\": \"hunter2\"}' } } } } } }",
        "requestBody: { content: { application/json: { example: { keys: 'one=hunter2' }, schema: { properties: { keys: { $ref: '#/components/schemas/Map' } } } } } }",
        "requestBody: { content: { application/json: { example: '{\"one\": \"hunter2\",}', MAP } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { example: { keys: 'one=hunter2' }, schema: { properties: { keys: { $ref: '#/components/schemas/Map' } } } } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { schema: { $ref: '#/components/schemas/Map', example: 'one=hunter2' } } } }",
        "requestBody: { content: { application/yaml: { schema: { $ref: '#/components/schemas/Map', example: \"one: |\\n  hunter2\\n\" } } } }",
        "requestBody: { content: { application/x-ndjson: { schema: { $ref: '#/components/schemas/Map', example: \"{\\\"one\\\": \\\"hunter2\\\"}\\n{\\\"two\\\": 7712034}\\n\" } } } }",
        "requestBody: { content: { multipart/form-data: { schema: { $ref: '#/components/schemas/Map', example: '{\"one\": \"hunter2\"}' } } } }",
        // The whole of it is one, or it has a name with a space.
        "requestBody: { content: { application/json: { schema: { type: string, format: password, example: '{\"x\": \"hunter2\"}' } } } }",
        "requestBody: { content: { application/json: { schema: { allOf: [{ $ref: '#/components/schemas/Secret' }], example: '[{\"x\": {\"y\": 7712034}}]' } } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { schema: { type: string, format: password, example: 'x=hunter2' } } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { schema: { $ref: '#/components/schemas/Map', example: 'my+name=hunter2' } } } }",
        "requestBody: { content: { multipart/form-data: { schema: { type: string, format: password, example: '{\"x\": \"hunter2\"}' } } } }",
        "requestBody: { content: { application/yaml: { schema: { $ref: '#/components/schemas/Map', example: 'my name: hunter2' } } } }",
        "requestBody: { content: { application/x-ndjson: { schema: { $ref: '#/components/schemas/Map', example: \"{\\\"my name\\\": \\\"hunter2\\\"}\\n{\\\"my name\\\": 7712034}\\n\" } } } }",
        "requestBody: { content: { application/xml: { schema: { type: string, format: password, example: '<a>hunter2</a>' } } } }",
        "requestBody: { content: { application/xml: { example: '<a>hunter2</a>', schema: { $ref: '#/components/schemas/Secret' } } } }",
        "requestBody: { content: { application/xml: { example: '<a><b>hunter2</b></a>', schema: { type: array, items: { $ref: '#/components/schemas/Secret' } } } } }",
        "requestBody: { content: { application/json: { example: hunter2, schema: { type: array, items: { $ref: '#/components/schemas/Secret' } } } } }",
        "requestBody: { content: { application/json: { example: { a: 'hunter2,7712034' }, schema: { properties: { a: { type: array, items: { $ref: '#/components/schemas/Secret' } } } } } } }",
        // In the value of what has a plain name: only the body says that `mine` is a secret, as a
        // schema of the same parameter would take all its value for one.
        "parameters: [{ in: query, name: a, example: 'Server=x;mine=hunter2' }], requestBody: { content: { application/json: { OWN } } }",
        "parameters: [{ in: header, name: a, example: 'https://a.test/?mine=hunter2&b=1' }], requestBody: { content: { application/json: { OWN } } }",
        "parameters: [{ in: query, name: a, example: 'https://a.test/?q=%7B%22mine%22%3A%22hunter2%22%7D&b=1' }], requestBody: { content: { application/json: { OWN } } }",
        "requestBody: { content: { application/json: { example: { a: 'https://ana maria:hunter2@a.test' } } } }",
        // With other capitals.
        "requestBody: { content: { application/json: { example: { Mine: hunter2 }, OWN } } }",
        "requestBody: { content: { application/json: { example: { MINE: 7712034 }, OWN } } }",
        "requestBody: { content: { application/xml: { example: '<a><Mine>hunter2</Mine></a>', OWN } } }",
        "requestBody: { content: { text/plain: { example: 'Mine=hunter2', OWN } } }",
        "requestBody: { content: { application/x-www-form-urlencoded: { example: 'Mine=hunter2', OWN } } }",
        "parameters: [{ in: query, name: a, style: deepObject, example: { Mine: hunter2 }, OWN }]",
        // A map of them.
        "requestBody: { content: { application/xml: { example: '<a><one>hunter2</one></a>', MAP } } }",
        "requestBody: { content: { application/xml: { example: '<a><s:one two=\"7712034\">hunter2</s:one></a>', MAP } } }",
        "requestBody: { content: { application/xml: { example: '<a><Keys><one>hunter2</one></Keys></a>', schema: { properties: { keys: { allOf: [{ $ref: '#/components/schemas/Map' }], xml: { name: Keys } } } } } } }",
        "requestBody: { content: { text/plain: { example: 'one=hunter2&two=7712034', MAP } } }",
        "requestBody: { content: { text/plain: { example: 'one: hunter2', MAP } } }",
        "parameters: [{ in: query, name: a, content: { application/json: { example: '{\"one\": \"hunter2\"}', MAP } } }]",
        "parameters: [{ in: query, name: a, content: { application/x-www-form-urlencoded: { example: 'one=hunter2', MAP } } }]",
        "parameters: [{ in: query, name: a, content: { application/x-www-form-urlencoded: { example: 'mine=hunter2', OWN } } }]",
        "parameters: [{ in: header, name: a, content: { application/xml: { example: '<one>hunter2</one>', MAP } } }]",
    ];
    let all = all.map(|says| says.replace("MAP", map).replace("OWN", own));
    let kept = that_keep_it(&all.each_ref().map(String::as_str));
    assert!(kept.is_empty(), "{kept:#?}");
}
