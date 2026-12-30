use std::collections::BTreeSet;

use serde_json::{Value as Json, json};

use super::*;
use crate::importing::ReadFiles;
use crate::importing::tests::sent::{Disk, all, at_first, read, requests, whats};
use crate::postman::SecretsGo;

/// Every secret that the HAR of Chrome has, as it is, and the pieces that would be enough.
const OF_CHROME: [&str; 24] = [
    "s%3Aq8ZtX2vLw0RkN4bYp7Jc.Hd91+Mf/3aGe",
    "s:q8ZtX2vLw0RkN4bYp7Jc.Hd91+Mf/3aGe",
    "q8ZtX2vLw0RkN4bYp7Jc",
    "Hd91",
    "eyJhbGciOiJub25lIn0",
    "aW52ZW50ZWQtc2lnbmF0dXJl",
    "rT7yUq29LmZx04KdVb8s",
    "0AfInv3ntedC0de77xYz",
    "Qm7vN0invented5gT",
    "p\"ass\\wörd-77",
    "wörd-77",
    "w%C3%B6rd-77",
    "4471",
    "csrf-first-01",
    "csrf-second-02",
    "dev-secret-0042",
    "inner-tok-9",
    "7f1c9a44e0b2d8536a9e0c1b2d3f4a5b",
    "Tr0ub4dor",
    "YW5hOlRyMHVi",
    "cs-form-55",
    "multi-key-31",
    "../id_rsa",
    "{{api_token}}",
];

const OF_FIREFOX: [&str; 2] = ["n0t4re4lsess1on", "f1refox-p4ss"];

/// All that a window is given of what was read.
fn shown(read: &ReadFiles, chosen: &BTreeSet<usize>) -> String {
    let import = read.import(chosen);
    format!(
        "{:?} {:?} {:?} {:?} {:?}",
        read.sent(),
        read.forgotten(chosen),
        import.collections(),
        import.environments(),
        import.left_out,
    )
}

#[test]
fn no_secret_of_a_har_is_in_what_is_written_nor_in_what_is_shown() {
    for (name, secrets) in [
        ("chrome.har", OF_CHROME.as_slice()),
        ("firefox.har", OF_FIREFOX.as_slice()),
    ] {
        let read = read(name);
        for chosen in [all(&read), at_first(&read)] {
            let import = read.import(&chosen);
            assert!(!import.has_secrets_to_keep());
            // The keychain of this one gives an error if something is kept there.
            let files = Disk::of(&import).files();
            assert!(files.len() > 4);
            for secret in secrets {
                for (path, says) in &files {
                    assert!(!path.contains(secret), "{secret} is in the name {path}");
                    assert!(!says.contains(secret), "{secret} is in {path}:\n{says}");
                }
                let shown = shown(&read, &chosen);
                assert!(!shown.contains(secret), "{secret} is shown:\n{shown}");
            }
        }
    }
}

#[test]
fn the_requests_of_chrome_arrive_as_they_were_sent_but_for_their_secrets() {
    let read = read("chrome.har");
    let import = read.import(&at_first(&read));
    let found = requests(&import);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "/v2/login",
            "/v2/orders",
            "/v2/orders/550e8400-e29b-41d4-a716-446655440000/notes",
            "/v2/reset/…/…",
            "/charge",
            "/receipt",
            "/go",
            "/account",
            "/js/app.js",
        ]
    );
    let (_, orders) = &found[1];
    assert_eq!(orders.method, "GET");
    assert_eq!(orders.url, "/v2/orders");
    let row = |rows: &[Row], name: &str| {
        let own = rows.iter().find(|row| row.name == name);
        own.and_then(|row| row.value.clone()).unwrap_or_default()
    };
    assert_eq!(row(&orders.query, "page"), "2");
    assert_eq!(
        row(&orders.headers, "authorization"),
        "Bearer {{authorization_api.shop.example}}"
    );
    assert_eq!(
        row(&orders.headers, "cookie"),
        "{{Cookie_api.shop.example}}"
    );
    assert_eq!(row(&orders.headers, "accept"), "application/json");
    for name in [":authority", "referer", "sec-ch-ua", "accept-encoding"] {
        assert_eq!(row(&orders.headers, name), "", "{name}");
    }
    // The token that changed is one variable, and what the login answered is where it was sent.
    let (_, notes) = &found[2];
    let csrf = "{{x-csrf-token_api.shop.example}}";
    assert_eq!(row(&orders.headers, "x-csrf-token"), csrf);
    assert_eq!(row(&notes.headers, "x-csrf-token"), csrf);
    let device = row(&notes.headers, "x-device");
    assert!(device.starts_with("{{secret_"), "{device}");
    let Some(Body::Json(Content::Text {
        text,
        variables: true,
    })) = &notes.body
    else {
        panic!("{:?}", notes.body);
    };
    assert!(
        text.contains("Leave it at the door") && text.contains(&device),
        "{text}"
    );
    assert!(text.contains(r"{\u007bapi_token}}"), "{text}");
    let (_, login) = &found[0];
    let Some(Body::Json(Content::Text { text, .. })) = &login.body else {
        panic!("{:?}", login.body);
    };
    let says: Json = serde_json::from_str(&text.replace(": {{", ": \"{{").replace("}},", "}}\","))
        .unwrap_or_default();
    assert!(
        text.contains("ana@shop.example") && text.contains("password_api.shop.example"),
        "{text} {says}"
    );
    let (_, go) = &found[6];
    let rows: Vec<&str> = go.query.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        rows,
        ["to"],
        "a secret that is a name, and a `{{{{` that was a text"
    );
}

#[test]
fn what_is_not_there_is_told() {
    let read = read("chrome.har");
    let import = read.import(&at_first(&read));
    let whats = whats(&import);
    let one = |name: &str| name.to_owned();
    for what in [
        What::RequestKind(one("wss")),
        What::BrowserHeader(one("referer")),
        What::BrowserHeader(one("sec-ch-ua")),
        What::LiteralBraces(one("q")),
        What::Row(one("…")),
        What::File(one("id_rsa")),
    ] {
        let times = whats.iter().filter(|own| ***own == what).count();
        assert_eq!(times, 1, "{what:?} in {whats:?}");
    }
}

#[test]
fn neither_images_nor_style_sheets_arrive_until_they_are_chosen() {
    for (name, left) in [("chrome.har", vec![1, 2]), ("firefox.har", vec![1, 2])] {
        let read = read(name);
        let sent = read.sent();
        let off = sent.iter().enumerate().filter(|(_, one)| !one.is_chosen);
        let off: Vec<usize> = off.map(|(at, _)| at).collect();
        assert_eq!(off, left, "{name}");
        assert_eq!(sent[1].kind, Kind::Style);
        assert_eq!(sent[2].kind, Kind::Image);
    }
    let read = read("chrome.har");
    let only = read.import(&BTreeSet::from([4]));
    assert_eq!(only.collections()[0].requests, 1);
    assert_eq!(only.collections()[0].folders, 0, "of one server alone");
    let nothing = read.import(&BTreeSet::new());
    assert!(nothing.collections.is_empty() && nothing.environments.is_empty());
}

#[test]
fn the_secrets_are_counted_by_the_server_that_they_were_sent_to() {
    let read = read("firefox.har");
    let count = |chosen: &[usize]| -> Vec<(String, usize)> {
        let chosen = chosen.iter().copied().collect();
        let all = read.forgotten(&chosen).into_iter();
        all.map(|one| (one.server, one.secrets)).collect()
    };
    let server = "www.shop.example".to_owned();
    assert_eq!(count(&[0]), [(server.clone(), 1)], "its cookies");
    assert_eq!(count(&[0, 3]), [(server, 2)], "and a password");
    assert_eq!(count(&[]), []);
    let import = read.import(&BTreeSet::from([0, 3]));
    let names = import.environments()[0].secrets.join(" ");
    assert_eq!(names, "Cookie_www.shop.example password_www.shop.example");
    let environment = Disk::of(&import).environment("firefox");
    assert_eq!(environment.matches("secret = \"prompt\"").count(), 2);
}

/// A HAR with one request.
fn one(request: Json) -> (Recorded, Import) {
    let says = json!({ "log": { "entries": [{ "request": request }] } });
    let read = match Recorded::read("one", &says) {
        Ok(read) => read,
        Err(error) => panic!("{error}"),
    };
    let import = read.import(&BTreeSet::from([0]));
    (read, import)
}

#[test]
fn nothing_is_written_out_of_the_folder_nor_with_a_reserved_name() {
    let urls = [
        "https://a.example/../../../outside",
        "https://a.example/..%2F..%2Foutside",
        "https://a.example/CON",
        "https://a.example/agents",
        "https://a.example/_folder",
        "https://a.example/a%00b:c*d",
        "https://../..",
        "https://a.example\\..\\..\\outside/x",
    ];
    let entries: Vec<Json> = urls
        .iter()
        .map(|url| json!({ "request": { "method": "GET", "url": url } }))
        .collect();
    let says = json!({ "log": { "entries": entries } });
    for name in ["../../up", "nul", "agents", "C:\\up", "_folder", ""] {
        let Ok(read) = Recorded::read(name, &says) else {
            panic!("{name}");
        };
        let import = read.import(&(0..urls.len()).collect());
        let disk = Disk::with(
            &import,
            SecretsGo::Nowhere,
            &crate::importing::tests::sent::NoKeychain,
        );
        for (path, _) in disk.files() {
            assert!(
                path == "personal" || path.starts_with("personal/"),
                "{path}"
            );
            for piece in path.split('/') {
                let own = piece.split('.').next().unwrap_or_default();
                let is_reserved = ["con", "nul", "agents", "tools"].contains(&own);
                assert!(!is_reserved && !piece.contains(".."), "{path}");
            }
        }
        disk.collections();
    }
}

#[test]
fn what_is_not_as_it_should_be_never_stops_the_rest() {
    let says = json!({ "log": { "entries": [
        1, null, {}, { "request": 3 },
        { "request": { "method": "G T", "url": "https://a.example/bad" } },
        { "request": { "method": "GET", "url": "https://a.example/ok", "headers": [1, {}, { "name": "A b", "value": "x" }, { "name": "X", "value": "a\nb" }] } },
        { "request": { "method": "GET", "url": "data:image/png;base64,AAAA" } },
    ] } });
    let Ok(read) = Recorded::read("odd", &says) else {
        panic!("it is read");
    };
    let import = read.import(&(0..read.len()).collect());
    let names: Vec<_> = requests(&import)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["/ok"]);
    Disk::of(&import).collections();
}

#[test]
fn a_brace_that_was_a_text_never_asks_for_a_variable_of_the_persons() {
    let bodies = [
        json!({ "mimeType": "application/json", "text": "{\"a\": \"{{api_token}}\"}" }),
        json!({ "mimeType": "application/json", "text": "{{api_token}}" }),
        json!({ "mimeType": "text/plain", "text": "a {{api_token}}" }),
        json!({ "mimeType": "text/xml", "text": "<a>{{api_token}}</a>" }),
        json!({ "mimeType": "application/x-www-form-urlencoded", "text": "a=%7B%7Bapi_token%7D%7D&b=1" }),
        json!({ "mimeType": "application/x-www-form-urlencoded", "params": [{ "name": "a", "value": "{{api_token}}" }] }),
        json!({ "mimeType": "{{api_token}}", "text": "x" }),
        json!({ "mimeType": "multipart/form-data; boundary=x", "text": "--x\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n{{api_token}}\r\n--x--\r\n" }),
    ];
    let all = bodies.iter().flat_map(|body| {
        // Nor is it one that would be made up when it is sent.
        ["api_token", "$guid"].map(|name| (body, name))
    });
    for (body, name) in all {
        let request = json!({
            "method": "POST",
            "url": "https://a.example/{{api_token}}/%7B%7Bapi_token%7D%7D?q={{api_token}}&r=%7B%7Bapi_token%7D%7D",
            "headers": [{ "name": "X-A", "value": "{{api_token}}" }],
            "postData": body,
        });
        let request = request.to_string().replace("api_token", name);
        let (_, import) = one(serde_json::from_str(&request).unwrap());
        let whole = format!("{{{{{name}}}}}");
        for (_, says) in requests(&import) {
            for text in texts_of(&says) {
                assert!(!variable_names(text).contains(&name), "{text}");
                assert!(!text.contains(&whole), "{text}");
            }
        }
        for (path, says) in Disk::of(&import).files() {
            assert!(!says.contains(&whole), "{path}: {says}");
        }
    }
}

#[test]
fn two_values_of_a_name_in_a_request_are_two_variables() {
    let (_, import) = one(json!({
        "method": "GET",
        "url": "https://a.example/?token=first-one-1&token=second-two-2",
    }));
    let (_, says) = &requests(&import)[0];
    let values: Vec<_> = says
        .query
        .iter()
        .filter_map(|row| row.value.clone())
        .collect();
    assert_eq!(values, ["{{token_a.example}}", "{{token_a.example_2}}"]);
}

/// A secret that nothing around it calls one is found because a server answered with it, or
/// because it was sent as one in another request, before or after.
#[test]
fn a_secret_is_found_wherever_else_it_was_sent() {
    let secret = "Zq8/+w=\"ñ\" k&2%x";
    let form = |text: &str| form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    let in_an_address = form(secret).replace('+', "%20");
    let in_a_json = json!(secret).to_string();
    let twice = json!({ "inner": json!({ "a": secret }).to_string() }).to_string();
    let post = |kind: &str, text: String| json!({ "method": "POST", "url": "https://b.example/post", "headers": [], "postData": { "mimeType": kind, "text": text } });
    let get = |url: String, value: &str| json!({ "method": "GET", "url": url, "headers": [{ "name": "X-Other", "value": value }] });
    let places = [
        get(format!("https://b.example/a/{in_an_address}/b"), "1"),
        get(format!("https://b.example/a?b={in_an_address}&c=1"), "1"),
        get(
            format!(
                "https://b.example/a?b={}&c=1",
                form(secret).to_lowercase().replace("zq", "Zq")
            ),
            "1",
        ),
        get(
            "https://b.example/a".to_owned(),
            &format!("before {secret} after"),
        ),
        post("application/json", format!("{{\"a\": {in_a_json}}}")),
        post("application/json", twice),
        post(
            "application/x-www-form-urlencoded",
            format!("data={}", form(&format!("{{\"a\": {in_a_json}}}"))),
        ),
        get(
            format!(
                "https://b.example/a?next={}",
                form(&format!("https://c.example/?b={}", form(secret)))
            ),
            "1",
        ),
        post(
            "application/x-www-form-urlencoded",
            format!("a={}&b=1", form(secret)),
        ),
        post("text/plain", format!("a {secret} b")),
        post("application/xml", format!("<a b='1'>{secret}</a>")),
        post(
            "multipart/form-data; boundary=x",
            format!(
                "--x\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n{secret}\r\n--x--\r\n"
            ),
        ),
    ];
    let login = json!({
        "request": { "method": "POST", "url": "https://a.example/login" },
        "response": { "content": { "mimeType": "application/json", "text": format!("{{\"session\": {{\"token\": {in_a_json}}}}}") } },
    });
    let sent_as_one = json!({
        "request": { "method": "GET", "url": "https://a.example/", "headers": [{ "name": "X-Api-Key", "value": secret }] },
    });
    for (at, place) in places.iter().enumerate() {
        let place = json!({ "request": place });
        for entries in [[&login, &place], [&place, &login], [&place, &sent_as_one]] {
            let says = json!({ "log": { "entries": entries } });
            let Ok(read) = Recorded::read("spread", &says) else {
                panic!("{at} is read");
            };
            let import = read.import(&(0..read.len()).collect());
            assert_eq!(requests(&import).len(), 2, "{at}");
            for (path, says) in Disk::of(&import).files() {
                assert!(
                    !says.contains("Zq8") && !path.contains("zq8"),
                    "{at}: {path}: {says}"
                );
            }
        }
    }
}

/// What tells where a server is, in an answer or in a cookie, is no secret: with a variable for
/// its name, nothing could be sent to it.
#[test]
fn a_server_is_never_taken_for_a_secret() {
    let server = "tienda2026.shop.example";
    let address = format!("https://{server}");
    let settings = json!({ "auth": { "audience": address, "token": "tok-of-settings-9" } });
    let openid = json!({ "token_endpoint": format!("{address}/oauth/token"), "issuer": address });
    let answer = |says: &Json| {
        json!({
            "request": { "method": "GET", "url": format!("{address}/config.json") },
            "response": { "content": { "mimeType": "application/json", "text": says.to_string() } },
        })
    };
    let cookies = format!("shop={server}; callback-url={address}; sid=n0t4re4lsess1on");
    // Even when it is where a secret goes.
    let as_one = json!({ "name": "X-Api-Key", "value": server });
    let own = json!({ "request": {
        "method": "GET",
        "url": format!("https://ana:n0t4re4lsess1on@{server}/v2/tok-of-settings-9/orders"),
        "headers": [{ "name": "Cookie", "value": cookies }, as_one],
    } });
    let other = json!({ "request": { "method": "GET", "url": "https://other.example/" } });
    let entries = [answer(&settings), answer(&openid), own, other];
    let says = json!({ "log": { "entries": entries } });
    let Ok(read) = Recorded::read("shop", &says) else {
        panic!("it is read");
    };
    let import = read.import(&(0..read.len()).collect());
    let found = requests(&import);
    let urls: Vec<&str> = found.iter().map(|(_, says)| says.url.as_str()).collect();
    let base = import.collections[0].says.base_url.as_ref();
    assert_eq!(base, Some(&address), "{urls:?}");
    assert_eq!(urls.iter().filter(|url| url.starts_with('/')).count(), 3);
    for (path, says) in Disk::of(&import).files() {
        for secret in ["n0t4re4lsess1on", "tok-of-settings-9"] {
            assert!(!says.contains(secret), "{path}: {says}");
        }
    }
}

/// Words that somebody joined, with a number after them, are the names of most fields.
#[test]
fn a_name_of_several_words_and_a_number_is_no_secret() {
    let field = "ctl00$MainContentPlaceHolder1$TextBoxAddressLine2";
    let names = ["shippingAddressLine1", "GetCustomerInvoicesV2", field];
    let query = json!({ "operationName": names[1], "variables": { names[0]: "Main street" } });
    let bodies = [
        json!({ "mimeType": "application/json", "text": query.to_string() }),
        json!({ "mimeType": "application/x-www-form-urlencoded", "params": names.map(|name| json!({ "name": name, "value": name })) }),
    ];
    for body in bodies {
        let (_, import) = one(json!({
            "method": "POST",
            "url": "https://a.example/api/GetCustomerInvoicesV2?shippingAddressLine1=x",
            "headers": [],
            "postData": body,
        }));
        let (_, says) = &requests(&import)[0];
        assert_eq!(says.url, "/api/GetCustomerInvoicesV2");
        assert_eq!(says.query[0].name, names[0]);
        match &says.body {
            Some(Body::Json(Content::Text { text, .. })) => {
                assert_eq!(serde_json::from_str::<Json>(text).unwrap(), query);
            }
            Some(Body::Form { fields }) => {
                let own: Vec<_> = fields.iter().map(|row| (&*row.name, &row.value)).collect();
                let all = names.map(|name| (name, Some(name.to_owned())));
                let all: Vec<_> = all.iter().map(|(name, value)| (*name, value)).collect();
                assert_eq!(own, all);
            }
            other => panic!("{other:?}"),
        }
        assert!(whats(&import).is_empty(), "{:?}", whats(&import));
        let environments = import.environments();
        assert!(environments.iter().all(|one| one.secrets.is_empty()));
    }
}

#[test]
#[ignore = "it measures, and a debug build is slow"]
fn the_traffic_of_a_long_visit_is_read_in_no_time() {
    let entry = |at: usize| {
        let session = format!("s{at:05}Kq8ZtX2vLw0RkN4bYp7Jc");
        let text = json!({ "id": at, "token": session, "text": "word ".repeat(1_000) }).to_string();
        json!({
            "request": {
                "method": "POST",
                "url": format!("https://s{}.example/items/{at}?page=1&token={session}", at % 20),
                "headers": [{ "name": "Cookie", "value": format!("sid={session}; theme=dark") }],
                "postData": { "mimeType": "application/json", "text": text },
            },
            "response": { "content": { "mimeType": "application/json", "text": text } },
        })
    };
    let entries: Vec<Json> = (0..MOST).map(entry).collect();
    let says = json!({ "log": { "entries": entries } });
    let start = std::time::Instant::now();
    let Ok(read) = Recorded::read("long", &says) else {
        panic!("it is read");
    };
    let reading = start.elapsed();
    let import = read.import(&(0..MOST).collect());
    assert_eq!(import.collections()[0].requests, MOST);
    let choosing = start.elapsed() - reading;
    println!("read in {reading:?}, chosen in {choosing:?}");
    assert!(
        reading.as_secs() < 5 && choosing.as_millis() < 1_000,
        "{reading:?} {choosing:?}"
    );
}

/// Nothing calls it a secret, and it is in a text of a JSON, beside one that has a name: only
/// that one was taken out of there.
#[test]
fn what_a_program_made_up_is_found_in_a_json_inside_another() {
    let random = "k3Jd92mZqP0sLx8VbN4t";
    let inside = json!({ "token": "inner-tok-9", "trace": random, "note": "door" }).to_string();
    let more = json!({ "deeper": inside }).to_string();
    for inner in [inside, more] {
        let body = json!({ "inner": inner, "plain": "yes" }).to_string();
        let (_, import) = one(json!({
            "method": "POST", "url": "https://a.example/one", "headers": [],
            "postData": { "mimeType": "application/json", "text": body },
        }));
        for (path, says) in Disk::of(&import).files() {
            for secret in [random, "inner-tok-9"] {
                assert!(!says.contains(secret), "{path}: {says}");
            }
        }
    }
}
