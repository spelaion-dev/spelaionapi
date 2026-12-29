use std::time::{Duration, Instant};

use jsonpath_rust::JsonPath as _;
use serde_json::{Value, json};

use super::*;

const SHOP: &str = r#"{
  "store": {
    "book": [
      {"category": "reference", "author": "Nigel Rees", "title": "Sayings of the Century", "price": 8.95},
      {"category": "fiction", "author": "Evelyn Waugh", "title": "Sword of Honour", "price": 12.99},
      {"category": "fiction", "author": "Herman Melville", "title": "Moby Dick", "isbn": "0-553-21311-3", "price": 8.99},
      {"category": "fiction", "author": "J. R. R. Tolkien", "title": "The Lord of the Rings", "isbn": "0-395-19395-8", "price": 22.99}
    ],
    "bicycle": {"color": "red", "price": 399}
  },
  "a'b\\": {"é": [[1, 2], [3, [4]], {"x": null, "y": false}]}, "limit": 10, "none": []
}"#;

const FEED: &str = r#"<?xml version="1.0"?>
<!DOCTYPE feed>
<feed xmlns="urn:feed" xmlns:m="urn:media" lang='en'>
  <!-- the first -->
  <entry id="1"><title>One &amp; only</title><m:thumb url="a.png"/></entry>
  <entry id="2"><title>Two</title><m:thumb url="b.png" m:size="3"/></entry>
  <other xmlns:m="urn:other"><m:thumb/><plain xmlns="">text<![CDATA[ <raw> ]]></plain></other>
</feed>"#;

fn body(text: &str) -> Body {
    Body::of(text.as_bytes()).unwrap()
}

fn matches(text: &str, format: Format, path: &str) -> Result<Matches, NotFound> {
    let path = BodyPath::read(path, format).unwrap_or_else(|it| panic!("{path}: {it:?}"));
    body(text).matches(&path, &Stop::default())
}

fn texts(text: &str, format: Format, path: &str) -> Vec<String> {
    let found = matches(text, format, path).unwrap();
    (0..found.len()).map(|at| found.text(at).unwrap()).collect()
}

fn json(path: &str) -> Vec<String> {
    texts(SHOP, Format::Json, path)
}

fn xml(path: &str) -> Vec<String> {
    texts(FEED, Format::Xml, path)
}

fn shown(text: &str, format: Format, path: &str) -> String {
    let found = matches(text, format, path).unwrap();
    let made = found.laid_out(&Stop::default()).unwrap();
    String::from_utf8(made.bytes(0, made.len() as usize).unwrap()).unwrap()
}

fn mistake(path: &str, format: Format) -> (Option<usize>, Mistake) {
    let problem = BodyPath::read(path, format).unwrap_err();
    (problem.at, problem.mistake)
}

#[test]
fn a_path_finds_what_it_says() {
    assert_eq!(json("$.store.bicycle.color"), ["red"]);
    assert_eq!(json(" $['store']['bicycle'][\"price\"]\n"), ["399"]);
    assert_eq!(
        json("$.store.book[*].price"),
        ["8.95", "12.99", "8.99", "22.99"]
    );
    assert_eq!(json("$..book[2].title"), ["Moby Dick"]);
    assert_eq!(json("$..book[-1,0].isbn"), ["0-395-19395-8"]);
    assert_eq!(json("$..book[?@.isbn].price"), ["8.99", "22.99"]);
    assert_eq!(
        json("$..book[?@.price < $.limit].author"),
        ["Nigel Rees", "Herman Melville"]
    );
    assert_eq!(
        json("$..book[?match(@.author, '.*[ ]W.*') || @.price > 20].price"),
        ["12.99", "22.99"]
    );
    assert_eq!(
        json("$.store.book[?length(@.title) == 9].title"),
        ["Moby Dick"]
    );
    assert_eq!(
        json("$.store.book[?count(@.*) > 4].price"),
        ["8.99", "22.99"]
    );
    let signs = r#"["^ab", "ab$", "ab", "a\nb"]"#;
    let signs = |path| texts(signs, Format::Json, path);
    assert_eq!(signs("$[?match(@, '^ab')]"), ["^ab"]);
    assert_eq!(signs("$[?search(@, 'b$')]"), ["ab$"]);
    assert_eq!(signs("$[?match(@, 'a[^$^]')]"), ["ab"]);
    assert_eq!(signs("$[?search(@, 'a.')]"), ["^ab", "ab$", "ab"]);
    assert_eq!(json("$.none[*]"), [""; 0]);
    assert_eq!(json("$.nothing.at.all"), [""; 0]);
}

/// The library has an evaluator too, which is slower, cannot be stopped and changes the numbers:
/// what each of them finds is the same.
#[test]
fn it_finds_the_same_as_the_library_that_reads_the_path() {
    let shop: Value = serde_json::from_str(SHOP).unwrap();
    for path in [
        "$",
        "$.*",
        "$..*",
        "$..price",
        "$..[0]",
        "$..[-1]",
        "$..[*]",
        "$..book[1:3]",
        "$..book[::-1]",
        "$..book[-2:]",
        "$..book[5:0:-2]",
        "$..book[::0]",
        "$..book[:-9:-1]",
        "$..book[-9:9:3]",
        "$['a\\'b\\\\']",
        "$['a\\'b\\\\'].é[1][1][0]",
        "$['a\\'b\\\\']['\\u00e9'][?@ == null]",
        "$..[?@ == null]",
        "$..[?@ == false]",
        "$..[?@.x == @.nothing]",
        "$..[?@.nothing == @.neither]",
        "$..[?@.nothing != null]",
        "$..[?@[0] == 1]",
        "$..[?@ == $['a\\'b\\\\'].é[0]]",
        "$..[?@ <= 'fiction']",
        "$..[?@ >= 8.99]",
        "$..[?@ >= null]",
        "$..[?!@.price]",
        "$..[?!(@.price > 9 && @.price < 13) && @.title]",
        "$..[?(@.color || @.isbn)].price",
        "$..[?length(@) == 3]",
        "$..[?length(@.nothing) == length(@.neither)]",
        "$..[?count(@..*) == 2]",
        "$..[?value(@..x) == null]",
        "$..[?search(@, 'e.+f')]",
        "$..[?match(@, 'f.*n')]",
        "$..[?match(@, 'f.*o')]",
        "$..[?search(@, '(')]",
        "$..book[?@.price == $.store.book[0].price]",
        "$..book[?$.nothing]",
        "$..book[?$..isbn]",
    ] {
        let theirs: Vec<Value> = shop.query(path).unwrap().into_iter().cloned().collect();
        let found = matches(SHOP, Format::Json, path).unwrap();
        let Found::Json { places, .. } = &found.found else {
            panic!()
        };
        let mut ours: Vec<Value> = places
            .iter()
            .map(|place| serde_json::from_slice(&found.text[within(place)]).unwrap())
            .collect();
        // Theirs has the names of an object in order, and ours as they came.
        let mut theirs = theirs;
        ours.sort_by_key(Value::to_string);
        theirs.sort_by_key(Value::to_string);
        assert_eq!(ours, theirs, "{path}");
    }
}

#[test]
fn what_is_found_is_as_it_came() {
    let numbers =
        r#"{"n": [1.50, 12345678901234567890, 1E400, -0], "t": "a\u00e9\n", "u": "\ud800"}"#;
    assert_eq!(
        shown(numbers, Format::Json, "$.n"),
        "[\n  1.50,\n  12345678901234567890,\n  1E400,\n  -0\n]"
    );
    assert_eq!(shown(numbers, Format::Json, "$.n[0]"), "1.50");
    // What can be several is a list, whatever it is.
    assert_eq!(
        shown(numbers, Format::Json, "$.n[1:2]"),
        "[\n  12345678901234567890\n]"
    );
    assert_eq!(shown(numbers, Format::Json, "$.t"), r#""a\u00e9\n""#);
    assert_eq!(texts(numbers, Format::Json, "$.t"), ["aé\n"]);
    assert_eq!(texts(numbers, Format::Json, "$.u"), ["\\ud800"]);
    assert_eq!(shown(numbers, Format::Json, "$.nothing"), "");
}

#[test]
fn a_long_number_is_compared_by_every_digit() {
    let ids = r#"[{"id": 9007199254740993}, {"id": 9007199254740992}, {"id": 9007199254740993.0}]"#;
    assert_eq!(
        texts(ids, Format::Json, "$[?@.id == $[0].id].id")[0],
        "9007199254740993"
    );
    let same = matches(ids, Format::Json, "$[?@.id == $[1].id]").unwrap();
    assert_eq!(same.len(), 2, "the one with a fraction is not exact");
}

#[test]
fn a_name_that_comes_twice_is_the_last_one() {
    let twice = r#"{"a": 1, "\u0061": 2, "b": {"a": 3, "a": 4}}"#;
    assert_eq!(texts(twice, Format::Json, "$.a"), ["2"]);
    assert_eq!(texts(twice, Format::Json, "$..a"), ["2", "4"]);
    assert_eq!(texts(twice, Format::Json, "$.*").len(), 3);
}

#[test]
fn values_one_after_another_are_each_a_root() {
    let lines = "{\"id\": 1}\n{\"id\": 2}\n";
    assert_eq!(texts(lines, Format::Json, "$.id"), ["1", "2"]);
    assert_eq!(shown(lines, Format::Json, "$.id"), "[\n  1,\n  2\n]");
}

#[test]
fn a_body_that_is_not_well_written_is_not_looked_in() {
    for text in [
        "",
        " ",
        "{",
        "[1,]",
        "[1 2]",
        "{\"a\" 1}",
        "{a: 1}",
        "[1]]",
        "[\"\\x\"]",
        "[01]",
        "[1}",
    ] {
        assert_eq!(
            matches(text, Format::Json, "$").unwrap_err(),
            NotFound::Malformed,
            "{text:?}"
        );
    }
    for text in ["", "a", "<a>", "<a></b>", "<a/><b/>", "<a b=c/>", "<x:a/>"] {
        assert_eq!(
            matches(text, Format::Xml, "/").unwrap_err(),
            NotFound::Malformed,
            "{text:?}"
        );
    }
}

#[test]
fn a_mistake_says_where_it_is() {
    for (path, at) in [
        ("a.b", 0),
        ("$.a[", 4),
        ("  $.a.", 6),
        ("$.a[?@.b = 1]", 9),
        ("$['a]", 2),
        ("$.a[?length(1) == 1 && lengthy]", 23),
    ] {
        let (found, mistake) = mistake(path, Format::Json);
        assert_eq!(mistake, Mistake::Written, "{path}");
        // The grammar says the furthest place that it understood.
        let found = found.unwrap_or_else(|| panic!("{path} has no place"));
        assert!(found.abs_diff(at) <= 2, "{path}: {found} and not {at}");
    }
    let function = |name: &str| Mistake::Function { name: name.into() };
    assert_eq!(
        mistake("$[?@.a == 'in(' && in(@.a, $.b)]", Format::Json),
        (Some(19), function("in"))
    );
    for (path, at) in [
        ("$[?length(@.a)]", 3),
        ("$[?count(@..*)]", 3),
        ("$[?@.a && length(@.*) < 3]", 10),
        ("$[?match(@.*, 'a')]", 3),
        ("$[?count('a') == 1]", 3),
    ] {
        assert_eq!(
            mistake(path, Format::Json),
            (Some(at), Mistake::Written),
            "{path}"
        );
    }
    assert_eq!(mistake(" ", Format::Json), (None, Mistake::Empty));
    assert_eq!(
        mistake(&"$".repeat(MAX_PATH + 1), Format::Json),
        (None, Mistake::TooLong)
    );

    for (path, at, expected) in [
        ("//[", 2, Mistake::Written),
        ("//a[", 4, Mistake::Written),
        ("//a]", 3, Mistake::Written),
        ("/a b", 3, Mistake::Written),
        ("//a[@b='c]", 7, Mistake::Written),
        ("//a[position(1)]", 4, Mistake::Written),
        ("count(//a, 1)", 0, Mistake::Written),
        ("//a[has(b)]", 4, function("has")),
        ("//a[@b=$c]", 7, Mistake::Variable),
        ("//under::a", 2, Mistake::Written),
        ("1 +", 3, Mistake::Written),
        ("  /a/", 5, Mistake::Written),
        ("$.store", 0, Mistake::Variable),
    ] {
        assert_eq!(mistake(path, Format::Xml), (Some(at), expected), "{path}");
    }
}

#[test]
fn every_kind_of_xpath_is_taken() {
    for path in [
        "/",
        "//entry",
        "/feed/entry[1]",
        "//*",
        "//m:*",
        "//@*",
        "//entry[@id = '2' and not(@no)]",
        "//entry[position() < last()]/title/text()",
        "//comment() | //processing-instruction('x') | //node()",
        "ancestor-or-self::node()/child::*",
        "count(//entry) div 2 * 3 mod 4 - -1",
        "(//entry)[2]/@id",
        "//div/div div 0.5",
        "string(//entry/@id)",
        "concat('a', \"b\", 1.5)",
        "../feed/./entry",
        "sum(//entry/@id) >= 3 or false()",
        "id('a')/b",
        "* * *",
    ] {
        let found = matches(FEED, Format::Xml, path);
        assert!(found.is_ok(), "{path}: {found:?}");
    }
}

#[test]
fn an_xpath_finds_what_it_says() {
    assert_eq!(xml("//@id"), ["1", "2"]);
    assert_eq!(xml("//m:thumb/@url"), ["a.png", "b.png"]);
    assert_eq!(xml("//@m:size"), ["3"]);
    assert_eq!(xml("//*[local-name()='title']"), ["One & only", "Two"]);
    assert_eq!(
        xml("//*[local-name()='title']/text()"),
        ["One & only", "Two"]
    );
    assert_eq!(xml("//plain"), ["text <raw> "]);
    assert_eq!(xml("count(//*[@id])"), ["2"]);
    assert_eq!(xml("//@id = 3"), ["false"]);
    assert_eq!(xml("//comment()").len(), 1);
    let of = |path| {
        texts(
            "<a><b x='1'><b x='2'/><c/></b><b x='3'><c/></b></a>",
            Format::Xml,
            path,
        )
    };
    assert_eq!(of("(//b)[2]/@x"), ["2"]);
    assert_eq!(of("(//b)[last()]/@x"), ["3"]);
    assert_eq!(of("(//b)[c][2]/@x"), ["3"]);
    assert_eq!(of("(//b)[@x > 1][1]/@x"), ["2"]);
    assert_eq!(of("(//b)[count(c)]/@x"), ["1"]);
    // Inside both of the first two, and once.
    assert_eq!(of("(//b | /a)//@x"), ["1", "2", "3"]);
    assert_eq!(of("(//b)[9]"), [""; 0]);
    assert_eq!(of("(//b)[0]/c"), [""; 0]);
    let of = |path| {
        texts(
            "<div mod='1'><?x a?><?y b?><div>2</div><or><and>3</and></or></div>",
            Format::Xml,
            path,
        )
    };
    assert_eq!(of("//div/div"), ["2"]);
    assert_eq!(of("/div/@mod"), ["1"]);
    assert_eq!(of("//div[2 div 2 = 1 and or/and]/div | //or"), ["2", "3"]);
    assert_eq!(of("(//div)[2]"), ["2"]);
    assert_eq!(of("(//div/or)[1]/and"), ["3"]);
    assert_eq!(of("name(//processing-instruction('y'))"), ["y"]);
    // Without a prefix it is an element of no namespace, as XPath says.
    assert_eq!(xml("//entry"), [""; 0]);
    let problem = matches(FEED, Format::Xml, "//a/no:b").unwrap_err();
    let name = "no".to_owned();
    assert_eq!(problem, NotFound::Prefix { name, at: 4 });
    assert_eq!(xml("//@xml:lang"), [""; 0]);
}

#[test]
fn what_an_xpath_finds_is_laid_out_one_after_another() {
    let text = "<a><b x='1'><c>t</c></b><b x='2'/><!--n--></a>";
    assert_eq!(
        shown(text, Format::Xml, "//b"),
        "<b x='1'>\n  <c>t</c>\n</b>\n<b x='2'/>"
    );
    assert_eq!(shown(text, Format::Xml, "//b/@x"), "1\n2");
    assert_eq!(
        shown(text, Format::Xml, "//c | //c/text() | //comment()"),
        "<c>t</c>\nt\n<!--n-->"
    );
    assert_eq!(shown(text, Format::Xml, "//d"), "");
}

/// A stack that ends closes the app, which no error can say.
#[test]
fn nothing_that_is_deep_ends_the_stack() {
    const DEEP: usize = 100_000;
    let deep = |open: &str, close: &str| format!("{}{}", open.repeat(DEEP), close.repeat(DEEP));
    let lists = deep("[", "]");
    assert_eq!(
        matches(&lists, Format::Json, "$..*").unwrap().len(),
        DEEP - 1
    );
    let two = format!("[{{\"a\": {lists}, \"b\": {lists}}}]");
    assert_eq!(
        matches(&two, Format::Json, "$[?@.a == @.b]").unwrap().len(),
        1
    );
    let place = body(&lists).way_to(Format::Json, 0, 3).unwrap().unwrap();
    assert_eq!(place.concat(), "$[0][0][0]");

    let tags = deep("<a>", "</a>");
    assert_eq!(
        matches(&tags, Format::Xml, "//a").unwrap_err(),
        NotFound::TooDeep
    );
    let near = format!("{}{}", "<a>".repeat(120), "</a>".repeat(120));
    assert_eq!(matches(&near, Format::Xml, "//a").unwrap().len(), 120);

    let many = 400;
    for (path, format) in [
        (
            format!("$[?{}@.a{}]", "(".repeat(many), ")".repeat(many)),
            Format::Json,
        ),
        (
            format!("${}{}", "[?@".repeat(many), "]".repeat(many)),
            Format::Json,
        ),
        (
            format!("{}1{}", "(".repeat(many), ")".repeat(many)),
            Format::Xml,
        ),
        (format!("{}1", "-".repeat(many)), Format::Xml),
        (
            format!("//a{}{}", "[a".repeat(many), "]".repeat(many)),
            Format::Xml,
        ),
    ] {
        assert_eq!(mistake(&path, format).1, Mistake::TooDeep, "{path}");
    }
    // As deep as they are taken, they run.
    let most = format!("$[?{}@.a{}]", "(".repeat(120), ")".repeat(120));
    assert_eq!(json(&most), [""; 0]);
    let most = format!("{}1{}", "(".repeat(30), ")".repeat(30));
    assert_eq!(xml(&most), ["1"]);
}

/// An XML can say that a word is a thousand others, and each of them a thousand more, or that it
/// is a file of this computer.
#[test]
fn an_xml_reads_nothing_else_and_does_not_grow() {
    let grows = r#"<!DOCTYPE a [<!ENTITY b "bbbbbbbbbbbbbbbbbbbb">
        <!ENTITY c "&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;">
        <!ENTITY d "&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;">
        <!ENTITY e "&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;">
        <!ENTITY f "&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;">]><a>&f;</a>"#;
    assert!(matches(grows, Format::Xml, "/a").is_err());

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("private.txt");
    std::fs::write(&file, "hunter1").unwrap();
    let address = url::Url::from_file_path(&file).unwrap();
    let outside = format!("<!DOCTYPE a [<!ENTITY b SYSTEM \"{address}\">]><a>&b;</a>");
    let found = matches(&outside, Format::Xml, "string(/a)");
    let said = found.map(|found| found.text(0).unwrap());
    assert!(!said.is_ok_and(|said| said.contains("hunter1")));
}

#[test]
fn a_search_stops_when_it_is_told_to() {
    let stopped = Stop::default();
    stopped.stop();
    let long = format!("[{}0]", "[1, 2], ".repeat(20_000));
    let slow = BodyPath::read(
        "$[?count($..*[?@ == 7]) == count($..*[?@ == @])]",
        Format::Json,
    )
    .unwrap();
    assert_eq!(
        body(&long).matches(&slow, &stopped).unwrap_err(),
        NotFound::Stopped
    );

    // While it is looking.
    let forever = format!("[{}]", [long.as_str(); 4].join(","));
    let endless = "$..[?count($..[?@ > 1]) == count(@..[?@ > 1])]..[?@..*]";
    let endless = BodyPath::read(endless, Format::Json);
    let (body, stop) = (body(&forever), Stop::default());
    let path = endless.unwrap();
    let other = stop.clone();
    let looking = std::thread::spawn(move || body.matches(&path, &other).map(|found| found.len()));
    std::thread::sleep(Duration::from_millis(100));
    let since = Instant::now();
    stop.stop();
    let ended = looking.join().unwrap();
    assert!(since.elapsed() < Duration::from_secs(5));
    // A quick computer may have ended before.
    assert!(matches!(ended, Err(NotFound::Stopped) | Ok(_)), "{ended:?}");

    let laid_out = matches(&long, Format::Json, "$[*]")
        .unwrap()
        .laid_out(&stopped);
    assert_eq!(laid_out.unwrap_err(), NotFound::Stopped);
}

#[test]
fn a_path_that_finds_without_end_is_left() {
    let list = format!("[{}0]", "0, ".repeat(5_000));
    let path = format!("$[{}*][*]", "*,".repeat(950));
    let nested = format!("[{list}, {list}, {list}, {list}, {list}]");
    let found = matches(&nested, Format::Json, &path);
    assert_eq!(found.unwrap_err(), NotFound::TooMany);
}

/// Every place of a body, as it came and laid out.
fn every_way(text: &str, format: Format, mut each: impl FnMut(&Body, u64, usize, &str)) {
    let came = body(text);
    for body in [came.laid_out(format).unwrap(), came] {
        for row in 0..body.rows() {
            let shown = &body.window(row, 1).unwrap()[0].text;
            for column in 0..=shown.encode_utf16().count() {
                let Some(way) = body.way_to(format, row, column).unwrap() else {
                    continue;
                };
                each(&body, row, column, &way.concat());
            }
        }
    }
}

#[test]
fn the_way_to_a_place_is_a_path_that_finds_it() {
    let mut ways = Vec::new();
    every_way(SHOP, Format::Json, |body, row, column, way| {
        let path = BodyPath::read(way, Format::Json).unwrap_or_else(|it| panic!("{way}: {it:?}"));
        let found = body.matches(&path, &Stop::default()).unwrap();
        assert_eq!(found.len(), 1, "{way}");
        let Found::Json { places, .. } = &found.found else {
            panic!()
        };
        let at = body.offset_at(row, column).unwrap().unwrap();
        // In its name it is before the value.
        assert!(at < u64::from(places[0].end), "{way}");
        ways.push(way.to_owned());
    });
    for way in [
        "$",
        "$.store.book[3].isbn",
        "$['a\\'b\\\\'].é[1][1][0]",
        "$.none",
    ] {
        assert!(ways.iter().any(|it| it == way), "{way}");
    }

    ways.clear();
    every_way(FEED, Format::Xml, |body, row, column, way| {
        let path = BodyPath::read(way, Format::Xml).unwrap_or_else(|it| panic!("{way}: {it:?}"));
        let found = body.matches(&path, &Stop::default()).unwrap();
        assert_eq!(found.len(), 1, "{way}");
        if let Found::Xml(pieces) = &found.found
            && let Piece::Markup(place) = &pieces[0]
        {
            let at = body.offset_at(row, column).unwrap().unwrap();
            assert!(place.contains(&(at as usize)), "{way}");
        }
        ways.push(way.to_owned());
    });
    let entry = "/*[local-name()='feed']/*[local-name()='entry'][2]";
    for way in [
        entry.to_owned(),
        format!("{entry}/@id"),
        format!("{entry}/m:thumb/@m:size"),
        "/*[local-name()='feed']/*[local-name()='other']/*[local-name()='thumb']".to_owned(),
        "/*[local-name()='feed']/*[local-name()='other']/plain".to_owned(),
    ] {
        assert!(ways.contains(&way), "{way}");
    }
}

#[test]
fn a_place_is_counted_as_a_page_does() {
    let text = "{\"a\": \"😀é\", \"b\": 1}";
    let body = body(text);
    let way = |column| {
        body.way_to(Format::Json, 0, column)
            .unwrap()
            .unwrap()
            .concat()
    };
    // The picture takes two of what a page counts, and four bytes.
    assert_eq!(
        (way(10), way(13), way(18), way(500)),
        ("$.a".into(), "$.b".into(), "$.b".into(), "$".into())
    );
    assert_eq!(body.way_to(Format::Json, 9, 0).unwrap(), None);
    let broken = Body::of(b"<a>\xff\xff\xff<b>c</b></a>").unwrap();
    assert_eq!(
        broken.way_to(Format::Xml, 0, 8).unwrap().unwrap().concat(),
        "/a/b"
    );
}

/// What the library says when it has looked enough is a text, and is told by it.
#[test]
fn the_library_still_says_when_it_has_looked_enough() {
    let document = uppsala::parse("<a><b/><b/><b/></a>").unwrap();
    let evaluator = uppsala::XPathEvaluator::new().with_max_node_visits(1);
    let error = evaluator
        .evaluate(&document, document.root(), "//b//b")
        .unwrap_err();
    assert!(error.to_string().contains(xml::SPENT), "{error}");
}

/// Of 50 MB in under a second, in a build as the one that is given to people:
/// `cargo test --release -p spelaionapi-core paths -- --ignored --nocapture`.
#[test]
#[ignore = "it measures, and a debug build is slow"]
fn a_long_body_is_answered_in_under_a_second() {
    let one = |id: usize| json!({"id": id, "name": format!("user {id}"), "tags": [1, 2], "in": {"x": null, "price": id % 97}});
    let mut text = String::from("[");
    let mut id = 0;
    while text.len() < 50 * 1024 * 1024 {
        text.push_str(&one(id).to_string());
        text.push(',');
        id += 1;
    }
    text.push_str("0]");
    let long = body(&text);
    for path in [
        "$[1000].name",
        "$[*].id",
        "$..name",
        "$[?@.in.price > 95].name",
        "$..[?@.price == 3]",
        "$..*",
    ] {
        let path_read = BodyPath::read(path, Format::Json).unwrap();
        let since = Instant::now();
        let found = long.matches(&path_read, &Stop::default()).unwrap();
        let looked = since.elapsed();
        let made = found.laid_out(&Stop::default()).unwrap();
        println!(
            "{path}: {} found in {looked:?}, laid out {:?}, {} rows",
            found.len(),
            since.elapsed(),
            made.rows()
        );
        if path != "$..*" {
            assert!(since.elapsed() < Duration::from_secs(1), "{path}");
        }
    }
    let since = Instant::now();
    long.way_to(Format::Json, long.rows() - 1, 5).unwrap();
    println!("the way to a place: {:?}", since.elapsed());
}
