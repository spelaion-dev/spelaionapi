//! What OpenAPI 3.2 adds (API-168).

use super::*;
use crate::send::address_with;

const LIBRARY: &str = include_str!("../../../tests/fixtures/openapi/library-3.2.yaml");

fn api_3_2(paths: &str, more: &str) -> String {
    api(paths, more).replace("openapi: 3.1.0", "openapi: 3.2.0")
}

fn one_3_2(says: &str, more: &str) -> (Request, Import) {
    let import = import(&api_3_2(&format!("  /a: {{ post: {{ {says} }} }}"), more));
    let first = all_in(&import.collections[0]).into_iter().next();
    let Some(first) = first else {
        panic!("{:?}", import.left_out);
    };
    (first.2, import)
}

fn body(content: &str) -> (Request, Import) {
    one_3_2(&format!("requestBody: {{ content: {{ {content} }} }}"), "")
}

/// What each parameter says, however it is written.
fn said(query: &[Parameter]) -> Vec<(String, String, bool)> {
    let one = |row: &Parameter| (row.called(), row.worth().unwrap_or_default(), row.enabled);
    query.iter().map(one).collect()
}

#[test]
fn a_library_arrives_with_its_folders_in_folders_and_its_other_methods() {
    let import = import(LIBRARY);
    let all = all_in(&import.collections[0]);
    let said: Vec<String> = all
        .iter()
        .map(|(inside, name, says)| format!("{inside}: {} {name}", says.method))
        .collect();
    assert_eq!(
        said,
        [
            ": purge Forget what was asked",
            "/Books: POST Add a book",
            "/Books: QUERY Ask for books",
            "/Books: COPY Copy a book",
            "/Books: GET Search",
            "/Books/Loans: POST Lend many",
            "/Books/Loans/late: GET See the late ones",
            "/Books/Loans/late: POST Write to who is late",
        ]
    );
    let collection = &import.collections[0];
    let books = &collection.folders[0];
    let about = |folder: &NewFolder| folder.says.description.clone();
    assert_eq!(about(books).as_deref(), Some("All that can be read"));
    let loans = &books.folders[0];
    assert_eq!(about(loans).as_deref(), Some("Who has each book"));
    assert_eq!(about(&loans.folders[0]), None);

    let token = "{{reader}}".to_owned();
    assert_eq!(collection.says.auth, Some(Auth::Bearer { token }));
    let environments = import.environments.iter().map(|one| one.name.as_str());
    let environments: Vec<&str> = environments.collect();
    assert_eq!(environments, ["Library (live)", "Library (trial)"]);

    let of = |name: &str| &all.iter().find(|one| one.1 == name).unwrap().2;
    assert_eq!(
        text_of(of("Ask for books")),
        "{\n  \"about\": \"rivers\"\n}"
    );
    let search = of("Search");
    assert_eq!(
        parameters(&search.query),
        [
            ("words", "river", true),
            ("pin", "{{pin}}", true),
            ("page", "", false),
        ]
    );
    let about = search.query.iter().map(|row| row.description.as_deref());
    let about: Vec<Option<&str>> = about.collect();
    assert_eq!(
        about,
        [Some("What is looked for"), None, Some("The first one is 1")]
    );
    let many = of("Lend many");
    assert_eq!(
        text_of(many),
        "{\"book\": 0,\"card_password\": \"{{card_password}}\"}\n"
    );
    assert_eq!(
        rows(&many.headers),
        [("Content-Type", "application/jsonl", true)]
    );
}

#[test]
fn the_report_of_the_library_says_all_that_is_not_here() {
    let import = import(LIBRARY);
    let said = import.left_out.iter();
    let said = said.map(|one| format!("{}: {:?}", one.place.join("/"), one.what));
    let mut said: Vec<String> = said.collect();
    said.sort();
    assert_eq!(
        said,
        [
            "Library/Books/Ask for books: OtherTag(\"partners\")",
            "Library/Books/Loans/late/See the late ones: Part(\"querystring: application/json\")",
            "Library/Books/Loans/late/Write to who is late: File(\"choose-a-file\")",
            "Library/Books/Loans/late/Write to who is late: Part(\"itemSchema\")",
            "Library/Books/Loans/late/Write to who is late: Part(\"multipart/mixed\")",
            "Library: Part(\"additionalOperations: POST /books\")",
            "Library: Part(\"kind: audience\")",
        ]
    );
}

#[test]
fn the_library_is_written_and_reads_back_with_no_example_of_a_secret() {
    let (files, all, _dir) = written(&import(LIBRARY));
    let collection = &all.collections[0];
    assert_eq!(collection.requests.len(), 1);
    for (path, text) in &files {
        for secret in ["hunter2", "4417"] {
            assert!(!text.contains(secret), "{}: {text}", path.display());
        }
    }
}

/// The document cannot say it, and somebody can write it.
#[test]
fn a_tag_that_is_in_itself_or_too_deep_ends() {
    let folders = |tags: &str, of: &str| {
        let paths = format!("  /a: {{ get: {{ tags: [{of}], summary: It }} }}");
        let import = import(&api_3_2(&paths, &format!("tags: [{tags}]")));
        let inside = all_in(&import.collections[0]).remove(0).0;
        (inside, import)
    };
    let (inside, import) = folders(
        "{ name: a, parent: b }, { name: b, parent: c }, { name: c, parent: a }",
        "a",
    );
    assert_eq!(inside, "/c/b/a");
    assert_eq!(whats(&import), [&What::Part("parent: a".to_owned())]);
    assert_eq!(folders("{ name: a, parent: a }", "a").0, "/a");
    // One that the document does not have is a folder too.
    assert_eq!(folders("{ name: a, parent: gone }", "a").0, "/gone/a");

    let deep = |n: usize| format!("{{ name: t{n}, parent: t{} }}", n + 1);
    let many: Vec<String> = (0..30_000).map(deep).collect();
    let started = cpu_time::ThreadTime::now();
    let (inside, _) = folders(&many.join(", "), "t0");
    assert_eq!(inside, "/t30000/t29999/t29998/t29997/t29996");
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
}

/// The names of the tags are of somebody else, also the ones of the folders that are only there
/// because others are in them.
#[test]
fn folders_in_folders_are_never_out_of_the_collection() {
    let tags = "tags: [{ name: a, summary: '../../out', parent: b }, { name: b, summary: 'C:\\out', parent: c }, { name: c, summary: CON, parent: '..' }]";
    let import = import(&api_3_2("  /a: { get: { tags: [a], summary: nul } }", tags));
    // It looks that each file is inside.
    let (files, all, _dir) = written(&import);
    assert_eq!(all.collections.len(), 1);
    for (path, _) in files {
        for part in path.iter() {
            let part = part.to_string_lossy().to_lowercase();
            let own = part.split('.').next().unwrap_or_default();
            assert!(!["con", "nul"].contains(&own), "{}", path.display());
        }
    }
}

#[test]
fn a_method_that_cannot_be_sent_is_left_out() {
    let paths = "  /a: { additionalOperations: { \"A B\": {}, \"A\\r\\nX: 1\": {}, '': {}, ghp_0123456789abcdefghijABCDEFGHIJ: {}, LINK: {} } }";
    let import = import(&api_3_2(paths, ""));
    let all = all_in(&import.collections[0]);
    let methods: Vec<&str> = all.iter().map(|one| one.2.method.as_str()).collect();
    assert_eq!(methods, ["LINK"]);
    assert_eq!(import.left_out.len(), 4, "{:?}", import.left_out);
    assert!(!format!("{:?}", import.left_out).contains("ghp_"));
}

#[test]
fn a_whole_query_is_read_as_it_is_written() {
    let query = |says: &str| {
        let form = "application/x-www-form-urlencoded";
        let says = format!(
            "parameters: [{{ in: querystring, name: q, required: true, content: {{ {form}: {{ {says} }} }} }}]"
        );
        let (request, import) = one_3_2(&says, "");
        written(&import);
        let rows = said(&request.query).into_iter();
        let rows = rows.map(|(name, value, is)| format!("{name}={value}:{is}"));
        rows.collect::<Vec<_>>().join(" ")
    };
    let text = "examples: { one: { serializedValue: 'a=1%2B1&b=x+y&a=2' } }";
    assert_eq!(query(text), "a=1+1:true a=2:true b=x y:true");
    let data = "examples: { one: { dataValue: { a: [1, 2], b: x } } }, encoding: { a: { explode: false } }";
    assert_eq!(query(data), "a=1,2:true b=x:true");
    // What is a secret is asked for, and a variable of the person's is never sent.
    let secret = "example: { password: hunter2, b: '{{token}}' }";
    assert_eq!(query(secret), "password={{password}}:true b=:true");
    let own = "schema: { allOf: [{ properties: { a: {} }, required: [a] }, { $ref: '#/paths/~1a' }], properties: { api_key: {}, c: { type: object } }, required: [api_key] }";
    assert_eq!(query(own), "api_key={{api_key}}:true c=:false a=:true");
}

#[test]
fn an_example_is_its_data_or_what_is_written() {
    let both = "examples: { one: { dataValue: { a: 1 }, serializedValue: '<a>one</a>' } }";
    let xml = body(&format!("application/xml: {{ {both} }}")).0;
    assert_eq!(text_of(&xml), "<a>one</a>");
    let json = body(&format!("application/json: {{ {both} }}")).0;
    assert_eq!(text_of(&json), "{\n  \"a\": 1\n}");
    let text = body("application/json: { examples: { one: { serializedValue: '\"x\"' } } }").0;
    assert_eq!(text_of(&text), "\"x\"");
    let lines = body("application/x-ndjson: { example: [{ a: 1, b: [x, y] }, 2] }").0;
    assert_eq!(text_of(&lines), "{\"a\": 1,\"b\": [\"x\",\"y\"]}\n2\n");
    let form = body(
        "application/x-www-form-urlencoded: { examples: { one: { serializedValue: 'a=1&b=2' } } }",
    );
    let Some(Body::Form { fields }) = &form.0.body else {
        panic!("{:?}", form.0.body);
    };
    assert_eq!(rows(fields), [("a", "1", true), ("b", "2", true)]);
    let (events, import) = body("text/event-stream: { itemSchema: { type: object } }");
    assert_eq!(text_of(&events), "");
    assert_eq!(whats(&import), [&What::Part("itemSchema".to_owned())]);

    let parameter = |says: &str| {
        let says = format!("parameters: [{{ in: query, name: a, required: true, {says} }}]");
        let request = one_3_2(&says, "").0;
        let rows = said(&request.query).into_iter();
        let rows = rows.map(|(name, value, _)| format!("{name}={value}"));
        rows.collect::<Vec<_>>().join(" ")
    };
    let of = |field: &str| parameter(&format!("examples: {{ one: {{ {field} }} }}"));
    assert_eq!(of("dataValue: [1, 2]"), "a=1 a=2");
    assert_eq!(of("serializedValue: 'a=x%20y&a=z'"), "a=x y a=z");
    assert_eq!(of("serializedValue: 'R=1&G=2'"), "R=1 G=2");
    assert_eq!(
        parameter("content: { text/plain: { examples: { one: { serializedValue: 'b=1' } } } }"),
        "a=b=1"
    );
}

/// With its name, as the text of 3.2 has it, whatever says how it is written.
#[test]
fn a_parameter_is_what_is_written_without_its_name() {
    let read = |says: &str| {
        let says = format!("parameters: [{{ in: query, name: filter, required: true, {says} }}]");
        let (request, import) = one_3_2(&says, "");
        let rows = said(&request.query).into_iter();
        let rows = rows.map(|(name, value, _)| format!("{name}={value}"));
        let rows = rows.collect::<Vec<_>>().join(" ");
        let is_told = whats(&import).contains(&&What::Part("serializedValue".to_owned()));
        (rows, is_told)
    };
    let of = |how: &str, value: &str| {
        read(&format!(
            "{how}, examples: {{ one: {{ serializedValue: '{value}' }} }}"
        ))
    };
    let json = "content: { application/json: { schema: { type: object } } }";
    for (how, value, expected) in [
        (
            "style: deepObject",
            "filter%5Bcolour%5D=red&filter%5Bsize%5D=a%20b",
            "filter[colour]=red filter[size]=a b",
        ),
        (
            "style: deepObject, explode: true",
            "filter[colour]=red",
            "filter[colour]=red",
        ),
        (
            json,
            "filter=%7B%22colour%22%3A%22a%26b%22%7D",
            "filter={\"colour\":\"a&b\"}",
        ),
        (json, "{\"colour\":\"a=b\"}", "filter={\"colour\":\"a=b\"}"),
        ("content: { text/plain: {} }", "filter=a%3Db", "filter=a=b"),
        // A list of names is no object with a secret.
        (
            "explode: false, schema: { type: array }",
            "filter=password,name",
            "filter=password,name",
        ),
        ("explode: false", "filter=R,100,G,200", "filter=R,100,G,200"),
    ] {
        assert_eq!(of(how, value), (expected.to_owned(), false), "{value}");
    }
    // What cannot be read as this one is told, and nothing is made up.
    for (how, value) in [
        ("style: deepObject", "colour=red"),
        ("style: deepObject", "filter%5Ba%5D%5Bb%5D=red"),
        ("style: deepObject", "filter%5Ba%5D=red&filter%5Ba%5D=blue"),
        ("explode: false", "colour=red"),
        (json, "other=%7B%7D"),
        (json, "filter=%7B%7D&other=1"),
        (json, "filter=1&filter=2"),
    ] {
        assert_eq!(of(how, value), ("filter=".to_owned(), true), "{value}");
    }
}

/// Since 3.2 a document can say how a parameter goes, and that is how it goes on going. All else that
/// it says is a text, which is written in the usual way.
#[test]
fn a_parameter_goes_as_a_document_writes_it() {
    let form = "application/x-www-form-urlencoded";
    let whole = |says: &str| {
        format!(
            "{{ in: querystring, name: q, required: true, content: {{ {form}: {{ {says} }} }} }}"
        )
    };
    let one = |says: &str| format!("{{ in: query, name: a, required: true, {says} }}");
    let written = |text: &str| format!("examples: {{ one: {{ serializedValue: '{text}' }} }}");
    for (parameter, sent) in [
        (one(&written("a=x%2Cy+z")), "?a=x%2Cy+z"),
        (
            one(&written("a=x%20y&a=x,y&a=x%2cy")),
            "?a=x%20y&a=x,y&a=x%2cy",
        ),
        (
            one(&format!("explode: false, {}", written("a=x%2Cy,z"))),
            "?a=x%2Cy,z",
        ),
        (
            one(&format!("style: deepObject, {}", written("a%5Bb%5D=1"))),
            "?a%5Bb%5D=1",
        ),
        (
            one(&format!(
                "content: {{ application/json: {{}} }}, {}",
                written("a=%7B%22b%22:1%7D")
            )),
            "?a=%7B%22b%22:1%7D",
        ),
        (
            whole(&written("b=x+y&a=%2C&b=x%20y")),
            "?b=x+y&b=x%20y&a=%2C",
        ),
        (whole("example: 'b=x+y&a=%2C'"), "?b=x+y&a=%2C"),
        // A text: what is in it means nothing else.
        (one("example: 'x%2Cy+z,1'"), "?a=x%252Cy%2Bz,1"),
        (one("examples: { one: { dataValue: 'x+y' } }"), "?a=x%2By"),
        (whole("example: { a: 'x%2Cy' }"), "?a=x%252Cy"),
        // What is a secret there is one, however it is written, and is asked for.
        (
            format!(
                "{}, {{ in: query, name: b, required: true, {} }}",
                one("schema: { type: string, format: password }, example: 'hunter2'"),
                written("b=1%2C2")
            ),
            "?a={{a}}&b=1%2C2",
        ),
        (
            one(&format!(
                "schema: {{ format: password }}, {}",
                written("a=hunter%2C2")
            )),
            "?a={{a}}",
        ),
        (
            whole(&written("api%5Fkey=hunter%2C2&b=1%2C2")),
            "?api_key={{api_key}}&b=1%2C2",
        ),
    ] {
        let (request, import) = one_3_2(&format!("parameters: [{parameter}]"), "");
        assert_eq!(address_with("", &request.query), sent, "{parameter}");
        let (files, ..) = super::written(&import);
        assert!(
            files.iter().all(|(_, text)| !text.contains("hunter")),
            "{files:?}"
        );
        assert!(request.query.iter().all(|row| row.enabled));
    }
    // One that is not required is there so, and is not sent.
    let says = one(&written("a=x%2Cy")).replace("true", "false, description: Which");
    let (request, _) = one_3_2(&format!("parameters: [{says}]"), "");
    let [only] = &request.query[..] else {
        panic!("{:?}", request.query);
    };
    assert_eq!((only.written().as_str(), only.enabled), ("a=x%2Cy", false));
    assert_eq!(only.description.as_deref(), Some("Which"));
    // Where a path has a query, it is written as it goes too.
    let import = import(&api_3_2("  '/x?a=1%2C2&b=c+d': { get: {} }", ""));
    let query = &all_in(&import.collections[0])[0].2.query;
    assert_eq!(address_with("", query), "?a=1%2C2&b=c+d");
}

#[test]
fn an_xml_says_which_node_each_field_is() {
    let xml = body(
        "application/xml: { schema: { xml: { name: book }, properties: { id: { type: integer, xml: { nodeType: attribute } }, title: { properties: { lang: { example: en, xml: { nodeType: attribute } }, own: { example: 'A & B', xml: { nodeType: text } } } }, tags: { type: array, xml: { nodeType: element }, items: { type: string, xml: { name: tag } } }, inside: { xml: { nodeType: none }, properties: { pages: { type: integer } } } } } }",
    )
    .0;
    assert_eq!(
        text_of(&xml),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<book id=\"0\">\n  <title lang=\"en\">A &amp; B</title>\n  <tags>\n    <tag>string</tag>\n  </tags>\n  <pages>0</pages>\n</book>\n"
    );
}

/// `$self` is only a name: what is not read is asked for, or told, as any other.
#[test]
fn where_a_document_says_that_it_is_is_never_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "parts.yaml",
        "$self: https://docs.example/api/shared\nget: { summary: Shared, parameters: [{ $ref: 'openapi#/components/parameters/a' }] }\n",
    );
    let text = "openapi: 3.2.0\n$self: https://docs.example/api/openapi\ninfo: { title: A }\npaths:\n  /own: { $ref: 'https://docs.example/api/openapi#/components/pathItems/own' }\n  /shared: { $ref: 'shared' }\n  /file: { $ref: 'parts.yaml' }\n  /gone: { $ref: 'https://docs.example/api/gone' }\ncomponents:\n  pathItems: { own: { get: { summary: Own } } }\n  parameters: { a: { name: a, in: query } }\n";
    let path = dir.path().join("api.yaml");
    let read = |files: &[&str]| {
        let files = files.iter().map(|name| (*name).to_owned()).collect();
        let choices = Choices {
            files,
            ..Choices::default()
        };
        let (import, described) = read(parsed(text).unwrap(), Some(&path), &choices).unwrap();
        let all = all_in(&import.collections[0]).into_iter();
        let names: Vec<String> = all
            .map(|one| format!("{} {}", one.1, one.2.query.len()))
            .collect();
        let not_read = import
            .left_out
            .into_iter()
            .filter_map(|one| match one.what {
                What::Elsewhere(name) => Some(name),
                _ => None,
            });
        (names, not_read.collect::<Vec<_>>(), described.files)
    };
    let (names, not_read, asked) = read(&[]);
    assert_eq!(names, ["Own 0"]);
    assert_eq!(
        not_read,
        ["https://docs.example/api/gone", "parts.yaml", "shared"]
    );
    assert_eq!(asked, ["parts.yaml"]);
    // Once it is read, it is what the other name says too.
    let (names, not_read, asked) = read(&["parts.yaml"]);
    assert_eq!(names, ["Own 0", "Shared 1", "Shared 1"]);
    assert_eq!(not_read, ["https://docs.example/api/gone"]);
    assert!(asked.is_empty());
}

/// It is somebody else's, and each file that is named is looked for from there.
#[test]
fn a_long_address_of_its_own_is_not_kept_for_each_file() {
    let long = "a".repeat(300_000);
    let own = |n: usize| {
        let same = "{ $ref: 'https://a.example/all.yaml#/a' }";
        format!("  /a{n}: {{ get: {{ parameters: [{{ $ref: 'b{n}.yaml' }}, {same}] }} }}\n")
    };
    let paths: String = (0..5_000).map(own).collect();
    for version in ["3.1.0", "3.2.0"] {
        let text = format!("$self: https://a.example/{long}\n{}", api(&paths, ""));
        let text = text.replace("openapi: 3.1.0", &format!("openapi: {version}"));
        let started = cpu_time::ThreadTime::now();
        let import = import(&text);
        assert_eq!(import.collections()[0].requests, 5_000);
        assert_eq!(import.left_out.len(), 5_001);
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    }
}

/// Two that only have the same name are not the same secret.
#[test]
fn a_scheme_can_be_said_by_its_place() {
    let more = "components: { securitySchemes: { key: { type: http, scheme: bearer } } }\nx-more: { key: { type: apiKey, in: header, name: X-Key } }";
    let paths = "  /a: { get: { security: [{ '#/components/securitySchemes/key': [] }] } }\n  /b: { get: { security: [{ '#/x-more/key': [] }] } }\n  /c: { get: { security: [{ 'https://a.example/s.yaml#/key': [] }] } }";
    let import = import(&api_3_2(paths, more));
    let asked = variables(&import, 0);
    let asked: Vec<&str> = asked[1..].iter().map(|one| one.0).collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked.contains(&"key"), "{asked:?}");
    let last = What::Auth("https://a.example/s.yaml#/key".to_owned());
    assert!(whats(&import).contains(&&last), "{:?}", import.left_out);
}

#[test]
fn what_3_2_adds_has_the_same_limits() {
    let long = long();
    for (path, more) in [
        (
            "{ $ref: '#/components/pathItems/a' }",
            format!(
                "pathItems: {{ a: {{ additionalOperations: {{ LINK: {{ description: '{long}' }} }} }} }}"
            ),
        ),
        (
            "{ get: { parameters: [{ $ref: '#/components/parameters/a' }] } }",
            format!(
                "parameters: {{ a: {{ in: querystring, name: a, content: {{ application/x-www-form-urlencoded: {{ example: 'a={long}' }} }} }} }}"
            ),
        ),
        (
            "{ post: { requestBody: { content: { application/jsonl: { $ref: '#/components/mediaTypes/a' } } } } }",
            format!("mediaTypes: {{ a: {{ itemSchema: {{ example: '{long}' }} }} }}"),
        ),
    ] {
        is_refused_soon(path, &more);
    }
    // Tags that say nothing new are looked at too.
    let many = vec!["a"; 100_000].join(", ");
    for tag in [
        "{ name: a }",
        "{ name: a, parent: b }",
        "{ name: a, kind: badge }",
    ] {
        let more = format!("pathItems: {{ a: {{ get: {{ tags: [{many}] }} }} }}");
        is_refused_soon_with(
            "{ $ref: '#/components/pathItems/a' }",
            &more,
            &format!("tags: [{tag}]"),
        );
    }
    // What is looked at until a secret is found counts as when there is none.
    let many = vec!["{}"; 60_000].join(", ");
    for value in ["a,1,b,1", "a,1,mine,x1y2z3"] {
        let more = format!(
            "pathItems: {{ a: {{ get: {{ parameters: [{{ name: filter, in: query, explode: false, schema: {{ type: object, properties: {{ a: {{ allOf: [{many}] }}, mine: {{ type: string, format: password }} }} }}, examples: {{ one: {{ serializedValue: 'filter={value}' }} }} }}] }} }} }}"
        );
        are_refused_soon(80, "{ $ref: '#/components/pathItems/a' }", &more, "");
    }
    // Schemas that have themselves, in a query.
    let (_, import) = one_3_2(
        "parameters: [{ in: querystring, name: a, content: { application/x-www-form-urlencoded: { schema: { $ref: '#/components/schemas/S' } } } }]",
        "components: { schemas: { S: { allOf: [{ $ref: '#/components/schemas/S' }], oneOf: [{ $ref: '#/components/schemas/S' }], properties: { a: { $ref: '#/components/schemas/S' } } } } }",
    );
    assert!(import.left_out.is_empty(), "{:?}", import.left_out);
}

/// Wherever 3.2 lets an example have one, and however it is written.
#[test]
fn a_secret_is_found_in_what_3_2_adds() {
    let form = "application/x-www-form-urlencoded";
    let whole = |says: &str| {
        format!(
            "parameters: [{{ in: querystring, name: q, required: true, content: {{ {form}: {{ {says} }} }} }}]"
        )
    };
    let one = |at: &str, says: &str| {
        format!(
            "parameters: [{{ in: {at}, name: filter, required: true, examples: {{ one: {{ {says} }} }} }}]"
        )
    };
    let written_as = |at: &str, how: &str, value: &str| {
        format!(
            "parameters: [{{ in: {at}, name: filter, required: true, {how}, examples: {{ one: {{ serializedValue: '{value}' }} }} }}]"
        )
    };
    let json = |schema: &str, value: &str| {
        written_as(
            "query",
            &format!("content: {{ application/json: {{ {schema} }} }}"),
            value,
        )
    };
    let deep = |schema: &str, value: &str| {
        written_as("query", &format!("style: deepObject, {schema}"), value)
    };
    let together = |at: &str, schema: &str, value: &str| {
        written_as(at, &format!("explode: false, {schema}"), value)
    };
    let body = |says: &str| format!("requestBody: {{ content: {{ {says} }} }}");
    let own = "schema: { properties: { mine: { type: string, format: password } } }";
    let map = "schema: { additionalProperties: { type: string, format: password } }";
    let list = "{ type: array, items: { type: string, format: password } }";
    let mut kept = Vec::new();
    for says in [
        // What the schema has as an example, written as a text.
        body(
            "application/jsonl: { itemSchema: { type: string, format: password, example: '{\"x\": \"hunter2\"}' } }",
        ),
        body(&format!(
            "application/jsonl: {{ itemS{}, example: '{{\"my name\": \"hunter2\"}}' }} }}",
            &map[1..map.len() - 2]
        )),
        body(&format!(
            "application/jsonl: {{ schema: {{ type: array, example: [{{ my name: hunter2 }}] }}, itemS{} }}",
            &map[1..]
        )),
        body(&format!(
            "application/jsonl: {{ {}, example: \"{{\\\"my name\\\": \\\"hunter2\\\"}}\\n\" }} }}",
            &map[..map.len() - 2]
        )),
        whole("schema: { type: string, format: password, example: 'x=hunter2' }"),
        whole(&format!(
            "{}, example: 'my+name=hunter2' }}",
            &map[..map.len() - 2]
        )),
        body(
            "application/xml: { examples: { a: { serializedValue: '<a>hunter2</a>' } }, schema: { format: password } }",
        ),
        whole(&format!(
            "{}, example: 'one=hunter2' }}",
            &map[..map.len() - 2]
        )),
        whole(&format!(
            "{}, example: 'Mine=hunter2' }}",
            &own[..own.len() - 2]
        )),
        body(&format!(
            "application/jsonl: {{ itemS{}, example: '{{\"one\": \"hunter2\"}}' }} }}",
            &map[1..map.len() - 2]
        )),
        body(&format!(
            "application/jsonl: {{ {}, example: \"{{\\\"one\\\": \\\"hunter2\\\"}}\\n\" }} }}",
            &map[..map.len() - 2]
        )),
        body(&format!(
            "application/xml: {{ examples: {{ a: {{ serializedValue: '<a><one>hunter2</one></a>' }} }}, {map} }}"
        )),
        whole(&format!("example: {{ one: hunter2 }}, {map}")),
        whole(&format!("example: 'one=hunter2', {map}")),
        whole(&format!(
            "schema: {{ properties: {{ mine: {list} }} }}, example: 'mine=hunter2&mine=7712034'"
        )),
        whole(
            "schema: { properties: { mine: { allOf: [{ format: password }], example: hunter2 } } }",
        ),
        whole(&format!(
            "schema: {{ properties: {{ keys: {{ {}, example: {{ one: hunter2 }} }} }} }}",
            &map["schema: { ".len()..map.len() - 2]
        )),
        body(&format!(
            "application/jsonl: {{ example: [{{ one: hunter2 }}, {{ two: 7712034 }}], itemS{} }}",
            &map[1..]
        )),
        body(&format!(
            "application/jsonl: {{ example: \"{{\\\"one\\\": \\\"hunter2\\\"}}\\n{{\\\"two\\\": 7712034}}\\n\", itemS{} }}",
            &map[1..]
        )),
        body(&format!(
            "application/jsonl: {{ examples: {{ a: {{ serializedValue: \"{{\\\"one\\\": \\\"hunter2\\\"}}\\n\" }} }}, itemS{} }}",
            &map[1..]
        )),
        body(&format!(
            "application/jsonl: {{ example: [hunter2], itemSchema: {} }}",
            &list["{ type: array, items: ".len()..list.len() - 2]
        )),
        body(
            "application/yaml: { examples: { a: { serializedValue: \"mine: |\\n  hunter2\\n\" } }, schema: { properties: { mine: { format: password } } } }",
        ),
        body(
            "application/xml: { schema: { properties: { a: { properties: { b: {}, mine: { format: password, example: hunter2, xml: { nodeType: attribute, name: Code } } } } } } }",
        ),
        whole("examples: { one: { serializedValue: 'password=hunter2&a=1' } }"),
        whole("example: { a: { password: hunter2 } }"),
        whole("example: { a: { password: hunter2 } }, encoding: { a: { style: deepObject } }"),
        whole("example: { a: { password: hunter2 } }, encoding: { a: { explode: false } }"),
        whole(&format!("example: {{ a: {{ mine: hunter2 }} }}, {own}")),
        whole(&format!(
            "examples: {{ one: {{ serializedValue: 'mine=hunter2' }} }}, {own}"
        )),
        whole(
            "schema: { properties: { mine: { type: string, format: password, example: 7712034 } } }",
        ),
        // Two things in an element, one of them its text.
        body(
            "application/xml: { schema: { properties: { a: { type: integer }, password: { example: hunter2, xml: { nodeType: text } } } } }",
        ),
        body(
            "application/xml: { schema: { properties: { a: { type: integer }, mine: { format: password, example: hunter2, xml: { nodeType: cdata } } } } }",
        ),
        body(
            "application/xml: { schema: { properties: { a: { type: integer }, mine: { format: password, example: hunter2, xml: { nodeType: text } } } } }",
        ),
        // A parameter as it is sent, that is a JSON or has its fields in its name.
        json(own, "filter=%7B%22mine%22%3A%22hunter2%22%7D"),
        json(own, "filter=%7B%22mine%22%3A7712034%7D"),
        json(
            own,
            "filter=%7B%22a%22%3A%5B1%5D%2C%22mine%22%3A%5B%22hunter2%22%5D%7D",
        ),
        json(map, "filter=%7B%22my%20name%22%3A%22hunter2%22%7D"),
        json("schema: {}", "filter=%7B%22password%22%3A%22hunter2%22%7D"),
        json("schema: { format: password }", "filter=%22hunter2%22"),
        json(own, "{\"mine\": \"hunter2\"}"),
        json(own, "mine=hunter2"),
        deep(own, "filter%5Bmine%5D=hunter2"),
        deep(own, "filter%5Bmine%5D%5Ba%5D=hunter2"),
        deep(map, "filter%5Bone%5D=hunter2"),
        deep("schema: {}", "filter%5Bpassword%5D=hunter2"),
        together("query", own, "filter=mine,hunter2"),
        together("query", map, "filter=one,hunter2"),
        together("query", "schema: {}", "filter=password,hunter2"),
        together("header", own, "mine,hunter2"),
        together(
            "query",
            &own.replace("format", "example: x, format"),
            "filter=a,1,mine,hunter2",
        ),
        together("path", own, "mine,hunter2"),
        together("path", own, "a,1,mine,7712034"),
        together("path", &format!("style: label, {own}"), ".mine,hunter2"),
        together(
            "path",
            &format!("style: matrix, {own}"),
            ";filter=mine,hunter2",
        ),
        written_as(
            "query",
            &format!("style: pipeDelimited, {own}"),
            "filter=mine%7Chunter2",
        ),
        written_as(
            "header",
            &format!("explode: true, {own}"),
            "a=1,mine=hunter2",
        ),
        written_as("path", &format!("explode: true, {own}"), "mine=hunter2,a=1"),
        one("query", "serializedValue: 'password=hunter2'"),
        one("query", "dataValue: { password: hunter2 }"),
        one("header", "dataValue: { password: hunter2 }"),
        body(
            "application/jsonl: { example: \"{\\\"password\\\": \\\"hunter2\\\"}\\n{\\\"password\\\": \\\"hunter2\\\"}\\n\" }",
        ),
        body(
            "application/jsonl: { example: [{ password: hunter2 }, { a: [{ password: hunter2 }] }] }",
        ),
        body(&format!(
            "application/jsonl: {{ example: [{{ mine: hunter2 }}, {{ mine: 7712034 }}], {own} }}"
        )),
        body(&format!(
            "application/jsonl: {{ itemS{} }}",
            own[1..].replace("format: password", "format: password, example: hunter2")
        )),
        body(
            "application/xml: { examples: { one: { serializedValue: '<a><password>hunter2</password></a>' } } }",
        ),
        body(
            "application/xml: { schema: { properties: { password: { example: hunter2, xml: { nodeType: text } } } } }",
        ),
        body(
            "application/xml: { schema: { properties: { a: { properties: { b: {}, mine: { format: password, example: hunter2, xml: { nodeType: cdata } } } } } } }",
        ),
        body(
            "application/json: { examples: { one: { serializedValue: '{\"password\": \"hunter2\"}' } } }",
        ),
        body(&format!(
            "application/json: {{ examples: {{ one: {{ dataValue: {{ mine: hunter2 }} }} }}, {own} }}"
        )),
        body(&format!(
            "{form}: {{ example: {{ a: {{ password: hunter2 }} }}, encoding: {{ a: {{ explode: false }} }} }}"
        )),
    ] {
        let path = format!("  /a/{{filter}}: {{ post: {{ {says} }} }}");
        let (files, ..) = written(&import(&api_3_2(&path, "")));
        let has =
            |(_, text): &(PathBuf, String)| text.contains("hunter2") || text.contains("7712034");
        if files.iter().any(has) {
            kept.push(says);
        }
    }
    assert!(kept.is_empty(), "{kept:#?}");
}

/// The example of a schema is read as the one of what it is of.
#[test]
fn the_example_of_a_schema_is_read_in_what_3_2_adds() {
    let says = "requestBody: { content: { application/jsonl: { itemSchema: { type: object, example: '{\"a\": 1}' } } } }";
    assert_eq!(text_of(&one_3_2(says, "").0), "{\"a\": 1}\n");
    let says = "parameters: [{ in: querystring, name: q, required: true, content: { application/x-www-form-urlencoded: { schema: { example: 'a=1&b=2' } } } }]";
    let query = one_3_2(says, "").0.query;
    assert_eq!(parameters(&query), [("a", "1", true), ("b", "2", true)]);
}

/// It has a name of its own since 3.2, which is the one of its environment.
#[test]
fn a_secret_of_the_name_of_a_server_is_in_no_name() {
    let import = import(
        "openapi: 3.2.0\ninfo: { title: Shop }\nservers: [{ url: 'https:ana:hunter2@a.example', name: 'Trial, password: hunter2', description: x }]\npaths: { /a: { get: {} } }\n",
    );
    assert_eq!(import.environments[0].name, "Shop (Trial, password: …)");
    let there = format!("{:?} {:?}", variables(&import, 0), import.left_out);
    assert!(!there.contains("hunter2"), "{there}");
}

/// Wherever what 3.2 adds has a text for people.
#[test]
fn a_secret_of_a_description_is_in_no_file() {
    let form = "application/x-www-form-urlencoded";
    for secret in [
        "password: hunter2",
        "<password>hunter2</password>",
        "mine: hunter2",
    ] {
        let tags = format!(
            "tags: [{{ name: a, description: \"{secret}\\nOf a tag.\", parent: b }}, {{ name: b, description: \"{secret}\\nOf its parent.\" }}]"
        );
        let field = format!("description: \"{secret}\\nOf a field.\"");
        let whole = format!(
            "{{ in: querystring, name: q, description: \"{secret}\\nOf all.\", content: {{ {form}: {{ schema: {{ properties: {{ x: {{}}, y: {{ {field} }}, mine: {{ format: password }} }} }} }} }} }}"
        );
        let paths = format!("  /a: {{ get: {{ tags: [a], parameters: [{whole}] }} }}");
        let import = import(&api_3_2(&paths, &tags));
        let (files, ..) = written(&import);
        let text: String = files.into_iter().map(|(_, text)| text).collect();
        for of in ["Of a tag.", "Of its parent.", "Of a field.", "Of all."] {
            assert!(text.contains(of), "{of} {text}");
        }
        assert!(!text.contains("hunter2"), "{secret}: {text}");
    }
}
