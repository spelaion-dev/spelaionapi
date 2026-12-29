use std::collections::BTreeSet;

use serde_json::{Value as Json, json};

use super::*;

/// <https://spec.openapis.org/oas/3.0/schema/2021-09-28>
const SCHEMA: &str = include_str!("../../../tests/fixtures/schemas/openapi-3.0.json");

/// The document of `export`, once it is a good one: by its schema, and by what the text of the
/// format says and a schema cannot.
fn checked(export: &Export) -> Json {
    let [name] = &export.files()[..] else {
        panic!("{:?}", export.files());
    };
    let document: Json = serde_json::from_str(&text_of(export, name)).unwrap();
    let schema: Json = serde_json::from_str(SCHEMA).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let wrong: Vec<String> = validator
        .iter_errors(&document)
        .map(|error| format!("{}: {error}", error.instance_path()))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}\n{document:#}");

    let mut ids = BTreeSet::new();
    let mut shapes = BTreeSet::new();
    let tags: BTreeSet<_> = document["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|tag| tag["name"].as_str().unwrap())
        .collect();
    for (path, operations) in document["paths"].as_object().unwrap() {
        let mut names = BTreeSet::new();
        let mut shape = String::new();
        for (at, piece) in path.split('{').enumerate() {
            let (name, rest) = piece.split_once('}').unwrap_or(("", piece));
            assert!(at == 0 || !name.is_empty(), "{path}");
            if at > 0 {
                names.insert(name);
                shape.push_str("{}");
            }
            shape.push_str(rest);
        }
        assert!(shapes.insert(shape), "{path}: twice");
        for (method, operation) in operations.as_object().unwrap() {
            let id = operation["operationId"].as_str().unwrap();
            assert!(ids.insert(id), "{id}: twice");
            let mut own = BTreeSet::new();
            let mut all = BTreeSet::new();
            for one in operation["parameters"].as_array().into_iter().flatten() {
                let (name, at) = (one["name"].as_str().unwrap(), one["in"].as_str().unwrap());
                assert!(all.insert((at, name.to_lowercase())), "{path}: {name}");
                if at == "path" {
                    own.insert(name);
                }
            }
            assert_eq!(own, names, "{method} {path}");
            for tag in operation["tags"].as_array().into_iter().flatten() {
                assert!(tags.contains(tag.as_str().unwrap()), "{tag}");
            }
            for one in operation["security"].as_array().into_iter().flatten() {
                for name in one.as_object().unwrap().keys() {
                    let scheme = &document["components"]["securitySchemes"][name];
                    assert!(scheme.is_object(), "{name}");
                }
            }
        }
    }
    document
}

#[test]
fn an_exported_openapi_is_one() {
    let person = Person::new(SHOP);
    let export = person.export(&["live"], Format::OpenApi);
    assert_eq!(export.files(), ["shop.openapi.json"]);
    let document = checked(&export);
    assert_eq!(document["info"]["title"], "Shop");
    assert_eq!(
        document["servers"],
        json!([{ "url": "https://api.shop.example", "description": "Live" }])
    );
    assert_eq!(
        document["tags"],
        json!([{ "name": "Orders", "description": "Of the customers" }])
    );
    let paths = &document["paths"];
    assert_eq!(
        paths["/v2/customers/{customer}/orders/{kind}"]["get"]["security"],
        json!([{ "header-x-api-key": [] }])
    );
    let create = &paths["/v2/orders"]["post"];
    assert_eq!(create["summary"], "Create an order");
    assert_eq!(create["security"], json!([{ "basic": [] }]));
    let media = &create["requestBody"]["content"]["application/json"];
    assert_eq!(
        media["example"]["a"],
        json!(["{{customer}}", { "b": null }])
    );
    // As it was written, in its order.
    let text = text_of(&export, "shop.openapi.json");
    assert!(text.contains("\"z\": 1.10,\n  \"a\""), "{text}");
    // It goes to another server, with no folder's credential.
    let login = &paths["/token"]["post"];
    assert_eq!(
        login["servers"],
        json!([{ "url": "https://login.shop.example" }])
    );
    assert_eq!(login["security"], json!([{ "query-key": [] }]));
    let form = &login["requestBody"]["content"]["application/x-www-form-urlencoded"];
    assert_eq!(form["schema"]["properties"]["user"]["example"], "a&b=c d");
    let upload = &paths["/"]["put"]["requestBody"]["content"]["multipart/form-data"];
    assert_eq!(upload["schema"]["properties"]["photo"]["format"], "binary");
    assert_eq!(upload["encoding"]["photo"]["contentType"], "image/png");

    let own = told(&export);
    for (place, what) in [
        ("Shop / Orders / Search", What::Off("from".into())),
        ("Shop / Orders / Search", What::Off("X-Trace".into())),
        ("Shop / Orders / Search", What::Header("Accept".into())),
        ("Shop / Orders / Search with a body", What::Body),
        ("Shop / Orders", What::Redirects),
        ("Shop / Orders / Create an order", What::Redirects),
        ("Shop / A template", What::Method("PURGE".into())),
        ("Shop / Log in", What::Off("old".into())),
        ("Shop / Upload", What::File("photo.png".into())),
        ("Shop / Upload", What::Off("none".into())),
    ] {
        assert!(
            own.contains(&(place.into(), what.clone())),
            "{what:?}: {own:#?}"
        );
    }
    assert_eq!(own.len(), 10, "{own:#?}");
}

#[test]
fn two_requests_with_one_path_are_one_there() {
    let get = |url: &str, more: &str| {
        format!("method = \"GET\"\nurl = \"https://a.example{url}\"\n{more}")
    };
    let person = Person::new(&[
        ("apis/api/a.toml", &get("/x/{id}", "[path]\nid = \"1\"")),
        (
            "apis/api/b.toml",
            &get("/x/{other}", "[path]\nother = \"2\""),
        ),
        (
            "apis/api/c.toml",
            &get("/x/{{id}}", "").replace("GET", "DELETE"),
        ),
        (
            "apis/api/d.toml",
            &get("/x/{id}/{{id}}/{id}.txt", "[path]\nid = \"1\""),
        ),
        (
            "apis/api/e.toml",
            &get(
                "/list",
                "query = [{ name = \"a\", value = \"1\" }, { name = \"a\", value = \"2\" }]\nheaders = [{ name = \"Authorization\", value = \"Bearer {{t}}\" }]",
            ),
        ),
    ]);
    let export = person.export(&[], Format::OpenApi);
    let document = checked(&export);
    assert_eq!(told(&export), [("api / b".into(), What::SameOperation)]);
    let paths = document["paths"].as_object().unwrap();
    let names: Vec<&String> = paths.keys().collect();
    assert_eq!(names, ["/list", "/x/{id}", "/x/{id}/{id_}/{id}.txt"]);
    let list = &document["paths"]["/list"]["get"];
    assert_eq!(list["parameters"][0]["example"], json!(["1", "2"]));
    assert_eq!(list["security"], json!([{ "bearer": [] }]));
    assert_eq!(document["servers"], json!([{ "url": "https://a.example" }]));
}

#[test]
fn a_server_that_is_not_known_is_told() {
    let person = Person::new(&[
        ("apis/api/a.toml", "method = \"GET\"\nurl = \"{{base}}\""),
        (
            "environments/live.toml",
            "[variables]\nbase = { secret = \"prompt\" }",
        ),
    ]);
    for chosen in [&[][..], &["live"]] {
        let export = person.export(chosen, Format::OpenApi);
        let document = checked(&export);
        assert_eq!(document.get("servers"), None);
        assert!(whats(&export).contains(&&What::NoServer("base".into())));
    }
}

#[test]
fn one_with_secrets_is_a_good_one_too() {
    let export = super::secrets::person().export(&["live", "test"], Format::OpenApi);
    checked(&export);
}
