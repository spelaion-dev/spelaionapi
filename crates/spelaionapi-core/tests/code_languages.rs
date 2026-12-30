//! What the programs that `code` writes send. Each language runs its own, against a server of the
//! test's, and what arrives is what arrives from the app for the same tab, but for what the code
//! says that it leaves out. A language that is not in this machine is said, and fails on GitHub's
//! Linux and Windows if they have it.
//!
//! Rust's brings `reqwest` from the network: it is run apart, with `-- --ignored`.

mod servers;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::code::{
    Code, CodeLanguage, LeftOut, OfFolder, OfScript, Runs, Saved, Script, copy_as_code, copy_as_k6,
    requests_in,
};
use spelaionapi_core::collections::{ApiKeyPlace, Auth, Body, Content, Part, Row};
use spelaionapi_core::curl::{Secrets, Shell};
use spelaionapi_core::environments::{RequestOf, Unsent};
use spelaionapi_core::folders::Folders;
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{Client, Draft, SendState, Terms};
use spelaionapi_core::trust::TrustedFolders;

/// Texts that some language, or whoever reads what it sends, could take for something else. The
/// ones that would run leave a file called `ran` where the program is.
const NASTY: &[&str] = &[
    r#"it's "quoted" \ \\ \" \' \n \x41 \u0022 \u{41} \101 %s %22 {0} {"#,
    r#""); open("ran", "w") #"#,
    r#"'); open('ran', 'w') #"#,
    r#"' + (await import("node:fs")).writeFileSync("ran", "") + '"#,
    r#"` + string(os.WriteFile("ran", nil, 0600)) + `"#,
    r#"${require("fs").writeFileSync("ran", "")} $x ${x} {$x} $(touch ran) `touch ran`"#,
    r##"#{File.write("ran", "")} #$0 #@a"##,
    r#"\u0022); java.nio.file.Files.createFile(java.nio.file.Path.of("ran")); //"#,
    r#""""; File.WriteAllText("ran", ""); /* */ // {x} ?> <?php touch("ran"); ?> </script>"#,
];

struct Case {
    name: &'static str,
    draft: Draft,
    /// Said by each language in its own way, and compared only here.
    also: &'static [&'static str],
}

fn text(text: impl Into<String>) -> Content {
    Content::Text {
        text: text.into(),
        variables: false,
    }
}

fn part(name: &str, value: Option<&str>, file: Option<&Path>, says: Option<&str>) -> Part {
    Part {
        name: name.into(),
        value: value.map(str::to_owned),
        file: file.map(|file| file.display().to_string()),
        content_type: says.map(str::to_owned),
        enabled: true,
        description: None,
    }
}

fn cases(dir: &Path) -> Vec<Case> {
    let case = |name, method: &str, target: &str, change: &dyn Fn(&mut Draft)| {
        let mut draft = Draft {
            method: method.into(),
            address: format!("http://127.0.0.1:PORT{target}"),
            ..Draft::default()
        };
        change(&mut draft);
        Case {
            name,
            draft,
            also: &[],
        }
    };
    let bytes: Vec<u8> = (0..=255).chain(*b"\r\n--x\r\n").collect();
    let file = dir.join("it's ${a} #{b} ñ.bin");
    std::fs::write(&file, bytes).unwrap();
    let json = dir.join("body.json");
    std::fs::write(&json, "{\"from\": \"a file\"}\r\n").unwrap();
    let whole = |path: &Path| path.display().to_string();
    let nasty = NASTY.join("\n");
    vec![
        Case {
            also: &["accept", "user-agent"],
            ..case(
                "rows",
                "GET",
                "/a%20b/c%2Fd?q=1%262&r={x}&s=[1]|^`&t=%C3%B1&u='$x'#top",
                &|draft| {
                    draft.headers = vec![
                        Row::new("X-Twice", "1"),
                        Row::new("Accept", "text/csv"),
                        Row::new("x-twice", "2"),
                        Row::new("X-Nothing", ""),
                        Row::new("User-Agent", "me/1"),
                        Row::new("Cookie", "a=1; b=\"2\""),
                    ];
                    let nasty = NASTY.iter().enumerate();
                    let nasty = nasty.map(|(at, text)| Row::new(format!("X-{at}"), *text));
                    draft.headers.extend(nasty);
                },
            )
        },
        case("json", "POST", "/", &|draft| {
            draft.body = Some(Body::Json(text(format!(
                "{{\r\n\t\"a\": [1, \"ñ 日本 🦇\"],\n\n  \"b\": \"\\u00f1 \\\"\"\n}}\n{nasty}"
            ))));
        }),
        case("hidden letters", "PUT", "/", &|draft| {
            draft.headers = vec![Row::new("content-type", "text/x; a=\"b\"")];
            draft.body = Some(Body::Text(text(
                "\0\u{1}\r\u{7f}\u{85}\u{a0}\u{2028}\u{2029}\u{202e}\u{200b}\u{feff}\u{e0041}`\"'",
            )));
        }),
        case("form", "PATCH", "/", &|draft| {
            let mut fields = vec![Row::new("a b", "1&2=3%"), Row::new("a b", "")];
            fields.push(Row::new("n", &*nasty));
            draft.body = Some(Body::Form { fields });
        }),
        case("parts", "POST", "/", &|draft| {
            draft.headers = vec![Row::new("Content-Type", "multipart/form-data")];
            draft.body = Some(Body::Multipart {
                parts: vec![
                    part("n", Some(&nasty), None, None),
                    part("n", Some("@x"), None, None),
                    part("a \"b\"\nñ $c #{d}", Some(""), None, None),
                    part("f", None, Some(&file), None),
                    part("g", None, Some(&json), Some("application/json")),
                ],
            });
        }),
        case("parts of a line", "POST", "/", &|draft| {
            draft.body = Some(Body::Multipart {
                parts: vec![
                    part("a", Some(NASTY[0]), None, None),
                    part("ñ", None, Some(&file), None),
                ],
            });
        }),
        case("a header with more than ASCII", "GET", "/", &|draft| {
            draft.headers = vec![Row::new("X-A", "ñ 日本 \"")];
        }),
        case("a sign after a \\", "GET", "/", &|draft| {
            draft.headers = vec![Row::new("X-A", r"C:\=a\:b"), Row::new("X-B", r"\\@")];
        }),
        case("a sign after a \\ in basic", "GET", "/", &|draft| {
            draft.auth = Some(Auth::Basic {
                username: "ana".into(),
                password: r"a\:b".into(),
            });
        }),
        case("typed parts", "POST", "/", &|draft| {
            draft.body = Some(Body::Multipart {
                parts: vec![
                    part("t", Some(&nasty), None, Some("text/plain; charset=utf-8")),
                    part("f", None, Some(&file), Some("image/png")),
                ],
            });
        }),
        case("a file", "POST", "/", &|draft| {
            draft.body = Some(Body::File { file: whole(&file) });
        }),
        case("a file of a type", "POST", "/", &|draft| {
            draft.body = Some(Body::Json(Content::File { file: whole(&json) }));
        }),
        case("get with a body", "GET", "/_search", &|draft| {
            draft.body = Some(Body::Json(text("{\"size\": 1}")));
        }),
        case("get with parts", "GET", "/", &|draft| {
            draft.body = Some(Body::Multipart {
                parts: vec![part("a", Some("1"), None, None)],
            });
        }),
        case("basic", "DELETE", "/", &|draft| {
            draft.auth = Some(Auth::Basic {
                username: "ana ñ".into(),
                password: NASTY[0].into(),
            });
        }),
        case("key", "PURGE", "/?a=1", &|draft| {
            draft.auth = Some(Auth::ApiKey {
                name: "k&y".into(),
                value: NASTY[1].into(),
                place: ApiKeyPlace::Query,
            });
        }),
        case("nothing to post", "POST", "/", &|draft| {
            draft.auth = Some(Auth::Bearer {
                token: "a.b-c".into(),
            });
        }),
        case("head", "HEAD", "/", &|_| {}),
        Case {
            also: &["host"],
            ..case("another host", "GET", "/", &|draft| {
                draft.headers = vec![Row::new("Host", "other.test")];
            })
        },
    ]
}

/// A request as it arrived.
struct Arrived {
    first: String,
    headers: Vec<(String, Vec<u8>)>,
    body: Vec<u8>,
}

impl Arrived {
    fn header(&self, name: &str) -> Option<String> {
        let found = self.headers.iter().find(|(own, _)| own == name)?;
        Some(String::from_utf8_lossy(&found.1).into_owned())
    }
}

/// Reads requests and answers each with somewhere else to go, on this same server: who follows it
/// is seen again.
fn server() -> (u16, Receiver<Arrived>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (arrived, requests) = channel();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            // One that connects and says nothing keeps nobody waiting.
            let arrived = arrived.clone();
            std::thread::spawn(move || attend(stream, port, &arrived));
        }
    });
    (port, requests)
}

fn attend(stream: TcpStream, port: u16, arrived: &Sender<Arrived>) -> Option<()> {
    let mut answers = stream.try_clone().ok()?;
    let mut stream = BufReader::new(stream);
    let mut line = || {
        let mut line = Vec::new();
        stream.read_until(b'\n', &mut line).ok()?;
        (!line.is_empty()).then(|| line.trim_ascii_end().to_vec())
    };
    let first = String::from_utf8_lossy(&line()?).into_owned();
    let mut headers = Vec::new();
    loop {
        let line = line()?;
        if line.is_empty() {
            break;
        }
        let colon = line.iter().position(|byte| *byte == b':')?;
        let name = String::from_utf8_lossy(&line[..colon]).to_ascii_lowercase();
        headers.push((name, line[colon + 1..].trim_ascii().to_vec()));
    }
    let mut request = Arrived {
        first,
        headers,
        body: Vec::new(),
    };
    if request.header("expect").is_some() {
        answers.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?;
    }
    if let Some(length) = request.header("content-length") {
        request.body = vec![0; length.parse().ok()?];
        stream.read_exact(&mut request.body).ok()?;
    } else if request.header("transfer-encoding").is_some() {
        loop {
            let mut size = String::new();
            stream.read_line(&mut size).ok()?;
            let mut chunk = vec![0; usize::from_str_radix(size.trim(), 16).ok()? + 2];
            stream.read_exact(&mut chunk).ok()?;
            chunk.truncate(chunk.len() - 2);
            if chunk.is_empty() {
                break;
            }
            request.body.extend(chunk);
        }
    }
    let answer = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/followed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    // Before it is answered: who sent it ends then.
    arrived.send(request).ok()?;
    answers.write_all(answer.as_bytes()).ok()?;
    // Said, and not left to when this is dropped: on Windows, a program that another test starts
    // just as this connection is accepted can have it too. It would stay open until that program
    // ends, and then it is reset, which can take the answer with it.
    answers.shutdown(Shutdown::Write).ok()
}

/// What each one says of itself and of the connection, and not of the request.
const ITS_OWN: &[&str] = &[
    "accept",
    "accept-encoding",
    "accept-language",
    "connection",
    "content-length",
    "expect",
    "host",
    "http2-settings",
    "sec-fetch-mode",
    "transfer-encoding",
    "upgrade",
    "user-agent",
];

/// A request, in a form where two that say the same are the same.
fn said(request: &Arrived, also: &[&str]) -> BTreeMap<String, String> {
    let shown = |bytes: &[u8]| bytes.escape_ascii().to_string();
    let mut said = BTreeMap::new();
    let mut first = request.first.split(' ');
    said.insert("method".into(), first.next().unwrap_or_default().to_owned());
    let target = first.next().unwrap_or_default();
    said.insert("target".into(), target_as_one(target));
    let mut boundary = None;
    for (name, value) in &request.headers {
        if ITS_OWN.contains(&&**name) && !also.contains(&&**name) {
            continue;
        }
        let mut value = shown(value);
        if name == "content-type"
            && let Some((start, own)) = value.clone().split_once("boundary=")
        {
            boundary = Some(own.replace("\\\"", ""));
            value = start.trim_end_matches([' ', ';']).to_owned();
        }
        let with = if name == "cookie" { "; " } else { ", " };
        said.entry(format!("header {name}"))
            .and_modify(|before: &mut String| {
                before.push_str(with);
                before.push_str(&value);
            })
            .or_insert(value);
    }
    match boundary {
        None => {
            said.insert("body".into(), shown(&request.body));
        }
        Some(boundary) => {
            for (at, part) in parts(&request.body, &boundary).into_iter().enumerate() {
                said.insert(format!("part {at}"), part);
            }
        }
    }
    said
}

/// `target` with what may or may not be encoded, encoded.
fn target_as_one(target: &str) -> String {
    let mut one = String::new();
    for letter in target.chars() {
        if "{}[]|^`'\"<>$!()*,;".contains(letter) {
            one.push_str(&format!("%{:02X}", u32::from(letter)));
        } else {
            one.push(letter);
        }
    }
    one
}

/// The parts of a body, each with its headers in order and its names as they read.
fn parts(body: &[u8], boundary: &str) -> Vec<String> {
    let find = |from: &[u8], what: &[u8]| from.windows(what.len()).position(|seen| seen == what);
    let mark = format!("\r\n--{boundary}");
    let whole = [b"\r\n", body].concat();
    let mut rest = &whole[..];
    let mut parts = Vec::new();
    while let Some(start) = find(rest, mark.as_bytes()) {
        rest = &rest[start + mark.len()..];
        if rest.starts_with(b"--") {
            break;
        }
        let end = find(rest, mark.as_bytes()).expect("a part ends");
        let part = &rest[..end];
        let head = find(part, b"\r\n\r\n").expect("a part has a head");
        let mut headers: Vec<String> = String::from_utf8_lossy(&part[..head])
            .lines()
            .map(str::trim)
            // `requests` and Ruby say more than they need of a part, or in another case.
            .filter(|line| !line.is_empty())
            .map(|line| {
                let (name, value) = line.split_once(':').unwrap_or((line, ""));
                let value = value.trim().replace("\\\"", "%22").replace('"', "");
                format!("{}: {value}", name.to_ascii_lowercase())
            })
            .collect();
        headers.sort();
        parts.push(format!(
            "{} | {}",
            headers.join(" | "),
            part[head + 4..].escape_ascii()
        ));
    }
    parts
}

/// What `program` prints, when it ends well. It is asked in `dir`.
fn answers(program: &str, args: &[&str], dir: &Path) -> Option<String> {
    let mut asks = Command::new(program);
    let asks = asks.args(args).current_dir(dir).stdin(Stdio::null());
    let asked = asks.output().ok()?;
    let said = String::from_utf8_lossy(&asked.stdout).into_owned();
    asked.status.success().then_some(said)
}

/// Whether GitHub's machine, if it is one, has the language.
fn must_be_here(language: CodeLanguage) -> bool {
    let is_on_linux_only = matches!(
        language,
        CodeLanguage::Swift
            | CodeLanguage::Wget(_)
            | CodeLanguage::Httpie(_)
            | CodeLanguage::C
            | CodeLanguage::Dart
            | CodeLanguage::R
    );
    let is_here = if is_on_linux_only {
        cfg!(target_os = "linux")
    } else {
        !cfg!(target_os = "macos")
    };
    is_here && std::env::var_os("GITHUB_ACTIONS").is_some()
}

/// How a code is tried.
enum Trial {
    Run(Command),
    /// It is what is said to the server.
    Say(String),
}

/// `codes`, each written in a folder of its own of `root` and ready to be run there. `None`: the
/// language is not in this machine.
fn trials(language: CodeLanguage, root: &Path, codes: &[String]) -> Option<Vec<Trial>> {
    let folder = |at: usize| root.join(at.to_string());
    let each = |file: &str, program: &str, args: &[&str]| {
        let one = |(at, code): (usize, &String)| {
            std::fs::write(folder(at).join(file), code).unwrap();
            let mut command = Command::new(program);
            command.args(args);
            Trial::Run(command)
        };
        Some(codes.iter().enumerate().map(one).collect())
    };
    let compiled = |file: &str, compile: &str| {
        let script = format!("{compile} && ./main");
        each(file, "sh", &["-c", &script])
    };
    match language {
        CodeLanguage::Python => {
            let python = ["python3", "python"]
                .into_iter()
                .find(|program| answers(program, &["-c", ""], root).is_some())?;
            if answers(python, &["-c", "import requests"], root).is_none() {
                // `pip` has the real one inside.
                let of_pip =
                    "import sys\nimport pip._vendor.requests as own\nsys.modules[__name__] = own\n";
                for at in 0..codes.len() {
                    std::fs::write(folder(at).join("requests.py"), of_pip).unwrap();
                }
                answers(python, &["-c", "import pip._vendor.requests"], root)?;
            }
            each("main.py", python, &["main.py"])
        }
        CodeLanguage::JavaScript => {
            answers("node", &["--version"], root)?;
            each("main.mjs", "node", &["main.mjs"])
        }
        CodeLanguage::Go => {
            answers("go", &["version"], root)?;
            // Together, and before their time counts: its library is compiled only once.
            for (at, code) in codes.iter().enumerate() {
                std::fs::write(folder(at).join("main.go"), code).unwrap();
            }
            std::fs::write(root.join("go.mod"), "module cases\n\ngo 1.21\n").unwrap();
            let args = ["build", "-o", "built/", "./..."];
            built(Command::new("go").args(args).current_dir(root));
            let one = |at| {
                let own = format!("{at}{}", std::env::consts::EXE_SUFFIX);
                Trial::Run(Command::new(root.join("built").join(own)))
            };
            Some((0..codes.len()).map(one).collect())
        }
        CodeLanguage::Java => {
            let java = java();
            answers(&java, &["--version"], root)?;
            each("Main.java", &java, &["Main.java"])
        }
        CodeLanguage::CSharp => {
            let sdks = answers("dotnet", &["--list-sdks"], root)?;
            // The first that runs a file with no project.
            let major = |line: &str| line.split('.').next()?.parse::<u32>().ok();
            sdks.lines().filter_map(major).find(|major| *major >= 10)?;
            each("main.cs", "dotnet", &["run", "main.cs"])
        }
        CodeLanguage::Php => {
            let has = answers("php", &["-r", "echo extension_loaded('curl');"], root)?;
            if has.trim() != "1" {
                return None;
            }
            each("main.php", "php", &["main.php"])
        }
        CodeLanguage::Ruby => {
            answers("ruby", &["--version"], root)?;
            each("main.rb", "ruby", &["main.rb"])
        }
        CodeLanguage::Kotlin => {
            // Its compiler takes long to start: all at once.
            let kotlinc = if cfg!(windows) {
                "kotlinc.bat"
            } else {
                "kotlinc"
            };
            answers(kotlinc, &["-version"], root)?;
            let files: Vec<String> = (0..codes.len()).map(|at| format!("Case{at}.kt")).collect();
            for (file, code) in files.iter().zip(codes) {
                std::fs::write(root.join(file), code).unwrap();
            }
            let files = files.iter().map(String::as_str);
            let args: Vec<&str> = files.chain(["-include-runtime", "-d", "all.jar"]).collect();
            built(Command::new(kotlinc).args(args).current_dir(root));
            let one = |at| {
                let mut command = Command::new(java());
                command.args(["-cp", "../all.jar", &format!("Case{at}Kt")]);
                Trial::Run(command)
            };
            Some((0..codes.len()).map(one).collect())
        }
        CodeLanguage::PowerShell => {
            answers("pwsh", &["-NoProfile", "-Command", "exit"], root)?;
            each("main.ps1", "pwsh", &["-NoProfile", "-File", "main.ps1"])
        }
        CodeLanguage::Swift => {
            if cfg!(target_os = "macos") {
                return None;
            }
            answers("swiftc", &["--version"], root)?;
            compiled("main.swift", "swiftc main.swift -o main")
        }
        CodeLanguage::C => {
            answers("curl-config", &["--version"], root)?;
            compiled("main.c", "cc -Wall -Werror main.c -o main -lcurl")
        }
        CodeLanguage::Rust => {
            let bins = root.join("src").join("bin");
            std::fs::create_dir_all(&bins).unwrap();
            for (at, code) in codes.iter().enumerate() {
                std::fs::write(bins.join(format!("case{at}.rs")), code).unwrap();
            }
            let manifest = "[package]\nname = \"cases\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[dependencies]\nreqwest = { version = \"0.13\", default-features = false, features = [\"blocking\"] }\n[workspace]\n";
            std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
            built(Command::new("cargo").arg("build").current_dir(root));
            let one = |at| {
                let own = format!("case{at}{}", std::env::consts::EXE_SUFFIX);
                Trial::Run(Command::new(root.join("target/debug").join(own)))
            };
            Some((0..codes.len()).map(one).collect())
        }
        CodeLanguage::Wget(_) => {
            answers("wget", &["--version"], root)?;
            // The answer goes elsewhere: that is no failure of the command.
            let script = "HOME=$PWD bash main.sh; test $? -eq 8 && echo 302";
            each("main.sh", "bash", &["-c", script])
        }
        CodeLanguage::Dart => {
            // Flutter's own first asks whether there is a newer one.
            let dart = std::env::var("DART").unwrap_or("dart".into());
            answers(&dart, &["--version"], root)?;
            each("main.dart", &dart, &["run", "main.dart"])
        }
        CodeLanguage::R => {
            answers("Rscript", &["-e", "library(httr2)"], root)?;
            each("main.R", "Rscript", &["main.R"])
        }
        CodeLanguage::Httpie(_) => {
            answers("http", &["--version"], root)?;
            // Its first line has the version before the status.
            let script = "bash main.sh > all.txt && head -n 1 all.txt | cut -d ' ' -f 2";
            each("main.sh", "bash", &["-c", script])
        }
        CodeLanguage::Agent => None,
        CodeLanguage::Http => Some(codes.iter().cloned().map(Trial::Say).collect()),
    }
}

/// The newest Java that GitHub's machines have, or this one's.
fn java() -> String {
    let own = std::env::var_os("JAVA_HOME_21_X64");
    let java = own.map_or("java".into(), |home| {
        Path::new(&home).join("bin").join("java")
    });
    java.display().to_string()
}

fn built(command: &mut Command) {
    let built = command.stdin(Stdio::null()).output().unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
}

const NETRC: &str = "machine 127.0.0.1\nlogin of-the-person\npassword of-the-person\n";

/// Runs the program and gives what it printed. One that hangs is stopped.
fn run(command: &mut Command, dir: &Path) -> Result<String, String> {
    let (out, errors) = (dir.join("out.txt"), dir.join("errors.txt"));
    // What a person may have for this server, and the app does not send.
    let of_the_person = dir.join(".netrc");
    std::fs::write(&of_the_person, NETRC).unwrap();
    let mut running = command
        .current_dir(dir)
        .env("NETRC", of_the_person)
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&out).unwrap())
        .stderr(std::fs::File::create(&errors).unwrap())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    let ended = loop {
        if let Some(status) = running.try_wait().unwrap() {
            break status.success();
        }
        // Some are compiled in it.
        if started.elapsed() > Duration::from_secs(300) {
            let _ = running.kill();
            let _ = running.wait();
            return Err("it did not end in five minutes".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let read = |path| String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
    if ended {
        Ok(read(&out))
    } else {
        Err(format!("{}\n{}", read(&out), read(&errors)))
    }
}

fn at_port(draft: &Draft, port: u16) -> Draft {
    Draft {
        address: draft.address.replace("PORT", &port.to_string()),
        ..draft.clone()
    }
}

/// What arrives when the app sends `draft`.
fn from_the_app(draft: &Draft) -> Arrived {
    let (port, requests) = server();
    let outgoing = at_port(draft, port).outgoing().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let state = runtime.block_on(async {
        servers::end(&mut Client::new().send(outgoing, Terms::default())).await
    });
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
    requests.recv_timeout(Duration::from_secs(10)).unwrap()
}

/// A case and the code of it, with the server that it sends to.
struct Tried {
    case: Case,
    dir: PathBuf,
    code: Code,
    trial: Trial,
    port: u16,
    requests: Receiver<Arrived>,
}

fn sends_what_the_app_does(language: CodeLanguage) {
    let files = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut cases = cases(files.path());
    if language == CodeLanguage::Http {
        // What a file has is not in it.
        cases.retain(|case| !is_left_out(language, case.name));
    }
    let mut servers = Vec::new();
    let mut codes = Vec::new();
    for (at, case) in cases.iter().enumerate() {
        std::fs::create_dir(root.path().join(at.to_string())).unwrap();
        let (port, requests) = server();
        let draft = at_port(&case.draft, port);
        codes.push(copy_as_code(&draft, None, language, Secrets::Shown).unwrap());
        servers.push((port, requests));
    }
    let texts: Vec<String> = codes.iter().map(|code| code.text.clone()).collect();
    let Some(trials) = trials(language, root.path(), &texts) else {
        assert!(
            !must_be_here(language),
            "{language:?} is not in this machine"
        );
        println!("code_languages: NOT TESTED with {language:?}: it is not in this machine");
        return;
    };
    let with_servers = codes.into_iter().zip(trials).zip(servers);
    let mut all: Vec<Tried> = cases
        .into_iter()
        .zip(with_servers)
        .enumerate()
        .map(|(at, (case, ((code, trial), (port, requests))))| Tried {
            case,
            dir: root.path().join(at.to_string()),
            code,
            trial,
            port,
            requests,
        })
        .collect();
    // A few at a time: some languages take seconds to start.
    let some = all.len().div_ceil(AT_ONCE);
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let some: Vec<_> = all
            .chunks_mut(some)
            .map(|some| {
                scope.spawn(move || {
                    let wrong = some.iter_mut().filter_map(|one| {
                        let why = what_is_wrong(language, one)?;
                        let (name, code) = (one.case.name, &one.code.text);
                        Some(format!("{language:?}, {name}: {why}\n{code}"))
                    });
                    wrong.collect::<Vec<_>>()
                })
            })
            .collect();
        let ended = some.into_iter().map(|some| some.join().unwrap());
        ended.flatten().collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// How many programs of a language run at the same time.
const AT_ONCE: usize = 3;

/// Whether the code for `case` leaves something out. No other one does.
fn is_left_out(language: CodeLanguage, case: &str) -> bool {
    match language {
        CodeLanguage::Java
        | CodeLanguage::Kotlin
        | CodeLanguage::PowerShell
        | CodeLanguage::Dart => case == "a header with more than ASCII",
        CodeLanguage::Swift => ["get with a body", "get with parts", "a file"].contains(&case),
        CodeLanguage::Wget(_) => {
            let not_as_it_is = [
                "parts",
                "parts of a line",
                "typed parts",
                "hidden letters",
                "a file",
            ];
            not_as_it_is.contains(&case)
        }
        CodeLanguage::Httpie(_) => {
            let not_as_it_is = [
                "parts",
                "parts of a line",
                "typed parts",
                "hidden letters",
                "a file",
                "a sign after a \\",
                "a sign after a \\ in basic",
            ];
            not_as_it_is.contains(&case)
        }
        // The first one has a header with nothing in it.
        CodeLanguage::R => ["rows", "hidden letters", "a file"].contains(&case),
        CodeLanguage::Http | CodeLanguage::Agent => [
            "parts",
            "parts of a line",
            "typed parts",
            "a file",
            "a file of a type",
        ]
        .contains(&case),
        CodeLanguage::Python
        | CodeLanguage::JavaScript
        | CodeLanguage::Go
        | CodeLanguage::CSharp
        | CodeLanguage::Php
        | CodeLanguage::Ruby
        | CodeLanguage::C
        | CodeLanguage::Rust => false,
    }
}

/// What a code does otherwise than the app.
fn what_is_wrong(language: CodeLanguage, tried: &mut Tried) -> Option<String> {
    let Case { name, draft, also } = &tried.case;
    let left_out = &tried.code.left_out;
    if left_out.is_empty() == is_left_out(language, name) {
        return Some(format!("it leaves out {left_out:?}"));
    }
    match &mut tried.trial {
        Trial::Say(text) => {
            let mut stream = TcpStream::connect(("127.0.0.1", tried.port)).unwrap();
            stream.write_all(text.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
        }
        Trial::Run(command) => match run(command, &tried.dir) {
            Err(errors) => return Some(errors),
            Ok(printed) if !printed.trim_start().starts_with("302") => {
                let errors = std::fs::read(tried.dir.join("errors.txt")).unwrap();
                let errors = String::from_utf8_lossy(&errors);
                return Some(format!("it says {printed}\n{errors}"));
            }
            Ok(_) => {}
        },
    }
    if tried.dir.join("ran").exists() {
        return Some("a text of the request was run".into());
    }
    let arrived: Vec<Arrived> = tried.requests.try_iter().collect();
    let [arrived] = &arrived[..] else {
        return Some(format!("{} requests arrived", arrived.len()));
    };
    let (mut expected, mut found) = (said(&from_the_app(draft), also), said(arrived, also));
    for one in left_out {
        match one {
            LeftOut::Header { name } => {
                expected.remove(&format!("header {}", name.to_ascii_lowercase()));
            }
            LeftOut::Body => {
                let is_of_it = |what: &str| {
                    what == "body" || what == "header content-type" || what.starts_with("part ")
                };
                expected.retain(|what, _| !is_of_it(what));
                assert_eq!(found.remove("body").as_deref(), Some(""));
            }
            LeftOut::NoType => {
                let says = found.remove("header content-type");
                assert_eq!(says.as_deref(), Some("application/octet-stream"));
            }
            LeftOut::File { path } => return Some(format!("{path} was tried")),
        }
    }
    let not_in = |one: &BTreeMap<String, String>, other: &BTreeMap<String, String>| {
        let mut only = one.clone();
        only.retain(|what, value| other.get(what) != Some(value));
        only
    };
    let (missing, other) = (not_in(&expected, &found), not_in(&found, &expected));
    if missing.is_empty() && other.is_empty() {
        return None;
    }
    Some(format!(
        "the app sends {missing:#?} and it sends {other:#?}"
    ))
}

#[test]
fn python_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Python);
}

#[test]
fn javascript_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::JavaScript);
}

#[test]
fn go_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Go);
}

#[test]
fn java_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Java);
}

#[test]
fn csharp_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::CSharp);
}

#[test]
fn php_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Php);
}

#[test]
fn ruby_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Ruby);
}

#[test]
fn kotlin_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Kotlin);
}

#[test]
fn powershell_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::PowerShell);
}

#[test]
fn swift_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Swift);
}

#[test]
fn c_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::C);
}

#[test]
#[ignore = "it brings reqwest from the network"]
fn rust_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Rust);
}

#[test]
fn wget_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Wget(Shell::Bash));
}

#[test]
fn httpie_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Httpie(Shell::Bash));
}

#[test]
fn dart_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::Dart);
}

#[test]
fn r_sends_what_the_app_does() {
    sends_what_the_app_does(CodeLanguage::R);
}

#[test]
fn http_is_what_the_app_sends() {
    sends_what_the_app_does(CodeLanguage::Http);
}

/// The script `script` run by the real k6 as many times as it says, with `secrets` in its
/// environment. `None`: it is not in this machine.
fn run_by_k6(script: &Script, secrets: &[(&str, &str)], dir: &Path) -> Option<()> {
    if answers("k6", &["version"], dir).is_none() {
        let is_githubs = std::env::var_os("GITHUB_ACTIONS").is_some();
        assert!(
            !is_githubs || cfg!(target_os = "macos"),
            "k6 is not in this machine"
        );
        println!("code_languages: NOT TESTED with k6: it is not in this machine");
        return None;
    }
    std::fs::write(dir.join("script.js"), &script.text).unwrap();
    let mut command = Command::new("k6");
    command
        .args(["run", "--quiet", "--no-color", "script.js"])
        // It says nothing of this to who makes it, nor listens to anyone.
        .env("K6_NO_USAGE_REPORT", "true")
        .env("K6_ADDRESS", "127.0.0.1:0")
        .envs(secrets.iter().copied());
    if let Err(errors) = run(&mut command, dir) {
        panic!("{errors}\n{}", script.text);
    }
    assert!(!dir.join("ran").exists(), "a text of a request was run");
    Some(())
}

/// What arrived and the app does not send, and the other way round.
fn compared(expected: &Arrived, found: &Arrived, also: &[&str]) -> Option<String> {
    let (expected, found) = (said(expected, also), said(found, also));
    (expected != found).then(|| format!("the app sends {expected:#?} and k6 sends {found:#?}"))
}

/// With nothing saved around them.
fn alone(requests: Vec<OfScript>) -> OfFolder {
    OfFolder {
        requests,
        saved: Saved::default(),
    }
}

#[test]
fn k6_sends_what_the_app_does() {
    let (files, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let cases = cases(files.path());
    let mut servers = Vec::new();
    let mut requests = Vec::new();
    for case in &cases {
        let (port, arrived) = server();
        requests.push(OfScript {
            name: format!("{} {}", case.name, NASTY.join("\n")),
            unsent: Ok(Unsent {
                draft: at_port(&case.draft, port),
                given: None,
                environment: None,
                request: RequestOf::New,
                proxy: PersonsProxy::directly(),
                trusted: None,
            }),
        });
        servers.push(arrived);
    }
    let runs = Runs {
        times: 1,
        seconds: 120,
    };
    let script = copy_as_k6(alone(requests), runs, &SecretSources::system());
    assert_eq!(script.left_out, []);
    let secrets = [
        ("API_A", "1"),
        ("API_B", "\"2\""),
        ("API_PASSWORD", NASTY[0]),
        ("API_K_Y", NASTY[1]),
        ("API_PASSWORD_2", r"a\:b"),
        ("API_TOKEN", "a.b-c"),
    ];
    assert_eq!(script.asked, secrets.map(|(name, _)| name));
    if run_by_k6(&script, &secrets, dir.path()).is_none() {
        return;
    }
    let mut wrong = Vec::new();
    for (case, arrived) in cases.iter().zip(servers) {
        let arrived: Vec<Arrived> = arrived.try_iter().collect();
        let why = match &arrived[..] {
            [arrived] => compared(&from_the_app(&case.draft), arrived, case.also),
            other => Some(format!("{} requests arrived", other.len())),
        };
        wrong.extend(why.map(|why| format!("{}: {why}", case.name)));
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.join("\n\n"), script.text);
}

/// A collection as the person has it in their disk: with what its folders give, a file, and a
/// secret of the environment, which k6 is given and the script does not have.
#[test]
fn k6_sends_a_collection_as_many_times_as_it_is_told() {
    let (personal, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (port, arrived) = server();
    let write = |name: &str, text: &str| {
        let file = personal.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write(
        "apis/shop/_folder.toml",
        "schema_version = 1\nname = \"Shop\"\nbase_url = \"{{base}}\"\n\
         headers = [{ name = \"X-Team\", value = \"shop\" }]\n\
         [auth]\ntype = \"bearer\"\ntoken = \"{{token}}\"\n",
    );
    write(
        "apis/shop/orders/_folder.toml",
        "schema_version = 1\nname = \"Orders\"\n\
         headers = [{ name = \"X-Part\", value = \"{{part}}\" }]\n",
    );
    write(
        "apis/shop/orders/new.toml",
        "schema_version = 1\nmethod = \"POST\"\nurl = \"/orders/{id}\"\n\
         query = [{ name = \"part\", value = \"{{part}}\" }]\npath = { id = \"a/b\" }\n\
         [body]\ntype = \"json\"\ntext = '{\"password\": \"{{token}}\", \"part\": \"{{part}}\"}'\n",
    );
    write(
        "apis/shop/photo.toml",
        "schema_version = 1\nmethod = \"PUT\"\nurl = \"/photo\"\n\
         query = [{ name = \"key\", value = \"{{token}}\" }]\n\
         [body]\ntype = \"file\"\nfile = \"photo.png\"\n",
    );
    let photo: Vec<u8> = (0..=255).collect();
    std::fs::write(personal.path().join("apis/shop/photo.png"), &photo).unwrap();
    write(
        "environments/test.toml",
        &format!(
            "schema_version = 1\n[variables]\nbase = \"http://127.0.0.1:{port}/v1\"\n\
             part = \"a b&c\"\ntoken = {{ secret = \"prompt\" }}\n"
        ),
    );
    let folders = Folders::new(personal.path());
    let environment = folders.open_environment("test").unwrap();
    let trusted = TrustedFolders::new(personal.path());
    let requests = requests_in(&folders, "shop", Some(&environment), &trusted).unwrap();
    let runs = Runs {
        times: 3,
        seconds: 60,
    };
    let script = copy_as_k6(requests, runs, &SecretSources::system());
    assert_eq!(script.left_out, []);
    assert_eq!(script.servers, [format!("http://127.0.0.1:{port}")]);
    assert_eq!(script.asked, ["API_TOKEN"]);
    let token = "it's \"a\" \\secret & ${more}";
    if run_by_k6(&script, &[("API_TOKEN", token)], dir.path()).is_none() {
        return;
    }
    let arrived: Vec<Arrived> = arrived.try_iter().collect();
    assert_eq!(arrived.len(), 6, "{}", script.text);
    let bearer = Row::new("Authorization", format!("Bearer {token}"));
    let mut new = Draft {
        method: "POST".into(),
        address: "http://127.0.0.1:PORT/v1/orders/a%2Fb?part=a%20b%26c".into(),
        ..Draft::default()
    };
    new.headers = vec![
        Row::new("X-Team", "shop"),
        Row::new("X-Part", "a b&c"),
        bearer.clone(),
    ];
    // As the app does: what a variable is worth goes as it is, also in a JSON.
    new.body = Some(Body::Json(text(format!(
        "{{\"password\": \"{token}\", \"part\": \"a b&c\"}}"
    ))));
    let photo = Draft {
        method: "PUT".into(),
        address:
            "http://127.0.0.1:PORT/v1/photo?key=it's%20%22a%22%20%5Csecret%20%26%20$%7Bmore%7D"
                .into(),
        headers: vec![Row::new("X-Team", "shop"), bearer],
        body: Some(Body::File {
            file: personal
                .path()
                .join("apis/shop/photo.png")
                .display()
                .to_string(),
        }),
        ..Draft::default()
    };
    let expected = [from_the_app(&new), from_the_app(&photo)];
    for (at, found) in arrived.iter().enumerate() {
        let wrong = compared(&expected[at % 2], found, &[]);
        assert_eq!(wrong, None, "{}", script.text);
    }
}

/// What the app makes up in each send, the script does too: another one each time, and the same one
/// where it has a label.
#[test]
fn k6_makes_up_another_one_each_time() {
    let dir = tempfile::tempdir().unwrap();
    let (port, arrived) = server();
    let says = "{{$guid.a}}|{{$guid}}|{{$timestamp}}|{{$date:+2d}}|{{$randomInt:-3:3}}|{{$randomString:40}}";
    let request = OfScript {
        name: "one".into(),
        unsent: Ok(Unsent {
            draft: Draft {
                method: "POST".into(),
                address: format!(
                    "http://127.0.0.1:{port}/{{{{$guid.a}}}}?at={{{{$isoTimestamp}}}}"
                ),
                body: Some(Body::Text(Content::Text {
                    text: says.into(),
                    variables: true,
                })),
                ..Draft::default()
            },
            given: None,
            environment: None,
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        }),
    };
    let runs = Runs {
        times: 20,
        seconds: 60,
    };
    let script = copy_as_k6(alone(vec![request]), runs, &SecretSources::system());
    assert_eq!(script.left_out, []);
    if run_by_k6(&script, &[], dir.path()).is_none() {
        return;
    }
    let arrived: Vec<Arrived> = arrived.try_iter().collect();
    assert_eq!(arrived.len(), 20, "{}", script.text);
    let mut seen = std::collections::BTreeSet::new();
    for one in &arrived {
        let body = String::from_utf8(one.body.clone()).unwrap();
        let words: Vec<&str> = body.split('|').collect();
        let [same, other, seconds, day, number, letters] = words[..] else {
            panic!("{body}");
        };
        // `POST /9b2f…?at=2026-12-30T17%3A02%3A09.123Z HTTP/1.1`
        let target = one.first.split(' ').nth(1).unwrap();
        let (path, at) = target.split_once("?at=").unwrap();
        assert_eq!(path, format!("/{same}"));
        assert_eq!((at.len(), &at[at.len() - 1..]), (28, "Z"), "{at}");
        assert_eq!((same.len(), other.len()), (36, 36), "{body}");
        assert!(seconds.parse::<u64>().unwrap() > 1_700_000_000, "{body}");
        assert_eq!((day.len(), &day[4..5]), (10, "-"), "{body}");
        assert!((-3..=3).contains(&number.parse::<i32>().unwrap()), "{body}");
        assert_eq!(letters.len(), 40, "{body}");
        seen.extend([same, other, letters].map(str::to_owned));
    }
    assert_eq!(seen.len(), 60, "one is made up twice: {seen:?}");
}

/// k6 does not start without a secret that the script asks for: nothing is sent with an empty one.
#[test]
fn k6_sends_nothing_without_its_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let (port, arrived) = server();
    let request = OfScript {
        name: "one".into(),
        unsent: Ok(Unsent {
            draft: Draft {
                method: "GET".into(),
                address: format!("http://127.0.0.1:{port}/"),
                auth: Some(Auth::Bearer {
                    token: "a.b-c".into(),
                }),
                ..Draft::default()
            },
            given: None,
            environment: None,
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        }),
    };
    let runs = Runs {
        times: 1,
        seconds: 60,
    };
    let script = copy_as_k6(alone(vec![request]), runs, &SecretSources::system());
    if answers("k6", &["version"], dir.path()).is_none() {
        println!("code_languages: NOT TESTED with k6: it is not in this machine");
        return;
    }
    let ran = std::panic::catch_unwind(|| run_by_k6(&script, &[], dir.path()));
    let why = ran.unwrap_err().downcast::<String>().unwrap();
    assert!(why.contains("API_TOKEN has no value"), "{why}");
    assert_eq!(arrived.try_iter().count(), 0);
}
