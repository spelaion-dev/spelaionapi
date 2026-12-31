//! What a document says in few letters and in many places: it is counted in each of them.

use super::super::documents::Documents;
use super::super::looks::Looks;
use super::*;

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
    let long = "a".repeat(LONG);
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
            12 * LONG,
        ),
        (
            "a JSON beside many schemas",
            parameter(&format!(
                r#""in": "query", "name": "a", "example": "{{}}", "schema": {{ "anyOf": [{}] }}"#,
                many(100, |_| "{}".to_owned())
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
    let long = "a".repeat(LONG);
    for (what, item) in [
        (
            "tags",
            format!(
                r#"{{ "get": {{ "tags": [{}] }} }}"#,
                many(51, |n| format!(r#""t{n}""#))
            ),
        ),
        (
            "methods",
            format!(
                r#"{{ "additionalOperations": {{ {} }} }}"#,
                many(50, |n| format!(r#""M{n}{}": {{}}"#, "M".repeat(130)))
            ),
        ),
    ] {
        let text = format!(r#"{{ "openapi": "3.2.0", "paths": {{ "/{long}": {item} }} }}"#);
        let looks = looks_of(&text);
        assert!(looks >= 50 * LONG, "{what}: {looks}");
    }
}

/// Each request has a copy of these: with the largest document, more than fits in a computer.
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
