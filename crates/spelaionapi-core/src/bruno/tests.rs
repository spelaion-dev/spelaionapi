use std::path::Path;

use serde_json::json;

use crate::importing::tests::{Arrived, SECRET};
use crate::openapi::Choices;
use crate::postman::{NotPostman, What};

/// A folder of the disk, with these files in it.
struct Disk(tempfile::TempDir);

impl Disk {
    fn of(files: &[(&str, &str)]) -> Self {
        let disk = Self(tempfile::tempdir().unwrap());
        for (name, text) in files {
            disk.put(name, text);
        }
        disk
    }

    fn put(&self, name: &str, text: &str) {
        let file = self.0.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn at(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }

    fn import(&self) -> Arrived {
        Arrived::read(&[self.0.path()])
    }

    fn problem(&self) -> NotPostman {
        let read = crate::importing::read_files(&[self.0.path()], &Choices::default());
        read.map(|_| ()).unwrap_err().problem
    }
}

const SHOP: &str = r#"{ "version": "1", "name": "Shop", "type": "collection",
    "ignore": ["node_modules", ".git", "old"],
    "proxy": { "enabled": true, "hostname": "proxy.example",
        "auth": { "password": "hunter2-the-secret" } },
    "clientCertificates": { "enabled": true, "certs": [{ "domain": "x", "passphrase": "hunter2-the-secret" }] } }"#;

/// The same shop in files `.bru` and in YAML: folders in folders, with what each gives.
const BRU: &[(&str, &str)] = &[
    ("bruno.json", SHOP),
    (
        "collection.bru",
        "headers {\n  X-Tenant: {{tenant}}\n  X-Trace: all\n}\n\nauth {\n  mode: bearer\n}\n\n\
         auth:bearer {\n  token: {{token}}\n}\n\nvars:pre-request {\n  tenant: acme\n  base: http://localhost\n}\n\n\
         script:pre-request {\n  bru.setVar('a', 1);\n}\n\ndocs {\n  What the shop answers\n}\n",
    ),
    (
        "orders/folder.bru",
        "meta {\n  name: Orders\n  seq: 2\n}\n\nheaders {\n  x-trace: orders\n}\n\nauth {\n  mode: none\n}\n\n\
         vars:pre-request {\n  base: {{base}}/v2\n  @object\n  page: '''\n    { \"size\": 20 }\n  '''\n  ~off: 1\n}\n",
    ),
    (
        "orders/search.bru",
        "meta {\n  name: Search\n  type: http\n  seq: 1\n  tags: [\n    slow\n  ]\n}\n\n\
         get {\n  url: {{base}}/customers/:customer/orders?size={{page.size}}&note=a b+c&d%20e\n  body: none\n  auth: inherit\n}\n\n\
         params:query {\n  @description('How many')\n  size: {{page.size}}\n  note: a b+c&d%20e\n  ~from: 2026\n}\n\n\
         params:path {\n  customer: 4 2\n}\n\nheaders {\n  X-Trace: mine\n  ~X-Tenant: other\n}\n\n\
         vars:post-response {\n  last: res.body.id\n}\n\nassert {\n  res.status: eq 200\n  ~res.body: isDefined\n}\n\n\
         tests {\n  test('x', () => {});\n}\n\nsettings {\n  encodeUrl: false\n  timeout: 1500\n  followRedirects: false\n  maxRedirects: 5\n}\n\n\
         example {\n  name: One\n}\n\nexample {\n  name: Two\n}\n",
    ),
    (
        "orders/create.bru",
        "meta {\n  name: Create\n  type: http\n}\n\npost {\n  url: {{base}}/orders\n  body: json\n  auth: none\n}\n\n\
         body:json {\n  {\n    // who\n    \"customer\": {{customer}},\n    \"at\": \"http://x\"\n  }\n}\n\n\
         body:xml {\n  <a/>\n}\n\nvars:pre-request {\n  customer: 42\n}\n",
    ),
    (
        "live.bru",
        "meta {\n  name: Live\n  type: ws\n}\n\nws {\n  url: ws://live\n}\n",
    ),
    (
        "old/gone.bru",
        "meta {\n  name: Gone\n}\n\nget {\n  url: http://gone\n}\n",
    ),
    ("node_modules/x/y.bru", "not one"),
    ("readme.md", "# Shop"),
    (".env", "KEY=hunter2-the-secret"),
    (
        "environments/base.bru",
        "vars {\n  token: hunter2-the-secret\n  base: https://api.shop.example\n}\ncolor: #fff\n",
    ),
    (
        "environments/test.bru",
        "vars {\n  base: https://test.shop.example\n  ~unused: 1\n}\nvars:secret [\n  pin,\n  ~no\n]\nextends: base\n",
    ),
];

const YAML: &[(&str, &str)] = &[
    (
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info: { name: Shop }
config:
  proxy: { inherit: false, config: { hostname: proxy.example, auth: { password: hunter2-the-secret } } }
  clientCertificates: [{ domain: x, passphrase: hunter2-the-secret }]
request:
  headers: [{ name: X-Tenant, value: "{{tenant}}" }, { name: X-Trace, value: all }]
  auth: { type: bearer, token: "{{token}}" }
  variables: [{ name: tenant, value: acme }, { name: base, value: http://localhost }]
  scripts: [{ type: before-request, code: "bru.setVar('a', 1)" }]
docs: { content: What the shop answers, type: text/markdown }
extensions: { bruno: { ignore: [node_modules, .git, old] } }
"#,
    ),
    (
        "orders/folder.yml",
        r#"
info: { name: Orders, type: folder, seq: 2 }
request:
  headers: [{ name: x-trace, value: orders }]
  variables:
    - { name: base, value: "{{base}}/v2" }
    - { name: page, value: { type: object, data: '{ "size": 20 }' } }
    - { name: off, value: "1", disabled: true }
"#,
    ),
    (
        "orders/search.yml",
        r#"
info: { name: Search, type: http, seq: 1, tags: [slow] }
http:
  method: GET
  url: "{{base}}/customers/:customer/orders?size={{page.size}}&note=a b+c&d%20e"
  params:
    - { name: size, value: "{{page.size}}", type: query, description: How many }
    - { name: note, value: "a b+c&d%20e", type: query }
    - { name: from, value: "2026", type: query, disabled: true }
    - { name: customer, value: "4 2", type: path }
  headers:
    - { name: X-Trace, value: mine }
    - { name: X-Tenant, value: other, disabled: true }
  auth: inherit
runtime:
  scripts: [{ type: tests, code: "test('x', () => {})" }]
  assertions:
    - { expression: res.status, operator: eq, value: "200" }
    - { expression: res.body, operator: isDefined, disabled: true }
  actions:
    - { type: set-variable, phase: after-response, selector: { expression: res.body.id }, variable: { name: last, scope: runtime } }
settings: { encodeUrl: false, timeout: 1500, followRedirects: false, maxRedirects: 5 }
examples: [{ name: One }, { name: Two }]
"#,
    ),
    (
        "orders/create.yml",
        r#"
info: { name: Create, type: http }
http:
  method: POST
  url: "{{base}}/orders"
  body:
    - { title: a, selected: false, body: { type: xml, data: <a/> } }
    - title: b
      selected: true
      body:
        type: json
        data: |-
          {
            // who
            "customer": {{customer}},
            "at": "http://x"
          }
runtime: { variables: [{ name: customer, value: 42 }] }
"#,
    ),
    (
        "live.yml",
        "info: { name: Live, type: websocket }\nwebsocket: { url: ws://live }\n",
    ),
    (
        "old/gone.yml",
        "info: { name: Gone }\nhttp: { url: http://gone }\n",
    ),
    ("node_modules/x/y.yml", "a: ["),
    (".env", "KEY=hunter2-the-secret"),
    (
        "environments/base.yml",
        "name: base\nvariables: [{ name: token, value: hunter2-the-secret }, { name: base, value: https://api.shop.example }]\n",
    ),
    (
        "environments/test.yml",
        "name: test\nextends: base\nvariables:\n  - { name: base, value: https://test.shop.example }\n\
         \x20 - { name: unused, value: 1, disabled: true }\n  - { name: pin, secret: true }\n  - { name: no, secret: true, disabled: true }\n",
    ),
];

#[test]
fn both_formats_send_what_they_sent() {
    for files in [BRU, YAML] {
        let shop = Disk::of(files).import();
        assert_eq!(shop.environments(), ["base", "test"]);
        assert_eq!(
            shop.sends("test", "Shop/Orders/Search"),
            "GET https://test.shop.example/v2/customers/4%202/orders?size=20&note=a%20b+c&d%20e\n\
             authorization: Bearer hunter2-the-secret\n\
             x-tenant: acme\n\
             x-trace: mine\n"
        );
        assert_eq!(
            shop.sends("base", "Shop/Orders/Create"),
            "POST https://api.shop.example/v2/orders\n\
             content-type: application/json\n\
             x-tenant: acme\n\
             x-trace: orders\n\
             {\n  \n  \"customer\": 42,\n  \"at\": \"http://x\"\n}"
        );
        assert_eq!(shop.worth("test", "pin"), Some(("?".into(), true)));
        shop.keeps(SECRET);
        let moved = |from: &str, to: &str| What::FolderVariableMoved {
            from: from.into(),
            to: to.into(),
        };
        for (place, what) in [
            ("Shop", What::Script),
            ("Shop", What::Proxy),
            ("Shop", What::Certificate),
            ("Shop/Live", What::RequestKind("WebSocket".into())),
            ("Shop/Orders", moved("base", "base_2")),
            ("Shop/Orders", moved("page.size", "page.size")),
            ("Shop/Orders", What::VariableOff("off".into())),
            ("Shop/Orders", moved("page", "page")),
            ("Shop/Orders/Create", moved("customer", "customer")),
            ("Shop/Orders/Create", What::BodyOff),
            ("Shop/Orders/Search", What::Script),
            ("Shop/Orders/Search", What::QueryVariables),
            ("Shop/Orders/Search", What::Checks(2)),
            ("Shop/Orders/Search", What::Examples(2)),
            ("Shop/Orders/Search", What::Part("tags".into())),
            ("Shop/Orders/Search", What::TakenFromAnswer("last".into())),
            ("test", What::VariableOff("unused".into())),
            ("test", What::VariableOff("no".into())),
        ] {
            shop.tells(place, &what);
        }
        assert_eq!(shop.told().len(), 18, "{:#?}", shop.told());
    }
}

/// The main file of a collection is as good as its folder, and no other of it is.
#[test]
fn a_collection_is_chosen_by_its_folder_or_by_its_main_file() {
    for (files, main) in [
        (BRU, "bruno.json"),
        (BRU, "collection.bru"),
        (YAML, "opencollection.yml"),
    ] {
        let disk = Disk::of(files);
        let arrived = Arrived::read(&[&disk.at(main)]);
        assert_eq!(arrived.import.collections()[0].requests, 2, "{main}");
    }
    let disk = Disk::of(BRU);
    let one = crate::importing::read_files(&[disk.at("live.bru")], &Choices::default());
    assert_eq!(one.map(|_| ()).unwrap_err().problem, NotPostman::Neither);
    // One that is in no collection.
    assert_eq!(Disk::of(&[("a.txt", "")]).problem(), NotPostman::Neither);
    assert_eq!(
        Disk::of(&[("bruno.json", "{ \"name\": hunter2")]).problem(),
        NotPostman::NotJson {
            detail: "line 1, column 11".into()
        }
    );
    assert_eq!(
        Disk::of(&[("opencollection.yml", "a: 1")]).problem(),
        NotPostman::Neither
    );
}

/// A YAML that has all of it: folders, requests and environments.
#[test]
fn a_collection_in_one_file_arrives() {
    let whole = format!(
        r#"
opencollection: 1.0.0
info: {{ name: Whole }}
bundled: true
config:
  environments:
    - {{ name: Local, variables: [{{ name: host, value: http://a.example }}, {{ name: token, value: {SECRET}, secret: true }}] }}
items:
  - info: {{ name: In, type: folder }}
    request: {{ auth: {{ type: apikey, key: X-Key, value: "{{{{token}}}}", placement: header }} }}
    items:
      - info: {{ name: Ask, type: graphql }}
        graphql:
          url: "{{{{host}}}}/graphql"
          method: POST
          body: {{ query: "{{ a }}", variables: "{{\"n\": 1}}" }}
          auth: inherit
"#
    );
    let arrived = Arrived::of(&[&whole]);
    let sent = arrived.sends("Local", "Whole/In/Ask");
    let (head, body) = sent.split_at(sent.find('{').unwrap());
    assert_eq!(
        head,
        format!("POST http://a.example/graphql\ncontent-type: application/json\nx-key: {SECRET}\n")
    );
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body, json!({ "query": "{ a }", "variables": { "n": 1 } }));
    arrived.keeps(SECRET);
    // The same file, called as the one of a folder.
    let disk = Disk::of(&[("opencollection.yml", &whole)]);
    assert_eq!(disk.import().import.collections()[0].requests, 1);
}

/// A request of a collection with nothing else, and what it sends.
fn alone(says: &str) -> Arrived {
    Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        ("one.bru", says),
        (
            "environments/E.bru",
            "vars {\n  host: http://a.example\n}\n",
        ),
    ])
    .import()
}

fn sends(says: &str) -> String {
    alone(says).sends("E", "C/one")
}

#[test]
fn who_sends_it_is_who_did() {
    let get = "GET http://a.example/";
    for (kind, block, sent) in [
        ("none", "", ""),
        ("inherit", "", ""),
        (
            "basic",
            "username: a\n  password: b",
            "authorization: Basic YTpi\n",
        ),
        ("bearer", "token: abc", "authorization: Bearer abc\n"),
        (
            "apikey",
            "key: X-K\n  value: v\n  placement: header",
            "x-k: v\n",
        ),
    ] {
        let says = format!(
            "get {{\n  url: {{{{host}}}}\n  auth: {kind}\n}}\nauth:{kind} {{\n  {block}\n}}\n"
        );
        assert_eq!(sends(&says), format!("{get}\n{sent}"), "{kind}");
    }
    let says = "get {\n  url: {{host}}\n  auth: apikey\n}\nauth:apikey {\n  key: k\n  value: v\n  placement: queryparams\n}\n";
    assert_eq!(sends(says), format!("{get}?k=v\n"));
    // The authentication wins over a header.
    let says = "get {\n  url: {{host}}\n  auth: bearer\n}\nheaders {\n  Authorization: Bearer of-the-header\n}\nauth:bearer {\n  token: abc\n}\n";
    assert_eq!(sends(says), format!("{get}\nauthorization: Bearer abc\n"));
    alone(says).tells("C/one", &What::SecondCredential("Authorization".into()));
    let says = says.replace("auth: bearer", "auth: none");
    assert_eq!(
        sends(&says),
        format!("{get}\nauthorization: Bearer of-the-header\n")
    );
    alone(&says).tells("C/one", &What::Part("auth:bearer".into()));
    // Those that are not here are told, with nothing that they have.
    for kind in [
        "oauth2",
        "digest",
        "awsv4",
        "ntlm",
        "wsse",
        "oauth1",
        "akamai-edgegrid",
    ] {
        let says = format!(
            "get {{\n  url: {{{{host}}}}\n  auth: {kind}\n}}\nauth:{kind} {{\n  password: {SECRET}\n}}\n\
             auth:{kind}:additional_params:auth_req:headers {{\n  X: {SECRET}\n}}\n"
        );
        let arrived = alone(&says);
        assert_eq!(arrived.told(), [format!("C/one: Auth({kind:?})")]);
        arrived.hides(SECRET);
        assert!(arrived.keychain_is_empty());
        assert_eq!(arrived.sends("E", "C/one"), format!("{get}\n"));
    }
}

/// What is in the place of a credential is a secret, whether it is sent or not: its variable is
/// in the file of the environment all the same.
#[test]
fn a_credential_that_is_not_sent_is_in_no_file() {
    let bru = |kind: &str, auth: &str, more: &str| {
        let one = format!("{kind} {{\n  url: http://a.example\n  auth: {auth}\n}}\n{more}\n");
        Disk::of(&[
            ("bruno.json", "{ \"name\": \"C\" }"),
            ("one.bru", &one),
            (
                "environments/E.bru",
                &format!("vars {{\n  shared: {SECRET}\n}}\n"),
            ),
        ])
        .import()
    };
    let header = "headers {\n  Authorization: Bearer {{shared}}\n}";
    for (kind, auth, more) in [
        (
            "get",
            "bearer",
            format!("auth:bearer {{\n  token: abc\n}}\n{header}"),
        ),
        (
            "get",
            "none",
            "auth:bearer {\n  token: {{shared}}\n}".into(),
        ),
        (
            "get",
            "oauth2",
            "auth:oauth2 {\n  client_secret: {{shared}}\n}".into(),
        ),
        ("ws", "none", header.to_owned()),
        (
            "ws",
            "none",
            "ws {\n  url: wss://a.example/?token={{shared}}\n}".into(),
        ),
        (
            "grpc",
            "none",
            "metadata {\n  authorization: {{shared}}\n}".into(),
        ),
    ] {
        println!("{kind} {auth} {more}");
        bru(kind, auth, &more).keeps(SECRET);
    }
    let yaml = |kind: &str, says: serde_json::Value| {
        let variables = json!([{ "name": "shared", "value": SECRET }]);
        let whole = json!({ "opencollection": "1.0.0", "info": { "name": "C" },
            "config": { "environments": [{ "name": "E", "variables": variables }] },
            "items": [{ "info": { "name": "one", "type": kind }, kind: says }] });
        Arrived::of(&[&whole.to_string()])
    };
    let by_header = json!([{ "name": "Authorization", "value": "Bearer {{shared}}" }]);
    for (kind, says) in [
        (
            "http",
            json!({ "auth": { "type": "bearer", "token": "abc" }, "headers": by_header }),
        ),
        (
            "http",
            json!({ "auth": { "type": "oauth2", "credentials": { "clientSecret": "{{shared}}" } } }),
        ),
        ("websocket", json!({ "headers": by_header })),
        (
            "websocket",
            json!({ "url": "wss://a.example/?token={{shared}}" }),
        ),
        (
            "grpc",
            json!({ "auth": { "type": "bearer", "token": "{{shared}}" } }),
        ),
    ] {
        println!("{kind} {says}");
        yaml(kind, says).keeps(SECRET);
    }
    // What is in no such place stays as it was.
    let trace = "headers {\n  X-Trace: {{shared}}\n}";
    let worth = bru("get", "none", trace).worth("E", "shared");
    assert_eq!(worth, Some((SECRET.into(), false)));
}

/// Who the token is for is said next to it, and it can be the server of all the requests.
#[test]
fn a_server_goes_on_being_one_when_a_token_is_asked_for_it() {
    let arrived = |field: &str, name: &str, value: &str| {
        let row = json!({ "name": name, "value": value, "placement": "body" });
        let auth = json!({ "type": "oauth2", "flow": "client_credentials",
            "accessTokenUrl": "https://login.example/oauth/token",
            "credentials": { "clientId": "{{id}}", "clientSecret": "{{shared}}" },
            "additionalParameters": { field: [row] } });
        let one = |name: &str, says: serde_json::Value| {
            let mut http = json!({ "method": "GET", "url": "https://{{domain}}/api/v2/users" });
            http["auth"] = says;
            json!({ "info": { "name": name, "type": "http" }, "http": http })
        };
        let variables = json!([{ "name": "domain", "value": "shop.example" },
            { "name": "id", "value": "x1" }, { "name": "shared", "value": SECRET },
            { "name": "other", "value": "of-the-other" }]);
        let whole = json!({ "opencollection": "1.0.0", "info": { "name": "C" },
            "config": { "environments": [{ "name": "E", "variables": variables }] },
            "items": [one("One", auth), one("Other", json!("inherit"))] });
        Arrived::of(&[&whole.to_string()])
    };
    for field in [
        "accessTokenRequest",
        "authorizationRequest",
        "refreshTokenRequest",
    ] {
        for name in ["audience", "resource"] {
            let arrived = arrived(field, name, "https://{{domain}}/api/v2/");
            arrived.keeps(SECRET);
            let sent = arrived.sends("E", "C/Other");
            assert_eq!(
                sent, "GET https://shop.example/api/v2/users\n",
                "{field} {name}"
            );
        }
        // One that is a secret goes on being so.
        arrived(field, "client_password", "{{other}}").keeps("of-the-other");
    }
}

#[test]
fn a_body_is_sent_as_it_was() {
    let post = |kind: &str, blocks: &str| {
        let says = format!("post {{\n  url: {{{{host}}}}\n  body: {kind}\n}}\n{blocks}\n");
        let sent = sends(&says);
        sent.strip_prefix("POST http://a.example/\n")
            .unwrap()
            .to_owned()
    };
    for (kind, blocks, sent) in [
        (
            "text",
            "body:text {\n  {{host}}\n    b\n}",
            "content-type: text/plain; charset=utf-8\nhttp://a.example\n  b",
        ),
        (
            "xml",
            "body:xml {\n  <a/>\n}",
            "content-type: application/xml\n<a/>",
        ),
        (
            "sparql",
            "body:sparql {\n  ASK {}\n}",
            "content-type: application/sparql-query\nASK {}",
        ),
        (
            "json",
            "body {\n  {}\n}",
            "content-type: application/json\n{}",
        ),
        (
            "json",
            "headers {\n  content-type: application/vnd.api+json\n}\nbody:json {\n  {}\n}",
            "content-type: application/vnd.api+json\n{}",
        ),
        (
            "formUrlEncoded",
            "body:form-urlencoded {\n  a: b c\n  ~d: e\n}",
            "content-type: application/x-www-form-urlencoded\na=b+c",
        ),
        ("none", "", ""),
    ] {
        assert_eq!(post(kind, blocks), sent, "{kind}");
    }
    let parts = post(
        "multipartForm",
        "body:multipart-form {\n  a: 1\n  b: {} @contentType(application/json)\n  ~c: 2\n}",
    );
    assert!(
        parts.contains("name=\"b\"\r\nContent-Type: application/json\r\n\r\n{}"),
        "{parts}"
    );
    assert!(!parts.contains("name=\"c\""));
}

/// A `%` and a `+` are sent as this program sends them, with the address encoded or as it is.
#[test]
fn an_address_is_sent_as_it_was() {
    let get = |url: &str, more: &str| {
        let sent = sends(&format!("get {{\n  url: {url}\n}}\n{more}"));
        sent.trim_end().to_owned()
    };
    let on = "settings {\n  encodeUrl: true\n}\n";
    for (url, more, sent) in [
        ("a.example/b?x=1#c", "", "GET http://a.example/b?x=1"),
        (
            "{{host}}?x=a%20b&y=c+d",
            "",
            "GET http://a.example/?x=a%20b&y=c+d",
        ),
        (
            "{{host}}?x=a%2Cb&y=a,b&f%5Bg%5D=%7e",
            "",
            "GET http://a.example/?x=a%2Cb&y=a,b&f%5Bg%5D=%7e",
        ),
        (
            "{{host}}?x=a%2Cb",
            "params:query {\n  x: a%2Cb\n}\n",
            "GET http://a.example/?x=a%2Cb",
        ),
        (
            "{{host}}?x=a%20b&y=c+d",
            on,
            "GET http://a.example/?x=a%2520b&y=c%2Bd",
        ),
        (
            "{{host}}?x=1",
            "params:query {\n  x: 2\n  ~y: 3\n}\n",
            "GET http://a.example/?x=1",
        ),
        (
            "{{host}}?x&y=",
            "params:query {\n  x:\n  y:\n}\n",
            "GET http://a.example/?x&y=",
        ),
    ] {
        assert_eq!(get(url, more), sent, "{url}");
    }
    // One that the address does not have is not sent, and is here to be turned on.
    let arrived = alone("get {\n  url: {{host}}?x=1\n}\nparams:query {\n  x: 1\n  api_id: 5\n}\n");
    assert_eq!(arrived.sends("E", "C/one"), "GET http://a.example/?x=1\n");
    let files = arrived.files();
    assert!(files.iter().any(|(_, text)| text.contains("api_id")));
    // What is said of each parameter goes with it, and one that is off is there.
    let arrived = alone(
        "get {\n  url: {{host}}?size=1\n}\nparams:query {\n  @description('How many')\n  size: 1\n  ~page: 2\n}\n",
    );
    assert_eq!(
        arrived.sends("E", "C/one"),
        "GET http://a.example/?size=1\n"
    );
    let says = arrived
        .files()
        .into_iter()
        .map(|(_, text)| text)
        .collect::<String>();
    assert!(says.contains("How many") && says.contains("page"), "{says}");
}

/// The value of a `:name` is written in the address as it is, with its `/`.
#[test]
fn a_path_is_sent_as_it_was() {
    let get = |url: &str| {
        let says = format!(
            "get {{\n  url: {url}\n}}\nparams:path {{\n  id: 7 a\n  of: x/{{{{api}}}}\n}}\nvars:pre-request {{\n  api: rest/v1\n}}\n"
        );
        sends(&says).trim_end().to_owned()
    };
    for (url, sent) in [
        ("{{host}}/{{api}}/b/:id", "a.example/rest/v1/b/7%20a"),
        ("{{host}}/:of/b", "a.example/x/rest/v1/b"),
        ("c.example/:of", "c.example/x/rest/v1"),
        ("c.example:81/:of/?of=:of", "c.example:81/x/rest/v1/?of=:of"),
    ] {
        assert_eq!(get(url), format!("GET http://{sent}"), "{url}");
    }
}

/// In the address nothing would say what it is.
#[test]
fn a_secret_of_a_path_is_never_written_in_the_address() {
    let key = "ab/hunter2/cd";
    let one = "get {\n  url: {{host}}/:token/b\n}\nparams:path {\n  token: VALUE\n}\n";
    let own = format!("{one}vars:pre-request {{\n  own: {key}\n}}\n");
    for says in [one.replace("VALUE", key), own.replace("VALUE", "{{own}}")] {
        let arrived = alone(&says);
        arrived.keeps(key);
        arrived.tells("C/one", &What::PathVariable("token".into()));
        assert_eq!(
            arrived.sends("E", "C/one"),
            "GET http://a.example/ab%2Fhunter2%2Fcd/b\n"
        );
    }
    // Nor in a variable that starts one.
    let arrived = alone(
        "get {\n  url: {{host}}/{{token}}/b\n}\nvars:pre-request {\n  token: {{own}}\n  own: ab/hunter2/cd\n}\n",
    );
    arrived.keeps(key);
    arrived.tells("C/one", &What::PathVariable("token".into()));
}

/// A block that is there twice goes on where the first one ended, and of two texts the last wins.
#[test]
fn a_block_can_be_written_twice() {
    let sent = sends(
        "post {\n  url: {{host}}\n  body: text\n}\nheaders {\n  x-a: 1\n}\nheaders {\n  x-b: 2\n}\n\
         body:text {\n  one\n}\nbody:text {\n  two\n}\n",
    );
    assert_eq!(
        sent,
        "POST http://a.example/\ncontent-type: text/plain; charset=utf-8\nx-a: 1\nx-b: 2\ntwo"
    );
}

/// Where nothing of the address was encoded, what a variable is worth is here: it is said, once, of
/// each request that has one in its query.
#[test]
fn that_a_variable_of_a_query_is_encoded_is_told_when_it_was_not() {
    let off = "settings {\n  encodeUrl: false\n}\n";
    let on = "settings {\n  encodeUrl: true\n}\n";
    for (url, more, is_told) in [
        ("{{host}}?a={{x}}&b={{x}}", off, true),
        ("{{host}}?a=1", off, false),
        ("{{host}}?a={{x}}", "", false),
        ("{{host}}?a={{x}}", on, false),
    ] {
        let arrived = alone(&format!("get {{\n  url: {url}\n}}\n{more}"));
        let told = arrived.told();
        let told = told.iter().filter(|one| one.contains("QueryVariables"));
        assert_eq!(told.count(), usize::from(is_told), "{url} {more}");
    }
}

/// How many redirects are followed says nothing where none is.
#[test]
fn a_redirect_is_followed_when_it_was() {
    for (says, follows, most, is_told) in [
        (
            "followRedirects: false\n  maxRedirects: 0",
            false,
            None,
            false,
        ),
        (
            "followRedirects: false\n  maxRedirects: 99",
            false,
            None,
            false,
        ),
        ("maxRedirects: 0", false, None, false),
        ("maxRedirects: 9", true, Some(9), false),
        ("maxRedirects: 50", true, Some(50), false),
        // More than what is followed here, and what is no number.
        ("maxRedirects: 51", true, None, true),
        ("maxRedirects: many", true, None, true),
    ] {
        let arrived = alone(&format!(
            "get {{\n  url: a.example\n}}\nsettings {{\n  {says}\n}}\n"
        ));
        let files = arrived.files();
        let all: String = files.into_iter().map(|(_, text)| text).collect();
        assert_eq!(!all.contains("follow_redirects = false"), follows, "{all}");
        let written = most.map(|most| format!("max_redirects = {most}\n"));
        assert_eq!(all.contains("max_redirects"), most.is_some(), "{all}");
        assert!(all.contains(&written.unwrap_or_default()), "{all}");
        assert_eq!(!arrived.told().is_empty(), is_told, "{says}");
    }
}

#[test]
fn a_secret_goes_to_the_keychain_and_to_no_file() {
    let request =
        |line: &str, blocks: &str| format!("post {{\n  url: {{{{host}}}}\n{line}\n}}\n{blocks}\n");
    let s = SECRET;
    for says in [
        request(
            "  auth: bearer",
            &format!("auth:bearer {{\n  token: {s}\n}}"),
        ),
        request(
            "  auth: basic",
            &format!("auth:basic {{\n  username: a\n  password: {s}\n}}"),
        ),
        request(
            "  auth: apikey",
            &format!("auth:apikey {{\n  key: a\n  value: {s}\n}}"),
        ),
        request("", &format!("headers {{\n  Authorization: Bearer {s}\n}}")),
        request("", &format!("headers {{\n  ~X-Api-Key: {s}\n}}")),
        request("", &format!("params:query {{\n  ~token: {s}\n}}")),
        format!("get {{\n  url: http://a.example?token={s}\n}}\n"),
        format!(
            "get {{\n  url: http://a.example?token={s}\n}}\nparams:query {{\n  token: {s}\n}}\n"
        ),
        format!("get {{\n  url: http://ana:{s}@a.example\n}}\n"),
        format!("get {{\n  url: http://a.example/:token\n}}\nparams:path {{\n  token: {s}\n}}\n"),
        request(
            "  body: json",
            &format!("body:json {{\n  {{ \"password\": \"{s}\" }}\n}}"),
        ),
        request(
            "  body: formUrlEncoded",
            &format!("body:form-urlencoded {{\n  password: {s}\n}}"),
        ),
        request(
            "  body: multipartForm",
            &format!("body:multipart-form {{\n  password: {s}\n}}"),
        ),
        request(
            "  body: graphql",
            &format!(
                "body:graphql {{\n  {{ a }}\n}}\nbody:graphql:vars {{\n  {{ \"password\": \"{s}\" }}\n}}"
            ),
        ),
        format!(
            "get {{\n  url: {{{{host}}}}/{{{{password}}}}\n}}\nvars:pre-request {{\n  password: {s}\n}}\n"
        ),
        format!(
            "get {{\n  url: {{{{host}}}}/{{{{a.password}}}}\n}}\nvars:pre-request {{\n  @object\n  a: '''\n    {{ \"password\": \"{s}\" }}\n  '''\n}}\n"
        ),
    ] {
        alone(&says).keeps(SECRET);
    }
    // In an environment, whatever it is called there.
    let env = format!("name: E\nvariables: [{{ name: plain, value: {s}, secret: true }}]\n");
    let whole = "opencollection: 1.0.0\ninfo: { name: C }\n";
    Disk::of(&[("opencollection.yml", whole), ("environments/E.yml", &env)])
        .import()
        .keeps(SECRET);
}

/// What is not sent and has no place is told by its name, and what it says is told nowhere.
#[test]
fn what_is_left_out_is_never_shown() {
    let says = format!(
        "get {{\n  url: {{{{host}}}}/{{{{?{SECRET}}}}}\n  body: none\n}}\nbody:json {{\n  {SECRET}\n}}\n\
         script:pre-request {{\n  {SECRET}\n}}\ntests {{\n  {SECRET}\n}}\nassert {{\n  res.a: eq {SECRET}\n}}\n\
         example {{\n  {SECRET}\n}}\nauth:basic {{\n  password: {SECRET}\n}}\nodd {{\n  a: {SECRET}\n}}\n"
    );
    let arrived = alone(&says.replace(&format!("/{{{{?{SECRET}}}}}"), ""));
    arrived.hides(SECRET);
    assert!(arrived.keychain_is_empty());
    let mut told = arrived.told();
    told.sort();
    let one = |what: &str| format!("C/one: {what}");
    assert_eq!(
        told,
        [
            one("BodyOff"),
            one("Checks(1)"),
            one("Examples(1)"),
            one("Part(\"auth:basic\")"),
            one("Part(\"odd\")"),
            one("Script"),
        ]
    );
}

/// Somebody pastes one where people read: a name of anything, or what is said of it.
#[test]
fn a_secret_in_a_name_is_shown_nowhere() {
    let k = "ghp_0123456789abcdefghij";
    let bru = format!(
        "meta {{\n  name: A {k}\n}}\nget {{\n  url: {{{{host}}}}/{{{{{k}}}}}/:{k}?{k}=1\n}}\nparams:path {{\n  {k}: a/b\n}}\n\
         headers {{\n  {k}: 1\n}}\nvars:pre-request {{\n  {k}: c/d\n  ~x-{k}: 1\n}}\nvars:post-response {{\n  {k}: res.body\n}}\n\
         settings {{\n  {k}: 1\n}}\n{k} {{\n  a: 1\n}}\ndocs {{\n  Password: {SECRET}, {k}\n}}\n"
    );
    let folder = format!("meta {{\n  name: F {k}\n}}\ndocs {{\n  Password: {SECRET}\n}}\n");
    let disk = Disk::of(&[
        ("bruno.json", &json!({ "name": k }).to_string()),
        (
            "collection.bru",
            &format!("docs {{\n  token: {SECRET}\n}}\n"),
        ),
        ("one.bru", &bru),
        ("in/folder.bru", &folder),
        ("in/two.bru", &bru),
        (&format!("{k}.bru"), "get {"),
        (&format!("{k}/three.bru"), "get {"),
        (
            &format!("environments/{k}.bru"),
            &format!("vars {{\n  host: http://a.example\n  {k}: {{{{no}}}}\n}}\n"),
        ),
        (&format!("environments/x-{k}.bru"), "vars {"),
    ]);
    let arrived = disk.import();
    arrived.hides(k);
    arrived.hides(SECRET);
}

/// The file `.env` is not read, and what it says is asked for as the secret that it is.
#[test]
fn what_is_of_the_system_is_asked_for() {
    let disk = Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        (".env", &format!("KEY={SECRET}")),
        (
            "one.bru",
            "get {\n  url: http://a.example\n  auth: bearer\n}\nauth:bearer {\n  token: {{process.env.KEY}}\n}\n",
        ),
        (
            "environments/E.bru",
            "vars {\n  key: {{process.env.KEY}}\n}\n",
        ),
    ]);
    let arrived = disk.import();
    arrived.hides(SECRET);
    assert_eq!(
        arrived.worth("E", "process.env.KEY"),
        Some(("?".into(), true))
    );
    // Nor is a half of it taken for it all.
    assert_eq!(arrived.worth("E", "key"), Some(("?".into(), true)));
    arrived.tells("E", &What::Nested("key".into()));
    assert_eq!(
        arrived.sends("E", "C/one"),
        "GET http://a.example/\nauthorization: Bearer ?\n"
    );
}

/// A secret has no value in these files. What is made of one is asked for where it has none, and
/// is as it was where it has one.
#[test]
fn a_value_made_of_a_secret_with_none_is_asked_for() {
    let disk = Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        (
            "collection.bru",
            "vars:pre-request {\n  login: {{api}}/login\n  plain: 1\n}\n",
        ),
        ("one.bru", "get {\n  url: {{login}}/{{plain}}\n}\n"),
        (
            "environments/Local.bru",
            "vars {\n  host: http://a.example\n  api: {{host}}/api\n}\n",
        ),
        (
            "environments/Real.bru",
            "vars {\n  api: {{host}}/api\n}\nvars:secret [\n  host\n]\n",
        ),
    ]);
    let arrived = disk.import();
    assert_eq!(
        arrived.sends("Local", "C/one"),
        "GET http://a.example/api/login/1\n"
    );
    for name in ["host", "api", "login"] {
        let asked = Some(("?".into(), true));
        assert_eq!(arrived.worth("Real", name), asked, "{name}");
    }
    assert_eq!(arrived.worth("Real", "plain"), Some(("1".into(), false)));
    for name in ["api", "login"] {
        arrived.tells("Real", &What::Nested(name.into()));
    }
    assert_eq!(arrived.told().len(), 2, "{:?}", arrived.told());
}

#[test]
fn no_file_that_a_request_names_is_read_nor_named() {
    let disk = Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        ("secrets/id_ed25519", SECRET),
        (
            "a.bru",
            "post {\n  url: http://a.example\n  body: file\n}\nbody:file {\n  file: @file(secrets/id_ed25519) @contentType(a/b)\n}\n",
        ),
        (
            "b.bru",
            "post {\n  url: http://a.example\n  body: multipartForm\n}\nbody:multipart-form {\n  f: @file(../../id_a|C:\\Users\\ana\\id_b)\n}\n",
        ),
    ]);
    let arrived = disk.import();
    arrived.hides(SECRET);
    arrived.tells("C/a", &What::File("id_ed25519".into()));
    arrived.tells("C/b", &What::File("id_a".into()));
    arrived.tells("C/b", &What::File("id_b".into()));
    for (file, text) in arrived.files() {
        assert!(
            !text.contains("..") && !text.contains("Users"),
            "{}\n{text}",
            file.display()
        );
    }
}

/// One file that is not as it should be is told, and the others arrive.
#[test]
fn a_broken_file_stops_no_other() {
    let disk = Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        ("fine.bru", "get {\n  url: http://a.example\n}\n"),
        ("broken.bru", &format!("get {{\n  url: {SECRET}")),
        ("empty.bru", ""),
        ("in/folder.bru", "meta {"),
        ("environments/bad.bru", &format!("vars {{\n {SECRET}")),
        (
            "environments/lost.bru",
            "vars {\n  a: 1\n}\nextends: nobody\n",
        ),
        (
            "environments/round.bru",
            "vars {\n  a: 2\n}\nextends: round\n",
        ),
    ]);
    std::fs::write(disk.at("bytes.bru"), [0xff, 0xfe, 0x00]).unwrap();
    let arrived = disk.import();
    arrived.hides(SECRET);
    assert_eq!(arrived.import.collections()[0].requests, 1);
    let not_read = |name: &str| What::NotRead(name.into());
    for (place, name) in [
        ("C", "broken.bru"),
        ("C", "bytes.bru"),
        ("C", "empty"),
        ("C/in", "folder.bru"),
        ("C", "bad.bru"),
        ("lost", "nobody"),
        ("round", "round"),
    ] {
        arrived.tells(place, &not_read(name));
    }
    assert_eq!(arrived.worth("round", "a"), Some(("2".into(), false)));
}

/// Nothing outside the folder is read, however it is linked from it.
#[test]
fn a_link_is_not_followed() {
    let outside = Disk::of(&[("a.bru", &format!("get {{\n  url: http://{SECRET}\n}}\n"))]);
    let disk = Disk::of(&[("bruno.json", "{ \"name\": \"C\" }")]);
    assert!(
        link(outside.0.path(), &disk.at("in")),
        "no link could be made"
    );
    let arrived = disk.import();
    arrived.hides(SECRET);
    assert_eq!(arrived.import.collections()[0].requests, 0);
    arrived.tells("C", &What::NotRead("in".into()));
}

/// Asking what a link leads to is following it: with one to another computer, Windows connects to
/// it. So each is told, and says the same whether it leads to a folder or to nothing.
#[test]
fn where_a_link_leads_is_not_asked() {
    let outside = Disk::of(&[("a.bru", &format!("get {{\n  url: http://{SECRET}\n}}\n"))]);
    let nowhere = outside.at("nowhere");
    for to in [outside.0.path(), &nowhere] {
        for (at, place) in [
            ("in", "C"),
            ("notes.txt", "C"),
            ("a.bru", "C"),
            ("collection.bru", "C"),
            ("environments", "C"),
            ("sub/in", "C/sub"),
            ("sub/folder.bru", "C/sub"),
        ] {
            let disk = Disk::of(&[
                ("bruno.json", "{ \"name\": \"C\" }"),
                ("sub/b.bru", "get {\n  url: http://a.example\n}\n"),
            ]);
            assert!(link(to, &disk.at(at)), "no link could be made");
            let arrived = disk.import();
            arrived.hides(SECRET);
            assert_eq!(arrived.import.collections()[0].requests, 1, "{at}");
            let name = at.rsplit('/').next().unwrap();
            let told = format!("{place}: NotRead({name:?})");
            assert_eq!(arrived.told(), [told], "{at} to {}", to.display());
        }
        for at in ["environments/in", "environments/in.bru"] {
            let disk = Disk::of(&[
                ("bruno.json", "{ \"name\": \"C\" }"),
                ("environments/e.bru", "vars {\n  a: 1\n}\n"),
            ]);
            assert!(link(to, &disk.at(at)), "no link could be made");
            let arrived = disk.import();
            arrived.hides(SECRET);
            let name = at.rsplit('/').next().unwrap();
            assert_eq!(arrived.told(), [format!("C: NotRead({name:?})")], "{at}");
        }
        // One that is not of the collection says nothing.
        let disk = Disk::of(&[("bruno.json", SHOP)]);
        let before = disk.import().told();
        for at in ["node_modules", "old", ".git"] {
            assert!(link(to, &disk.at(at)), "no link could be made");
        }
        assert_eq!(disk.import().told(), before);
    }
}

/// The main file of a collection is one more of what somebody else wrote.
#[test]
fn a_main_file_that_is_a_link_is_not_followed() {
    let outside = Disk::of(&[
        ("bruno.json", "{ \"name\": \"Outside\" }"),
        ("a.bru", &format!("get {{\n  url: http://{SECRET}\n}}\n")),
    ]);
    let nowhere = outside.at("nowhere");
    for to in [outside.0.path(), &nowhere] {
        for at in [
            "bruno.json",
            "opencollection.yml",
            "collection.bru",
            "a.bru",
        ] {
            let disk = Disk::of(&[]);
            assert!(link(to, &disk.at(at)), "no link could be made");
            let read = crate::importing::read_files(&[disk.at(at)], &Choices::default());
            let problem = read.map(|_| ()).unwrap_err().problem;
            assert_eq!(problem, NotPostman::Neither, "{at} to {}", to.display());
        }
    }
    // With another that is not a link, the collection is there.
    let disk = Disk::of(&[(
        "opencollection.yml",
        "opencollection: 1.0.0\ninfo:\n  name: C\n",
    )]);
    assert!(
        link(&nowhere, &disk.at("bruno.json")),
        "no link could be made"
    );
    let arrived = Arrived::read(&[&disk.at("bruno.json")]);
    assert_eq!(arrived.told(), ["C: NotRead(\"bruno.json\")"]);
}

/// The one that somebody chooses is theirs, as a folder of theirs that is in another disk.
#[test]
fn a_link_that_is_chosen_is_followed() {
    let own = Disk::of(&[
        ("bruno.json", "{ \"name\": \"C\" }"),
        ("a.bru", "get {\n  url: http://a.example\n}\n"),
    ]);
    let disk = Disk::of(&[]);
    assert!(
        link(own.0.path(), &disk.at("shop")),
        "no link could be made"
    );
    for chosen in [disk.at("shop"), disk.at("shop").join("bruno.json")] {
        let arrived = Arrived::read(&[&chosen]);
        assert_eq!(arrived.import.collections()[0].requests, 1);
        assert_eq!(arrived.told(), [""; 0]);
    }
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> bool {
    std::os::unix::fs::symlink(to, at).is_ok()
}

/// A junction: anybody can make one.
#[cfg(windows)]
fn link(to: &Path, at: &Path) -> bool {
    // What is after a `/` is an option for it.
    let at: std::path::PathBuf = at.components().collect();
    let mut command = std::process::Command::new("cmd");
    command.args(["/c", "mklink", "/J"]).arg(at).arg(to);
    command.output().is_ok_and(|made| made.status.success())
}

#[test]
fn a_folder_without_end_is_refused() {
    let disk = Disk::of(&[("bruno.json", "{ \"name\": \"C\" }")]);
    let deep = vec!["d"; 40].join("/");
    disk.put(
        &format!("{deep}/one.bru"),
        "get {\n  url: http://a.example\n}\n",
    );
    let arrived = disk.import();
    assert_eq!(arrived.import.collections()[0].requests, 0);
    assert_eq!(arrived.told().len(), 1, "{:?}", arrived.told());
    assert!(arrived.told()[0].ends_with("NotRead(\"d\")"));
    // As many files as are allowed, whatever they are, and as many bytes.
    for n in 0..200 {
        disk.put(&format!("{n}.txt"), "");
    }
    assert_eq!(disk.problem(), NotPostman::TooMany);
    let disk = Disk::of(&[("bruno.json", "{}")]);
    let half = " ".repeat(33 * 1024 * 1024);
    disk.put("a.bru", &half);
    disk.put("b.bru", &half);
    assert_eq!(disk.problem(), NotPostman::TooLarge);
}

/// Environments that have what another has, which has what another has: each is all of them.
#[test]
fn environments_that_grow_without_end_are_refused() {
    let mut all = Vec::new();
    for n in 0..400 {
        let variables =
            (0..40).map(|one| json!({ "name": format!("v{n}_{one}"), "value": "x".repeat(40) }));
        let variables: Vec<_> = variables.collect();
        all.push(json!({ "name": format!("e{n}"), "extends": format!("e{}", n + 1), "variables": variables }));
    }
    let whole = json!({ "opencollection": "1.0.0", "config": { "environments": all } });
    let read = Arrived::try_of(&[&whole.to_string()]);
    assert_eq!(read.err(), Some(NotPostman::TooLarge));
}

/// Its names are of whoever wrote it: each file stays in the folder of the import.
#[test]
fn a_name_goes_nowhere_else() {
    let named =
        |name: &str| format!("meta {{\n  name: {name}\n}}\nget {{\n  url: http://a.example\n}}\n");
    for name in [
        "../../out",
        "CON",
        "nul.toml",
        "a/b\\c",
        "C:\\x",
        "..",
        ".",
        "_folder",
        "a\u{0}b",
        " ",
    ] {
        let disk = Disk::of(&[
            ("bruno.json", &json!({ "name": name }).to_string()),
            ("one.bru", &named(name)),
            ("two.bru", &named(name)),
            ("in/folder.bru", &format!("meta {{\n  name: {name}\n}}\n")),
            ("in/one.bru", &named(name)),
        ]);
        let arrived = disk.import();
        assert_eq!(arrived.import.collections()[0].requests, 3, "{name}");
        let requests = arrived
            .files()
            .into_iter()
            .filter(|(file, text)| text.contains("a.example") && !file.ends_with("_folder.toml"));
        assert_eq!(requests.count(), 3, "{name}");
    }
}

/// An object is a variable, and so is each part of it: what is a secret in one is not left in
/// clear in the other.
#[test]
fn a_secret_in_an_object_is_in_clear_nowhere() {
    let object = |name: &str, says: &str| format!("  @object\n  {name}: '''\n    {says}\n  '''\n");
    let small = |env: &str, folder: &str, token: &str| {
        let one = format!(
            "get {{\n  url: {{{{tenants.url}}}}/a\n  auth: bearer\n}}\nauth:bearer {{\n  token: {token}\n}}\n"
        );
        let folder = format!("meta {{\n  name: F\n}}\nvars:pre-request {{\n{folder}}}\n");
        Disk::of(&[
            ("bruno.json", "{ \"name\": \"C\" }"),
            ("f/folder.bru", &folder),
            ("f/one.bru", &one),
            ("environments/E.bru", env),
        ])
        .import()
    };
    let whole =
        format!("{{ \"acme\": \"{SECRET}\", \"url\": \"http://a.example\", \"region\": \"eu\" }}");
    let own = object("tenants", &whole);
    let vars = |own: &str| format!("vars {{\n{own}}}\n");
    let part = "{{tenants.acme}}";

    // One part is who sends it. The others are as they were.
    let arrived = small(&vars(&own), "", part);
    arrived.keeps(SECRET);
    let is = |name: &str| arrived.worth("E", name).map(|(_, is_secret)| is_secret);
    assert_eq!(is("tenants"), Some(true));
    assert_eq!(is("tenants.region"), Some(false));
    assert_eq!(is("tenants.url"), Some(false));
    assert_eq!(
        arrived.sends("E", "C/F/one"),
        format!("GET http://a.example/a\nauthorization: Bearer {SECRET}\n")
    );

    // All of it is, or somebody says that it is a secret, or that a part of it is.
    let two = object("tenants", &format!("{{ \"in\": [{whole}] }}"));
    let deep = format!("{}\"{SECRET}\"{}", "{\"a\":".repeat(100), "}".repeat(100));
    let last = format!("{{{{tenants{}}}}}", ".a".repeat(100));
    for (env, folder, token) in [
        (vars(&own), "", "{{tenants}}"),
        (vars(&own), "", "{{tenants[\"acme\"]}}"),
        (vars(&own), "", "{{ tenants['acme'] }}"),
        (vars(&own), "", "{{tenants[acme]}}"),
        (vars(&two), "", "{{tenants.in.0.acme}}"),
        (vars(&two), "", "{{tenants.in}}"),
        (vars(&object("tenants", &deep)), "", &*last),
        (
            vars(&own) + "vars:secret [\n  other,\n  tenants\n]\n",
            "",
            "x",
        ),
        (
            format!("vars:secret [\n  tenants\n]\n{}", vars(&own)),
            "",
            "x",
        ),
        (
            format!("vars:secret [\n  tenants.acme\n]\n{}", vars(&own)),
            "",
            "x",
        ),
        // In a folder, whoever says it.
        (String::new(), &*own, part),
        (String::new(), &own, "{{tenants}}"),
        ("vars:secret [\n  tenants\n]\n".to_owned(), &own, "x"),
        ("vars:secret [\n  tenants.acme\n]\n".to_owned(), &own, "x"),
        // Where a folder says a part of what it is made of there are two, with the same secret.
        (
            vars(&format!(
                "{}  more: 2\n",
                object("tenants", &format!("[\"{SECRET}{{{{more}}}}\"]"))
            )),
            "  more: 1\n",
            "{{tenants.0}}",
        ),
        (
            vars(&format!("  plain: {SECRET}{{{{more}}}}\n  more: 2\n")),
            "  more: 1\n",
            "{{plain}}",
        ),
    ] {
        let arrived = small(&env, folder, token);
        arrived.hides(SECRET);
        assert!(!arrived.keychain_is_empty(), "{env}{folder}{token}");
    }
}

/// What a file says that is a secret is one wherever it is said again, before or after.
#[test]
fn a_secret_is_one_whatever_says_it_again() {
    let code = format!("vars {{\n  code: {SECRET}\n}}\n");
    let marked = "vars:secret [\n  code\n]\n";
    let off = "vars:secret [\n  ~code\n]\n";
    let bru = |files: &[(&str, &str)]| {
        let mut all = vec![
            ("bruno.json", "{ \"name\": \"C\" }"),
            ("a.bru", "get {\n  url: http://a.example/{{code}}\n}\n"),
        ];
        all.extend_from_slice(files);
        Disk::of(&all).import()
    };
    for one in [format!("{marked}{code}"), format!("{off}{code}")] {
        bru(&[("environments/E.bru", &one)]).keeps(SECRET);
    }
    // The one that it extends says it.
    let extends = format!("{code}extends: base\n");
    let files = [
        ("environments/base.bru", marked),
        ("environments/E.bru", &extends),
    ];
    bru(&files).keeps(SECRET);
    // Another environment, or the collection's own.
    let own = code.replace("vars", "vars:pre-request");
    bru(&[
        ("environments/E.bru", marked),
        ("environments/F.bru", &code),
    ])
    .keeps(SECRET);
    bru(&[
        ("environments/E.bru", marked),
        ("environments/F.bru", "vars {\n  a: 1\n}\n"),
        ("collection.bru", &own),
    ])
    .keeps(SECRET);
    // In YAML, twice.
    let whole = "opencollection: 1.0.0\ninfo: { name: C }\n";
    for is_on in ["", ", disabled: true"] {
        let env = format!(
            "name: E\nvariables:\n  - {{ name: code, value: x, secret: true{is_on} }}\n  - {{ name: code, value: {SECRET} }}\n"
        );
        Disk::of(&[("opencollection.yml", whole), ("environments/E.yml", &env)])
            .import()
            .keeps(SECRET);
    }
}

/// A folder can say again what an environment keeps as a secret: its server is what is asked,
/// and an address with who sends it, or with a key, is no server.
#[test]
fn only_a_server_is_no_secret_where_a_folder_says_it_again() {
    let small = |value: &str| {
        let folder = format!("meta {{\n  name: F\n}}\nvars:pre-request {{\n  hook: {value}\n}}\n");
        Disk::of(&[
            ("bruno.json", "{ \"name\": \"C\" }"),
            ("f/folder.bru", &folder),
            ("f/one.bru", "get {\n  url: {{hook}}/a\n}\n"),
            ("environments/E.bru", "vars:secret [\n  hook\n]\n"),
        ])
        .import()
    };
    let arrived = small("http://a.example/v2");
    assert_eq!(arrived.sends("E", "C/F/one"), "GET http://a.example/v2/a\n");
    small(&format!("https://a.example/hook?x={SECRET}")).hides(SECRET);
}

#[test]
fn a_collection_keeps_its_order() {
    let request = |name: &str, seq: &str| {
        format!("meta {{\n  name: {name}\n  type: http\n{seq}}}\n\nget {{\n  url: http://a\n}}\n")
    };
    let folder = |name: &str, seq: &str| format!("meta {{\n  name: {name}\n{seq}}}\n");
    let files = [
        (
            "bruno.json",
            r#"{ "version": "1", "name": "Shop", "type": "collection" }"#.to_owned(),
        ),
        ("a.bru", request("A", "  seq: 10\n")),
        ("b.bru", request("B", "  seq: 2\n")),
        ("c.bru", request("C", "")),
        // The number of a folder is its place, among those that have none by name.
        ("w/folder.bru", folder("W", "  seq: 1\n")),
        ("x/folder.bru", folder("X", "")),
        ("y/folder.bru", folder("Y", "  seq: 99\n")),
        ("v/folder.bru", folder("V", "")),
        ("v/in.bru", request("In", "")),
    ];
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(at, text)| (*at, text.as_str()))
        .collect();
    let arrived = Disk::of(&files).import();
    let placed = |all: &[(&str, i64)]| -> Vec<(String, Option<i64>)> {
        let all = all.iter();
        all.map(|(name, n)| ((*name).to_owned(), Some(*n)))
            .collect()
    };
    let all = [
        ("W/", 100),
        ("V/", 200),
        ("X/", 300),
        ("Y/", 400),
        ("B", 500),
        ("A", 600),
        ("C", 700),
    ];
    assert_eq!(arrived.in_order("Shop"), placed(&all));
    assert_eq!(arrived.in_order("Shop/V"), [("In".to_owned(), None)]);

    let arrived = Arrived::of(&["
opencollection: 1.0.0
info: { name: Whole }
items:
  - { info: { name: Second, type: http, seq: 2 }, http: { method: GET, url: http://a } }
  - { info: { name: First, type: http, seq: 1 }, http: { method: GET, url: http://a } }
  - { info: { name: Folder, type: folder }, items: [] }
"]);
    let all = [("Folder/", 100), ("First", 200), ("Second", 300)];
    assert_eq!(arrived.in_order("Whole"), placed(&all));
}
