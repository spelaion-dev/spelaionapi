use serde_json::{Value as Json, json};

use crate::importing::read_files;
use crate::importing::tests::{Arrived, SECRET};
use crate::openapi::Choices;
use crate::postman::{NotPostman, What};

fn export(resources: Json) -> String {
    json!({ "yaakVersion": "2026.9.1", "yaakSchema": 4, "timestamp": "2026-12-01T10:00:00",
        "resources": resources })
    .to_string()
}

/// `says`, with what every thing of a kind has.
fn with(mut whole: Json, says: Json) -> Json {
    for (field, value) in says.as_object().unwrap() {
        whole[field] = value.clone();
    }
    whole
}

fn workspace(says: Json) -> Json {
    with(
        json!({ "model": "workspace", "id": "wk", "name": "Shop", "variables": null,
            "authentication": {}, "authenticationType": null, "headers": [],
            "settingValidateCertificates": true, "settingFollowRedirects": true,
            "settingRequestTimeout": 0, "settingSendCookies": true, "settingHttpVersion": "auto" }),
        says,
    )
}

fn folder(id: &str, says: Json) -> Json {
    with(
        json!({ "model": "folder", "id": id, "name": id, "workspaceId": "wk", "folderId": null,
            "authentication": {}, "authenticationType": null, "headers": [],
            "settingFollowRedirects": { "enabled": false, "value": true } }),
        says,
    )
}

fn request(says: Json) -> Json {
    with(
        json!({ "model": "http_request", "id": "rq", "name": "One", "workspaceId": "wk",
            "folderId": null, "method": "GET", "url": "http://a.example", "headers": [],
            "urlParameters": [], "authentication": {}, "authenticationType": null,
            "body": {}, "bodyType": null }),
        says,
    )
}

fn environment(name: &str, parent: (&str, Option<&str>), variables: Json) -> Json {
    let all = variables.as_object().unwrap().iter();
    let variables: Vec<Json> = all
        .map(|(name, value)| json!({ "enabled": true, "name": name, "value": value }))
        .collect();
    json!({ "model": "environment", "id": format!("ev_{name}"), "name": name,
        "workspaceId": "wk", "parentModel": parent.0, "parentId": parent.1,
        "variables": variables })
}

const BASE: (&str, Option<&str>) = ("workspace", None);
const CHOSEN: (&str, Option<&str>) = ("environment", None);

/// A workspace with a request, and what `says` of its other lists.
fn small(requests: &[Json], says: Json) -> String {
    let mut all = json!({ "workspaces": [workspace(json!({}))], "httpRequests": requests,
        "environments": [environment("Global", BASE, json!({ "any": "1" }))] });
    all = with(all, says);
    export(all)
}

/// What a request alone sends.
fn sends(says: Json) -> String {
    Arrived::of(&[&small(&[request(says)], json!({}))]).sends("Shop", "Shop/One")
}

#[test]
fn a_workspace_sends_what_it_sent() {
    let shop = export(json!({
        "workspaces": [workspace(json!({
            "description": "What the shop answers",
            "headers": [
                { "enabled": true, "name": "X-Tenant", "value": "${[ tenant ]}" },
                { "enabled": true, "name": "X-Trace", "value": "of-all" }],
            "authenticationType": "bearer",
            "authentication": { "token": "${[ token ]}" },
            "urlParameters": [{ "enabled": true, "name": "key", "value": "w" },
                { "enabled": true, "name": "lang", "value": "es" }],
        }))],
        "environments": [
            environment("Global", BASE, json!({
                "base": "https://api.shop.example", "tenant": "acme", "token": SECRET,
                "root": "${[ base ]}/v2" })),
            environment("Staging", CHOSEN, json!({ "base": "https://staging.shop.example" })),
            environment("Production", CHOSEN, json!({ "tenant": "acme-pro" })),
            environment("Orders", ("folder", Some("fl1")), json!({ "size": "20", "tenant": "of-${[ size ]}" })),
        ],
        "folders": [
            folder("fl2", json!({ "name": "Old", "folderId": "fl1", "authenticationType": "none",
                "headers": [{ "enabled": false, "name": "x-trace", "value": "" }] })),
            folder("fl1", json!({ "name": "Orders",
                "urlParameters": [{ "enabled": true, "name": "key", "value": "f" }] })),
        ],
        "httpRequests": [
            request(json!({ "id": "a", "name": "Search", "folderId": "fl1",
                "url": "${[ root ]}/customers/:customer/orders?status=open",
                "urlParameters": [
                    { "enabled": true, "name": ":customer", "value": "4 2" },
                    { "enabled": true, "name": "size", "value": "${[ size ]}" },
                    { "enabled": true, "name": "note", "value": "a b+c&d%20e" },
                    { "enabled": false, "name": "from", "value": "2026" },
                    { "enabled": false, "name": "lang", "value": "" }],
                "headers": [{ "enabled": true, "name": "X-Trace", "value": "mine" },
                    { "enabled": true, "name": "X-Trace", "value": "again" }] })),
            request(json!({ "id": "b", "name": "List", "folderId": "fl2", "url": "${[ root ]}/old" })),
            request(json!({ "id": "c", "name": "Create", "method": "POST", "url": "${[ base ]}/orders",
                "bodyType": "application/json",
                "body": { "text": "{\n  // Whose it is\n  \"id\": \"${[ uuid.v4() ]}\",\n}" } })),
        ],
        "grpcRequests": [{ "id": "g", "name": "Stock", "workspaceId": "wk", "folderId": "fl1" }],
        "websocketRequests": [{ "id": "s", "name": "Live", "workspaceId": "wk", "folderId": null }],
    }));
    let shop = Arrived::of(&[&shop]);
    assert_eq!(shop.environments(), ["Staging", "Production"]);
    assert_eq!(
        shop.sends("Staging", "Shop/Orders/Search"),
        format!(
            "GET https://staging.shop.example/v2/customers/4%202/orders?status=open&key=f&size=20&note=a%20b%2Bc%26d%2520e\n\
             authorization: Bearer {SECRET}\nx-tenant: of-20\nx-trace: again\nx-trace: mine\n"
        )
    );
    // The header that is off there stops the one of the workspace.
    assert_eq!(
        shop.sends("Production", "Shop/Orders/Old/List"),
        "GET https://api.shop.example/v2/old?lang=es&key=f\nx-tenant: of-20\n"
    );
    // What nothing works out is told, and is not sent as if it was there.
    let create = shop.sends("Production", "Shop/Create");
    assert!(create.contains("dynamic.uuid.v4"), "{create}");
    assert_eq!(shop.import.no_value, ["dynamic.uuid.v4"]);
    shop.keeps(SECRET);
    for (place, what) in [
        ("Shop/Orders/Stock", What::RequestKind("gRPC".into())),
        ("Shop/Live", What::RequestKind("WebSocket".into())),
        (
            "Shop/Orders",
            What::FolderVariableMoved {
                from: "tenant".into(),
                to: "tenant_2".into(),
            },
        ),
        (
            "",
            What::Dynamic {
                from: "${[ uuid.v4(…) ]}".into(),
                to: "dynamic.uuid.v4".into(),
            },
        ),
    ] {
        shop.tells(place, &what);
    }
}

/// The variables of everybody were of the workspace first, and then of an environment that said
/// so in two ways.
#[test]
fn older_exports_are_read_as_yaak_reads_them() {
    let get = |url: &str| request(json!({ "url": url }));
    let of = |name: &str, says: Json| {
        with(
            json!({ "id": name, "name": name, "workspaceId": "wk" }),
            says,
        )
    };
    let host = json!([{ "name": "host", "value": "http://base.example" }]);
    let test = json!([{ "enabled": true, "name": "path", "value": "test" }]);
    let url = "${[ host ]}/${[ path ]}";
    for (schema, resources) in [
        (
            1,
            json!({ "workspaces": [workspace(json!({ "variables": host }))],
            "environments": [of("Test", json!({ "variables": test }))], "requests": [get(url)] }),
        ),
        (
            2,
            json!({ "workspaces": [workspace(json!({ "variables": host }))],
            "environments": [of("Test", json!({ "variables": test }))], "httpRequests": [get(url)] }),
        ),
        (
            3,
            json!({ "workspaces": [{ "id": "wk", "name": "Shop" }], "httpRequests": [get(url)],
            "environments": [of("Test", json!({ "variables": test, "environmentId": "b" })),
                of("b", json!({ "variables": host, "environmentId": null }))] }),
        ),
        (
            4,
            json!({ "workspaces": [{ "id": "wk", "name": "Shop" }], "httpRequests": [get(url)],
            "environments": [of("Test", json!({ "variables": test, "base": false })),
                of("b", json!({ "variables": host, "base": true }))] }),
        ),
    ] {
        let text = json!({ "yaakSchema": schema, "resources": resources }).to_string();
        let arrived = Arrived::of(&[&text]);
        assert_eq!(arrived.environments(), ["Test"], "{schema}");
        assert_eq!(
            arrived.sends("Test", "Shop/One"),
            "GET http://base.example/test\n",
            "{schema}"
        );
    }
}

/// None of them sees the variables of another.
#[test]
fn each_workspace_is_a_collection() {
    let two = |id: &str, name: &str, host: &str| {
        let own = json!({ "workspaceId": id });
        let mut base = environment("Global", BASE, json!({ "host": host }));
        base["workspaceId"] = id.into();
        let one = with(own, json!({ "url": "${[ host ]}/x" }));
        (
            workspace(json!({ "id": id, "name": name })),
            base,
            request(one),
        )
    };
    let (a, b) = (
        two("1", "A", "http://a.example"),
        two("2", "B", "http://b.example"),
    );
    let arrived = Arrived::of(&[&export(
        json!({ "workspaces": [a.0, b.0], "environments": [b.1, a.1], "httpRequests": [b.2, a.2] }),
    )]);
    assert_eq!(arrived.sends("A", "A/One"), "GET http://a.example/x\n");
    assert_eq!(arrived.sends("B", "B/One"), "GET http://b.example/x\n");
}

#[test]
fn a_secret_goes_to_the_keychain_and_to_no_file() {
    let row = |name: &str, value: &str| json!([{ "enabled": true, "name": name, "value": value }]);
    let off = |name: &str| json!([{ "enabled": false, "name": name, "value": SECRET }]);
    let auth =
        |kind: &str, says: Json| json!({ "authenticationType": kind, "authentication": says });
    let post = |kind: &str, says: Json| json!({ "method": "POST", "bodyType": kind, "body": says });
    let of_header = format!("Bearer {SECRET}");
    let places = [
        auth("bearer", json!({ "token": SECRET })),
        auth("bearer", json!({ "token": SECRET, "prefix": "" })),
        auth("bearer", json!({ "token": SECRET, "prefix": "Token" })),
        auth("bearer", json!({ "token": format!("${{[ '{SECRET}' ]}}") })),
        auth("basic", json!({ "username": "ana", "password": SECRET })),
        auth("basic", json!({ "username": SECRET, "password": "" })),
        auth(
            "apikey",
            json!({ "location": "query", "key": "id", "value": SECRET }),
        ),
        auth(
            "apikey",
            json!({ "location": "header", "key": "X-Id", "value": SECRET }),
        ),
        json!({ "url": format!("http://ana:{SECRET}@a.example/b") }),
        json!({ "url": format!("http://a.example/b?token={SECRET}") }),
        json!({ "urlParameters": row("api_key", SECRET) }),
        json!({ "urlParameters": off("api_key") }),
        json!({ "url": "http://a.example/:token", "urlParameters": row(":token", SECRET) }),
        json!({ "headers": row("Authorization", &of_header) }),
        json!({ "headers": off("Authorization") }),
        json!({ "headers": row("Cookie", &format!("a=1; s={SECRET}")) }),
        json!({ "headers": [{ "name": "cookie", "value": "a=1" }, { "name": "Cookie", "value": format!("s={SECRET}") }] }),
        json!({ "bodyType": "graphql", "body": { "query": "{ a }",
            "variables": json!({ "password": SECRET }).to_string() } }),
        json!({ "url": "http://a.example/:id:x?q=1", "urlParameters": row(":id", &format!("password={SECRET}")) }),
        json!({ "url": "http://a.example/:token:revoke", "urlParameters": row(":token", SECRET) }),
        post(
            "application/json",
            json!({ "text": format!("{{ // x\n\"password\": \"{SECRET}\" }}"), "sendJsonComments": true }),
        ),
        post(
            "application/json",
            json!({ "text": format!("{{ \"a\": ${{[ n ]}}, \"password\": \"{SECRET}\" }}") }),
        ),
        post(
            "application/json",
            json!({ "text": json!({ "password": SECRET }).to_string() }),
        ),
        post(
            "application/json",
            json!({ "text": format!("{{ /* {{{{a}}}} */ \"password\": \"{SECRET}\", \"b\": \"{{{{c}}}}\", }}") }),
        ),
        post(
            "graphql",
            json!({ "query": "{ a }", "variables": json!({ "password": SECRET }).to_string() }),
        ),
        post(
            "text/xml",
            json!({ "text": format!("<a><password>{SECRET}</password></a>") }),
        ),
        post(
            "application/x-www-form-urlencoded",
            json!({ "form": row("password", SECRET) }),
        ),
        post(
            "multipart/form-data",
            json!({ "form": row("password", SECRET) }),
        ),
    ];
    for says in places {
        let text = small(&[request(says)], json!({}));
        Arrived::of(&[&text]).keeps(SECRET);
    }
    // In a folder, in a workspace, and in each kind of environment.
    let inside = [request(
        json!({ "folderId": "F", "url": "http://a.example/${[ token ]}" }),
    )];
    let own = json!({ "token": SECRET });
    for says in [
        json!({ "folders": [folder("F", auth("bearer", json!({ "token": SECRET })))] }),
        json!({ "folders": [folder("F", json!({ "headers": row("X-Api-Key", SECRET) }))] }),
        json!({ "folders": [folder("F", json!({ "headers": row("Authorization", &of_header) }))] }),
        json!({ "folders": [folder("F", json!({ "urlParameters": row("api_key", SECRET) }))] }),
        json!({ "workspaces": [workspace(auth("basic", json!({ "username": "a", "password": SECRET })))] }),
        json!({ "workspaces": [workspace(json!({ "urlParameters": row("api_key", SECRET) }))] }),
        json!({ "environments": [environment("E", BASE, own.clone())] }),
        json!({ "environments": [environment("E", CHOSEN, own.clone())] }),
        json!({ "folders": [folder("F", json!({}))],
            "environments": [environment("E", ("folder", Some("F")), own.clone())] }),
    ] {
        let text = small(
            &inside,
            with(json!({ "folders": [folder("F", json!({}))] }), says),
        );
        Arrived::of(&[&text]).keeps(SECRET);
    }
    // Its name says nothing, and what it is used for does.
    let plain = environment("E", CHOSEN, json!({ "plain": SECRET }));
    let one = request(auth("bearer", json!({ "token": "${[ plain ]}" })));
    let text = small(&[one], json!({ "environments": [plain] }));
    Arrived::of(&[&text]).keeps(SECRET);
}

/// What it encrypted, and what is in the keychain of the system, is not in the file: it is asked
/// for, and the text that is there is taken for no secret.
#[test]
fn a_secret_that_is_not_in_the_file_is_asked_for() {
    let kept = "${[ secure(value='YENC_ZW5jcnlwdGVk') ]}";
    let own = environment(
        "Test",
        CHOSEN,
        json!({ "pin": kept, "all": format!("{kept}/x") }),
    );
    let one = request(json!({
        "authenticationType": "bearer", "authentication": { "token": "${[ pin ]}" },
        "headers": [
            { "enabled": true, "name": "X-Other", "value": "${[ keychain(service='mail', account='ana') ]}" },
            { "enabled": true, "name": "X-Again", "value": kept }],
    }));
    let arrived = Arrived::of(&[&small(&[one], json!({ "environments": [own] }))]);
    let asked = Some(("?".to_owned(), true));
    for name in ["pin", "secure", "keychain"] {
        assert_eq!(arrived.worth("Test", name), asked, "{name}");
    }
    for written in ["YENC_", "ZW5jcnlwdGVk", "mail"] {
        arrived.hides(written);
    }
    assert!(arrived.keychain_is_empty());
    assert_eq!(
        arrived.sends("Test", "Shop/One"),
        "GET http://a.example/\nauthorization: Bearer ?\nx-again: ?\nx-other: ?\n"
    );
    let what = What::Dynamic {
        from: "${[ keychain(…) ]}".into(),
        to: "keychain".into(),
    };
    arrived.tells("", &what);
}

#[test]
fn what_a_template_is_given_is_told_nowhere() {
    let arrived = Arrived::of(&[&small(
        &[request(json!({
            "method": "POST",
            "url": format!("http://a.example/${{[ prompt.text(label='{SECRET}') ]}}"),
            "headers": [{ "enabled": true, "name": "X-A",
                "value": format!("${{[ base64.encode(value='{SECRET}') ]}}") }],
            "bodyType": "text/plain",
            "body": { "text": format!("${{[ hash.md5(input='{SECRET}') ]}}") },
        }))],
        json!({}),
    )]);
    arrived.hides(SECRET);
    assert!(arrived.keychain_is_empty());
    assert_eq!(arrived.told().len(), 3, "{:?}", arrived.told());
}

/// Somebody pastes one where people read: a name of anything, or what is said of it.
#[test]
fn a_secret_in_a_name_is_shown_nowhere() {
    let k = "ghp_0123456789abcdefghij";
    let named = json!([{ "enabled": true, "name": k, "value": "1" }]);
    let own = json!({ k: "c/d", "host": "http://a.example" });
    let mut off = environment("off", CHOSEN, json!({ k: "1" }));
    off["variables"][0]["enabled"] = false.into();
    let all = json!({
        "workspaces": [workspace(json!({ "name": k, "description": format!("token: {SECRET}") }))],
        "environments": [environment(k, BASE, own.clone()), environment(k, CHOSEN, own.clone()),
            environment(k, ("folder", Some("f")), own.clone()),
            environment(k, ("folder", Some("nobody")), own), off],
        "folders": [folder("f", json!({ "name": k, "description": format!("Password: {SECRET}") })),
            folder("x", json!({ "name": k, "folderId": "y" })),
            folder("y", json!({ "name": k, "folderId": "x" }))],
        "httpRequests": [request(json!({ "name": k, "folderId": "f", "method": "POST",
            "description": format!("Password: {SECRET}, {k}"),
            "url": format!("${{[ host ]}}/${{[ {k} ]}}/${{[ no{k} ]}}/${{[ {k}() ]}}/:{k}?{k}=1"),
            "urlParameters": [{ "enabled": true, "name": format!(":{k}"), "value": "1" },
                { "enabled": true, "name": k, "value": "1" }],
            "headers": named, "authenticationType": k, "authentication": { k: 1 },
            "bodyType": "multipart/form-data",
            "body": { "form": [{ "name": k, "file": format!("/home/ana/{k}"), "filename": k }] } })),
            request(json!({ "name": k, "bodyType": k, "method": "POST" }))],
        "grpcRequests": [{ "name": k, "workspaceId": "wk", "folderId": "f" }],
        k: [1],
    });
    let arrived = Arrived::of(&[&export(all)]);
    arrived.hides(k);
    arrived.hides(SECRET);
}

#[test]
fn who_sends_it_is_who_did() {
    let auth =
        |kind: &str, says: Json| json!({ "authenticationType": kind, "authentication": says });
    let get = "GET http://a.example/";
    for (kind, says, line, header) in [
        ("none", json!({}), get, ""),
        (
            "bearer",
            json!({ "token": " abc " }),
            get,
            "authorization: Bearer abc\n",
        ),
        (
            "bearer",
            json!({ "token": "abc", "prefix": "JWT" }),
            get,
            "authorization: JWT abc\n",
        ),
        (
            "bearer",
            json!({ "token": "abc", "prefix": "" }),
            get,
            "authorization: abc\n",
        ),
        (
            "bearer",
            json!({ "token": "abc", "disabled": true }),
            get,
            "",
        ),
        (
            "bearer",
            json!({ "token": "abc", "disabled": false }),
            get,
            "authorization: Bearer abc\n",
        ),
        (
            "basic",
            json!({ "username": "a", "password": "b" }),
            get,
            "authorization: Basic YTpi\n",
        ),
        (
            "apikey",
            json!({ "key": "X-K", "value": "v" }),
            get,
            "x-k: v\n",
        ),
        (
            "apikey",
            json!({ "location": "query", "key": "k", "value": "v" }),
            "GET http://a.example/?k=v",
            "",
        ),
    ] {
        let sent = sends(auth(kind, says.clone()));
        assert_eq!(sent, format!("{line}\n{header}"), "{kind} {says}");
    }
    // One that is not here is told, and is sent with none.
    for (kind, says) in [
        ("oauth2", json!({ "clientSecret": SECRET })),
        ("digest", json!({ "username": "a", "password": SECRET })),
        ("awsv4", json!({ "secretAccessKey": SECRET })),
        // It is on or off as something says when it is sent.
        (
            "bearer",
            json!({ "token": SECRET, "disabled": "${[ no ]}" }),
        ),
    ] {
        let arrived = Arrived::of(&[&small(&[request(auth(kind, says))], json!({}))]);
        arrived.tells("Shop/One", &What::Auth(kind.into()));
        arrived.hides(SECRET);
        assert_eq!(arrived.sends("Shop", "Shop/One"), format!("{get}\n"));
    }
}

/// What the authentication sends is in the place of a header of that name, wherever each is.
#[test]
fn a_header_never_wins_over_the_authentication() {
    let header = |value: &str, enabled: bool| json!([{ "enabled": enabled, "name": "Authorization", "value": value }]);
    let bearer = |token: &str| json!({ "authenticationType": "bearer", "authentication": { "token": token } });
    let sent = |of_folder: Json, own: Json| {
        let one = request(with(json!({ "folderId": "F" }), own));
        let text = small(&[one], json!({ "folders": [folder("F", of_folder)] }));
        let sent = Arrived::of(&[&text]).sends("Shop", "Shop/F/One");
        sent.strip_prefix("GET http://a.example/\n")
            .unwrap()
            .to_owned()
    };
    let none = json!({});
    let by_header = |value: &str| json!({ "headers": header(value, true) });
    assert_eq!(
        sent(bearer("of-folder"), by_header("Bearer mine")),
        "authorization: Bearer of-folder\n"
    );
    assert_eq!(
        sent(by_header("Bearer of-folder"), bearer("mine")),
        "authorization: Bearer mine\n"
    );
    assert_eq!(
        sent(by_header("Bearer of-folder"), none.clone()),
        "authorization: Bearer of-folder\n"
    );
    assert_eq!(
        sent(by_header("Bearer of-folder"), by_header("Bearer mine")),
        "authorization: Bearer mine\n"
    );
    // One that is off there stops the one of the folder, and nothing is sent in its place.
    assert_eq!(
        sent(
            by_header("Bearer of-folder"),
            json!({ "headers": header("", false) })
        ),
        ""
    );
    assert_eq!(
        sent(bearer("of-folder"), json!({ "authenticationType": "none" })),
        ""
    );
}

/// A server that has its own key in the address never got the one of all.
#[test]
fn what_the_address_says_is_not_given_again() {
    let arrived = |name: &str, in_folder: bool, url: &str| {
        let given = json!({ "urlParameters":
            [{ "enabled": true, "name": name, "value": SECRET }] });
        let (all, own) = if in_folder {
            (json!({}), given)
        } else {
            (given, json!({}))
        };
        Arrived::of(&[&small(
            &[request(json!({ "folderId": "F", "url": url }))],
            json!({ "workspaces": [workspace(all)], "folders": [folder("F", own)] }),
        )])
    };
    for (name, url, sent) in [
        ("api_key", "/v1?api_key=theirs", "/v1?api_key=theirs"),
        ("api_key", "/v1?a=1&api_key#top", "/v1?a=1&api_key"),
        ("api_key", "/v1?api%5Fkey=x", "/v1?api_key=x"),
        ("api key", "/v1?api+key=x", "/v1?api%20key=x"),
        ("api key", "/v1?api%20key=x", "/v1?api%20key=x"),
        ("api_key", "/v1?${[ 'api_key' ]}=x", "/v1?api_key=x"),
        ("${[ 'api_key' ]}", "/v1?api_key=x", "/v1?api_key=x"),
    ] {
        for in_folder in [false, true] {
            let arrived = arrived(name, in_folder, &format!("https://partner.example{url}"));
            arrived.hides(SECRET);
            assert_eq!(
                arrived.sends("Shop", "Shop/F/One"),
                format!("GET https://partner.example{sent}\n"),
                "{name}"
            );
        }
    }
    // A part of a path is the request's own to fill: it is asked for, and the one of all is not
    // sent apart either.
    for url in ["/:token/y", "/v1/:token", "/v1/:token?a=1"] {
        for in_folder in [false, true] {
            let arrived = arrived(
                ":token",
                in_folder,
                &format!("https://partner.example{url}"),
            );
            arrived.hides(SECRET);
            assert!(arrived.keychain_is_empty(), "{url}");
            let sent = arrived.sends("Shop", "Shop/F/One");
            assert_eq!(sent, "`{token}` has no value", "{url}");
        }
    }
    let in_two_parts = arrived(":token", false, "https://partner.example/:token:revoke");
    in_two_parts.hides(SECRET);
    assert!(in_two_parts.keychain_is_empty());
    // None of these is one, and it goes on being sent.
    for (name, url, sent) in [
        ("api_key", "/v1", "/v1?"),
        ("api_key", "/api_key?a=api_key", "/api_key?a=api_key&"),
        (
            "api_key",
            "/v1?API_KEY=x&api_key2=y",
            "/v1?API_KEY=x&api_key2=y&",
        ),
        ("api_key", "/v1#?api_key=x", "/v1?"),
        ("api_key", "/v1?${[ any ]}=x", "/v1?x=x&"),
        (":token", "/x:token/token", "/x:token/token?"),
    ] {
        let url = url.replace("${[ any ]}", "${[ 'x' ]}");
        let arrived = arrived(name, false, &format!("https://partner.example{url}"));
        let line = format!("GET https://partner.example{sent}{name}={SECRET}\n");
        assert_eq!(
            arrived.sends("Shop", "Shop/F/One").replace("%3A", ":"),
            line
        );
    }
}

/// The nearest one that has a name says it, whatever is written there.
#[test]
fn a_parameter_of_all_is_sent_where_none_is_nearer() {
    let row = |name: &str, value: &str, enabled: bool| json!({ "enabled": enabled, "name": name, "value": value });
    let arrived = |of_all: Json, of_folder: Json, own: Json| {
        let one = request(json!({ "folderId": "F", "urlParameters": own }));
        let says = json!({ "workspaces": [workspace(json!({ "urlParameters": of_all }))],
            "folders": [folder("F", json!({ "urlParameters": of_folder }))] });
        Arrived::of(&[&small(&[one], says)])
    };
    let sent = |of_all: Json, of_folder: Json, own: Json| {
        let sent = arrived(of_all, of_folder, own).sends("Shop", "Shop/F/One");
        sent.strip_prefix("GET http://a.example/")
            .unwrap()
            .to_owned()
    };
    for (of_all, of_folder, own, expected) in [
        (row("a", "all", true), json!([]), json!([]), "?a=all\n"),
        // One that is off stops the one above.
        (
            row("a", "all", true),
            json!([row("a", "near", false)]),
            json!([]),
            "\n",
        ),
        (
            row("a", "all", true),
            json!([]),
            json!([row("a", "own", false)]),
            "\n",
        ),
        // A name can be written as a text in a tag.
        (
            row("a", "all", true),
            json!([]),
            json!([row("${[ 'a' ]}", "own", true)]),
            "?a=own\n",
        ),
        // And one with a variable is the same in both. Here no name has one: it is told.
        (
            row("${[ any ]}", "all", true),
            json!([]),
            json!([row("${[ any ]}", "own", false)]),
            "\n",
        ),
        (row("", "all", true), json!([]), json!([]), "\n"),
    ] {
        let sent = sent(json!([of_all]), of_folder.clone(), own.clone());
        assert_eq!(sent, expected, "{of_all} {of_folder} {own}");
    }
    // With no name it is none, and there is nothing to tell of it.
    let nameless = arrived(json!([row("", "all", true)]), json!([]), json!([]));
    assert!(nameless.told().is_empty(), "{:?}", nameless.told());
}

/// What is in the place of a credential is a secret, whether it is sent or not: its variable is
/// in the file of the environment all the same.
#[test]
fn a_credential_that_is_not_sent_is_in_no_file() {
    let shared = "${[ shared ]}";
    let arrived = |of_all: &Json, of_folder: &Json, own: &Json, lists: &Json| {
        let own = with(json!({ "folderId": "F" }), own.clone());
        let base = environment("Global", BASE, json!({ "shared": SECRET, "no": "1" }));
        let says = json!({ "workspaces": [workspace(of_all.clone())],
            "folders": [folder("F", of_folder.clone())], "environments": [base] });
        Arrived::of(&[&small(&[request(own)], with(says, lists.clone()))])
    };
    let rows = |field: &str, name: &str, value: &str, enabled: bool| json!({ field: [{ "enabled": enabled, "name": name, "value": value }] });
    let given = |name: &str, enabled: bool| rows("urlParameters", name, shared, enabled);
    let own = |name: &str| rows("urlParameters", name, "mine", true);
    let header = |name: &str, value: &str, enabled: bool| rows("headers", name, value, enabled);
    let auth =
        |kind: &str, says: Json| json!({ "authenticationType": kind, "authentication": says });
    let to = |url: &str| json!({ "url": format!("http://a.example{url}") });
    let bearer = auth("bearer", json!({ "token": "abc" }));
    let key = auth("apikey", json!({ "key": "X-Client", "value": "abc" }));
    let none = json!({});
    let mut all = vec![
        // The key of all, where the address, a folder or the request says another one.
        (given("api_key", true), none.clone(), to("/?api_key=theirs")),
        (none.clone(), given("api_key", true), to("/?api_key=theirs")),
        (given(":token", true), none.clone(), to("/:token")),
        (none.clone(), given(":token", true), to("/:token")),
        (given("api_key", true), none.clone(), own("api_key")),
        (given("api_key", true), own("api_key"), none.clone()),
        (
            given("${[ 'api_key' ]}", true),
            own("api_key"),
            none.clone(),
        ),
        (given("api_key", false), none.clone(), none.clone()),
        // A header, where the authentication wins.
        (
            none.clone(),
            none.clone(),
            with(
                bearer.clone(),
                header("Authorization", &format!("Bearer {shared}"), true),
            ),
        ),
        (
            none.clone(),
            with(bearer.clone(), header("authorization", shared, true)),
            none.clone(),
        ),
        (
            none.clone(),
            none.clone(),
            with(key.clone(), header("x-client", shared, true)),
        ),
        (key.clone(), none.clone(), header("X-Client", shared, true)),
        (header("X-Client", shared, true), none.clone(), key.clone()),
        (none.clone(), header("X-Client", shared, true), key.clone()),
        (key.clone(), none.clone(), header("X-Client", shared, false)),
        (
            none.clone(),
            none.clone(),
            json!({ "headers": [{ "name": "Authorization", "value": shared },
                { "name": "Authorization", "value": "mine" }] }),
        ),
    ];
    // An authentication that is off, that is another one now, or that is not here.
    for says in [
        auth("bearer", json!({ "token": shared, "disabled": true })),
        auth(
            "bearer",
            json!({ "token": shared, "disabled": "${[ no ]}" }),
        ),
        auth(
            "basic",
            json!({ "username": shared, "password": "", "disabled": true }),
        ),
        auth(
            "apikey",
            json!({ "key": "X-Client", "value": shared, "disabled": true }),
        ),
        auth("none", json!({ "token": shared })),
        json!({ "authentication": { "password": shared } }),
        auth("oauth2", json!({ "clientSecret": shared })),
        auth("awsv4", json!({ "secretAccessKey": shared })),
        auth(
            "oauth2",
            json!({ "accessTokenUrl": format!("https://b.example/?token={shared}") }),
        ),
        auth(
            "jwt",
            json!({ "payload": format!("{{\"password\": \"{shared}\"}}") }),
        ),
    ] {
        all.push((says.clone(), none.clone(), none.clone()));
        all.push((none.clone(), says.clone(), none.clone()));
        all.push((none.clone(), none.clone(), says));
    }
    // Who sends it is in the address too.
    let url = json!({ "url": format!("http://ana:{shared}@a.example") });
    all.push((none.clone(), none.clone(), with(bearer, url)));
    for (of_all, of_folder, own) in &all {
        println!("{of_all} {of_folder} {own}");
        arrived(of_all, of_folder, own, &none).keeps(SECRET);
    }
    // One that no request has, and those of a request that is not here.
    arrived(
        &given("api_key", true),
        &none,
        &none,
        &json!({ "httpRequests": [] }),
    )
    .keeps(SECRET);
    for (list, says) in [
        ("websocketRequests", header("Authorization", shared, true)),
        (
            "websocketRequests",
            auth("bearer", json!({ "token": shared })),
        ),
        ("websocketRequests", given("api_key", true)),
        (
            "websocketRequests",
            json!({ "url": format!("wss://a.example/?token={shared}") }),
        ),
        (
            "grpcRequests",
            rows("metadata", "authorization", shared, true),
        ),
    ] {
        println!("{list} {says}");
        let one = with(
            json!({ "id": "o", "name": "Other", "workspaceId": "wk", "folderId": "F" }),
            says,
        );
        arrived(&none, &none, &none, &json!({ list: [one] })).keeps(SECRET);
    }
    // What is in no such place stays as it was.
    for (of_folder, own) in [
        (rows("urlParameters", "page", shared, true), own("page")),
        (header("X-Trace", shared, true), key.clone()),
        (
            auth(
                "oauth2",
                json!({ "accessTokenUrl": format!("{shared}/token"), "clientId": "a" }),
            ),
            none.clone(),
        ),
        (
            auth(
                "basic",
                json!({ "username": shared, "password": "b", "disabled": true }),
            ),
            none.clone(),
        ),
    ] {
        let arrived = arrived(&none, &of_folder, &own, &none);
        let worth = arrived.worth("Shop", "shared");
        assert_eq!(worth, Some((SECRET.into(), false)), "{of_folder} {own}");
    }
}

/// It is no more here, and what it was made of still is, in the files of the environments.
#[test]
fn what_a_credential_is_worked_out_of_is_one() {
    let arrived = |says: Json, more: Json, folder_has: bool| {
        let own = with(json!({ "folderId": "F" }), says);
        let of_all = with(json!({ "shared": SECRET }), more);
        let mut environments = vec![environment("Global", BASE, of_all)];
        if folder_has {
            environments[0] = environment("Global", BASE, json!({ "any": "1" }));
            let own = environment("Own", ("folder", Some("F")), json!({ "shared": SECRET }));
            environments.push(own);
        }
        let says = json!({ "folders": [folder("F", json!({}))], "environments": environments });
        Arrived::of(&[&small(&[request(own)], says)])
    };
    let header = |name: &str, value: &str| json!({ "headers": [{ "name": name, "value": value }] });
    let bearer = json!({ "authenticationType": "bearer", "authentication": { "token": "${[ f(a=shared) ]}" } });
    let off = with(
        bearer.clone(),
        json!({ "authentication": { "token": "${[ f(a=shared) ]}", "disabled": true } }),
    );
    let body = json!({ "method": "POST", "bodyType": "application/json",
        "body": { "text": "{\"password\": \"${[ hash.sha1(input=shared) ]}\"}" } });
    let asked = json!({ "method": "GET", "bodyType": "graphql", "body": { "query": "{ a }",
        "variables": "{\"password\": \"${[ shared ]}\"}" } });
    for says in [
        bearer,
        off,
        body,
        asked,
        header("Authorization", "Basic ${[ base64.encode(value=shared) ]}"),
        header(
            "Authorization",
            "Basic ${[ base64.encode(value='u:${[ shared ]}') ]}",
        ),
        header("X-Api-Key", "${[ a(b=c(d=1, e=shared), f=true) ]}"),
        header(
            "X-Api-Key",
            "${[ prompt.text(label='Key', defaultValue=shared) ]}",
        ),
        // Whatever it is for.
        header("X-Any", "${[ hash.md5(input='a', password=shared) ]}"),
        header("X-Any", "${[ a(token=b(c='-${[ shared ]}')) ]}"),
        header("X-Any", "${[ 1password.item(token=shared, item='a') ]}"),
    ] {
        for folder_has in [false, true] {
            println!("{says} {folder_has}");
            arrived(says.clone(), json!({}), folder_has).keeps(SECRET);
        }
    }
    // Through another variable, which can be made of it too.
    let through = json!({ "worked": "${[ base64.encode(value=shared) ]}" });
    arrived(header("X-Api-Key", "${[ worked ]}"), through.clone(), false).keeps(SECRET);
    // What is no credential stays as it was.
    for says in [
        header("X-Any", "${[ hash.md5(input=shared) ]}"),
        header("X-Any", "${[ worked ]}"),
        header("X-Any", "${[ a(token='b', c=shared) ]}"),
        header("X-Api-Key", "${[ a(b='shared') ]}"),
        header("X-Api-Key", "${[ shared(b=nobody) ]}"),
    ] {
        let arrived = arrived(says.clone(), through.clone(), false);
        let worth = arrived.worth("Shop", "shared");
        assert_eq!(worth, Some((SECRET.into(), false)), "{says}");
    }
}

/// Those that are on, of the nearest one that has any, in one header.
#[test]
fn several_cookies_are_sent_as_one() {
    let cookies = |all: &[(&str, &str, bool)]| -> Json {
        let one = |(name, value, enabled): &(&str, &str, bool)| json!({ "enabled": enabled, "name": name, "value": value });
        json!({ "headers": all.iter().map(one).collect::<Json>() })
    };
    let own = cookies(&[
        ("Cookie", "a=1", true),
        ("X-A", "1", true),
        ("cookie", "b=2", true),
        ("Cookie", "off=3", false),
        ("COOKIE", "c=${[ any ]}", true),
    ]);
    let get = "GET http://a.example/\n";
    let sent = format!("{get}cookie: a=1; b=2; c=1\nx-a: 1\n");
    assert_eq!(sends(own.clone()), sent);
    let of_folder = |own: Json| {
        let one = request(with(json!({ "folderId": "F" }), own));
        let folders = json!({ "folders": [folder("F", cookies(&[
            ("Cookie", "f=1", true), ("Cookie", "g=2", true)]))] });
        Arrived::of(&[&small(&[one], folders)]).sends("Shop", "Shop/F/One")
    };
    assert_eq!(of_folder(json!({})), format!("{get}cookie: f=1; g=2\n"));
    assert_eq!(of_folder(own), sent);
}

#[test]
fn a_body_is_sent_as_it_was() {
    let post = |kind: &str, body: Json| {
        let sent = sends(json!({ "method": "POST", "bodyType": kind, "body": body }));
        sent.strip_prefix("POST http://a.example/\n")
            .unwrap()
            .to_owned()
    };
    for (kind, body, sent) in [
        (
            "application/json",
            json!({ "text": "{\"a\": ${[ '1' ]}, // one\n}" }),
            "content-type: application/json\n{\"a\": 1 \n}",
        ),
        (
            "application/json",
            json!({ "text": "[1] // one", "sendJsonComments": true }),
            "content-type: application/json\n[1] // one",
        ),
        (
            "text/xml",
            json!({ "text": "<a/>" }),
            "content-type: text/xml\n<a/>",
        ),
        (
            "graphql",
            json!({ "query": "query A { a }", "variables": "{\"b\": 1}", "operationName": "A" }),
            "content-type: application/json\n{\n  \"query\": \"query A { a }\",\n  \"variables\": {\"b\": 1},\n  \"operationName\": \"A\"\n}",
        ),
        (
            "application/x-www-form-urlencoded",
            json!({ "form": [{ "name": "a b", "value": "c&d" },
                { "enabled": false, "name": "x", "value": "y" }] }),
            "content-type: application/x-www-form-urlencoded\na+b=c%26d",
        ),
        ("application/json", json!({ "text": "" }), ""),
    ] {
        assert_eq!(post(kind, body.clone()), sent, "{kind} {body}");
    }
    let parts = post(
        "multipart/form-data",
        json!({ "form": [{ "name": "a", "value": "1" },
            { "name": "b", "value": "{}", "contentType": "application/json" }] }),
    );
    assert!(
        parts.contains("name=\"b\"\r\nContent-Type: application/json\r\n\r\n{}"),
        "{parts}"
    );
    // With GET it is in the address.
    let get = sends(json!({ "bodyType": "graphql", "url": "http://a.example/g",
        "urlParameters": [{ "enabled": true, "name": "query", "value": "old" }],
        "body": { "query": "{ a }", "variables": " " } }));
    assert_eq!(get, "GET http://a.example/g?query=%7B%20a%20%7D\n");
}

/// There two braces are text, also with the name of a variable between them.
#[test]
fn two_braces_are_sent_as_they_are() {
    let own = environment(
        "Test",
        CHOSEN,
        json!({ "name": "Ana", "hello": "{{name}} ${[ name ]}" }),
    );
    let one = request(
        json!({ "method": "POST", "url": "http://a.example/{{name}}",
        "headers": [{ "enabled": true, "name": "X-A", "value": "${[ hello ]}" }],
        "bodyType": "text/plain", "body": { "text": "{{{name}}} ${[ name ]} {{#if a}}" } }),
    );
    let arrived = Arrived::of(&[&small(&[one], json!({ "environments": [own] }))]);
    assert_eq!(
        arrived.sends("Test", "Shop/One"),
        "POST http://a.example/%7B%7Bname%7D%7D\ncontent-type: text/plain; charset=utf-8\n\
         x-a: {{name}} Ana\n{{{name}}} Ana {{#if a}}"
    );
    let what = What::Renamed {
        from: "{{".into(),
        to: "braces".into(),
    };
    arrived.tells("", &what);
    assert_eq!(arrived.told().len(), 1, "{:?}", arrived.told());
}

#[test]
fn an_address_is_the_one_that_it_was() {
    let row = |name: &str, value: &str| json!({ "enabled": true, "name": name, "value": value });
    for (url, rows, sent) in [
        ("a.example/x", json!([]), "http://a.example/x"),
        ("shop.dev/x", json!([]), "https://shop.dev/x"),
        ("http://shop.dev", json!([]), "http://shop.dev/"),
        (
            "http://a.example/:id/:id:cancel?q=%20a",
            json!([row(":id", "4/2"), row(":other", "x"), row("e", "")]),
            "http://a.example/4%2F2/4%2F2:cancel?q=%20a&%3Aother=x&e=",
        ),
        // A name that only starts so is another one.
        (
            "http://a.example/:idea",
            json!([row(":idea", "x"), row(":id", "y")]),
            "http://a.example/x?%3Aid=y",
        ),
    ] {
        let sent = format!("GET {sent}\n");
        assert_eq!(sends(json!({ "url": url, "urlParameters": rows })), sent);
    }
}

#[test]
fn how_it_is_sent_comes_from_what_it_is_in() {
    let on = |value: Json| json!({ "enabled": true, "value": value });
    let text = small(
        &[
            request(json!({ "id": "1", "name": "In", "folderId": "F" })),
            request(json!({ "id": "2", "name": "Own", "folderId": "F",
                "settingFollowRedirects": on(json!(true)), "settingRequestTimeout": on(json!(0)),
                "settingValidateCertificates": on(json!(false)),
                "settingSendCookies": { "enabled": false, "value": false },
                "settingHttpVersion": on(json!("http2")) })),
        ],
        json!({
            "workspaces": [workspace(json!({ "settingFollowRedirects": false,
                "settingStoreCookies": false,
                "settingDnsOverrides": [{ "hostname": "a.example", "ipv4": ["127.0.0.1"] }] }))],
            "folders": [folder("F", json!({ "settingRequestTimeout": on(json!(2500)) }))],
        }),
    );
    let arrived = Arrived::of(&[&text]);
    let says = |name: &str| {
        let name = format!("name = \"{name}\"");
        let mut texts = arrived.files().into_iter().map(|(_, text)| text);
        texts.find(|text| text.contains(&name)).unwrap()
    };
    let (inside, own) = (says("In"), says("Own"));
    assert!(inside.contains("timeout = 3"), "{inside}");
    assert!(inside.contains("follow_redirects = false"), "{inside}");
    assert!(own.contains("follow_redirects = true"), "{own}");
    assert!(!own.contains("timeout"), "{own}");
    for (place, what) in [
        ("Shop", What::Setting("storeCookies".into())),
        ("Shop", What::Setting("dnsOverrides".into())),
        ("Shop/F/Own", What::VerificationOff),
        ("Shop/F/Own", What::Setting("httpVersion".into())),
    ] {
        arrived.tells(place, &what);
    }
    assert_eq!(arrived.told().len(), 4, "{:?}", arrived.told());
}

/// A file that a request names is anywhere in the disk of whoever imports it.
#[test]
fn no_file_of_the_persons_is_named() {
    for file in [
        "/home/ana/.ssh/id_ed25519",
        "C:\\Users\\ana\\.ssh\\id_ed25519",
        "../../id_ed25519",
    ] {
        for (kind, body) in [
            ("binary", json!({ "filePath": file })),
            (
                "multipart/form-data",
                json!({ "form": [{ "name": "f", "file": file, "value": "" }] }),
            ),
        ] {
            let one = request(json!({ "method": "POST", "bodyType": kind, "body": body }));
            let arrived = Arrived::of(&[&small(&[one], json!({}))]);
            arrived.tells("Shop/One", &What::File("id_ed25519".into()));
            for (_, text) in arrived.files() {
                assert!(!text.contains(".ssh") && !text.contains(".."), "{text}");
            }
        }
    }
}

#[test]
fn a_list_that_goes_round_or_has_no_end_does_not_hang() {
    let inside = |id: &str, parent: &str| folder(id, json!({ "folderId": parent }));
    // Each is in the other, and what they have is told with them.
    let text = small(
        &[request(json!({ "name": "Lost", "folderId": "a" }))],
        json!({ "folders": [inside("a", "b"), inside("b", "a")] }),
    );
    let arrived = Arrived::of(&[&text]);
    for name in ["a", "b", "Lost"] {
        arrived.tells("", &What::NotRead(name.into()));
    }
    // Deeper than any thread's stack.
    let deep: Vec<Json> = (1..20_000)
        .map(|n| inside(&format!("f{n}"), &format!("f{}", n - 1)))
        .chain([folder("f0", json!({}))])
        .collect();
    let arrived = Arrived::of(&[&small(&[], json!({ "folders": deep }))]);
    assert_eq!(arrived.told().len(), 1, "{:?}", arrived.told());
    // What is in nothing that is there is not lost, nor is one whose folder is there twice.
    let text = small(
        &[request(
            json!({ "folderId": "nobody", "workspaceId": "nobody" }),
        )],
        json!({ "folders": [folder("f", json!({})), folder("f", json!({}))] }),
    );
    let arrived = Arrived::of(&[&text]);
    let counted = &arrived.import.collections()[0];
    assert_eq!((counted.folders, counted.requests), (2, 1));
}

/// A small file that asks for more than there is room for is refused, and soon.
#[test]
fn nothing_grows_without_end() {
    let rows = |n: usize| -> Json {
        let one = |n| json!({ "enabled": true, "name": format!("p{n}"), "value": "x".repeat(50) });
        (0..n).map(one).collect()
    };
    let many = |n: usize, says: &dyn Fn(usize) -> Json| -> Vec<Json> {
        (0..n).map(|n| request(says(n))).collect()
    };
    let given = json!({ "workspaces": [workspace(json!({ "urlParameters": rows(5_000) }))] });
    let braces = "{{a".repeat(20_000_000);
    let body = json!({ "bodyType": "text/plain", "method": "POST", "body": { "text": braces } });
    let of_all = environment("E", BASE, json!({ "a": braces }));
    // Many of both, each looked for among the others. Nothing is written.
    let lots = vec![json!({}); 50_000];
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("lots.json");
    let lots = export(json!({ "workspaces": lots, "environments": lots }));
    std::fs::write(&file, lots).unwrap();
    let started = std::time::Instant::now();
    let import = read_files(&[&file], &Choices::default()).unwrap().import;
    assert!(started.elapsed().as_secs() < 60, "workspaces");
    assert_eq!(import.collections.len(), 50_000);
    for (name, text) in [
        ("a body", small(&[request(body)], json!({}))),
        (
            "a variable",
            small(&[], json!({ "environments": [of_all] })),
        ),
        ("parameters", small(&many(5_000, &|_| json!({})), given)),
    ] {
        let started = std::time::Instant::now();
        let read = Arrived::try_of(&[&text]).err();
        assert!(started.elapsed().as_secs() < 60, "{name}");
        assert_eq!(read, Some(NotPostman::TooLarge), "{name}");
    }
}

#[test]
fn what_is_not_as_it_should_be_stops_nothing() {
    for text in [
        "{\"yaakSchema\": 4}",
        "{\"resources\": {}}",
        "{\"yaakSchema\": 4, \"resources\": []}",
    ] {
        assert_eq!(Arrived::try_of(&[text]).err(), Some(NotPostman::Neither));
    }
    let odd = export(json!({
        "workspaces": [1, { "id": "wk", "name": 7, "headers": "yes", "urlParameters": { "a": 1 } }],
        "environments": [2, { "workspaceId": "wk", "parentModel": 1, "variables": "x" }],
        "folders": [3, { "id": 4 }],
        "httpRequests": ["x", { "workspaceId": "wk", "name": "Odd", "method": ["GET"], "url": { "a": 1 },
            "headers": [1, { "name": "a" }], "body": "text", "bodyType": "application/json",
            "authentication": "x", "authenticationType": 3 }],
        "grpcRequests": {},
    }));
    let arrived = Arrived::of(&[&odd]);
    let names: Vec<String> = arrived
        .import
        .collections()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["unnamed", "7"]);
    // With nothing, there is nothing.
    let none = Arrived::of(&[&export(json!({}))]);
    assert!(none.import.collections().is_empty() && none.environments().is_empty());
}

/// Seconds are made up here with the name `timestamp`, and none of these is so many seconds.
#[test]
fn a_time_that_is_worked_out_is_not_made_up_as_another() {
    for (written, to) in [
        ("timestamp.unixMillis()", "timestamp_unixMillis"),
        ("timestamp.iso8601(date='2020-01-01')", "timestamp_iso8601"),
        ("timestamp.format(format='yyyy')", "timestamp_format"),
        ("timestamp.unix(date='2020-01-01')", "timestamp_unix"),
        ("timestamp()", "timestamp_2"),
        ("guid(a='b')", "guid_2"),
        ("uuid.v4()", "uuid.v4"),
    ] {
        let value = format!("${{[ {written} ]}}");
        let headers = json!([{ "enabled": true, "name": "X-At", "value": value }]);
        let (name, _) = written.split_once('(').unwrap();
        let arrived = Arrived::of(&[&small(&[request(json!({ "headers": headers }))], json!({}))]);
        let (from, to) = (format!("${{[ {name}(…) ]}}"), format!("dynamic.{to}"));
        let told = arrived.sends("Shop", "Shop/One");
        assert_eq!(told, format!("the variable `{to}` has no value"));
        arrived.tells("", &What::Dynamic { from, to });
    }
}

#[test]
fn a_workspace_keeps_its_order() {
    let one = |id: &str, place: Json, made: &str| {
        request(json!({ "id": id, "name": id, "sortPriority": place, "createdAt": made }))
    };
    let (first, second) = ("2026-01-01T00:00:00", "2026-01-02T00:00:00");
    let folders = [folder("Folder", json!({ "sortPriority": 0.5 }))];
    let requests = [
        one("A", json!(1000), first),
        // Of two in the same place, the one that was made first, and then by the id.
        one("B", json!(1), second),
        one("D", json!(1), first),
        one("C", json!(1), first),
        one("E", json!(-1_700_000_000_000_i64), second),
        one("None", Json::Null, first),
        request(json!({ "id": "in", "name": "In", "folderId": "Folder" })),
    ];
    let arrived = Arrived::of(&[&small(&requests, json!({ "folders": folders }))]);
    let names = ["E", "None", "Folder/", "C", "D", "B", "A"];
    let all = names.iter().zip((1..).map(|n: i64| n * 100));
    let all: Vec<_> = all.map(|(name, n)| ((*name).to_owned(), Some(n))).collect();
    assert_eq!(arrived.in_order("Shop"), all);
    assert_eq!(
        arrived.in_order("Shop/Folder"),
        [("In".to_owned(), Some(100))]
    );
}
