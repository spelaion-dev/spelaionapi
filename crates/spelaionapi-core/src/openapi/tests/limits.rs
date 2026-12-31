//! What a document says in many places is counted in each of them.

use super::super::documents::Documents;
use super::super::looks::Looks;
use super::super::security::Who;
use super::*;
use crate::collections::{ApiKeyPlace, Row};

/// The letters of a text that is long for what it is.
const LONG: usize = 20_000;

/// A document whose `paths` are all the item `item`, with `more` in its components.
fn again(paths: usize, item: &str, more: &str) -> String {
    let path = |n| format!(r##""/a{n}": {{ "$ref": "#/components/pathItems/a" }}"##);
    let paths: Vec<String> = (0..paths).map(path).collect();
    format!(
        r#"{{ "openapi": "3.2.0", "paths": {{ {} }}, "components": {{ "pathItems": {{ "a": {item} }}, {more} }} }}"#,
        paths.join(",")
    )
}

fn many(n: usize, one: impl Fn(usize) -> String) -> String {
    (0..n).map(one).collect::<Vec<_>>().join(",")
}

fn body(media: &str, says: &str) -> String {
    format!(r#"{{ "post": {{ "requestBody": {{ "content": {{ "{media}": {{ {says} }} }} }} }} }}"#)
}

fn parameter(says: &str) -> String {
    format!(r#"{{ "get": {{ "parameters": [{{ {says} }}] }} }}"#)
}

/// The schema of a body with `n` fields, all of them the schema `S`.
fn fields_of_s(n: usize) -> String {
    let field = |n| format!(r##""p{n}": {{ "$ref": "#/components/schemas/S" }}"##);
    format!(r#""schema": {{ "properties": {{ {} }} }}"#, many(n, field))
}

/// How many times the document `text` is looked at.
fn looks_of(text: &str) -> usize {
    let documents = Documents::new(parsed(text).unwrap(), None, &[]);
    import_of(&documents, &Choices::default()).unwrap();
    documents.looks.taken()
}

#[test]
fn what_is_said_again_is_counted_each_time() {
    // What can be next to a secret, which takes the most.
    let long = ":a".repeat(LONG / 2);
    let form = "application/x-www-form-urlencoded";
    let none = r#""schemas": {}"#;
    let chain = many(28, |n| {
        let next = n + 1;
        format!(r##""S{n}": {{ "$ref": "#/components/schemas/S{next}" }}"##)
    });
    for (what, item, more, least) in [
        (
            "a reference that leads nowhere",
            parameter(&format!(r##""$ref": "#/{long}""##)),
            none.to_owned(),
            LONG / 2,
        ),
        (
            "a parameter of another place",
            parameter(&format!(r#""in": "cookie", "name": "{long}""#)),
            none.to_owned(),
            LONG,
        ),
        (
            "a parameter that is not in the path",
            parameter(&format!(r#""in": "path", "name": "{long}""#)),
            none.to_owned(),
            LONG,
        ),
        (
            "the name of a whole query",
            parameter(&format!(r#""in": "querystring", "name": "{long}""#)),
            none.to_owned(),
            LONG,
        ),
        (
            "the type of a whole query",
            parameter(&format!(
                r#""in": "querystring", "name": "a", "content": {{ "{long}": {{}} }}"#
            )),
            none.to_owned(),
            LONG,
        ),
        (
            "where the example of a parameter is",
            parameter(&format!(
                r#""in": "query", "name": "a", "examples": {{ "a": {{ "externalValue": "{long}" }} }}"#
            )),
            none.to_owned(),
            LONG,
        ),
        (
            "where the example of a body is",
            body(
                form,
                &format!(r#""examples": {{ "a": {{ "externalValue": "{long}" }} }}"#),
            ),
            none.to_owned(),
            LONG,
        ),
        (
            "another type of a body",
            body(form, &format!(r#""x": 1 }}, "{long}": {{ "x": 1"#)),
            none.to_owned(),
            LONG,
        ),
        (
            "what says which shape it is",
            body("application/json", &fields_of_s(10)),
            format!(
                r##""schemas": {{ "C": {{ "properties": {{ "x": {{ "type": "string" }} }} }}, "S": {{ "oneOf": [{{ "$ref": "#/components/schemas/C" }}], "discriminator": {{ "propertyName": "k", "mapping": {{ {} }} }} }} }}"##,
                many(2_000, |n| format!(r##""m{n}": "#/m""##))
            ),
            10 * 2_000,
        ),
        (
            "a chain of references to what is not sent",
            body("application/json", &fields_of_s(100)),
            format!(
                r##""schemas": {{ "S": {{ "$ref": "#/components/schemas/S0" }}, {chain}, "S28": {{ "readOnly": true }} }}"##
            ),
            100 * 28 * 16,
        ),
        (
            "what is said of an operation",
            format!(r#"{{ "get": {{ "description": "{long}" }} }}"#),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "the name of a row",
            parameter(&format!(r#""in": "query", "name": "{long}""#)),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "the value of a row",
            parameter(&format!(
                r#""in": "query", "name": "a", "example": "{long}""#
            )),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "a text",
            body("text/plain", &format!(r#""example": "{long}""#)),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "a JSON",
            body("application/json", &format!(r#""example": ["{long}"]"#)),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "a server",
            format!(r#"{{ "get": {{ "servers": [{{ "url": "https://a/{long}" }}] }} }}"#),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "the variable of a server",
            format!(
                r#"{{ "get": {{ "servers": [{{ "url": "https://a/{{b}}", "variables": {{ "b": {{ "default": "{long}" }} }} }}] }} }}"#
            ),
            none.to_owned(),
            8 * LONG,
        ),
        (
            "a text that can be what a schema says",
            parameter(&format!(
                r#""in": "query", "name": "a", "example": "{long}", "schema": {{ "anyOf": [{{ "items": {{}} }}, {{ "items": {{}} }}] }}"#
            )),
            none.to_owned(),
            3 * 8 * LONG,
        ),
        (
            "a JSON that can be what a schema says",
            parameter(&format!(
                r#""in": "query", "name": "a", "example": "[\"{long}\"]", "schema": {{ "anyOf": [{{ "items": {{}} }}, {{ "items": {{}} }}] }}"#
            )),
            none.to_owned(),
            3 * 8 * LONG,
        ),
        (
            "where each shape is",
            body("application/json", &fields_of_s(10)),
            format!(
                r##""schemas": {{ "C": {{ "properties": {{ "x": {{ "type": "string" }} }} }}, "S": {{ "oneOf": [{{ "$ref": "#/components/schemas/C" }}], "discriminator": {{ "propertyName": "k", "mapping": {{ {} }} }} }} }}"##,
                many(20, |n| format!(r##""m{n}": "{long}""##))
            ),
            10 * 20 * LONG / 16,
        ),
        (
            "a JSON beside many schemas",
            parameter(&format!(
                r#""in": "query", "name": "a", "example": "{{}}", "schema": {{ "anyOf": [{}] }}"#,
                many(100, |_| r#"{ "items": {} }"#.to_owned())
            )),
            none.to_owned(),
            100 * 300,
        ),
    ] {
        let looks = |paths| looks_of(&again(paths, &item, &more));
        let each = (looks(6) - looks(1)) / 5;
        assert!(each >= least, "{what}: {each}");
    }
}

/// The path is told with each thing that is told of its operations.
#[test]
fn what_is_told_is_counted_each_time() {
    let looks = |path: &str, item: &str| {
        looks_of(&format!(
            r#"{{ "openapi": "3.2.0", "paths": {{ "/{path}": {item} }} }}"#
        ))
    };
    let long = ":a".repeat(LONG / 2);
    let methods = many(50, |n| format!(r#""M{n}{}": {{}}"#, "M".repeat(130)));
    let methods = format!(r#"{{ "additionalOperations": {{ {methods} }} }}"#);
    let of_methods = looks(&long, &methods);
    assert!(of_methods >= 50 * LONG, "{of_methods}");
    // The address of the request, which has a name of its own.
    let named = r#"{ "get": { "summary": "a" } }"#;
    assert!(looks(&long, named) >= 8 * LONG);
    // Only how it starts is told: what is after is not looked at for that.
    let parts = "&a".repeat(LONG);
    let of_its_name = looks(&parts, r#"{ "get": {} }"#) - looks(&parts, named);
    assert!(of_its_name < LONG / 10, "{of_its_name}");
}

/// The tags of an operation that are not its folder are told, each one with the same path.
#[test]
fn what_is_the_same_for_all_is_read_once() {
    let long = ":a".repeat(LONG / 2);
    let looks = |tags| {
        looks_of(&format!(
            r#"{{ "openapi": "3.2.0", "paths": {{ "/{long}": {{ "get": {{ "tags": [{}] }} }} }} }}"#,
            many(tags, |n| format!(r#""t{n}""#))
        ))
    };
    let more = looks(52) - looks(2);
    assert!(more < LONG, "{more}");
}

/// Each request has a copy of these.
#[test]
fn what_each_request_keeps_is_counted() {
    let long = "a".repeat(1_000_000);
    let form = "application/x-www-form-urlencoded";
    let key = |more: &str| {
        format!(
            r#""securitySchemes": {{ "k": {{ "type": "apiKey", "in": "query", "name": "{long}" }} }} }}{more}, "x": {{"#
        )
    };
    for (what, item, more) in [
        (
            "the type of a part",
            body(
                "multipart/form-data",
                &format!(
                    r#""example": {{ "a": "b" }}, "encoding": {{ "a": {{ "contentType": "a/{long}" }} }}"#
                ),
            ),
            r#""schemas": {}"#.to_owned(),
        ),
        (
            "the name of a key",
            r#"{ "get": { "security": [{ "k": [] }] } }"#.to_owned(),
            key(r#", "security": []"#),
        ),
        (
            "the name of the key of all of them",
            r#"{ "get": {} }"#.to_owned(),
            key(r#", "security": [{ "k": [] }]"#),
        ),
        (
            "the name of a field that is required",
            parameter(&format!(
                r#""in": "querystring", "name": "a", "content": {{ "{form}": {{ "schema": {{ "required": ["{long}"] }} }} }}"#
            )),
            r#""schemas": {}"#.to_owned(),
        ),
    ] {
        let read = |paths| {
            let says = parsed(&again(paths, &item, &more)).unwrap();
            read(says, None, &Choices::default()).map(|_| ())
        };
        assert_eq!(read(1), Ok(()), "{what}");
        assert_eq!(read(70), Err(NotPostman::SaysTooMuch), "{what}");
    }
}

/// The same key in many ways of which none can be sent whole: it is looked for once in each,
/// and that is before any request has it.
#[test]
fn what_is_looked_for_is_counted_each_time() {
    let long = "a".repeat(1_000_000);
    let same = |n| format!(r##""k{n}": {{ "$ref": "#/components/securitySchemes/k" }}"##);
    let text = format!(
        r#"{{ "openapi": "3.2.0", "components": {{ "securitySchemes": {{ "k": {{ "type": "apiKey", "in": "query", "name": "{long}" }}, {} }} }} }}"#,
        many(70, same)
    );
    let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
    let choices = Choices::default();
    let is_read = |ways: usize, key: &dyn Fn(usize) -> String| {
        let way = |n| vec![key(n), format!("none{n}")];
        let ways: Vec<_> = (0..ways).map(way).collect();
        Reader::new(&documents, &choices).who(&ways, &[]).is_ok()
    };
    // The same name each time, and another one each time for the same key.
    let keys: [&dyn Fn(usize) -> String; 2] = [&|_| "k".to_owned(), &|n| format!("k{n}")];
    for key in keys {
        assert!(is_read(1, key));
        assert!(!is_read(70, key));
    }
    assert!(!documents.looks.is_over());
}

/// An XML has a name for each field, and a thousand of them can have the same one.
#[test]
fn what_is_written_is_counted_before() {
    let long = "a".repeat(LONG);
    let xml = format!(r#""xml": {{ "prefix": "{long}", "name": "{long}" }}"#);
    for says in [
        format!(r#""type": "string", {xml}"#),
        format!(r#""type": "array", "items": {{ "type": "string", {xml} }}"#),
    ] {
        let more = format!(r#""schemas": {{ "S": {{ {says} }} }}"#);
        let import = import(&again(
            1,
            &body("application/xml", &fields_of_s(1_000)),
            &more,
        ));
        let all = all_in(&import.collections[0]);
        assert!(text_of(&all[0].2).len() < 1_000_000);
        assert!(whats(&import).contains(&&What::BodyCut));
    }
    // A password has all its names from before.
    let more = format!(r#""schemas": {{ "S": {{ "format": "password", {xml} }} }}"#);
    let item = body("application/json", &fields_of_s(200));
    let looks = looks_of(&again(1, &item, &more));
    assert!(looks >= 200 * 3 * LONG * 16, "{looks}");
}

/// Each one of a list has the name of the list: it is counted before the first one is written.
/// Then the variable of its secret is not there yet.
#[test]
fn what_is_written_again_is_counted_before() {
    let name = format!("token{}", "a".repeat(100_000));
    let many_of = |n: usize| vec!["1"; n].join(",");
    let form = "application/x-www-form-urlencoded";
    let list = |n: usize| format!(r#""example": {{ "{name}": [{}] }}"#, many_of(n));
    let deep = |n: usize| many(n, |n| format!(r#""f{n}": 1"#));
    let row = |more: &str| parameter(&format!(r#""in": "query", "name": "{name}", {more}"#));
    let all: [(&str, &dyn Fn(usize) -> String); 6] = [
        ("a parameter", &|n| {
            row(&format!(r#""example": [{}]"#, many_of(n)))
        }),
        ("the fields of a parameter", &|n| {
            row(&format!(
                r#""style": "deepObject", "example": {{ {} }}"#,
                deep(n)
            ))
        }),
        ("a form", &|n| body(form, &list(n))),
        ("some parts", &|n| body("multipart/form-data", &list(n))),
        ("an XML", &|n| body("application/xml", &list(n))),
        ("the first element of an XML", &|n| {
            let xml = format!(r#""schema": {{ "xml": {{ "name": "{name}" }} }}"#);
            let list = format!(r#""example": [{}], {xml}"#, many_of(n));
            body("application/xml", &list)
        }),
    ];
    let choices = Choices::default();
    for (what, item) in all {
        for (n, is_read) in [(20, true), (1_000, false)] {
            let documents = Documents::new(parsed(&item(n)).unwrap(), None, &[]);
            let mut reader = Reader::new(&documents, &choices);
            let mut request = Request::new("GET", "http://a");
            let first = documents.first();
            let says = first.get("get").or_else(|| first.get("post")).unwrap();
            let path = super::super::parameters::Path::read("/a");
            let read = reader
                .parameters(&mut request, &path, [first, says], &[])
                .and_then(|()| reader.body(&mut request, says, &[]));
            assert_eq!(read.is_ok(), is_read, "{what}");
            assert_eq!(reader.asked().is_empty(), !is_read, "{what}");
        }
    }
}

/// And whether it is the name of a secret is looked at once.
#[test]
fn what_was_looked_at_is_not_looked_at_again() {
    let name = "a".repeat(300_000);
    let texts = vec![r#""x""#; 6_000].join(",");
    let numbers = vec!["1"; 6_000].join(",");
    let password = r#""schema": { "properties": { "p": { "format": "password" } } }"#;
    for (what, item) in [
        (
            "a header",
            parameter(&format!(
                r#""in": "header", "name": "{name}", "example": [{texts}]"#
            )),
        ),
        (
            "a JSON",
            body(
                "application/json",
                &format!(r#""example": {{ "{name}": [{texts}] }}"#),
            ),
        ),
        (
            "a JSON with passwords",
            body(
                "application/json",
                &format!(r#""example": {{ "{name}": [{numbers}] }}, {password}"#),
            ),
        ),
    ] {
        let says = parsed(&again(1, &item, r#""schemas": {}"#)).unwrap();
        let started = std::time::Instant::now();
        assert!(read(says, None, &Choices::default()).is_ok(), "{what}");
        let took = started.elapsed();
        assert!(took.as_secs() < 5, "{what}: {took:?}");
    }
}

/// Thousands of keys beside thousands of rows.
#[test]
fn what_is_sent_already_is_known_soon() {
    let documents = Documents::new(parsed("{}").unwrap(), None, &[]);
    let choices = Choices::default();
    let more = (0..5_000).map(|n| (ApiKeyPlace::Header, Row::new(format!("Key{n}"), "x")));
    let who = Who {
        auth: Auth::None,
        more: more.collect(),
    };
    let mut request = Request::new("GET", "http://a");
    request.headers = (0..60_000)
        .map(|n| Row::new(format!("row{n}"), "x"))
        .collect();
    request.headers.push(Row::new("kEY7", "x"));
    request.query = vec![Row::new("Key7", "x")];
    let started = std::time::Instant::now();
    let mut reader = Reader::new(&documents, &choices);
    reader.one_credential(&mut request, &who, &[]).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 5, "{took:?}");
    // The one of the keys, and not the other one that is called as it.
    assert_eq!(request.headers.len(), 60_000 + 5_000);
    assert!(request.headers.iter().all(|row| row.name != "kEY7"));
    assert_eq!(request.query.len(), 1);
}

/// An element with a name of its own whose content takes all the room: what there is room for
/// arrives, in it.
#[test]
fn an_xml_that_is_cut_has_what_there_was_room_for() {
    let text = "x".repeat(200);
    let lines = |xml: bool| {
        many(2_000, |n| {
            let name = format!(r#", "xml": {{ "name": "TheNumber{n}OfThem", "prefix": "ord" }}"#);
            let name = if xml { name.as_str() } else { "" };
            format!(r#""p{n}": {{ "type": "string", "example": "{text}"{name} }}"#)
        })
    };
    let written = |xml: bool| {
        let schema = format!(
            r#""schema": {{ "properties": {{ "Body": {{ "xml": {{ "name": "Body", "prefix": "soap" }}, "properties": {{ {} }} }} }} }}"#,
            lines(xml)
        );
        let import = import(&again(
            1,
            &body("application/xml", &schema),
            r#""schemas": {}"#,
        ));
        assert!(whats(&import).contains(&&What::BodyCut));
        let all = all_in(&import.collections[0]);
        let written = text_of(&all[0].2);
        assert!(written.contains("</soap:Body>"));
        written.matches(&text).count()
    };
    // A name like any other takes no room.
    let whole = written(false);
    assert!(whole > 400, "{whole}");
    assert_eq!(written(true), whole);
}

/// Wherever it ends, nothing that was read until then is given: a secret could be in it.
#[test]
fn with_fewer_looks_than_it_takes_nothing_is_read() {
    let shop = include_str!("../../../tests/fixtures/openapi/shop.yaml");
    let library = include_str!("../../../tests/fixtures/openapi/library-3.2.yaml");
    for text in [shop, library] {
        let choices = Choices::default();
        let mut documents = Documents::new(parsed(text).unwrap(), None, &[]);
        assert!(import_of(&documents, &choices).is_ok());
        let whole = documents.looks.taken();
        let last = (whole - 50..=whole).chain((1..whole).step_by(whole / 100));
        for most in last {
            documents = Documents::new(parsed(text).unwrap(), None, &[]);
            documents.looks = Looks::of(most);
            let read = import_of(&documents, &choices);
            assert_eq!(read.err(), Some(NotPostman::SaysTooMuch), "{most}");
        }
        documents = Documents::new(parsed(text).unwrap(), None, &[]);
        documents.looks = Looks::of(whole + 1);
        assert!(import_of(&documents, &choices).is_ok());
    }
}
