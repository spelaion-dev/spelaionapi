use std::time::{Duration, Instant};

use serde_json::json;

use super::*;
use crate::body::Format;

fn body(text: &str) -> Body {
    Body::of(text.as_bytes()).unwrap()
}

fn json(text: &str, path: Option<&str>) -> Result<Table, NotTable> {
    let path = path.map(|path| BodyPath::read(path, Format::Json).unwrap());
    body(text).json_table(path.as_ref(), &Stop::default())
}

fn csv(text: &str) -> Result<Table, NotTable> {
    body(text).csv_table(&Stop::default())
}

fn names(table: &Table) -> Vec<&str> {
    let name = |column: &'_ Column| column.name.is_some();
    let named = table.columns().iter().filter(|column| name(column));
    named
        .map(|column| column.name.as_deref().unwrap())
        .collect()
}

/// What is seen, a text for each row, with `-` where there is nothing.
fn seen(table: &Table, arranged: &Arranged) -> Vec<String> {
    let cell = |cell: &Option<Shown>| cell.as_ref().map_or("-".into(), |cell| cell.text.clone());
    table
        .window(arranged, 0, usize::MAX, 0..usize::MAX)
        .iter()
        .map(|row| row.cells.iter().map(cell).collect::<Vec<_>>().join("|"))
        .collect()
}

fn all(table: &Table) -> Vec<String> {
    seen(table, &Arranged::AS_IT_CAME)
}

fn sorted(table: &Table, column: usize, descending: bool) -> Vec<String> {
    let sort = Sort { column, descending };
    let arranged = table.arranged("", Some(sort), &Stop::default()).unwrap();
    seen(table, &arranged)
}

const PEOPLE: &str = r#"{"page": 1, "people": [
    {"name": "Ana", "age": 9, "in": {"x": 1, "y": [ 1, 2 ]}},
    {"age": 10, "city": "Lugo", "name": "\u00c1lex"},
    {"name": null, "is": true, "a\"b": "two\nlines"},
    {}
]}"#;

#[test]
fn objects_with_different_fields_are_one_table() {
    let table = json(PEOPLE, Some("$.people")).unwrap();
    assert_eq!(names(&table), ["name", "age", "in", "city", "is", "a\"b"]);
    assert_eq!(
        all(&table),
        [
            r#"Ana|9|{"x":1,"y":[1,2]}|-|-|-"#,
            "Álex|10|-|Lugo|-|-",
            "null|-|-|-|true|two\nlines",
            "-|-|-|-|-|-",
        ]
    );
    let row = &table.window(&Arranged::AS_IT_CAME, 2, 1, 0..2)[0];
    assert_eq!((row.place, row.cells.len()), (2, 2));
    assert_eq!(row.cells[0].as_ref().unwrap().kind, Kind::Null);
}

#[test]
fn a_list_is_what_the_body_is_or_what_a_path_finds() {
    let list = r#"[{"a": 1}, {"a": 2, "a": 3}]"#;
    assert_eq!(all(&json(list, None).unwrap()), ["1", "3"]);
    assert_eq!(all(&json("{\"a\": 1}\n{\"b\": 2}", None).unwrap()).len(), 2);
    assert_eq!(all(&json("[]", None).unwrap()).len(), 0);
    // The ones that a path chooses, though it is one.
    for path in ["$.people[*]", "$..people[?@.age]", "$.people[0:1]"] {
        assert!(json(PEOPLE, Some(path)).is_ok(), "{path}");
    }
    for (text, path) in [
        ("{\"a\": 1}", None),
        ("[1, 2]", None),
        ("[{}, 1]", None),
        ("3", None),
        (PEOPLE, Some("$.people[0]")),
        (PEOPLE, Some("$..age")),
    ] {
        assert_eq!(json(text, path).unwrap_err(), NotTable::NotList, "{text}");
    }
    let malformed = NotTable::NotFound(NotFound::Malformed);
    assert_eq!(json("[{\"a\": ]", None).unwrap_err(), malformed);
}

#[test]
fn a_csv_is_read_whatever_is_between_its_values() {
    let expected = ["Ana|1,5|-", "\"Bea\"|two\r\nlines|3", "|x|-"];
    for (separator, value) in [(',', "\"1,5\""), (';', "1,5"), ('\t', "1,5"), ('|', "1,5")] {
        let text = "\u{feff}\r\nname;n\r\nAna;1,5\r\n\"\"\"Bea\"\"\";\"two\r\nlines\";3\r\n\r\n;x";
        let text = text.replace("1,5", value);
        let table = csv(&text.replace(';', &separator.to_string())).unwrap();
        assert_eq!(all(&table), expected, "{separator}");
        assert_eq!(table.columns()[0].name.as_deref(), Some("name"));
        assert_eq!(table.columns()[2].name, None);
    }
    assert_eq!(all(&csv("a\rb\rc").unwrap()), ["b", "c"]);
    assert_eq!(all(&csv("a,b\n1,\n").unwrap()), ["1|"]);
    assert_eq!(
        all(&csv("a\n5\" pipe\n\"x\"y\n").unwrap()),
        ["5\" pipe", "xy"]
    );
    assert_eq!(
        (csv("").unwrap().rows(), csv("a,b").unwrap().rows()),
        (0, 0)
    );
    let malformed = NotTable::NotFound(NotFound::Malformed);
    assert_eq!(csv("a\n\"no end").unwrap_err(), malformed);
}

#[test]
fn it_is_sorted_by_what_each_value_is() {
    let list = json!([
        {"v": 10}, {"v": "b"}, {}, {"v": 9.5}, {"v": "A"}, {"v": null},
        {"v": 9007199254740993_i64}, {"v": 9007199254740992_i64}, {"v": true}, {"v": [2]},
    ]);
    let table = json(&list.to_string(), None).unwrap();
    let up = [
        "9.5",
        "10",
        "9007199254740992",
        "9007199254740993",
        "A",
        "b",
        "true",
        "[2]",
    ];
    let mut expected: Vec<_> = up.to_vec();
    // What has nothing is last, both ways, and in the order in which it came.
    expected.extend(["-", "null"]);
    assert_eq!(sorted(&table, 0, false), expected);
    let mut expected: Vec<_> = up.iter().rev().copied().collect();
    expected.extend(["-", "null"]);
    assert_eq!(sorted(&table, 0, true), expected);
    // A CSV has numbers too, though all of its values are in quotes.
    let table = csv("n\n\"10\"\n\"9\"\n007\n\"\"\n-1").unwrap();
    assert_eq!(sorted(&table, 0, false), ["-1", "9", "10", "007", ""]);
}

#[test]
fn numbers_that_only_differ_in_their_last_digits_do_not_break_the_order() {
    let near = |at: u64| match at % 3 {
        0 => format!("{{\"n\":{}}}", 9_007_199_254_740_990 + at % 7),
        1 => format!("{{\"n\":{}.0}}", 9_007_199_254_740_990 + at % 5),
        _ => format!("{{\"n\":{}e0}}", 9_007_199_254_740_990 + at % 11),
    };
    let list: Vec<_> = (0..5000).map(near).collect();
    let table = json(&format!("[{}]", list.join(",")), None).unwrap();
    assert_eq!(sorted(&table, 0, false).len(), 1000);
}

#[test]
fn it_is_filtered_by_a_text_of_any_column() {
    let table = json(PEOPLE, Some("$.people")).unwrap();
    let filtered = |text: &str, sort| table.arranged(text, sort, &Stop::default()).unwrap();
    assert_eq!(table.seen(&filtered("áLEX", None)), 1);
    assert_eq!(table.seen(&filtered("{\"x\":1", None)), 1);
    assert_eq!(table.seen(&filtered(".", None)), 0, "it is a text");
    let sort = Some(Sort {
        column: 1,
        descending: true,
    });
    let both = filtered("l", sort);
    assert_eq!(table.seen(&both), 2);
    assert_eq!(table.window(&both, 0, 1, 0..1)[0].place, 1);
    assert_eq!(table.cell(&both, 0, 0).as_deref(), Some("Álex"));
    assert_eq!(table.cell(&both, 0, 2), None);
    assert_eq!(table.cell(&both, 9, 0), None);
    let long = "a".repeat(2000);
    let long = table.arranged(&long, None, &Stop::default());
    assert_eq!(long, Err(NotArranged::Search(SearchProblem::TooLong)));
}

#[test]
fn it_is_written_as_a_csv_that_reads_the_same() {
    let table = json(PEOPLE, Some("$.people")).unwrap();
    let written = table.csv(&Arranged::AS_IT_CAME).unwrap();
    let expected = [
        "name,age,in,city,is,\"a\"\"b\"",
        "Ana,9,\"{\"\"x\"\":1,\"\"y\"\":[1,2]}\",,,",
        "Álex,10,,Lugo,,",
        ",,,,true,\"two\nlines\"",
        ",,,,,",
        "",
    ];
    assert_eq!(written, expected.join("\r\n"));
    let again = csv(&written).unwrap();
    assert_eq!(names(&again), names(&table));
    assert_eq!(again.csv(&Arranged::AS_IT_CAME).unwrap(), written);
    // What is seen, in its order.
    let found = table.arranged("ana", None, &Stop::default()).unwrap();
    assert_eq!(table.csv(&found).unwrap().lines().count(), 2);
    // A record of one value with nothing is not lost.
    let one = json(r#"[{"a": ""}, {"a": " b"}]"#, None).unwrap();
    let one = one.csv(&Arranged::AS_IT_CAME).unwrap();
    assert_eq!(one, "a\r\n\"\"\r\n\" b\"\r\n");
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("people.csv");
    table.save_csv(&Arranged::AS_IT_CAME, &file).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), written);
}

#[test]
fn what_is_too_much_is_said_and_never_cut_in_silence() {
    let wide: Vec<_> = (0..=MOST_COLUMNS)
        .map(|at| format!("{{\"f{at}\":1}}"))
        .collect();
    let text = format!("[{}]", wide.join(","));
    assert_eq!(json(&text, None).unwrap_err(), NotTable::TooWide);
    let header = vec!["a"; MOST_COLUMNS + 1].join(",");
    assert_eq!(csv(&header).unwrap_err(), NotTable::TooWide);
    let long = "x".repeat(SHOWN + 1);
    let table = json(&json!([{"a": long, "b": 1}]).to_string(), None).unwrap();
    let row = &table.window(&Arranged::AS_IT_CAME, 0, 1, 0..1)[0];
    let cell = row.cells[0].as_ref().unwrap();
    assert_eq!((cell.text.len(), cell.is_cut), (SHOWN, true));
    assert_eq!(table.cell(&Arranged::AS_IT_CAME, 0, 0), Some(long));
    assert_eq!(table.columns()[0].longest, SHOWN);
    let heavy = "x".repeat(MOST_COPIED);
    let table = json(&json!([{"a": heavy}]).to_string(), None).unwrap();
    assert_eq!(table.csv(&Arranged::AS_IT_CAME), None);
}

#[test]
fn it_stops_when_it_is_told_to() {
    let list: Vec<_> = (0..20_000).map(|at| json!({"a": at})).collect();
    let text = json!(list).to_string();
    let stop = Stop::default();
    let table = body(&text).json_table(None, &stop).unwrap();
    stop.stop();
    let stopped = NotTable::NotFound(NotFound::Stopped);
    assert_eq!(body(&text).json_table(None, &stop).unwrap_err(), stopped);
    let lines = "a\n".repeat(20_000);
    assert_eq!(body(&lines).csv_table(&stop).unwrap_err(), stopped);
    let filtered = table.arranged("a", None, &stop);
    assert_eq!(filtered, Err(NotArranged::Stopped));
}

/// The one of the card: 100,000 objects with different fields.
/// `cargo test --release -p spelaionapi-core table -- --ignored --nocapture`.
#[test]
#[ignore = "it measures, and a debug build is slow"]
fn a_hundred_thousand_objects_are_read_in_no_time() {
    let one = |at: usize| {
        let mut one = json!({"id": at, "name": format!("user {at}"), "in": {"x": null}});
        one[format!("field {}", at % 300)] = json!(at % 97);
        one.to_string()
    };
    let list: Vec<_> = (0..100_000).map(one).collect();
    let long = body(&format!("[{}]", list.join(",")));
    let timed = |what: &str, since: Instant| {
        println!("{what}: {:?}", since.elapsed());
        assert!(since.elapsed() < Duration::from_secs(1), "{what}");
    };
    let since = Instant::now();
    let table = long.json_table(None, &Stop::default()).unwrap();
    timed("read", since);
    assert_eq!((table.rows(), table.columns().len()), (100_000, 303));
    let since = Instant::now();
    let sort = Some(Sort {
        column: 1,
        descending: true,
    });
    let arranged = table.arranged("9", sort, &Stop::default()).unwrap();
    timed("filtered and sorted", since);
    let since = Instant::now();
    table.window(&arranged, 20_000, 200, 0..50);
    timed("a window", since);
    let since = Instant::now();
    let csv = table.csv(&arranged).unwrap();
    timed("as a CSV", since);
    println!("{} bytes", csv.len());
}
