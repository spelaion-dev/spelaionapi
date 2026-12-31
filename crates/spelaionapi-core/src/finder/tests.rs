use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;
use crate::collections::{Body, Content, Request, Row};
use crate::folders::Folders;

struct Person {
    dir: tempfile::TempDir,
}

const SECRET: &str = "hunter2-of-somebody";
/// One that is known by its shape, wherever it is.
const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: crate::real_folder::real_folder(),
        };
        for (file, text) in [
            (
                "me/apis/shop/_folder.toml",
                "schema_version = 1\nname = \"Shop\"\nbase_url = \"https://api.shop.example/v2\"\nheaders = [{ name = \"X-Requested-By\", value = \"{{api_user}}\" }]\n",
            ),
            (
                "me/apis/shop/orders/search.toml",
                "schema_version = 1\nname = \"Search orders\"\nmethod = \"GET\"\nurl = \"/customers/{customer}/orders\"\nquery = [{ name = \"status\", value = \"open\" }]\nheaders = [{ name = \"Accept\", value = \"application/json\" }]\n[path]\ncustomer = \"42\"\n",
            ),
            (
                "me/apis/shop/orders/create.toml",
                "schema_version = 1\nname = \"Create an order\"\nmethod = \"POST\"\nurl = \"/orders\"\n[body]\ntype = \"json\"\ntext = '''\n{\n  \"Customer\": 42,\n  \"requested_by\": \"{{api_user}}\"\n}\n'''\n",
            ),
            (
                "me/apis/shop/reorder.toml",
                "schema_version = 1\nmethod = \"PATCH\"\nurl = \"https://other.example/reorder\"\n",
            ),
            (
                "me/apis/shop/broken.toml",
                "schema_version = 1\nmethod = 7\n",
            ),
            (
                "me/environments/production.toml",
                "schema_version = 1\nname = \"Production orders\"\n[variables]\nbase = \"https://api.shop.example\"\n",
            ),
        ] {
            person.write(file, text);
        }
        person
    }

    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.at(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn folders(&self) -> Folders {
        Folders::new(&self.at("me"))
    }

    fn finder(&self) -> Finder {
        self.finder_by("me")
    }

    /// The one of the person whose folder is reached by `me`.
    fn finder_by(&self, me: &str) -> Finder {
        let folders = Folders::new(&self.at(me));
        let mut finder = Finder::new(&self.at(me), folders.load_requests());
        finder.set_environments(&folders.load_environments());
        finder
    }

    fn names(&self, text: &str, last_used: &[Target]) -> Vec<String> {
        let found = self.finder().by_name(text, last_used);
        assert_eq!(found.total, found.first.len());
        found.first.into_iter().map(|seen| seen.name).collect()
    }

    /// Where `text` is inside: who has it, in which part and in which line.
    fn inside(&self, text: &str) -> Vec<(String, Part, String)> {
        self.inside_by("me", text)
    }

    fn inside_by(&self, me: &str, text: &str) -> Vec<(String, Part, String)> {
        let found = self.finder_by(me).inside(text, &[]);
        assert_eq!(found.total, found.first.len());
        let each = found.first.into_iter();
        each.map(|(seen, place)| (seen.name, place.part, place.line))
            .collect()
    }
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut made = std::process::Command::new("cmd");
        let made = made.args(["/C", "mklink", "/J"]);
        let made = made.args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")));
        assert!(made.output().unwrap().status.success());
    }
}

fn request(id: &str) -> Target {
    Target::Request(id.to_owned())
}

#[test]
fn everything_is_found_by_its_name_method_address_or_folder() {
    let person = Person::new();
    for (text, expected) in [
        ("create", vec!["Create an order"]),
        ("CREATE an", vec!["Create an order"]),
        ("patch", vec!["reorder"]),
        // The address is whole, with what its folder gives.
        ("shop.example customers", vec!["Search orders"]),
        ("other.example", vec!["reorder"]),
        // Its folder and its method, in any order.
        ("post orders", vec!["Create an order"]),
        ("post shop", vec!["Create an order"]),
        ("production", vec!["Production orders"]),
        // Its file does not load, but it is there.
        ("broken", vec!["broken"]),
        ("nothing has this", vec![]),
        // No word goes from the end of a text to the next.
        ("shoporders", vec![]),
    ] {
        assert_eq!(person.names(text, &[]), expected, "{text}");
    }
    let found = person.finder().by_name("search", &[]);
    let expected = Seen {
        target: request("shop/orders/search"),
        name: "Search orders".to_owned(),
        above: vec!["Shop".to_owned(), "orders".to_owned()],
        sends: Some(Sends {
            method: "GET".to_owned(),
            address: "https://api.shop.example/v2/customers/{customer}/orders".to_owned(),
        }),
    };
    assert_eq!(found.first, [expected]);
}

#[test]
fn the_ones_that_are_more_like_it_go_first() {
    let person = Person::new();
    // Its name starts so, a word of it does, and it has it in the middle.
    assert_eq!(
        person.names("order", &[]),
        [
            "orders",
            "Create an order",
            "Search orders",
            "Production orders",
            "reorder",
        ]
    );
    let names = person.names("orders", &[]);
    assert_eq!(names[0], "orders");
    assert_eq!(names.last().unwrap(), "Create an order");
}

#[test]
fn the_last_ones_used_go_first() {
    let person = Person::new();
    let used = [
        request("shop/reorder"),
        // One that is not there any more is nothing.
        request("shop/gone"),
        Target::Environment("production".to_owned()),
        // The same id, but of a request.
        request("shop/orders"),
    ];
    let names = person.names("order", &used);
    assert_eq!(names[..3], ["reorder", "Production orders", "orders"]);
    // With nothing written, all there is.
    let names = person.names("  ", &used);
    assert_eq!(names[..3], ["reorder", "Production orders", "Shop"]);
    assert_eq!(names.len(), 7);
}

#[test]
fn it_goes_on_with_what_is_there_now() {
    let person = Person::new();
    let mut finder = person.finder();
    assert_eq!(finder.inside("accept", &[]).total, 1);
    fs::remove_file(person.at("me/apis/shop/orders/search.toml")).unwrap();
    person.write("me/environments/staging.toml", "schema_version = 1\n");
    let folders = person.folders();
    finder.set_requests(folders.load_requests());
    assert_eq!(finder.inside("accept", &[]).total, 0);
    assert_eq!(finder.by_name("search", &[]).total, 0);
    // It still has the environments that it had.
    assert_eq!(finder.by_name("production", &[]).total, 1);
    assert_eq!(finder.by_name("staging", &[]).total, 0);
    finder.set_environments(&folders.load_environments());
    assert_eq!(finder.by_name("staging", &[]).total, 1);
}

#[test]
fn what_is_used_is_kept_for_the_next_time() {
    let person = Person::new();
    let used = LastUsed::new(&person.at("me"));
    assert_eq!(used.read(), []);
    let production = Target::Environment("production".to_owned());
    for target in [
        request("shop/reorder"),
        production.clone(),
        Target::Folder("shop".to_owned()),
        request("shop/reorder"),
    ] {
        used.add(target).unwrap();
    }
    let expected = [
        request("shop/reorder"),
        Target::Folder("shop".to_owned()),
        production,
    ];
    assert_eq!(LastUsed::new(&person.at("me")).read(), expected);
    for n in 0..60 {
        used.add(request(&format!("shop/{n}"))).unwrap();
    }
    let kept = used.read();
    assert_eq!(kept.len(), 50);
    assert_eq!(kept[0], request("shop/59"));
}

#[test]
fn what_is_used_at_the_same_time_is_all_kept() {
    let person = Person::new();
    let used = LastUsed::new(&person.at("me"));
    std::thread::scope(|scope| {
        for n in 0..20 {
            let used = &used;
            scope.spawn(move || used.add(request(&format!("shop/{n}"))).unwrap());
        }
    });
    assert_eq!(used.read().len(), 20);
}

#[test]
fn a_file_of_the_last_used_that_is_not_known_is_left_as_it_is() {
    let person = Person::new();
    let used = LastUsed::new(&person.at("me"));
    for text in ["schema_version = 2\nused = 3\n", "not even toml"] {
        person.write("me/api/last-used.toml", text);
        assert_eq!(used.read(), []);
        used.add(request("shop/reorder")).unwrap();
        let now = fs::read_to_string(person.at("me/api/last-used.toml")).unwrap();
        assert_eq!(now, text);
    }
}

#[test]
fn what_is_written_inside_is_found_with_its_place() {
    let person = Person::new();
    let of = |name: &str, part, line: &str| (name.to_owned(), part, line.to_owned());
    for (text, expected) in [
        (
            "accept",
            vec![of(
                "Search orders",
                Part::Header,
                "Accept: application/json",
            )],
        ),
        // As it is: not its words.
        ("json accept", vec![]),
        (
            "status=OPEN",
            vec![of("Search orders", Part::Parameter, "status=open")],
        ),
        // What a folder gives is of the folder, and not of each request below it.
        (
            "{{api_user}}",
            vec![
                of("Shop", Part::Header, "X-Requested-By: {{api_user}}"),
                of(
                    "Create an order",
                    Part::Body,
                    "\"requested_by\": \"{{api_user}}\"",
                ),
            ],
        ),
        (
            "customer",
            vec![
                of(
                    "Search orders",
                    Part::Address,
                    "/customers/{customer}/orders",
                ),
                of("Create an order", Part::Body, "\"Customer\": 42,"),
            ],
        ),
        ("", vec![]),
        ("  ", vec![]),
    ] {
        let mut found = person.inside(text);
        let mut expected = expected;
        found.sort_by(|a, b| a.0.cmp(&b.0));
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(found, expected, "{text}");
    }
    let found = person
        .finder()
        .inside("customer", &[request("shop/orders/create")]);
    assert_eq!(found.first[0].0.name, "Create an order");
    let (_, place) = &found.first[1];
    assert_eq!(place.others, 1);
}

/// One that is written encoded is found by what its table shows.
#[test]
fn a_parameter_is_found_by_what_it_says() {
    let person = Person::new();
    person.write(
        "me/apis/shop/marked.toml",
        &format!(
            "schema_version = 1\nmethod = \"GET\"\nurl = \"http://a\"\nquery = [{{ name = \"filter%5Bcolor%5D\", value = \"dark%2Cred\", encoded = true }}, {{ name = \"api%5Fkey\", value = \"{SECRET}\", encoded = true }}]\n"
        ),
    );
    let expected = (
        "marked".to_owned(),
        Part::Parameter,
        "filter[color]=dark,red".to_owned(),
    );
    for text in ["filter[color]", "dark,red", "color]=dark"] {
        assert_eq!(
            person.inside(text),
            std::slice::from_ref(&expected),
            "{text}"
        );
    }
    for text in ["%5bcolor", "dark%2c", SECRET] {
        assert_eq!(person.inside(text), [], "{text}");
    }
    let [(_, _, line)] = &person.inside("api_key")[..] else {
        panic!("its name is no secret");
    };
    assert!(!line.contains("hunter2"), "{line}");
}

#[test]
fn a_long_line_is_shown_around_what_is_found() {
    let person = Person::new();
    let long = format!("{}İé NEEDLE {}", "a".repeat(5000), "b".repeat(5000));
    let text = format!(
        "schema_version = 1\nmethod = \"POST\"\nurl = \"http://a\"\n[body]\ntype = \"text\"\ntext = \"\"\"first\n{long}\"\"\"\n"
    );
    person.write("me/apis/shop/long.toml", &text);
    let found = person.inside("needle");
    let [(_, Part::Body, line)] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert!(line.contains("NEEDLE bbb"), "{line}");
    assert!(line.starts_with("…aaa") && line.ends_with("bbb…"), "{line}");
    assert!(line.chars().count() < 130, "{line}");
}

#[test]
fn what_looks_to_be_secret_is_neither_found_nor_shown() {
    let person = Person::new();
    person.write(
        "me/apis/shop/secrets.toml",
        &format!(
            "schema_version = 1\ndescription = \"password={SECRET}\"\nmethod = \"POST\"\nurl = \"https://a.example/x/{TOKEN}\"\nquery = [{{ name = \"api_key\", value = \"{SECRET}\" }}]\nheaders = [{{ name = \"Authorization\", value = \"Bearer {SECRET}\", description = \"token: {SECRET}\" }}, {{ name = \"Cookie\", value = \"session={SECRET}\" }}, {{ name = \"X-Needle\", value = \"1\" }}]\n[body]\ntype = \"json\"\ntext = '{{\"password\": \"{SECRET}\", \"needle\": 1}}'\n"
        ),
    );
    person.write(
        "me/apis/shop/form.toml",
        &format!(
            "schema_version = 1\nmethod = \"POST\"\nurl = \"http://a\"\n[body]\ntype = \"multipart\"\nparts = [{{ name = \"password\", value = \"{SECRET}\", description = \"password={SECRET}\" }}, {{ name = \"f\", file = \"body.json\" }}]\n"
        ),
    );
    person.write(
        "me/apis/shop/body.json",
        &format!("{{\"client_secret\": \"{SECRET}\", \"in_file\": \"needle\"}}"),
    );
    person.write(
        "me/apis/shop/given/_folder.toml",
        &format!(
            "schema_version = 1\nbase_url = \"https://a.example/{TOKEN}\"\ndescription = \"password={SECRET}\"\nheaders = [{{ name = \"X-Api-Key\", value = \"{SECRET}\" }}]\n"
        ),
    );
    person.write(
        "me/apis/shop/given/one.toml",
        "schema_version = 1\nmethod = \"GET\"\nurl = \"/one\"\n",
    );
    person.write(
        "me/environments/other.toml",
        &format!("schema_version = 1\n[variables]\npassword = \"{SECRET}\"\n"),
    );
    // Its parts load: what is not found is not found for being hidden.
    assert_eq!(person.names("secrets", &[]), ["secrets"]);
    assert_eq!(person.names("a.example/x", &[]), ["secrets"]);
    assert_eq!(person.names("get a.example one", &[]), ["one"]);
    assert_eq!(person.inside("x-needle").len(), 1);
    assert_eq!(person.inside("in_file").len(), 1);

    let finder = person.finder();
    for text in [
        SECRET,
        "hunter2",
        "of-somebody",
        &SECRET.to_uppercase(),
        TOKEN,
        "ghp_abc",
    ] {
        assert_eq!(finder.inside(text, &[]).total, 0, "{text}");
        assert_eq!(finder.by_name(text, &[]).total, 0, "{text}");
    }
    for text in [
        "a.example",
        "api_key",
        "x-api-key",
        "bearer",
        "session",
        "password",
        "token",
        "secret",
        "needle",
        "body.json",
    ] {
        let found = format!(
            "{:?} {:?}",
            finder.inside(text, &[]),
            finder.by_name(text, &[])
        );
        assert!(!found.contains("hunter2"), "{text}: {found}");
        assert!(!found.contains("ghp_"), "{text}: {found}");
    }
    // A secret that is left to a variable is no secret: who uses it is found.
    person.write(
        "me/apis/shop/uses.toml",
        "schema_version = 1\nmethod = \"GET\"\nurl = \"http://a\"\n[auth]\ntype = \"bearer\"\ntoken = \"{{api_token}}\"\n",
    );
    let expected = (
        "uses".to_owned(),
        Part::Auth,
        "Bearer {{api_token}}".to_owned(),
    );
    assert_eq!(person.inside("api_token"), [expected]);
}

#[test]
fn only_the_body_files_of_the_collection_are_read() {
    let person = Person::new();
    let key = person.at("home/id_rsa");
    person.write("home/id_rsa", "needle of a key");
    person.write("me/apis/other/theirs.json", "needle of another collection");
    person.write("me/apis/shop/orders/mine.json", "first\nneedle of mine");
    person.write("me/apis/shop/orders/files/deep.json", "needle of a folder");
    // Outside, by a link that is in the collection.
    let link = person.at("me/apis/shop/orders/linked");
    link_folder(&link, &person.at("home"));
    person.write("me/apis/shop/orders/big.json", &"needle ".repeat(100_000));
    fs::write(
        person.at("me/apis/shop/orders/no-text.bin"),
        b"needle \xff\xfe",
    )
    .unwrap();
    let whole = key.display().to_string().replace('\\', "/");
    for (name, file) in [
        ("whole", whole.as_str()),
        ("up", "../../../../home/id_rsa"),
        ("theirs", "../../other/theirs.json"),
        ("mine", "mine.json"),
        ("deep", "files/deep.json"),
        ("linked", "linked/id_rsa"),
        ("big", "big.json"),
        ("no-text", "no-text.bin"),
        ("gone", "gone.json"),
        ("folder", "."),
    ] {
        person.write(
            &format!("me/apis/shop/orders/{name}.toml"),
            &format!("schema_version = 1\nmethod = \"POST\"\nurl = \"http://a\"\n[body]\ntype = \"file\"\nfile = \"{file}\"\n"),
        );
    }
    let of = |name: &str, line: &str| (name.to_owned(), Part::BodyFile, line.to_owned());
    let expected = [
        of("deep", "needle of a folder"),
        of("mine", "needle of mine"),
    ];
    assert_eq!(person.inside("needle"), expected);
    // Their own folder can be behind a link, itself or one that it is in: `~/.config` often is.
    link_folder(&person.at("me-too"), &person.at("me"));
    link_folder(&person.at("above"), person.dir.path());
    for me in ["me-too", "above/me"] {
        assert_eq!(person.inside_by(me, "needle"), expected, "{me}");
    }
    // Its name is written in the request: that is found, wherever the file is.
    assert_eq!(person.inside("theirs.json").len(), 1);
}

#[test]
fn what_is_of_a_team_says_so_and_has_its_whole_id() {
    let person = Person::new();
    person.write(
        "repo/.spelaion/apis/billing/pay.toml",
        "schema_version = 1\nmethod = \"POST\"\nurl = \"http://a/pay\"\nheaders = [{ name = \"X-Team\", value = \"1\" }]\n",
    );
    person.write(
        "repo/.spelaion/apis/billing/theirs.toml",
        "schema_version = 1\nmethod = \"POST\"\nurl = \"http://a/\"\n[body]\ntype = \"file\"\nfile = \"../../../../home/id_rsa\"\n",
    );
    person.write(
        "repo/.spelaion/environments/staging.toml",
        "schema_version = 1\nname = \"Staging\"\n",
    );
    person.write("home/id_rsa", "a key");
    let team = person.folders().open(&person.at("repo")).unwrap();
    let finder = person.finder();
    let one = |text: &str| {
        let found = finder.by_name(text, &[]);
        assert_eq!(found.total, 1, "{text}: {found:?}");
        found.first.into_iter().next().unwrap()
    };
    let pay = one("post pay");
    assert_eq!(pay.target, Target::Request(team.id_of("billing/pay")));
    assert_eq!(pay.above, ["repo", "billing"]);
    let staging = one("staging");
    assert_eq!(staging.target, Target::Environment(team.id_of("staging")));
    assert_eq!(staging.above, ["repo"]);
    // The whole folder, first, for its name.
    let found = finder.by_name("repo", &[]);
    assert_eq!(found.first[0].target, Target::Folder(team.id()));
    let found = finder.inside("x-team", &[]);
    assert_eq!(found.first[0].0, pay);
    assert_eq!(finder.inside("a key", &[]).total, 0);
}

/// 5,000 requests, more than almost anybody has. The times are of a build with no optimizations, on
/// the slowest machine that runs the tests: the real ones are many times shorter.
#[test]
fn five_thousand_requests_are_searched_as_somebody_types() {
    let person = Person::new();
    let body = "{ \"customer\": 42, \"lines\": [1, 2, 3] }\n".repeat(20);
    let request = |n: usize| {
        let mut says = Request::new("POST", format!("https://api.example/things/{n}"));
        says.name = Some(format!("Request number {n}"));
        says.headers = vec![Row::new("X-Number", n.to_string())];
        says.body = Some(Body::Json(Content::Text {
            text: body.clone(),
            variables: true,
        }));
        RequestEntry {
            id: format!("big/request-{n}"),
            file: PathBuf::new(),
            content: Ok(says),
        }
    };
    let big = Folder {
        id: "big".to_owned(),
        path: PathBuf::new(),
        defaults: Defaults::None,
        folders: Vec::new(),
        requests: (0..5_000).map(request).collect(),
    };
    let folders = person.folders();
    let mut requests = folders.load_requests();
    requests.own.collections = vec![big];
    let time = |what: &str, most: u64, work: &dyn Fn() -> usize, total: usize| {
        let started = Instant::now();
        assert_eq!(work(), total, "{what}");
        let took = started.elapsed();
        println!("{what}: {took:?}");
        assert!(took < Duration::from_millis(most), "{what} took {took:?}");
    };
    let started = Instant::now();
    let finder = Finder::new(&person.at("me"), requests);
    println!("getting ready: {:?}", started.elapsed());
    let names = |text: &str| finder.by_name(text, &[]).total;
    time("one letter", 1_000, &|| names("q"), 5_000);
    time("a name", 1_000, &|| names("request number 4999"), 1);
    time("an address", 1_000, &|| names("things/499"), 11);
    let inside = |text: &str| finder.inside(text, &[]).total;
    time(
        "inside, the first time",
        60_000,
        &|| inside("x-number: 4999"),
        1,
    );
    time("inside", 2_000, &|| inside("x-number: 4998"), 1);
    time("inside, all of them", 2_000, &|| inside("lines"), 5_000);
    time("inside, none", 2_000, &|| inside("nobody wrote this"), 0);
}
