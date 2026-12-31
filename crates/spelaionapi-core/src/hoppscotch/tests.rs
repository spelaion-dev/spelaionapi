use serde_json::{Value as Json, json};

use crate::importing::tests::{Arrived, SECRET};
use crate::postman::{NotPostman, What};

/// `says`, with what every thing of a kind has.
fn with(mut whole: Json, says: Json) -> Json {
    for (field, value) in says.as_object().unwrap() {
        whole[field] = value.clone();
    }
    whole
}

fn collection(name: &str, says: Json) -> Json {
    with(
        json!({ "v": 12, "id": name, "name": name, "folders": [], "requests": [],
            "auth": { "authType": "inherit", "authActive": true }, "headers": [], "variables": [],
            "description": null, "preRequestScript": "", "testScript": "" }),
        says,
    )
}

fn request(says: Json) -> Json {
    with(
        json!({ "v": "17", "name": "One", "method": "GET", "endpoint": "http://a.example",
            "params": [], "headers": [], "preRequestScript": "export {};\n", "testScript": "",
            "auth": { "authType": "inherit", "authActive": true },
            "body": { "contentType": null, "body": null }, "requestVariables": [],
            "responses": {}, "description": null }),
        says,
    )
}

fn graphql(says: Json) -> Json {
    with(
        json!({ "v": 10, "name": "One", "url": "http://a.example/graphql", "headers": [],
            "query": "{ a }", "variables": "",
            "auth": { "authType": "inherit", "authActive": true } }),
        says,
    )
}

/// As it is exported: with what somebody typed in its own computer blank.
fn variables(own: Json) -> Json {
    let all = own.as_object().unwrap().iter();
    all.map(|(name, value)| {
        json!({ "key": name, "initialValue": value, "currentValue": "", "secret": false })
    })
    .collect()
}

fn secret(name: &str) -> Json {
    json!({ "key": name, "initialValue": "", "currentValue": "", "secret": true })
}

fn environment(name: &str, own: Json) -> Json {
    json!({ "v": 2, "id": format!("id-{name}"), "name": name, "variables": variables(own) })
}

fn global(own: Json) -> String {
    json!({ "v": 2, "id": "Global", "name": "Global", "variables": variables(own) }).to_string()
}

/// A collection with a request, and an environment.
fn small(requests: &[Json], says: Json) -> Arrived {
    let shop = collection("Shop", with(json!({ "requests": requests }), says));
    let own = environment("Local", json!({ "any": "1" }));
    Arrived::of(&[&json!([shop]).to_string(), &own.to_string()])
}

/// What a request alone sends.
fn sends(says: Json) -> String {
    small(&[request(says)], json!({})).sends("Local", "Shop/One")
}

fn row(name: &str, value: &str, active: bool) -> Json {
    json!({ "key": name, "value": value, "active": active, "description": "" })
}

#[test]
fn a_collection_sends_what_it_sent() {
    let shop = collection(
        "Shop",
        json!({
            "description": "What the shop answers",
            "auth": { "authType": "bearer", "authActive": true, "token": "<<token>>" },
            "headers": [row("X-Tenant", "<<tenant>>", true), row("X-Trace", "of-all", true)],
            "variables": variables(json!({ "root": "<<base>>/v2", "size": "20" })),
            "folders": [
                collection("Orders", json!({
                    "v": 12,
                    "headers": [row("x-trace", "of-orders", true), row("X-Off", "1", false)],
                    "variables": variables(json!({ "size": "50" })),
                    "folders": [collection("Old", json!({
                        "auth": { "authType": "none", "authActive": true },
                        "requests": [request(json!({ "name": "List", "endpoint": "<<root>>/old" }))],
                    }))],
                    "requests": [request(json!({
                        "name": "Search",
                        "endpoint": "<<root>>/customers/<<id>>/orders?status=open",
                        "params": [row("size", "<<size>>", true), row("note", "a b+c&d", true),
                            row("done", "a%20b", true), row("from", "2026", false)],
                        "headers": [row("X-Trace", "mine", true), row("X-Tenant", "off", false)],
                        "requestVariables": [row("id", "42", true), row("no", "1", false)],
                        "responses": { "Fine": { "name": "Fine", "status": "OK", "code": 200 } },
                        "testScript": "export {};\npw.test('x', () => {});",
                    }))],
                })),
            ],
            "requests": [
                request(json!({ "name": "Create", "method": "POST", "endpoint": "<<base>>/orders",
                    "body": { "contentType": "application/json",
                        "body": "{\n  // Whose it is\n  \"id\": \"<<$guid>>\",\n}" } })),
                graphql(json!({ "name": "Graph", "url": "<<base>>/graphql",
                    "query": "query A { a }", "variables": "{\"b\": 1}" })),
            ],
        }),
    );
    let mut staging = environment(
        "Staging",
        json!({ "base": "https://staging.shop.example", "tenant": "" }),
    );
    staging["variables"]
        .as_array_mut()
        .unwrap()
        .push(secret("token"));
    let production = environment(
        "Production",
        json!({ "tenant": "acme-pro", "token": SECRET }),
    );
    let shop = Arrived::of(&[
        &json!([shop]).to_string(),
        &json!([staging, production]).to_string(),
        &global(json!({ "base": "https://api.shop.example", "tenant": "acme" })),
    ]);
    assert_eq!(shop.environments(), ["Staging", "Production"]);
    assert_eq!(
        shop.sends("Production", "Shop/Orders/Search"),
        format!(
            "GET https://api.shop.example/v2/customers/42/orders?status=open&size=50&note=a%20b%2Bc%26d&done=a%20b\n\
             authorization: Bearer {SECRET}\nx-tenant: acme-pro\nx-trace: mine\n"
        )
    );
    // What is worth nothing in an environment is what it is in the one of all.
    assert_eq!(
        shop.sends("Staging", "Shop/Orders/Old/List"),
        "GET https://staging.shop.example/v2/old\nx-tenant: acme\nx-trace: of-orders\n"
    );
    assert_eq!(
        shop.sends("Production", "Shop/Graph"),
        format!(
            "POST https://api.shop.example/graphql\nauthorization: Bearer {SECRET}\n\
             content-type: application/json\nx-tenant: acme-pro\nx-trace: of-all\n\
             {{\n  \"query\": \"query A {{ a }}\",\n  \"variables\": {{\"b\": 1}}\n}}"
        )
    );
    assert_eq!(shop.worth("Staging", "token"), Some(("?".into(), true)));
    let create = shop.sends("Production", "Shop/Create");
    let is_made_up = regex::Regex::new("\"id\": \"[0-9a-f-]{36}\"").unwrap();
    assert!(is_made_up.is_match(&create), "{create}");
    assert!(shop.import.no_value.is_empty());
    shop.keeps(SECRET);
    for (place, what) in [
        ("Shop/Orders/Search", What::Script),
        ("Shop/Orders/Search", What::Examples(1)),
        ("Shop/Orders/Search", What::VariableOff("no".into())),
    ] {
        shop.tells(place, &what);
    }
}

/// Each sees every environment, and not what another has of its own.
#[test]
fn the_collections_of_a_file_have_the_same_environments() {
    let of = |name: &str, own: Json| {
        let one = request(json!({ "endpoint": "<<host>>/<<path>>" }));
        collection(
            name,
            json!({ "variables": variables(own), "requests": [one] }),
        )
    };
    let all = json!([
        of("A", json!({ "path": "a" })),
        of("B", json!({ "path": "b" })),
        of("C", json!({}))
    ]);
    let night = environment("Night", json!({ "host": "http://night.example" })).to_string();
    let day = environment("Day", json!({ "host": "http://day.example" })).to_string();
    let arrived = Arrived::of(&[&all.to_string(), &night, &day]);
    assert_eq!(arrived.environments(), ["Night", "Day"]);
    assert_eq!(
        arrived.sends("Night", "A/One"),
        "GET http://night.example/a\n"
    );
    assert_eq!(arrived.sends("Day", "B/One"), "GET http://day.example/b\n");
    // The path of another is not the one of this.
    assert_eq!(
        arrived.import.no_value.len(),
        1,
        "{:?}",
        arrived.import.no_value
    );
    // With no environment there is one, that has what all of them have.
    let host = global(json!({ "host": "http://a.example" }));
    let arrived = Arrived::of(&[&all.to_string(), &host]);
    assert_eq!(arrived.environments(), ["A"]);
    assert_eq!(arrived.sends("A", "B/One"), "GET http://a.example/b\n");
    // Alone, they are environments with no collection.
    let arrived = Arrived::of(&[&night, &host]);
    assert!(arrived.import.collections().is_empty());
    assert_eq!(arrived.environments(), ["Night"]);
    let arrived = Arrived::of(&[&host]);
    assert_eq!(arrived.environments(), ["Global"]);
}

/// What one of them uses as a credential is one in the environments that another sees too.
#[test]
fn a_secret_of_a_collection_is_one_for_all_of_them() {
    let uses = request(
        json!({ "auth": { "authType": "bearer", "authActive": true, "token": "<<plain>>" } }),
    );
    let shows = request(json!({ "endpoint": "http://b.example/<<plain>>" }));
    let all = json!([
        collection("A", json!({ "requests": [shows] })),
        collection("B", json!({ "requests": [uses] })),
    ]);
    let own = environment("Local", json!({ "plain": SECRET }));
    Arrived::of(&[&all.to_string(), &own.to_string()]).keeps(SECRET);
    // The same with what one of them, or a request, keeps as a secret.
    let marked = json!([secret("plain")]);
    for says in [
        json!({ "variables": marked }),
        json!({ "folders": [collection("In", json!({ "variables": marked }))] }),
    ] {
        let all = json!([collection("A", json!({})), collection("B", says)]);
        for own in [
            environment("Local", json!({ "plain": SECRET })).to_string(),
            global(json!({ "plain": SECRET })),
        ] {
            Arrived::of(&[&all.to_string(), &own]).keeps(SECRET);
        }
    }
}

#[test]
fn a_secret_goes_to_the_keychain_and_to_no_file() {
    let auth = |kind: &str, says: Json| json!({ "auth": with(json!({ "authType": kind, "authActive": true }), says) });
    let post = |kind: &str, body: Json| json!({ "method": "POST", "body": { "contentType": kind, "body": body } });
    let of_header = format!("Bearer {SECRET}");
    let places = [
        auth("bearer", json!({ "token": SECRET })),
        auth("basic", json!({ "username": "ana", "password": SECRET })),
        auth(
            "api-key",
            json!({ "key": "id", "value": SECRET, "addTo": "QUERY_PARAMS" }),
        ),
        auth(
            "api-key",
            json!({ "key": "X-Id", "value": SECRET, "addTo": "HEADERS" }),
        ),
        json!({ "endpoint": format!("http://ana:{SECRET}@a.example/b") }),
        json!({ "endpoint": format!("http://a.example/b?token={SECRET}") }),
        json!({ "params": [row("api_key", SECRET, true)] }),
        json!({ "params": [row("api_key", SECRET, false)] }),
        json!({ "headers": [row("Authorization", &of_header, true)] }),
        json!({ "headers": [row("Authorization", &of_header, false)] }),
        json!({ "headers": [row("X-Api-Key", SECRET, true), row("X-Api-Key", "2", true)] }),
        json!({ "headers": [row("Cookie", &format!("a=1; s={SECRET}"), true)] }),
        json!({ "endpoint": "http://a.example/<<token>>", "requestVariables": [row("token", SECRET, true)] }),
        post(
            "application/json",
            json!(json!({ "password": SECRET }).to_string()),
        ),
        post(
            "application/json",
            json!(format!(
                "{{ /* {{{{a}}}} */ \"password\": \"{SECRET}\", \"b\": \"{{{{c}}}}\", }}"
            )),
        ),
        post(
            "application/json",
            json!(format!("{{ \"a\": <<n>>, \"password\": \"{SECRET}\" }}")),
        ),
        post(
            "application/xml",
            json!(format!("<a><password>{SECRET}</password></a>")),
        ),
        post(
            "application/x-www-form-urlencoded",
            json!(format!("password: {SECRET}")),
        ),
        post(
            "application/x-www-form-urlencoded",
            json!(format!("# password: {SECRET}")),
        ),
        post(
            "application/x-www-form-urlencoded",
            json!(format!("\"password\": \"{SECRET}\"")),
        ),
        post(
            "multipart/form-data",
            json!([{ "key": "password", "value": SECRET, "isFile": false, "active": true }]),
        ),
    ];
    for says in places {
        small(&[request(says)], json!({})).keeps(SECRET);
    }
    for says in [
        auth("bearer", json!({ "token": SECRET })),
        json!({ "headers": [row("Authorization", &of_header, true)] }),
        json!({ "variables": json!({ "password": SECRET }).to_string() }),
    ] {
        small(&[graphql(says)], json!({})).keeps(SECRET);
    }
    // In a collection, in a folder, and in each kind of environment.
    let one = || request(json!({ "endpoint": "http://a.example/<<token>>" }));
    let own = json!({ "token": SECRET });
    for says in [
        auth("bearer", json!({ "token": SECRET })),
        json!({ "headers": [row("Authorization", &of_header, true)] }),
        json!({ "headers": [row("X-Api-Key", SECRET, true)] }),
        json!({ "variables": variables(own.clone()) }),
        // An older one has what its own computer had.
        json!({ "variables": [{ "key": "pin", "initialValue": "", "currentValue": SECRET, "secret": true }] }),
    ] {
        small(&[one()], says.clone()).keeps(SECRET);
        let folder = collection("F", with(json!({ "requests": [one()] }), says));
        small(&[], json!({ "folders": [folder] })).keeps(SECRET);
    }
    let shop = json!([collection("Shop", json!({ "requests": [one()] }))]).to_string();
    for file in [
        environment("Local", own.clone()).to_string(),
        json!([environment("Local", own.clone())]).to_string(),
        global(own),
        json!([{ "key": "token", "value": SECRET }]).to_string(),
        json!({ "name": "Local", "variables": [{ "key": "token", "value": SECRET }] }).to_string(),
        json!({ "v": 1, "id": "x", "name": "Local",
            "variables": [{ "key": "pin", "value": SECRET, "secret": true }] })
        .to_string(),
    ] {
        Arrived::of(&[&shop, &file]).keeps(SECRET);
    }
}

/// Somebody pastes one where people read: a name of anything, or what is said of it.
#[test]
fn a_secret_in_a_name_is_shown_nowhere() {
    let k = "ghp_0123456789abcdefghij";
    let own = json!({ k: "c/d", "host": "http://a.example" });
    let mut auth = json!({ "authType": k, "authActive": true });
    auth[k] = json!(1);
    let one = request(json!({ "name": k, "method": "POST",
        "description": format!("Password: {SECRET}, {k}"),
        "endpoint": format!("<<host>>/<<{k}>>/<<no{k}>>/<<${k}>>/:{k}?{k}=1"),
        "params": [{ "key": k, "value": "1", "active": true, "description": k }],
        "headers": [row(k, "1", true), row(k, "2", true), row(k, "3", false)],
        "requestVariables": [row(k, "1", true), row(k, "2", false)],
        "responses": { k: { "name": k } },
        "auth": auth,
        "body": { "contentType": "multipart/form-data", "body": [
            { "key": k, "value": [{ "name": k }], "isFile": true, "active": true }] } }));
    let odd =
        request(json!({ "name": k, "method": "POST", "body": { "contentType": k, "body": 1 } }));
    let folder = collection(
        k,
        json!({ "description": format!("Password: {SECRET}"),
        "variables": variables(own.clone()), "requests": [one, odd, graphql(json!({ "name": k }))] }),
    );
    let whole = collection(
        k,
        json!({ "description": format!("token: {SECRET}"), "folders": [folder] }),
    );
    let arrived = Arrived::of(&[
        &json!([whole]).to_string(),
        &environment(k, own.clone()).to_string(),
        &global(own),
    ]);
    arrived.hides(k);
    arrived.hides(SECRET);
}

#[test]
fn who_sends_it_is_who_did() {
    let get = "GET http://a.example/";
    for (says, line, header) in [
        (json!({ "authType": "none" }), get, ""),
        (json!({ "authType": "inherit" }), get, ""),
        (
            json!({ "authType": "bearer", "token": "abc" }),
            get,
            "authorization: Bearer abc\n",
        ),
        (
            json!({ "authType": "bearer", "token": "abc", "authActive": false }),
            get,
            "",
        ),
        (
            json!({ "authType": "basic", "username": "a", "password": "b" }),
            get,
            "authorization: Basic YTpi\n",
        ),
        (
            json!({ "authType": "api-key", "key": "X-K", "value": "v", "addTo": "Headers" }),
            get,
            "x-k: v\n",
        ),
        (
            json!({ "authType": "api-key", "key": "k", "value": "v", "addTo": "QUERY_PARAMS" }),
            "GET http://a.example/?k=v",
            "",
        ),
        (
            json!({ "authType": "api-key", "key": "k", "value": "v", "addTo": "Query params" }),
            "GET http://a.example/?k=v",
            "",
        ),
    ] {
        assert_eq!(
            sends(json!({ "auth": says })),
            format!("{line}\n{header}"),
            "{says}"
        );
    }
    // One that is not here is told, and is sent with none.
    for (kind, says) in [
        (
            "oauth-2",
            json!({ "grantTypeInfo": { "token": SECRET, "clientSecret": SECRET } }),
        ),
        ("aws-signature", json!({ "secretKey": SECRET })),
        ("digest", json!({ "username": "a", "password": SECRET })),
        ("jwt", json!({ "secret": SECRET })),
    ] {
        let auth = with(json!({ "authType": kind, "authActive": true }), says);
        let arrived = small(&[request(json!({ "auth": auth }))], json!({}));
        arrived.tells("Shop/One", &What::Auth(kind.into()));
        arrived.hides(SECRET);
        assert_eq!(arrived.sends("Local", "Shop/One"), format!("{get}\n"));
    }
    // The nearest one that says something decides, and a header that says it wins over it.
    let bearer = |token: &str| json!({ "authType": "bearer", "authActive": true, "token": token });
    let sent = |of_collection: Json, own: Json| {
        small(&[request(own)], of_collection).sends("Local", "Shop/One")
    };
    let off = json!({ "authType": "bearer", "authActive": false, "token": "x" });
    let header = json!({ "headers": [row("authorization", "Bearer of-the-header", true)] });
    let all = json!({ "auth": bearer("of-all") });
    let said = |who: &str| format!("{get}\nauthorization: Bearer {who}\n");
    assert_eq!(sent(all.clone(), json!({})), said("of-all"));
    assert_eq!(
        sent(all.clone(), json!({ "auth": bearer("mine") })),
        said("mine")
    );
    assert_eq!(
        sent(all.clone(), json!({ "auth": off })),
        format!("{get}\n")
    );
    // It has a mark of its own for the one of its folder: only a request is without it then.
    let inherit = |is_on: bool| json!({ "auth": { "authType": "inherit", "authActive": is_on } });
    assert_eq!(sent(all.clone(), inherit(true)), said("of-all"));
    assert_eq!(sent(all.clone(), inherit(false)), format!("{get}\n"));
    let folder = with(
        json!({ "requests": [request(inherit(true))] }),
        inherit(false),
    );
    let folders = with(
        all.clone(),
        json!({ "folders": [collection("In", folder)] }),
    );
    assert_eq!(
        small(&[], folders).sends("Local", "Shop/In/One"),
        said("of-all")
    );
    assert_eq!(sent(all, header.clone()), said("of-the-header"));
    assert_eq!(
        sent(header, json!({ "auth": bearer("mine") })),
        said("of-the-header")
    );
}

/// In a request of GraphQL, a header of its own wins over the authentication, and that one over
/// the header of a collection. In the others, any header does.
#[test]
fn a_header_wins_over_the_authentication_where_it_did() {
    let bearer = |token: &str| json!({ "auth": { "authType": "bearer", "authActive": true, "token": token } });
    let key = |value: &str| {
        json!({ "auth": { "authType": "api-key", "authActive": true, "key": "X-Api-Key",
            "value": value, "addTo": "HEADERS" } })
    };
    let by = |name: &str, value: &str| json!({ "headers": [row(name, value, true)] });
    let both = |a: Json, b: Json| with(a, b);
    for (name, auth, prefix) in [
        ("Authorization", &bearer as &dyn Fn(&str) -> Json, "Bearer "),
        ("X-Api-Key", &key, ""),
    ] {
        let header = |who: &str| by(name, &format!("{prefix}{who}"));
        let called = if name == "X-Api-Key" {
            "x-api-key"
        } else {
            "bearer"
        };
        for (above, own, by_rest, by_graphql) in [
            (
                both(auth("auth"), header("header")),
                json!({}),
                "header",
                "auth",
            ),
            (header("header"), auth("auth"), "header", "auth"),
            (auth("auth"), header("header"), "header", "header"),
            (
                header("above"),
                both(auth("auth"), header("own")),
                "own",
                "own",
            ),
            (
                both(auth("above"), header("up")),
                header("own"),
                "own",
                "own",
            ),
            (header("header"), json!({}), "header", "header"),
        ] {
            for (one, expected) in [
                (request(own.clone()), by_rest),
                (graphql(own.clone()), by_graphql),
            ] {
                let is_graphql = one.get("query").is_some();
                // Also when there is a folder between the two.
                let direct = small(std::slice::from_ref(&one), above.clone());
                let inside = collection("In", json!({ "requests": [one] }));
                let deep = small(&[], with(above.clone(), json!({ "folders": [inside] })));
                for (arrived, place) in [(&direct, "Shop/One"), (&deep, "Shop/In/One")] {
                    let sent = arrived.sends("Local", place);
                    let of_name: Vec<&str> = sent
                        .lines()
                        .filter_map(|line| line.strip_prefix(&name.to_lowercase()))
                        .collect();
                    let expected = format!(": {prefix}{expected}");
                    assert_eq!(of_name, [expected], "{is_graphql} {above} {own}\n{sent}");
                }
            }
        }
        // What stays is what is told that stays: a collection says what its other requests send.
        let whole = both(auth("auth"), header("header"));
        let arrived = small(&[graphql(json!({}))], whole.clone());
        arrived.tells("Shop", &What::SecondCredential(called.into()));
        let arrived = small(&[graphql(whole)], json!({}));
        arrived.tells("Shop/One", &What::SecondCredential(called.into()));
        // It is as much of a secret as the one that it is in the place of.
        let arrived = small(&[request(header(SECRET))], auth("auth"));
        arrived.keeps(SECRET);
    }
    // With the one of its folder off, there is none that wins.
    let off = json!({ "auth": { "authType": "inherit", "authActive": false } });
    let above = both(bearer("auth"), by("Authorization", "Bearer header"));
    let sent = small(&[graphql(off)], above).sends("Local", "Shop/One");
    assert!(sent.contains("authorization: Bearer header\n"), "{sent}");
}

/// A collection can have requests of both kinds, in any of its folders: each one is sent as its
/// own kind is.
#[test]
fn a_request_of_graphql_changes_nothing_of_the_others() {
    let bearer = |token: &str| json!({ "auth": { "authType": "bearer", "authActive": true, "token": token } });
    let key = json!({ "auth": { "authType": "api-key", "authActive": true, "key": "X-Api-Key",
        "value": "k", "addTo": "HEADERS" } });
    let by = |rows: &[Json]| json!({ "headers": rows });
    let of_all = row("Authorization", "Bearer of-all", true);
    let named = |one: Json, name: &str| with(one, json!({ "name": name }));
    // One of each, with a GraphQL before and after, in the collection and in a folder.
    let arrived = |above: &Json, own: &Json| {
        let requests = json!({ "requests": [
            named(graphql(own.clone()), "Ask"), named(request(own.clone()), "Get"),
            named(graphql(own.clone()), "Again") ] });
        let folders = json!({ "folders": [collection("In", requests.clone()),
            collection("Rest", json!({ "requests": [named(request(own.clone()), "Get")] }))] });
        small(&[], with(with(above.clone(), requests), folders))
    };
    let authorization = "authorization: Bearer ";
    let above = by(std::slice::from_ref(&of_all));
    let both = with(bearer("auth"), above.clone());
    let two = by(&[
        row("authorization", "Bearer first", true),
        row("Authorization", "Bearer last", true),
    ]);
    let off = by(&[row("Authorization", "Bearer off", false)]);
    for (above, own, by_rest, by_graphql) in [
        (above.clone(), bearer("mine"), "of-all", "mine"),
        (above.clone(), json!({}), "of-all", "of-all"),
        (both.clone(), json!({}), "of-all", "auth"),
        (both.clone(), bearer("mine"), "of-all", "mine"),
        (both, two, "last", "last"),
        (bearer("auth"), off.clone(), "auth", "auth"),
        (above.clone(), with(bearer("mine"), off), "of-all", "mine"),
    ] {
        let arrived = arrived(&above, &own);
        for (place, who) in [
            ("Shop/Ask", by_graphql),
            ("Shop/Get", by_rest),
            ("Shop/Again", by_graphql),
            ("Shop/In/Ask", by_graphql),
            ("Shop/In/Get", by_rest),
            ("Shop/In/Again", by_graphql),
            ("Shop/Rest/Get", by_rest),
        ] {
            let sent = arrived.sends("Local", place);
            let found: Vec<&str> = sent
                .lines()
                .filter_map(|line| line.strip_prefix(authorization))
                .collect();
            assert_eq!(found, [who], "{place} {above} {own}\n{sent}");
        }
    }
    let above = by(&[of_all]);
    // Only one is sent there too, so there is nothing to tell.
    let told = arrived(&above, &bearer("mine")).told();
    let of_ask = told.iter().filter(|one| one.starts_with("Shop/Ask:"));
    assert_eq!(of_ask.count(), 0, "{told:?}");
    // There a key is sent with the header of the collection, and here only one of the two is:
    // the other one is told.
    let second = What::SecondCredential("Authorization".into());
    for (above, own) in [(above.clone(), key.clone()), (with(key, above), json!({}))] {
        let arrived = arrived(&above, &own);
        for place in ["Shop/Ask", "Shop/In/Ask"] {
            let sent = arrived.sends("Local", place);
            assert!(sent.contains("x-api-key: k\n"), "{sent}");
            assert!(!sent.contains("authorization"), "{sent}");
            arrived.tells(place, &second);
        }
        for place in ["Shop/Get", "Shop/In/Get", "Shop/Rest/Get"] {
            let sent = arrived.sends("Local", place);
            assert!(sent.contains("authorization: Bearer of-all\n"), "{sent}");
        }
    }
}

/// What is in the place of a credential is a secret, whether it is sent or not: its variable is
/// in the file of the environment all the same.
#[test]
fn a_credential_that_is_not_sent_is_in_no_file() {
    let shared = "<<shared>>";
    let auth = |kind: &str, is_on: bool, says: Json| json!({ "auth": with(json!({ "authType": kind, "authActive": is_on }), says) });
    let bearer = |token: &str| auth("bearer", true, json!({ "token": token }));
    let key = |value: &str| {
        let says = json!({ "key": "X-Client", "value": value, "addTo": "HEADERS" });
        auth("api-key", true, says)
    };
    let by = |name: &str, value: &str| json!({ "headers": [row(name, value, true)] });
    let of_bearer = format!("Bearer {shared}");
    let mut all = vec![
        // The one that the other wins over.
        with(key(shared), by("X-Client", "abc")),
        with(key("abc"), by("x-client", shared)),
        with(bearer(shared), by("Authorization", "Bearer abc")),
        with(bearer("abc"), by("Authorization", &of_bearer)),
        with(key("abc"), by("Authorization", &of_bearer)),
        with(
            key("abc"),
            json!({ "headers": [row("X-Client", shared, false)] }),
        ),
        json!({ "headers": [row("Authorization", shared, true), row("Authorization", "b", true)] }),
        // Off, or not here.
        auth("bearer", false, json!({ "token": shared })),
        auth(
            "basic",
            false,
            json!({ "username": shared, "password": "" }),
        ),
        auth("none", true, json!({ "password": shared })),
        auth(
            "oauth-2",
            true,
            json!({ "grantTypeInfo": { "clientSecret": shared } }),
        ),
        auth("aws-signature", true, json!({ "secretKey": shared })),
        auth("hawk", true, json!({ "authKey": shared })),
    ];
    // What is sent when it asks for a token.
    let asked = json!([{ "id": 1, "key": "client_password", "value": shared, "active": true }]);
    let asked = json!({ "grantTypeInfo": { "tokenRequestParams": asked } });
    all.push(auth("oauth-2", true, asked));
    // As the first version says it.
    for field in ["httpPassword", "httpUser", "bearerToken"] {
        all.push(json!({ "auth": "None", field: shared }));
    }
    let arrived = |of_all: &Json, requests: &[Json]| {
        let shop = collection(
            "Shop",
            with(json!({ "requests": requests }), of_all.clone()),
        );
        let own = environment("Local", json!({ "shared": SECRET }));
        Arrived::of(&[&json!([shop]).to_string(), &own.to_string()])
    };
    let none = json!({});
    for says in &all {
        println!("{says}");
        arrived(says, &[]).keeps(SECRET);
        arrived(says, &[request(none.clone())]).keeps(SECRET);
        arrived(says, &[graphql(none.clone())]).keeps(SECRET);
        arrived(&none, &[request(says.clone())]).keeps(SECRET);
        arrived(&none, &[graphql(says.clone())]).keeps(SECRET);
    }
    // What is in no such place stays as it was.
    let endpoint = json!({ "grantTypeInfo": { "tokenEndpoint": format!("{shared}/token") } });
    for says in [
        with(key("abc"), by("X-Trace", shared)),
        auth("oauth-2", true, endpoint),
        // What the key is called.
        auth(
            "api-key",
            false,
            json!({ "key": shared, "value": "abc", "addTo": "HEADERS" }),
        ),
        auth(
            "basic",
            false,
            json!({ "username": shared, "password": "b" }),
        ),
    ] {
        let arrived = arrived(&none, &[request(says.clone())]);
        let worth = arrived.worth("Local", "shared");
        assert_eq!(worth, Some((SECRET.into(), false)), "{says}");
    }
}

#[test]
fn a_body_is_sent_as_it_was() {
    let post = |kind: &str, body: Json| {
        let sent =
            sends(json!({ "method": "POST", "body": { "contentType": kind, "body": body } }));
        sent.strip_prefix("POST http://a.example/\n")
            .unwrap()
            .to_owned()
    };
    for (kind, body, sent) in [
        (
            "application/json",
            "{\"a\": <<any>>, // one\n}",
            "content-type: application/json\n{\"a\": 1 \n}",
        ),
        (
            "application/vnd.api+json",
            "{} // one",
            "content-type: application/vnd.api+json\n{} ",
        ),
        (
            "application/xml",
            "<a/>",
            "content-type: application/xml\n<a/>",
        ),
        (
            "text/html",
            "<a>//</a>",
            "content-type: text/html\n<a>//</a>",
        ),
        (
            "application/x-www-form-urlencoded",
            "a b: c&d\n#x: y\n\"e:\": \" f \"",
            "content-type: application/x-www-form-urlencoded\na+b=c%26d&e%3A=+f+",
        ),
        ("application/json", "", ""),
    ] {
        assert_eq!(post(kind, json!(body)), sent, "{kind} {body}");
    }
    let parts = post(
        "multipart/form-data",
        json!([{ "key": "a", "value": "1", "isFile": false, "active": true },
            { "key": "b", "value": "{}", "isFile": false, "active": true, "contentType": "application/json" }]),
    );
    assert!(
        parts.contains("name=\"b\"\r\nContent-Type: application/json\r\n\r\n{}"),
        "{parts}"
    );
    // A header that says the type is the one that is sent.
    let own = sends(
        json!({ "method": "POST", "headers": [row("Content-Type", "text/csv", true)],
        "body": { "contentType": "text/plain", "body": "a,b" } }),
    );
    assert_eq!(own, "POST http://a.example/\ncontent-type: text/csv\na,b");
    // A file is not in what is exported.
    for (kind, body) in [
        ("application/octet-stream", json!({})),
        (
            "multipart/form-data",
            json!([{ "key": "f", "value": [{}, {}], "isFile": true, "active": true }]),
        ),
    ] {
        let one =
            request(json!({ "method": "POST", "body": { "contentType": kind, "body": body } }));
        let arrived = small(&[one], json!({}));
        arrived.tells("Shop/One", &What::File("choose-a-file".into()));
    }
}

/// There two braces are text, also with the name of a variable between them.
#[test]
fn two_braces_are_sent_as_they_are() {
    let one = request(
        json!({ "method": "POST", "endpoint": "http://a.example/{{name}}",
        "headers": [row("X-A", "<<hello>>", true)],
        "body": { "contentType": "text/plain", "body": "{{{name}}} <<name>> <<EOF >> {{#if a}}" } }),
    );
    let own = environment(
        "Local",
        json!({ "name": "Ana", "hello": "{{name}} <<name>>" }),
    );
    let shop = json!([collection("Shop", json!({ "requests": [one] }))]);
    let arrived = Arrived::of(&[&shop.to_string(), &own.to_string()]);
    assert_eq!(
        arrived.sends("Local", "Shop/One"),
        "POST http://a.example/%7B%7Bname%7D%7D\ncontent-type: text/plain; charset=utf-8\n\
         x-a: {{name}} Ana\n{{{name}}} Ana <<EOF >> {{#if a}}"
    );
}

#[test]
fn an_address_is_the_one_that_it_was() {
    for (endpoint, sent) in [
        ("a.example/x", "https://a.example/x"),
        (" localhost:3000/x", "http://localhost:3000/x"),
        ("127.0.0.1:80", "http://127.0.0.1/"),
        (
            "http://a.example/x?q=a%20b&c",
            "http://a.example/x?q=a%20b&c",
        ),
    ] {
        assert_eq!(
            sends(json!({ "endpoint": endpoint })),
            format!("GET {sent}\n")
        );
    }
}

/// What is encoded there is not encoded again, and goes on being sent in the way it was written.
#[test]
fn a_parameter_that_is_encoded_already_has_the_mark() {
    for (value, says, sent) in [
        ("a%2Cb", "value = \"a%2Cb\", encoded = true", "a%2Cb"),
        (
            "a%2Fb+c",
            "value = \"a%2Fb%2Bc\", encoded = true",
            "a%2Fb%2Bc",
        ),
        ("a%20b", "value = \"a b\" }", "a%20b"),
        ("a, b", "value = \"a, b\" }", "a,%20b"),
        ("100%", "value = \"100%\" }", "100%25"),
    ] {
        let params = json!([row("q", value, true)]);
        let one = request(json!({ "endpoint": "http://a.example/", "params": params }));
        let arrived = small(&[one], json!({}));
        assert_eq!(
            arrived.sends("Local", "Shop/One"),
            format!("GET http://a.example/?q={sent}\n")
        );
        let texts: String = arrived.files().into_iter().map(|(_, text)| text).collect();
        assert!(texts.contains(says), "{value}: {texts}");
    }
}

/// The first request had its address in two parts and its credentials beside them, and the first
/// collections had neither a version nor anything but what is in them.
#[test]
fn older_exports_are_read() {
    let old = |says: Json| {
        with(
            json!({ "url": "https://a.example", "path": "/x", "headers": [], "params": [],
                "name": "One", "method": "POST", "preRequestScript": "", "testScript": "",
                "contentType": "application/json", "body": "", "rawParams": "{\"a\": 1}" }),
            says,
        )
    };
    let body = "content-type: application/json\n{\"a\": 1}";
    for (says, header) in [
        (json!({ "auth": "None" }), String::new()),
        (
            json!({ "auth": "Bearer Token", "bearerToken": SECRET }),
            format!("authorization: Bearer {SECRET}\n"),
        ),
        (
            json!({ "auth": "Basic Auth", "httpUser": "a", "httpPassword": "b" }),
            "authorization: Basic YTpi\n".to_owned(),
        ),
    ] {
        let whole = json!([{ "name": "Shop", "folders": [], "requests": [old(says)] }]);
        let own = json!([{ "name": "Local", "variables": [{ "key": "any", "value": "1" }] }]);
        let arrived = Arrived::of(&[&whole.to_string(), &own.to_string()]);
        let sent = format!("POST https://a.example/x\n{header}{body}");
        assert_eq!(arrived.sends("Local", "Shop/One"), sent);
        arrived.hides(SECRET);
    }
    // Every version of a request between that one and the last says the same in the same place.
    for version in 1..=17 {
        let one =
            request(json!({ "v": version.to_string(), "headers": [row("X-A", "<<a>>", true)] }));
        let whole =
            json!({ "v": version.min(12), "name": "Shop", "folders": [], "requests": [one] });
        let own = json!({ "v": 1, "id": "x", "name": "Local",
            "variables": [{ "key": "a", "value": "1", "secret": false }] });
        let arrived = Arrived::of(&[&whole.to_string(), &own.to_string()]);
        let sent = arrived.sends("Local", "Shop/One");
        assert_eq!(sent, "GET http://a.example/\nx-a: 1\n", "{version}");
    }
}

/// What is worth nothing leaves its place to another, and a secret never does.
#[test]
fn a_variable_with_nothing_in_it_is_the_one_of_another_place() {
    let twice = json!({ "v": 2, "id": "x", "name": "Local", "variables": [
        { "key": "a", "initialValue": "", "currentValue": "", "secret": false },
        { "key": "a", "initialValue": "first", "currentValue": "", "secret": false },
        { "key": "a", "initialValue": "second", "currentValue": "", "secret": false },
        { "key": "b", "initialValue": "of-local", "currentValue": "now", "secret": false },
        { "key": "c", "initialValue": "", "currentValue": "", "secret": false },
        secret("pin")] });
    let shop = collection(
        "Shop",
        json!({
        "variables": variables(json!({ "a": "", "d": "" })),
        "requests": [request(json!({ "endpoint": "http://a.example/<<a>>/<<b>>/<<c>>/x" }))] }),
    );
    let arrived = Arrived::of(&[
        &shop.to_string(),
        &twice.to_string(),
        &global(json!({ "c": "of-all", "pin": "1234" })),
    ]);
    assert_eq!(
        arrived.sends("Local", "Shop/One"),
        "GET http://a.example/first/now/of-all/x\n"
    );
    assert_eq!(arrived.worth("Local", "pin"), Some(("?".into(), true)));
    assert_eq!(arrived.worth("Local", "d"), Some((String::new(), false)));
}

/// It is the one of an environment then, and not the one of the collection that it is in.
#[test]
fn a_variable_with_nothing_in_a_folder_hides_the_one_above() {
    let ask = request(json!({ "endpoint": "http://a.example/<<x>>/<<y>>" }));
    let shop = json!({
        "variables": variables(json!({ "x": "above", "y": "of-<<x>>" })),
        "auth": { "authType": "bearer", "authActive": true, "token": "t-<<x>>" },
        "requests": [ask],
        "folders": [
            collection("In", json!({ "variables": variables(json!({ "x": "" })), "requests": [ask],
                "folders": [collection("Deep", json!({ "requests": [ask] }))] })),
            collection("Own", json!({ "variables": variables(json!({ "x": "own" })), "requests": [ask] })),
        ],
    });
    let arrived = small(&[], shop.clone());
    // With no environment that has it, it is worth nothing.
    assert!(!arrived.sends("Local", "Shop/In/One").contains("above"));
    let own = environment("Local", json!({ "x": "local" }));
    let other = environment("Other", json!({ "x": "other" }));
    let shop = collection("Shop", shop).to_string();
    let arrived = Arrived::of(&[&shop, &own.to_string(), &other.to_string()]);
    for (environment, at, x) in [
        ("Local", "Shop/One", "above"),
        ("Local", "Shop/In/One", "local"),
        ("Other", "Shop/In/One", "other"),
        ("Local", "Shop/In/Deep/One", "local"),
        ("Local", "Shop/Own/One", "own"),
    ] {
        assert_eq!(
            arrived.sends(environment, at),
            format!("GET http://a.example/{x}/of-{x}\nauthorization: Bearer t-{x}\n"),
            "{environment}: {at}"
        );
    }
}

#[test]
fn what_is_too_much_is_refused_or_told() {
    // Folders in folders: a JSON has fewer than would be too many for a stack.
    let mut deep = collection(
        "f",
        json!({ "requests": [request(json!({ "name": "Lost" }))] }),
    );
    for _ in 0..40 {
        deep = collection("f", json!({ "folders": [deep] }));
    }
    let arrived = Arrived::of(&[&deep.to_string()]);
    arrived.tells(&vec!["f"; 33].join("/"), &What::NotRead("f".into()));
    let deeper = format!(
        "{}{}",
        "{\"v\":1,\"requests\":[],\"folders\":[".repeat(100_000),
        "]}".repeat(100_000)
    );
    let read = Arrived::try_of(&[&deeper]).err();
    assert!(matches!(read, Some(NotPostman::NotJson { .. })), "{read:?}");
    // A small file that asks for more than there is room for.
    let own: serde_json::Map<String, Json> = (0..3_000)
        .map(|n| (format!("v{n}"), json!("x".repeat(100))))
        .collect();
    let many: Vec<Json> = (0..2_000)
        .map(|n| environment(&format!("e{n}"), json!({})))
        .collect();
    let shop = collection("Shop", json!({ "variables": variables(Json::Object(own)) }));
    let started = std::time::Instant::now();
    let read = Arrived::try_of(&[&shop.to_string(), &Json::Array(many).to_string()]).err();
    assert!(started.elapsed().as_secs() < 60);
    assert_eq!(read, Some(NotPostman::TooLarge));
}

#[test]
fn what_is_none_of_its_files_is_said() {
    let try_one = |text: &Json| Arrived::try_of(&[&text.to_string()]).err();
    for text in [
        json!([]),
        json!([1]),
        json!({ "name": "x", "variables": [{ "name": "a" }] }),
        json!({ "name": "x", "variables": [] }),
        json!({ "folders": [] }),
    ] {
        assert_eq!(try_one(&text), Some(NotPostman::Neither), "{text}");
    }
    // Thunder Client's have the two lists too: it is not read yet, and is never read by halves.
    let thunder = json!({ "_id": "r", "colId": "c", "containerId": "", "name": "One", "sortNum": 1,
        "url": "http://a.example", "method": "GET", "headers": [{ "name": "a", "value": "1" }],
        "auth": { "type": "bearer", "bearer": SECRET } });
    for text in [
        json!({ "clientName": "Thunder Client", "collectionName": "Shop", "collectionId": "c",
            "dateExported": "2026-12-01T10:00:00.000Z", "version": "1.2", "folders": [],
            "requests": [thunder], "ref": "x" }),
        json!({ "_id": "c", "colName": "Shop", "created": "2026-12-01T10:00:00.000Z", "sortNum": 1,
            "folders": [], "requests": [thunder] }),
        json!([{ "_id": "c", "colName": "Shop", "folders": [], "requests": [thunder] }]),
        json!({ "clientName": "Thunder Client", "environmentName": "Local", "version": "1.2",
            "variables": [{ "name": "a", "value": "1" }] }),
    ] {
        assert_eq!(try_one(&text), Some(NotPostman::Neither), "{text}");
    }
    // The first of Postman's has the two lists too.
    let old = json!({ "id": "1", "name": "Old", "order": [], "folders": [], "requests": [] });
    assert_eq!(try_one(&old), Some(NotPostman::OldFormat));
    // What is there but is not what it should be stops nothing.
    let odd = json!([
        { "v": 5, "name": 7, "folders": [1], "headers": "yes", "auth": 3, "variables": [1, {}],
            "requests": [2, { "name": "Odd", "method": ["GET"], "endpoint": { "a": 1 }, "params": "x",
                "headers": [1, { "key": "a" }], "body": "text", "auth": { "authType": 1 },
                "responses": [], "requestVariables": {} }] },
        8,
    ]);
    let arrived = Arrived::of(&[&odd.to_string()]);
    let names: Vec<String> = arrived
        .import
        .collections()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["7", "unnamed"]);
}

#[test]
fn it_arrives_with_the_files_of_other_programs() {
    let one = request(json!({ "endpoint": "<<host>>/h" }));
    let shop = json!([collection("H", json!({ "requests": [one] }))]).to_string();
    let own = environment("Local", json!({ "host": "http://h.example" })).to_string();
    let yaak = json!({ "yaakVersion": "2026.9.1", "yaakSchema": 4, "resources": {
        "workspaces": [{ "id": "w", "name": "Y" }],
        "environments": [{ "id": "e", "workspaceId": "w", "name": "Local", "parentModel": "environment",
            "variables": [{ "name": "host", "value": "http://y.example" }] }],
        "httpRequests": [{ "id": "r", "workspaceId": "w", "name": "One", "method": "GET", "url": "${[ host ]}/y" }] } })
    .to_string();
    let postman = json!({ "info": { "name": "P" }, "item": [
        { "name": "One", "request": { "method": "GET", "url": "http://p.example/p" } }] })
    .to_string();
    let arrived = Arrived::of(&[&own, &yaak, &postman, &shop]);
    assert_eq!(arrived.environments(), ["Local (Y)", "Local (H)"]);
    assert_eq!(
        arrived.sends("Local (Y)", "Y/One"),
        "GET http://y.example/y\n"
    );
    assert_eq!(
        arrived.sends("Local (H)", "H/One"),
        "GET http://h.example/h\n"
    );
}

/// A server, who sends and what a variable is worth are never made up (ADR-008).
#[test]
fn what_is_made_up_there_is_made_up_here() {
    let with = |endpoint: &str, value: &str| {
        let row = json!({ "key": "X-Of", "value": value, "active": true, "description": "" });
        sends(json!({ "endpoint": endpoint, "headers": [row] }))
    };
    let told = with(
        "http://a.example/<<$guid>>?at=<<$timestamp>>",
        "<<$isoTimestamp>>",
    );
    let is_made_up = regex::Regex::new(
        r"^GET http://a\.example/[0-9a-f-]{36}\?at=\d{10}\nx-of: \d{4}-[0-9T:.-]+Z\n$",
    );
    assert!(is_made_up.unwrap().is_match(&told), "{told}");
    for (endpoint, value, to) in [
        ("http://<<$guid>>.example", "", "guid"),
        ("http://a.example", "<<$nobody>>", "nobody"),
        ("http://a.example", "<<$guid.a>>", "guid_a"),
    ] {
        let told = with(endpoint, value);
        assert_eq!(told, format!("the variable `dynamic.{to}` has no value"));
    }
}

#[test]
fn a_collection_keeps_its_order() {
    let one = |name: &str| request(json!({ "name": name }));
    let inside = collection("Z", json!({ "requests": [one("Y"), one("X")] }));
    let folders = [inside, collection("A", json!({}))];
    let arrived = small(
        &[one("Q"), one("B"), one("P")],
        json!({ "folders": folders }),
    );
    // As they are shown there: the folders, and then the requests.
    let in_order = |at: &str, names: &[&str]| {
        let all = names.iter().zip((1..).map(|n: i64| n * 100));
        let all: Vec<_> = all.map(|(name, n)| ((*name).to_owned(), Some(n))).collect();
        assert_eq!(arrived.in_order(at), all);
    };
    in_order("Shop", &["Z/", "A/", "Q", "B", "P"]);
    in_order("Shop/Z", &["Y", "X"]);
}
