use serde_json::{Value as Json, json};

use crate::importing::tests::{Arrived, SECRET, import_of, worth_in};
use crate::postman::{NotPostman, What};

mod common;

/// A shop, in the format 5: folders in folders, with what each gives to what is in it.
const SHOP: &str = r##"
type: collection.insomnia.rest/5.0
schema_version: "5.1"
name: Shop
meta:
  id: wrk_1
  description: What the shop answers
collection:
  - name: Orders
    meta: { id: fld_1, sortKey: -2 }
    environment:
      base: "{{ _.base }}/v2"
      page: { size: 20 }
    headers:
      - { name: X-Tenant, value: "{{ _.tenant }}" }
      - { name: X-Trace, value: "of-{{ _.page.size }}" }
    authentication:
      type: bearer
      token: "{{ _.token }}"
    children:
      - name: Search
        url: "{{ _.base }}/customers/:customer/orders?status=open"
        method: GET
        meta: { id: req_1 }
        parameters:
          - { name: size, value: "{{ _.page.size }}" }
          - { name: note, value: "a b+c&d%20e" }
          - { name: flag, value: "" }
          - { name: from, value: "2026", disabled: true }
        pathParameters:
          - { name: customer, value: "4 2" }
        headers:
          - { name: X-Trace, value: mine }
          - { name: X-Tenant, value: other, disabled: true }
        scripts:
          afterResponse: "insomnia.test('x', () => {})"
        settings:
          followRedirects: "off"
          cookies: { send: false, store: true }
      - name: Create
        url: "{{ _.base }}/orders"
        method: POST
        meta: { id: req_2 }
        headers:
          - { name: Content-Type, value: application/json }
        body:
          mimeType: application/json
          text: |-
            {"id": "{% uuid 'v4' %}", "customer": 42}
      - name: Old
        meta: { id: fld_2 }
        authentication: { type: none }
        environment: { tenant: legacy }
        children:
          - name: List
            url: "{{ _.base }}/old"
            method: GET
            meta: { id: req_3 }
  - name: Status
    url: status.shop.example/ping
    method: GET
    meta: { id: req_4 }
  - name: Live
    url: wss://live.shop.example
    meta: { id: ws-req_1 }
  - name: Stock
    url: grpc.shop.example
    protoMethodName: /stock.Stock/Get
    meta: { id: greq_1 }
cookieJar:
  name: Default Jar
  cookies: [{ key: session, value: hunter2-the-secret }]
environments:
  name: Base Environment
  data:
    base: https://api.shop.example
    tenant: acme
    token: hunter2-the-secret
  subEnvironments:
    - name: Staging
      data:
        base: "https://staging.shop.example"
        token: "of-staging-the-secret"
    - name: Production
      data: { tenant: acme-pro }
testSuites:
  - name: Smoke
    tests: [{ name: a, code: "x()" }, { name: b, code: "y()" }]
spec:
  contents: { openapi: 3.0.0 }
"##;

#[test]
fn a_collection_of_the_format_5_sends_what_it_sent() {
    let shop = Arrived::of(&[SHOP]);
    assert_eq!(shop.environments(), ["Staging", "Production"]);
    assert_eq!(shop.import.no_value, Vec::<String>::new());
    assert_eq!(
        shop.sends("Production", "Shop/Orders/Search"),
        "GET https://api.shop.example/v2/customers/4%202/orders?status=open&size=20&note=a%20b%2Bc%26d%20e&flag\n\
         authorization: Bearer hunter2-the-secret\n\
         x-tenant: acme-pro\n\
         x-trace: mine\n\
         x-trace: of-20\n"
    );
    assert_eq!(
        shop.sends("Staging", "Shop/Orders/Old/List"),
        "GET https://staging.shop.example/v2/old\nx-tenant: legacy\nx-trace: of-20\n"
    );
    assert_eq!(
        shop.sends("Staging", "Shop/Status"),
        "GET http://status.shop.example/ping\n"
    );
    // Another id in each send, as there.
    let create = shop.sends("Staging", "Shop/Orders/Create");
    assert!(
        !create.contains("{{") && !create.contains("uuid"),
        "{create}"
    );
    assert_ne!(create, shop.sends("Staging", "Shop/Orders/Create"));

    shop.keeps(SECRET);
    shop.keeps("of-staging-the-secret");
    for (place, what) in [
        ("Shop/Orders/Search", What::Script),
        ("Shop/Orders/Search", What::Setting("sendCookies".into())),
        ("Shop/Live", What::RequestKind("WebSocket".into())),
        ("Shop/Stock", What::RequestKind("gRPC".into())),
        ("Shop", What::Part("cookie jar".into())),
        ("Shop", What::Part("api spec".into())),
        ("Shop", What::Checks(2)),
        (
            "Shop/Orders",
            What::FolderVariableMoved {
                from: "base".into(),
                to: "base_2".into(),
            },
        ),
        (
            "Shop/Orders",
            What::FolderVariableMoved {
                from: "page.size".into(),
                to: "page.size".into(),
            },
        ),
    ] {
        shop.tells(place, &what);
    }
}

fn export(resources: Json) -> String {
    json!({ "_type": "export", "__export_format": 4, "resources": resources }).to_string()
}

/// The parts of a small collection, with `more` in it.
fn small(more: &[Json]) -> String {
    let mut all = vec![
        json!({ "_id": "w", "_type": "workspace", "name": "Small", "scope": "collection" }),
        json!({ "_id": "e", "_type": "environment", "parentId": "w", "name": "Base",
            "data": { "host": "http://a.example" } }),
    ];
    all.extend(more.iter().cloned());
    export(Json::Array(all))
}

fn request(says: Json) -> Json {
    let mut whole = json!({ "_id": "r", "_type": "request", "parentId": "w", "name": "One",
        "method": "GET", "url": "http://a.example" });
    for (field, value) in says.as_object().unwrap() {
        whole[field] = value.clone();
    }
    whole
}

/// What a request alone sends.
fn sends(says: Json) -> String {
    Arrived::of(&[&small(&[request(says)])]).sends("Small", "Small/One")
}

#[test]
fn a_collection_of_the_format_4_arrives_from_its_list() {
    // In any order, and in YAML too.
    let list = json!([
        { "_id": "r1", "_type": "request", "parentId": "f2", "name": "Deep", "method": "DELETE",
            "url": "{{ base }}/{{ _.shop['id-1'] }}", "authentication": {} },
        { "_id": "f2", "_type": "request_group", "parentId": "f1", "name": "In" },
        { "_id": "f1", "_type": "request_group", "parentId": "w", "name": "Out",
            "authentication": { "type": "apikey", "key": "X-Api-Key", "value": "{{ key }}", "addTo": "header" } },
        { "_id": "s1", "_type": "environment", "parentId": "e", "name": "Test",
            "data": { "base": "http://test.example", "shop": { "id-1": 7 } } },
        { "_id": "e", "_type": "environment", "parentId": "w", "name": "Base Environment",
            "data": { "base": "http://base.example", "key": SECRET, "shop": { "id-1": 1, "id-2": 2 } } },
        { "_id": "w", "_type": "workspace", "parentId": null, "name": "List", "scope": "design" },
        { "_id": "j", "_type": "cookie_jar", "parentId": "w", "name": "Jar", "cookies": [] },
        { "_id": "a", "_type": "api_spec", "parentId": "w", "fileName": "x", "contents": "" },
        { "_id": "g", "_type": "grpc_request", "parentId": "f1", "name": "Call" },
        { "_id": "m", "_type": "mock_server", "parentId": "w", "name": "Mock" },
        { "_id": "u", "_type": "unit_test_suite", "parentId": "w", "name": "Suite" },
        { "_id": "t", "_type": "unit_test", "parentId": "u", "name": "It works", "code": "x" },
    ]);
    let yaml = format!("_type: export\n__export_format: 4\nresources: {list}\n");
    for text in [export(list.clone()), yaml] {
        let arrived = Arrived::of(&[&text]);
        assert_eq!(arrived.environments(), ["Test"]);
        assert_eq!(
            arrived.sends("Test", "List/Out/In/Deep"),
            format!("DELETE http://test.example/7\nx-api-key: {SECRET}\n")
        );
        arrived.keeps(SECRET);
        arrived.tells("List/Out/Call", &What::RequestKind("gRPC".into()));
        arrived.tells("List", &What::Part("mock server".into()));
        arrived.tells("List", &What::Checks(1));
        assert_eq!(arrived.told().len(), 3, "{:?}", arrived.told());
    }
}

#[test]
fn a_list_that_goes_round_or_has_no_end_does_not_hang() {
    let folder = |id: &str, parent: &str| json!({ "_id": id, "_type": "request_group", "parentId": parent, "name": id });
    // Each is in the other.
    let arrived = Arrived::of(&[&small(&[folder("a", "b"), folder("b", "a")])]);
    arrived.tells("Small", &What::NotRead("a".into()));
    arrived.tells("Small", &What::NotRead("b".into()));
    // Two with the same name are not twice what is in them.
    let twice: Vec<Json> = (1..40)
        .flat_map(|n| {
            let one = folder(&format!("f{n}"), &format!("f{}", n - 1));
            [one.clone(), one]
        })
        .chain([folder("f0", "w")])
        .collect();
    let arrived = Arrived::of(&[&small(&twice)]);
    let counted = &arrived.import.collections()[0];
    assert!(counted.folders < 80, "{}", counted.folders);
    assert!(arrived.told().iter().any(|one| one.contains("NotRead")));
    // Deeper than any thread's stack.
    let deep: Vec<Json> = (1..20_000)
        .map(|n| folder(&format!("f{n}"), &format!("f{}", n - 1)))
        .chain([folder("f0", "w")])
        .collect();
    let arrived = Arrived::of(&[&small(&deep)]);
    assert_eq!(arrived.told().len(), 1, "{:?}", arrived.told());
    // What is in nothing is not lost.
    let alone = export(json!([request(json!({ "parentId": "nobody" }))]));
    let arrived = Arrived::of(&[&alone]);
    assert_eq!(arrived.import.collections()[0].requests, 1);
}

#[test]
fn a_secret_goes_to_the_keychain_and_to_no_file() {
    let in_auth = |says: Json| json!({ "authentication": says });
    let in_body = |media: &str, text: String| json!({ "method": "POST", "body": { "mimeType": media, "text": text } });
    let places = [
        in_auth(json!({ "type": "bearer", "token": SECRET })),
        in_auth(json!({ "type": "bearer", "token": SECRET, "prefix": "Token" })),
        in_auth(json!({ "type": "basic", "username": "ana", "password": SECRET })),
        in_auth(json!({ "type": "basic", "username": SECRET, "password": "" })),
        in_auth(json!({ "type": "apikey", "key": "id", "value": SECRET, "addTo": "queryParams" })),
        json!({ "url": format!("http://ana:{SECRET}@a.example/b") }),
        json!({ "url": format!("http://a.example/b?token={SECRET}") }),
        json!({ "parameters": [{ "name": "api_key", "value": SECRET }] }),
        json!({ "parameters": [{ "name": "api_key", "value": SECRET, "disabled": true }] }),
        json!({ "url": "http://a.example/:token",
            "pathParameters": [{ "name": "token", "value": SECRET }] }),
        json!({ "headers": [{ "name": "Authorization", "value": format!("Bearer {SECRET}") }] }),
        json!({ "headers": [{ "name": "Authorization", "value": SECRET, "disabled": true }] }),
        json!({ "headers": [{ "name": "Cookie", "value": format!("a=1; s={SECRET}") }] }),
        in_body(
            "application/json",
            json!({ "password": SECRET }).to_string(),
        ),
        in_body(
            "application/graphql",
            json!({ "query": "{ a }", "variables": { "password": SECRET } }).to_string(),
        ),
        in_body(
            "application/xml",
            format!("<a><password>{SECRET}</password></a>"),
        ),
        json!({ "method": "POST", "body": { "mimeType": "application/x-www-form-urlencoded",
            "params": [{ "name": "password", "value": SECRET }] } }),
        json!({ "method": "POST", "body": { "mimeType": "multipart/form-data",
            "params": [{ "name": "password", "value": SECRET }] } }),
    ];
    for says in places {
        let arrived = Arrived::of(&[&small(&[request(says)])]);
        arrived.keeps(SECRET);
    }
    // In a folder, in its variables, and in an environment.
    let folder = |says: Json| {
        let mut folder =
            json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F" });
        for (field, value) in says.as_object().unwrap() {
            folder[field] = value.clone();
        }
        small(&[
            folder,
            request(json!({ "parentId": "f", "url": "{{ host }}/{{ _.a.token }}" })),
        ])
    };
    for says in [
        json!({ "environment": { "a": { "token": SECRET } } }),
        json!({ "headers": [{ "name": "X-Api-Key", "value": SECRET }] }),
        json!({ "headers": [{ "name": "Authorization", "value": format!("Bearer {SECRET}") }] }),
        in_auth(json!({ "type": "bearer", "token": SECRET })),
    ] {
        Arrived::of(&[&folder(says)]).keeps(SECRET);
    }
    // A confidential one is a secret whatever it is called.
    let own = json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "S",
        "data": { "plain": SECRET }, "confidentialKeys": ["plain"] });
    Arrived::of(&[&small(&[own])]).keeps(SECRET);
    let own = json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "S",
        "kvPairData": [{ "name": "plain", "value": SECRET }], "confidentialKeys": ["plain"] });
    Arrived::of(&[&small(&[own])]).keeps(SECRET);
}

/// A variable that is confidential goes on being so where something says it again and does not.
#[test]
fn a_confidential_variable_is_one_wherever_it_is_said_again() {
    let export = |sub: Json, folder: Json| {
        export(json!([
            { "_id": "w", "_type": "workspace", "name": "Small", "scope": "collection" },
            { "_id": "e", "_type": "environment", "parentId": "w", "name": "Base",
                "data": { "plain": "x1" }, "confidentialKeys": ["plain"] },
            { "_id": "s", "_type": "environment", "parentId": "e", "name": "S", "data": sub },
            { "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
                "environment": folder },
            { "_id": "r", "_type": "request", "parentId": "f", "name": "One", "method": "GET",
                "url": "http://a.example/{{ plain }}" },
        ]))
    };
    let own = json!({ "plain": SECRET });
    Arrived::of(&[&export(own.clone(), json!({}))]).keeps(SECRET);
    Arrived::of(&[&export(json!({}), own)]).keeps(SECRET);
    // Also when it is a folder that says so.
    let of_folder = self::export(json!([
        { "_id": "w", "_type": "workspace", "name": "Small", "scope": "collection" },
        { "_id": "e", "_type": "environment", "parentId": "w", "name": "Base",
            "data": { "plain": SECRET } },
        { "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
            "environment": { "plain": "x1" }, "confidentialKeys": ["plain"] },
    ]));
    Arrived::of(&[&of_folder]).keeps(SECRET);
}

/// What has others inside is confidential with all of them, wherever one is said.
#[test]
fn what_is_inside_a_confidential_one_is_so_too() {
    let export = |base: Json, sub: Json, folder: Json| {
        let mut all = [
            json!({ "_id": "e", "_type": "environment", "parentId": "w", "name": "Base" }),
            json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "S" }),
            json!({ "_id": "t", "_type": "environment", "parentId": "e", "name": "T",
                "data": { "other": "x1" } }),
            json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F" }),
        ];
        for (at, says) in [(0, base), (1, sub), (3, folder)] {
            for (field, value) in says.as_object().unwrap() {
                all[at][field] = value.clone();
            }
        }
        let mut whole = vec![
            json!({ "_id": "w", "_type": "workspace", "name": "Small", "scope": "collection" }),
            json!({ "_id": "r", "_type": "request", "parentId": "f", "name": "One",
                "method": "GET", "url": "http://a.example/{{ _.db.b }}" }),
        ];
        whole.extend(all);
        export(Json::Array(whole))
    };
    let marked = |data: Json| json!({ "data": data, "confidentialKeys": ["db"] });
    let own = json!({ "db": { "b": SECRET } });
    let data = |own: &Json| json!({ "data": own });
    let folder = |own: &Json| json!({ "environment": own });
    let none = json!({});
    for (base, sub, folder) in [
        (
            marked(json!({ "db": { "a": "x" } })),
            data(&own),
            none.clone(),
        ),
        (marked(json!({ "db": {} })), data(&own), none.clone()),
        (
            marked(json!({})),
            data(&json!({ "db": SECRET })),
            none.clone(),
        ),
        (
            marked(json!({ "db": { "a": "x" } })),
            none.clone(),
            folder(&own),
        ),
        (
            data(&own),
            marked(json!({ "db": { "a": "x" } })),
            none.clone(),
        ),
        (
            none.clone(),
            marked(json!({ "db": { "a": "x" } })),
            folder(&own),
        ),
        // As the pairs of the table, also one that is off.
        (
            json!({ "kvPairData": [{ "name": "db", "value": "{}", "type": "json",
                "isConfidential": true, "enabled": false }] }),
            data(&own),
            none.clone(),
        ),
        (
            json!({ "kvPairData": [{ "name": "db", "value": "x", "type": "secret" }] }),
            json!({ "kvPairData": [{ "name": "db", "value": SECRET }] }),
            none.clone(),
        ),
    ] {
        let text = export(base, sub, folder);
        let arrived = Arrived::of(&[&text]);
        arrived.hides(SECRET);
        assert!(!arrived.keychain_is_empty(), "{text}");
    }
    // Another name that only starts so is another one.
    let own = json!({ "data": { "dbs": "x1" } });
    let arrived = Arrived::of(&[&export(marked(json!({ "db": {} })), own, none)]);
    assert_eq!(arrived.worth("S", "dbs"), Some(("x1".into(), false)));
}

#[test]
fn what_a_template_is_given_is_told_nowhere() {
    let body = format!("{{% hash 'md5', 'hex', '{SECRET}' %}} {{{{ '{SECRET}' | upper }}}}");
    let arrived = Arrived::of(&[&small(&[request(json!({
        "method": "POST",
        "url": format!("{{{{ host }}}}/{{% prompt 'Say', '{SECRET}' %}}"),
        "headers": [{ "name": "X-A", "value": format!("{{% base64 'encode', '{SECRET}' %}}") }],
        "body": { "mimeType": "text/plain", "text": body },
    }))])]);
    arrived.hides(SECRET);
    assert!(arrived.keychain_is_empty());
    let mut told = arrived.told();
    told.sort();
    assert_eq!(told.len(), 4, "{told:?}");
    assert_eq!(arrived.import.no_value.len(), 4);
}

/// What has no place in the environments of all is told, and once.
#[test]
fn what_is_left_out_of_the_environments_of_all_is_told() {
    let of_all = r#"
type: environment.insomnia.rest/5.0
name: Everybody
environments: { name: Global, kvPairData: [{ name: "off", value: x, enabled: false }] }
"#;
    let another = small(&[]).replace("\"Small\"", "\"Other\"");
    let arrived = Arrived::of(&[&small(&[]), &another, of_all]);
    arrived.tells("Everybody", &What::VariableOff("off".into()));
    assert_eq!(arrived.told().len(), 1, "{:?}", arrived.told());
}

/// Somebody pastes one where people read: a name of anything, or what is said of it.
#[test]
fn a_secret_in_a_name_is_shown_nowhere() {
    let k = "ghp_0123456789abcdefghij";
    let mut own = json!({ "host": "http://a.example" });
    own[k] = json!("c/d");
    let mut auth = json!({ "type": k });
    auth[k] = json!(1);
    let all = json!([
        { "_id": "w", "_type": "workspace", "name": k, "description": format!("token: {SECRET}") },
        { "_id": "e", "_type": "environment", "parentId": "w", "name": k, "data": own },
        { "_id": "s", "_type": "environment", "parentId": "e", "name": format!("S {k}"),
            "data": own },
        { "_id": "f", "_type": "request_group", "parentId": "w", "name": k,
            "description": format!("Password: {SECRET}"), "environment": own },
        { "_id": "r", "_type": "request", "parentId": "f", "name": k, "method": "POST",
            "description": format!("Password: {SECRET}, {k}"),
            "url": format!("{{{{ host }}}}/{{{{ {k} }}}}/{{{{ _.no{k} }}}}/:{k}?{k}=1"),
            "pathParameters": [{ "name": k, "value": "1" }],
            "headers": [{ "name": k, "value": "1" }],
            "parameters": [{ "name": k, "value": "1", "description": k }],
            "authentication": auth,
            "body": { "mimeType": "multipart/form-data",
                "params": [{ "name": k, "type": "file", "fileName": format!("/home/ana/{k}") }] } },
        { "_id": "g", "_type": "websocket_request", "parentId": "f", "name": k },
        { "_id": "h", "_type": k, "parentId": "f", "name": k },
        { "_id": "i", "_type": "request", "parentId": "nobody", "name": k },
    ]);
    let arrived = Arrived::of(&[&export(all)]);
    arrived.hides(k);
    arrived.hides(SECRET);
}

/// What is encrypted cannot be read here: it is asked for, and not taken for the secret.
#[test]
fn a_secret_of_the_vault_is_asked_for() {
    let base = json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "S",
        "data": { "__insomnia_vault": { "pin": "ZW5jcnlwdGVk" }, "a": 1 },
        "kvPairData": [
            { "id": "1", "name": "pin", "value": "ZW5jcnlwdGVk", "type": "secret", "enabled": true },
            { "id": "2", "name": "off", "value": "x", "type": "str", "enabled": false },
        ] });
    let one =
        request(json!({ "authentication": { "type": "bearer", "token": "{{ _.vault.pin }}" } }));
    let arrived = Arrived::of(&[&small(&[base, one])]);
    assert_eq!(arrived.worth("S", "vault.pin"), Some(("?".into(), true)));
    assert_eq!(arrived.worth("S", "a"), Some(("1".into(), false)));
    arrived.hides("ZW5jcnlwdGVk");
    arrived.tells("Small", &What::VariableOff("off".into()));
    assert_eq!(
        arrived.sends("S", "Small/One"),
        "GET http://a.example/\nauthorization: Bearer ?\n"
    );
}

#[test]
fn who_sends_it_is_who_did() {
    let auth = |says: Json| sends(json!({ "authentication": says }));
    let get = "GET http://a.example/";
    for (says, line, header) in [
        (json!({}), get, ""),
        (json!({ "type": "none" }), get, ""),
        (
            json!({ "type": "bearer", "token": "abc" }),
            get,
            "authorization: Bearer abc\n",
        ),
        (
            json!({ "type": "bearer", "token": "abc", "prefix": "JWT" }),
            get,
            "authorization: JWT abc\n",
        ),
        (
            json!({ "type": "bearer", "token": "abc", "disabled": true }),
            get,
            "",
        ),
        (
            json!({ "type": "basic", "username": "a", "password": "b" }),
            get,
            "authorization: Basic YTpi\n",
        ),
        (
            json!({ "type": "apikey", "key": "X-K", "value": "v" }),
            get,
            "x-k: v\n",
        ),
        (
            json!({ "type": "apikey", "key": "k", "value": "v", "addTo": "queryParams" }),
            "GET http://a.example/?k=v",
            "",
        ),
    ] {
        assert_eq!(auth(says.clone()), format!("{line}\n{header}"), "{says}");
    }
    // One that is not here is told, and is sent with none.
    for (kind, says) in [
        (
            "oauth2",
            json!({ "type": "oauth2", "clientSecret": SECRET }),
        ),
        (
            "digest",
            json!({ "type": "digest", "username": "a", "password": SECRET }),
        ),
        ("iam", json!({ "type": "iam", "secretAccessKey": SECRET })),
        (
            "apikey",
            json!({ "type": "apikey", "key": "k", "value": SECRET, "addTo": "cookie" }),
        ),
    ] {
        let arrived = Arrived::of(&[&small(&[request(json!({ "authentication": says }))])]);
        arrived.tells("Small/One", &What::Auth(kind.into()));
        arrived.hides(SECRET);
        assert_eq!(arrived.sends("Small", "Small/One"), format!("{get}\n"));
    }
    // A header that says it wins over the authentication, also when a folder has it.
    let header = json!([{ "name": "authorization", "value": "Bearer of-the-header" }]);
    let bearer = json!({ "type": "bearer", "token": "abc" });
    let folder = json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
        "headers": header, "authentication": { "type": "basic", "username": "x", "password": "y" } });
    let own = json!({ "headers": header, "authentication": bearer });
    let inside = json!({ "parentId": "f", "authentication": bearer });
    let said = "GET http://a.example/\nauthorization: Bearer of-the-header\n";
    assert_eq!(sends(own), said);
    let arrived = Arrived::of(&[&small(&[folder, request(inside)])]);
    assert_eq!(arrived.sends("Small", "Small/F/One"), said);
    arrived.tells("Small/F", &What::SecondCredential("basic".into()));
    arrived.tells("Small/F/One", &What::SecondCredential("bearer".into()));
}

/// What is in the place of a credential is a secret, whether it is sent or not: its variable is
/// in the file of the environment all the same.
#[test]
fn a_credential_that_is_not_sent_is_in_no_file() {
    let shared = "{{ _.shared }}";
    let header = |name: &str, value: &str| json!([{ "name": name, "value": value }]);
    let by = |name: &str, value: &str| json!({ "headers": header(name, value) });
    let auth = |says: Json| json!({ "authentication": says });
    let both = |says: Json, headers: Json| json!({ "authentication": says, "headers": headers });
    let bearer = |token: &str| json!({ "type": "bearer", "token": token });
    let key = json!({ "type": "apikey", "key": "X-Client", "value": "abc", "addTo": "header" });
    let arrived = |of_folder: &Json, own: &Json, kind: &str| {
        let base = json!({ "_id": "e", "_type": "environment", "parentId": "w", "name": "Base",
            "data": { "shared": SECRET } });
        let mut folder =
            json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F" });
        let mut one = request(json!({ "parentId": "f", "_type": kind }));
        for (whole, says) in [(&mut folder, of_folder), (&mut one, own)] {
            for (field, value) in says.as_object().unwrap() {
                whole[field] = value.clone();
            }
        }
        let own =
            json!({ "_id": "w", "_type": "workspace", "name": "Small", "scope": "collection" });
        Arrived::of(&[&export(json!([own, base, folder, one]))])
    };
    let none = json!({});
    for says in [
        // The one that the other wins over.
        both(bearer(shared), header("Authorization", "Bearer abc")),
        both(
            json!({ "type": "basic", "username": "a", "password": shared }),
            header("Authorization", "Bearer abc"),
        ),
        both(key.clone(), header("x-client", shared)),
        json!({ "headers": [{ "name": "Authorization", "value": shared },
            { "name": "Authorization", "value": "b" }] }),
        // Off, or not here.
        auth(json!({ "type": "bearer", "token": shared, "disabled": true })),
        auth(json!({ "type": "none", "password": shared })),
        auth(json!({ "type": "oauth2", "clientSecret": shared })),
        auth(json!({ "type": "hawk", "id": "a", "key": shared })),
    ] {
        println!("{says}");
        arrived(&says, &none, "request").keeps(SECRET);
        arrived(&none, &says, "request").keeps(SECRET);
    }
    // No part of the address has it.
    let path = json!({ "pathParameters": [{ "name": "token", "value": shared }] });
    arrived(&none, &path, "request").keeps(SECRET);
    // Those of a request that is not here.
    for (kind, says) in [
        ("websocket_request", auth(bearer(shared))),
        ("websocket_request", by("Authorization", shared)),
        (
            "websocket_request",
            json!({ "parameters": header("api_key", shared) }),
        ),
        (
            "websocket_request",
            json!({ "url": format!("wss://a.example/?token={shared}") }),
        ),
        (
            "grpc_request",
            json!({ "metadata": header("authorization", shared) }),
        ),
    ] {
        println!("{kind} {says}");
        arrived(&none, &says, kind).keeps(SECRET);
        let mut one =
            json!({ "name": "One", "url": "ws://a.example", "meta": { "id": "ws-req_1" } });
        for (field, value) in says.as_object().unwrap() {
            one[field] = value.clone();
        }
        let whole = json!({ "type": "collection.insomnia.rest/5.0", "name": "Small",
            "collection": [one], "environments": { "name": "Base", "data": { "shared": SECRET } } });
        Arrived::of(&[&whole.to_string()]).keeps(SECRET);
    }
    // Of what is worked out there, or has no value, nothing is told nor asked for.
    let asks = "{{ _['my nobody'] }}{% prompt 'Token' %}{{ _.shared }}";
    let says = auth(json!({ "type": "bearer", "token": asks, "disabled": true }));
    let asked = arrived(&none, &says, "request");
    asked.keeps(SECRET);
    assert_eq!(asked.told(), ["Small/F/One: Part(\"authentication\")"]);
    assert!(asked.import.no_value.is_empty());
    assert_eq!(asked.import.environments[0].variables.len(), 1);
    // The one that is hidden is the one of its folder, which has another name here.
    let off = auth(json!({ "type": "bearer", "token": shared, "disabled": true }));
    let mut folder = off.clone();
    folder["environment"] = json!({ "shared": "of-the-folder" });
    let of_folder = arrived(&folder, &off, "request");
    of_folder.hides("of-the-folder");
    let worth = of_folder.worth("Small", "shared");
    assert_eq!(worth, Some((SECRET.into(), false)));
    // One that only its folder has.
    let mut folder = auth(json!({ "type": "bearer", "token": "{{ _.mine }}", "disabled": true }));
    folder["environment"] = json!({ "mine": "of-the-folder" });
    arrived(&folder, &none, "request").hides("of-the-folder");
    // What is in no such place stays as it was.
    let url = format!("{shared}/token");
    for says in [
        both(key, header("X-Trace", shared)),
        auth(json!({ "type": "oauth2", "accessTokenUrl": url, "clientId": "a" })),
    ] {
        let worth = arrived(&none, &says, "request").worth("Small", "shared");
        assert_eq!(worth, Some((SECRET.into(), false)), "{says}");
    }
}

/// What a variable is worth is more than one part of a path there, and one here.
/// It is no more here, and what it was made of still is, in the files of the environments.
#[test]
fn what_a_credential_is_worked_out_of_is_one() {
    let base = |data: Json| {
        json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "Test",
            "data": data })
    };
    let header =
        |name: &str, value: &str| request(json!({ "headers": [{ "name": name, "value": value }] }));
    for value in [
        "Basic {% base64 'encode', 'normal', _.shared %}",
        "Basic {% base64 'encode', 'normal', shared %}",
        "Basic {% base64 'encode', 'normal', 'u:{{ _.shared }}' %}",
        "Basic {% base64 'encode', 'normal', 'it\\'s {{ _.shared | upper }}' %}",
        "Bearer {{ _.shared | trim }}",
        "Bearer {{ 1 ~ ('a' ~ shared) }}",
        "Bearer {{ worked }}",
    ] {
        let data = json!({ "shared": SECRET, "worked": "{{ _.shared | trim }}" });
        println!("{value}");
        Arrived::of(&[&small(&[base(data), header("Authorization", value)])]).keeps(SECRET);
    }
    let data = json!({ "of": { "it": SECRET } });
    let value = "{{ _.of['it'] | trim }}";
    Arrived::of(&[&small(&[base(data), header("X-Api-Key", value)])]).keeps(SECRET);
    for (name, value) in [
        ("X-Any", "{{ _.shared | trim }}"),
        ("X-Api-Key", "{% a 'shared' %}"),
        ("X-Api-Key", "{% shared 'a' %}"),
    ] {
        let all = [base(json!({ "shared": SECRET })), header(name, value)];
        let worth = Arrived::of(&[&small(&all)]).worth("Test", "shared");
        assert_eq!(worth, Some((SECRET.into(), false)), "{name}: {value}");
    }
}

#[test]
fn a_variable_with_a_path_in_it_is_sent_as_it_was() {
    let part = |id: &str, name: &str, data: Json| json!({ "_id": id, "_type": "environment", "parentId": "e", "name": name, "data": data });
    let one = |name: &str, url: &str| {
        request(
            json!({ "_id": name, "parentId": "f", "name": name, "url": url,
            "pathParameters": [{ "name": "id", "value": "a/{{ api }}" }] }),
        )
    };
    let arrived = Arrived::of(&[&small(&[
        json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
            "environment": { "api": "{{ version }}/shop", "key": SECRET, "token": "v2/a-token" } }),
        part(
            "x",
            "X",
            json!({ "version": "rest/v1", "one": "o", "all": "orders?size=1" }),
        ),
        part(
            "y",
            "Y",
            json!({ "version": "v2", "one": "o", "all": "orders" }),
        ),
        one("Path", "{{ host }}/{{ api }}/orders?q={{ api }}"),
        one("Again", "{{ host }}/{{ api }}"),
        one("Query", "{{ host }}/{{ all }}"),
        one("Two", "{{ host }}/{{ all }}?page=2"),
        one("Plain", "http://b.example/x/{{ version }}/y/{{ one }}"),
        one("Part", "{{ host }}/{{ one }}/:id"),
        one("After", "{{ host }}/:id/{{ version }}"),
        one("Secret", "{{ host }}/{{ key }}/{{ version }}"),
        one("Slash", "{{ host }}/{{ token }}"),
    ])]);
    for (environment, name, address) in [
        (
            "X",
            "Path",
            "a.example/rest/v1/shop/orders?q=rest%2Fv1%2Fshop",
        ),
        ("Y", "Path", "a.example/v2/shop/orders?q=v2%2Fshop"),
        ("X", "Again", "a.example/rest/v1/shop"),
        ("X", "Query", "a.example/orders?size=1"),
        ("X", "Plain", "b.example/x/rest/v1/y/o"),
        ("X", "Part", "a.example/o/a%2Frest%2Fv1%2Fshop"),
        // These are told.
        ("X", "Two", "a.example/orders%3Fsize%3D1?page=2"),
        ("X", "After", "a.example/a%2Frest%2Fv1%2Fshop/rest%2Fv1"),
        ("X", "Secret", &format!("a.example/{SECRET}/rest%2Fv1")),
        // What an address starts with is in clear, so a secret is never in it.
        ("X", "Slash", "a.example/v2%2Fa-token"),
    ] {
        let sent = arrived.sends(environment, &format!("Small/F/{name}"));
        assert_eq!(sent, format!("GET http://{address}\n"), "{environment}");
    }
    for (name, variable) in [
        ("After", "version"),
        ("Secret", "version"),
        ("Slash", "token"),
        ("Two", "all"),
    ] {
        let what = What::PathVariable(variable.into());
        arrived.tells(&format!("Small/F/{name}"), &what);
    }
    // The two that start the same have one between them.
    let changed = |from: &str, to: &str| What::Renamed {
        from: from.into(),
        to: to.into(),
    };
    arrived.tells("", &changed("host + api", "host_api"));
    arrived.tells("", &changed("version", "version_2"));
    assert_eq!(arrived.worth("X", "host_api_2"), None);
    arrived.keeps(SECRET);
}

/// A credential of a folder goes to the servers that it went to, and says so in each request.
#[test]
fn a_request_to_another_server_has_what_its_folder_gave() {
    let folder = json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
        "headers": [{ "name": "X-Api-Key", "value": SECRET }, { "name": "X-Plain", "value": "1" }],
        "authentication": { "type": "bearer", "token": "abc" } });
    let one = |name: &str, url: &str| {
        request(json!({ "_id": name, "parentId": "f", "name": name, "url": url }))
    };
    let arrived = Arrived::of(&[&small(&[
        folder,
        one("A", "{{ host }}/a"),
        one("B", "{{ host }}/b"),
        one("Other", "http://other.example/c"),
    ])]);
    for (name, address) in [("A", "a.example/a"), ("Other", "other.example/c")] {
        assert_eq!(
            arrived.sends("Small", &format!("Small/F/{name}")),
            format!(
                "GET http://{address}\nauthorization: Bearer abc\nx-api-key: {SECRET}\nx-plain: 1\n"
            )
        );
    }
    arrived.keeps(SECRET);
}

#[test]
fn a_body_is_sent_as_it_was() {
    let post = |body: Json| {
        let sent = sends(json!({ "method": "POST", "body": body }));
        sent.strip_prefix("POST http://a.example/\n")
            .unwrap()
            .to_owned()
    };
    for (body, sent) in [
        (
            json!({ "mimeType": "application/json", "text": "{\"a\": {{ host }}}" }),
            "content-type: application/json\n{\"a\": http://a.example}",
        ),
        (
            json!({ "mimeType": "application/vnd.api+json", "text": "{}" }),
            "content-type: application/vnd.api+json\n{}",
        ),
        (
            json!({ "mimeType": "application/yaml", "text": "a: 1" }),
            "content-type: application/yaml\na: 1",
        ),
        (
            json!({ "mimeType": "application/graphql", "text": "{\"query\":\"{ a }\"}" }),
            "content-type: application/json\n{\"query\":\"{ a }\"}",
        ),
        (
            json!({ "mimeType": "application/x-www-form-urlencoded", "params": [
                { "name": "a b", "value": "c&d" }, { "name": "x", "value": "y", "disabled": true }] }),
            "content-type: application/x-www-form-urlencoded\na+b=c%26d",
        ),
        (json!({ "mimeType": "application/json", "text": "" }), ""),
        (json!({}), ""),
    ] {
        assert_eq!(post(body.clone()), sent, "{body}");
    }
    // One with GET is sent too.
    let get = sends(json!({ "body": { "mimeType": "text/plain", "text": "x" } }));
    assert_eq!(
        get,
        "GET http://a.example/\ncontent-type: text/plain; charset=utf-8\nx"
    );
    // What separates the parts is not what the file said.
    let parts = post(json!({ "mimeType": "multipart/form-data", "params": [
        { "name": "a", "value": "1" }, { "name": "b", "value": "{}", "multiline": "application/json" }] }));
    assert!(
        parts.contains("name=\"b\"\r\nContent-Type: application/json\r\n\r\n{}"),
        "{parts}"
    );
}

/// A file that a request names is anywhere in the disk of whoever imports it.
#[test]
fn no_file_of_the_persons_is_named() {
    for file in [
        "/home/ana/.ssh/id_ed25519",
        "C:\\Users\\ana\\.ssh\\id_ed25519",
        "../../id_ed25519",
    ] {
        for body in [
            json!({ "mimeType": "application/octet-stream", "fileName": file }),
            json!({ "mimeType": "multipart/form-data",
                "params": [{ "name": "f", "type": "file", "fileName": file }] }),
        ] {
            let arrived = Arrived::of(&[&small(&[request(
                json!({ "method": "POST", "body": body }),
            )])]);
            arrived.tells("Small/One", &What::File("id_ed25519".into()));
            for (_, text) in arrived.files() {
                assert!(!text.contains(".ssh") && !text.contains(".."), "{text}");
            }
        }
    }
}

/// Environments of all the collections: each one has them, and what it says itself wins.
#[test]
fn environments_of_all_go_to_each_collection() {
    let all = r#"
type: environment.insomnia.rest/5.0
name: Everywhere
environments:
  name: Base
  data: { host: http://all.example, who: all }
  subEnvironments:
    - { name: Night, data: { who: night, host: http://night.example } }
"#;
    let small = small(&[request(json!({ "url": "{{ host }}/{{ who }}" }))]);
    let arrived = Arrived::of(&[&small, all]);
    assert_eq!(arrived.environments(), ["Night"]);
    let sent = arrived.sends("Night", "Small/One");
    assert_eq!(sent, "GET http://a.example/night\n");
    // Alone, they are environments with no collection.
    let arrived = Arrived::of(&[all]);
    assert!(arrived.import.collections().is_empty());
    assert_eq!(arrived.worth("Night", "who"), Some(("night".into(), false)));
    // Two collections never see each other's.
    let other = r#"
type: collection.insomnia.rest/5.0
name: Other
collection:
  - { name: One, method: GET, url: "{{ _.host }}/x", meta: { id: req_1 } }
environments: { name: Base, data: { host: http://b.example } }
"#;
    let arrived = Arrived::of(&[&small, other]);
    assert_eq!(arrived.environments(), ["Small", "Other"]);
    assert_eq!(
        arrived.sends("Other", "Other/One"),
        "GET http://b.example/x\n"
    );
}

/// An environment of all the collections, with one more in it, in each format.
fn of_all(base: Json, night: Json) -> [String; 2] {
    let version_5 = json!({ "type": "environment.insomnia.rest/5.0", "name": "Everywhere",
        "environments": { "name": "Base", "data": base,
            "subEnvironments": [{ "name": "Night", "data": night }] } });
    let version_4 = json!([
        { "_id": "g", "_type": "workspace", "name": "Everywhere", "scope": "environment" },
        { "_id": "b", "_type": "environment", "parentId": "g", "name": "Base", "data": base },
        { "_id": "n", "_type": "environment", "parentId": "b", "name": "Night", "data": night },
    ]);
    [version_5.to_string(), export(version_4)]
}

/// `small`, with another name.
fn named(name: &str, more: &[Json]) -> String {
    small(more).replace("\"Small\"", &format!("{name:?}"))
}

fn with_token(token: &str) -> Json {
    request(json!({ "authentication": { "type": "bearer", "token": token } }))
}

#[test]
fn a_secret_of_an_environment_of_the_format_5_is_one_for_every_collection() {
    is_one_for_every_collection(|[version_5, _]| version_5);
}

#[test]
fn a_secret_of_a_workspace_of_environments_is_one_for_every_collection() {
    is_one_for_every_collection(|[_, version_4]| version_4);
}

/// Each collection has its own copy of those, and what one uses as a secret is one in all.
fn is_one_for_every_collection(format: fn([String; 2]) -> String) {
    let folder = |data: Json| {
        json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "F",
            "environment": data })
    };
    let in_folder = |url: &str| request(json!({ "parentId": "f", "url": url }));
    let own = |data: Json| json!({ "_id": "o", "_type": "environment", "parentId": "e", "name": "Own", "data": data });
    let in_header = vec![request(
        json!({ "headers": [{ "name": "X-Api-Key", "value": "{{ _.plain }}" }] }),
    )];
    let in_its_own = vec![
        with_token("{{ _.mine }}"),
        own(json!({ "mine": "{{ _.plain }}" })),
    ];
    let as_server = vec![request(json!({ "url": "http://{{ _.plain }}/x" }))];
    let uses = [
        vec![with_token("{{ _.plain }}")],
        vec![with_token("{{ _.plain | trim }}")],
        in_header.clone(),
        // Through another of all, one of its own, and one of a folder.
        vec![with_token("{{ _.whole }}")],
        in_its_own.clone(),
        vec![
            json!({ "_id": "g", "_type": "request_group", "parentId": "w", "name": "G",
                "environment": { "deep": "{{ _.plain }}" } }),
            request(json!({ "parentId": "g",
                "authentication": { "type": "bearer", "token": "{{ _.deep }}" } })),
        ],
    ];
    let shows = [
        vec![],
        vec![request(json!({ "url": "http://a.example/{{ _.plain }}" }))],
        as_server.clone(),
        // Here it is a copy, with what the folder says.
        vec![
            folder(json!({ "end": "x" })),
            in_folder("http://a.example/{{ _.plain }}"),
        ],
    ];
    let plain = format!("{SECRET}{{{{ _.end }}}}");
    let whole = "{{ _.plain }}";
    let base = json!({ "plain": plain, "whole": whole, "end": "-x" });
    let everywhere = of_all(base.clone(), json!({ "who": "night" }));
    let in_night = of_all(
        json!({ "whole": whole, "end": "-x" }),
        json!({ "plain": plain }),
    );
    for (all, is_in_night) in [(everywhere, false), (in_night, true)] {
        let all = format(all);
        for (uses, shows) in uses
            .iter()
            .flat_map(|one| shows.iter().map(move |two| (one, two)))
        {
            // It is what it is in one collection with the two. A server is no secret for the name
            // of a place, or nothing could be sent, nor for a token that has no value in this
            // environment: and with no server, one that has it in none is no secret either.
            let is_in_clear = match *shows == as_server {
                true => *uses == in_header || *uses == in_its_own,
                false => *uses == in_its_own && is_in_night,
            };
            let expected = Some((format!("{SECRET}-x"), !is_in_clear));
            let both = named("Both", &[uses.clone(), shows.clone()].concat());
            let both = import_of(&[&both, &all]).unwrap();
            let both = worth_in(&both, "Night", "plain");
            assert_eq!(both, expected, "{uses:?} {shows:?}");
            let (one, other) = (named("One", uses), named("Other", shows));
            for files in [[&one, &other, &all], [&all, &other, &one]] {
                let arrived = Arrived::of(&files.map(String::as_str));
                if !is_in_clear {
                    arrived.keeps(SECRET);
                }
                let worth = arrived.worth("Night (Other)", "plain");
                assert_eq!(worth, expected, "{uses:?} {shows:?}");
            }
        }
    }
}

/// Only what is a secret for one of them is so for the others, and only when it is the same.
#[test]
fn what_no_collection_uses_as_a_secret_stays_in_clear() {
    let shows = [request(
        json!({ "url": "{{ _.api.host }}/{{ _.api.version }}/{{ _.plain }}" }),
    )];
    let api = json!({ "host": "http://shop.example", "version": "v2", "k": SECRET });
    for all in of_all(
        json!({ "plain": "x1", "api": api }),
        json!({ "who": "night" }),
    ) {
        // Nobody does.
        let all = all.as_str();
        let (one, other) = (named("One", &shows), named("Other", &shows));
        let arrived = Arrived::of(&[&one, &other, all]);
        assert!(arrived.keychain_is_empty());
        let clear = |text: &str| Some((text.to_owned(), false));
        for environment in ["Night (One)", "Night (Other)"] {
            assert_eq!(arrived.worth(environment, "plain"), clear("x1"));
            assert_eq!(arrived.worth(environment, "api.k"), clear(SECRET));
        }
        // One does with a part of an object: the others of its parts are what they were.
        let mut uses = shows.to_vec();
        uses.push(with_token("{{ _.api.k }}"));
        let one = named("One", &uses);
        let arrived = Arrived::of(&[&one, &other, all]);
        arrived.keeps(SECRET);
        for environment in ["Night (One)", "Night (Other)"] {
            assert_eq!(arrived.worth(environment, "plain"), clear("x1"));
            assert_eq!(arrived.worth(environment, "api.version"), clear("v2"));
            assert_eq!(
                arrived.worth(environment, "api.host"),
                clear("http://shop.example")
            );
        }
        assert_eq!(
            arrived.sends("Night (Other)", "Other/One"),
            "GET http://shop.example/v2/x1\n"
        );
        // One of its own with the same name is another one, and says nothing of the one of all.
        let one = named("One", &[with_token("{{ _.plain }}")]);
        let own = named("Other", &shows).replace("\"data\":{", "\"data\":{\"plain\":\"own\",");
        let arrived = Arrived::of(&[&one, &own, all]);
        let secret = Some(("x1".to_owned(), true));
        assert_eq!(arrived.worth("Night (One)", "plain"), secret);
        assert_eq!(arrived.worth("Night (Other)", "plain"), clear("own"));
        let one = named("One", &shows);
        let own = named("Other", &[with_token("{{ _.plain }}")])
            .replace("\"data\":{", "\"data\":{\"plain\":\"own\",");
        let arrived = Arrived::of(&[&one, &own, all]);
        assert_eq!(arrived.worth("Night (One)", "plain"), clear("x1"));
        assert_eq!(
            arrived.worth("Night (Other)", "plain"),
            Some(("own".to_owned(), true))
        );
    }
}

#[test]
fn what_is_none_of_its_files_is_said() {
    let try_one = |text: &str| Arrived::try_of(&[text]).err();
    for text in [
        "just text",
        "a: 1",
        "type: other.example/5.0",
        "{\"_type\": \"export\"}",
    ] {
        assert_eq!(try_one(text), Some(NotPostman::Neither), "{text}");
    }
    let old = json!({ "_type": "export", "__export_format": 3, "resources": [] });
    assert_eq!(try_one(&old.to_string()), Some(NotPostman::OldFormat));
    let broken = format!("type: collection.insomnia.rest/5.0\nname: [{SECRET}");
    let Some(NotPostman::NotYaml { detail }) = try_one(&broken) else {
        panic!("{:?}", try_one(&broken));
    };
    assert!(detail.starts_with("line ") && !detail.contains(SECRET));
    // What is there but is not what it should be stops nothing.
    let odd = r#"
type: collection.insomnia.rest/5.0
name: 7
collection:
  - 1
  - name: Odd
    method: [GET]
    url: { a: 1 }
    headers: yes
    parameters: [1, { name: a }]
    body: text
    authentication: x
  - { name: Fine, method: GET, url: http://a.example, meta: 3 }
environments: { data: [1], subEnvironments: 3 }
"#;
    let arrived = Arrived::of(&[odd]);
    assert_eq!(arrived.import.collections()[0].name, "7");
}

fn placed(all: &[(&str, i64)]) -> Vec<(String, Option<i64>)> {
    let all = all.iter();
    all.map(|(name, n)| ((*name).to_owned(), Some(*n)))
        .collect()
}

#[test]
fn a_collection_keeps_its_order() {
    let one = |id: &str, name: &str, key: Json| {
        request(json!({ "_id": id, "name": name, "metaSortKey": key }))
    };
    let folder = json!({ "_id": "f", "_type": "request_group", "parentId": "w", "name": "Folder", "metaSortKey": -1.5 });
    let inside = request(json!({ "_id": "i", "parentId": "f", "name": "In" }));
    let arrived = Arrived::of(&[&small(&[
        one("a", "A", json!(3)),
        one("b", "B", json!(-1_700_000_000_000_i64)),
        folder,
        // As they are shown there: of two in the same place, the one with the higher id.
        one("c", "C", json!(-1)),
        one("d", "D", json!(-1)),
        request(json!({ "_id": "e", "name": "None" })),
        inside,
    ])]);
    let all = [
        ("B", 100),
        ("Folder/", 200),
        ("D", 300),
        ("C", 400),
        ("None", 500),
        ("A", 600),
    ];
    assert_eq!(arrived.in_order("Small"), placed(&all));
    // Nobody said one there.
    assert_eq!(arrived.in_order("Small/Folder"), [("In".to_owned(), None)]);

    let arrived = Arrived::of(&["
type: collection.insomnia.rest/5.0
name: Five
collection:
  - { name: Last, url: http://a, method: GET, meta: { id: req_1, sortKey: 5 } }
  - { name: Folder, meta: { id: fld_1, sortKey: -5 }, children: [{ name: In, url: http://a, method: GET }] }
  - { name: First, url: http://a, method: GET, meta: { id: req_2, sortKey: -10 } }
"]);
    let all = [("First", 100), ("Folder/", 200), ("Last", 300)];
    assert_eq!(arrived.in_order("Five"), placed(&all));
}

/// A server, who sends and what a variable is worth are never made up (ADR-008).
#[test]
fn a_tag_is_made_up_only_where_something_can_be() {
    let now = "{% now 'unix', '' %}";
    let told = sends(
        json!({ "url": format!("http://a.example/{{% uuid 'v4' %}}?at={now}"),
        "headers": [{ "name": "X-At", "value": "{% now 'iso-8601', '' %}" }] }),
    );
    let is_made_up = regex::Regex::new(
        r"^GET http://a\.example/[0-9a-f-]{36}\?at=\d{10}\nx-at: \d{4}-[0-9T:.-]+Z\n$",
    );
    assert!(is_made_up.unwrap().is_match(&told), "{told}");

    let environment = json!({ "_id": "t", "_type": "environment", "parentId": "e",
        "name": "Test", "data": { "id": "{% uuid 'v4' %}" } });
    let arrived = Arrived::of(&[&small(&[
        environment,
        request(json!({ "url": "http://{% uuid 'v4' %}.example/{{ id }}",
            "headers": [{ "name": "X-One", "value": "{% uuid 'v1' %}" }] })),
    ])]);
    let mut no_value = arrived.import.no_value.clone();
    no_value.retain(|name| name.starts_with("dynamic."));
    no_value.sort();
    assert_eq!(no_value, ["dynamic.guid", "dynamic.uuid"]);
    for to in no_value {
        let from = "{% uuid … %}".into();
        arrived.tells("", &What::Dynamic { from, to });
    }
}
