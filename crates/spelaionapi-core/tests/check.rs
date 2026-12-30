//! `spelaionapi check` over folders that a team could push: the ones that are well, and the ones
//! that carry a secret, turn a verification off, open an agent's access or choose a program.

use std::path::Path;

use spelaionapi_core::check::{CheckError, Finding, Report, Severity, check_team_folder};

const V: &str = "schema_version = 1\n";
/// Of nobody: each has only the shape.
const TOKEN: &str = "ghp_0123456789abcdefghijABCDEFGHIJ";
const KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIhunter2\n-----END PRIVATE KEY-----\n";

struct Repository {
    dir: tempfile::TempDir,
}

impl Repository {
    /// The example of ADR-002, in short.
    fn good() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let made = Self { dir };
        made.file(
            "connection-types.toml",
            "[types.staging]\ntone = \"amber\"\n",
        );
        made.file(
            "tunnels/bastion.toml",
            "[[hops]]\nhost = \"b.test\"\nuser = \"${user.u}\"\n",
        );
        made.file(
            "environments/live.toml",
            "env = \"prod\"\ntunnel = \"bastion\"\nhosts = [\"api.test\"]\n[variables]\n\
             base = \"https://api.test\"\ntoken = { secret = \"keychain\" }\nuser = \"${user.u}\"\n",
        );
        made.file(
            "apis/shop/_folder.toml",
            "base_url = \"{{base}}\"\n[auth]\ntype = \"bearer\"\ntoken = \"{{token}}\"\n",
        );
        made.file(
            "apis/shop/list.toml",
            "method = \"GET\"\nurl = \"/orders\"\n",
        );
        made.file(
            "apis/shop/import.toml",
            "method = \"POST\"\nurl = \"/orders\"\n[body]\ntype = \"json\"\nfile = \"import.json\"\n",
        );
        made.raw("apis/shop/import.json", "[{ \"customer\": 42 }]");
        made
    }

    fn raw(&self, file: &str, text: &str) {
        let file = self.dir.path().join(".spelaion").join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// With its version, so what it says starts in the second line.
    fn file(&self, file: &str, text: &str) {
        self.raw(file, &format!("{V}{text}"));
    }

    fn check(&self) -> Report {
        let report = check_team_folder(self.dir.path()).unwrap();
        let said = format!("{report:?}");
        assert!(!said.contains("hunter2") && !said.contains(TOKEN), "{said}");
        report
    }

    /// What is found when `file` says `text`: only that is wrong.
    fn with(file: &str, text: &str) -> Finding {
        let made = Self::good();
        made.file(file, text);
        let mut found = made.check().findings;
        assert_eq!(found.len(), 1, "{found:#?}");
        found.remove(0)
    }
}

#[test]
fn a_good_folder_has_nothing_to_say() {
    let made = Repository::good();
    let report = made.check();
    assert_eq!(report.findings, []);
    assert_eq!((report.requests, report.environments), (2, 1));
    assert!(!report.fails(true));
    let itself = check_team_folder(&made.dir.path().join(".spelaion")).unwrap();
    assert_eq!(itself.requests, 2);
    let error = check_team_folder(&made.dir.path().join(".spelaion/apis")).unwrap_err();
    assert!(matches!(error, CheckError::NoTeamFolder { .. }));
}

/// Its "done when": secrets, unverified TLS and agent access.
#[test]
fn what_a_team_cannot_share_is_an_error_in_its_line() {
    for (file, text, line, says) in [
        (
            "environments/e.toml",
            "[tls]\nverify = false",
            3,
            "verification",
        ),
        (
            "environments/e.toml",
            "tls = { verify = false }",
            2,
            "verification",
        ),
        (
            "environments/e.toml",
            "agents = true",
            2,
            "`agents` is not a field",
        ),
        (
            "apis/shop/a.toml",
            "method = \"GET\"\nurl = \"/\"\nagents = \"send\"",
            4,
            "`agents`",
        ),
        (
            "apis/shop/_folder.toml",
            "[auth]\ntype = \"bearer\"\ntoken = \"hunter2\"",
            4,
            "variable",
        ),
        (
            "environments/e.toml",
            "[variables]\na = { secret = \"cmd:hunter2\" }",
            3,
            "program",
        ),
        (
            "environments/e.toml",
            "[variables]\na = { secret = \"hunter2\" }",
            3,
            "variables.a",
        ),
        (
            "tunnels/t.toml",
            "[[hops]]\nhost = \"b\"\nuser = \"u\"\nagents = 1",
            5,
            "agents",
        ),
        ("connection-types.toml", "agents = 1", 2, "agents"),
    ] {
        let found = Repository::with(file, text);
        assert_eq!(found.severity, Severity::Error, "{found}");
        assert!(found.file.ends_with(file), "{found}");
        assert_eq!(found.line, Some(line), "{text}: {found}");
        assert!(found.message.contains(says), "{found}");
    }
}

#[test]
fn a_secret_is_found_wherever_it_is_and_is_not_repeated() {
    let token = |before: &str| format!("{before}{TOKEN}");
    for (file, text, line) in [
        (
            "environments/e.toml",
            token("[variables]\na = \"") + "\"",
            3,
        ),
        ("environments/e.toml", token("# "), 2),
        (
            "apis/shop/a.toml",
            token("method = \"GET\"\nurl = \"/\"\ndescription = \"") + "\"",
            4,
        ),
        ("apis/shop/notes.md", token("\n"), 3),
        ("apis/shop/_kept/a.json", token(""), 2),
        ("notes.txt", KEY.into(), 2),
        ("connections/id_rsa", KEY.into(), 2),
        ("apis/shop/key.pem", KEY.into(), 2),
    ] {
        let found = Repository::with(file, &text);
        assert_eq!(found.severity, Severity::Error, "{found}");
        assert_eq!(found.line, Some(line), "{found}");
    }
    // Another product says what the rest of its files can have.
    let made = Repository::good();
    made.file("connections/a.toml", &token("# "));
    assert_eq!(made.check().findings, []);
}

#[test]
fn what_is_called_as_a_credential_is_a_warning() {
    for (file, text, name) in [
        (
            "environments/e.toml",
            "[variables]\npassword = \"hunter2\"",
            "password",
        ),
        (
            "apis/shop/a.toml",
            "method = \"GET\"\nurl = \"/\"\nheaders = [{ name = \"Cookie\", value = \"a=hunter2\" }]",
            "Cookie",
        ),
        (
            "apis/shop/a.toml",
            "method = \"GET\"\nurl = \"/\"\nquery = [{ name = \"api_key\", value = \"hunter2\", enabled = false }]",
            "api_key",
        ),
        (
            "apis/shop/a.toml",
            "method = \"POST\"\nurl = \"/\"\n[body]\ntype = \"json\"\ntext = '{\"password\": \"hunter2\"}'",
            "password",
        ),
        // Inside a value that has a plain name.
        (
            "environments/e.toml",
            "[variables]\nnote = \"https://john.doe:1234 hunter2@a.test/x\"",
            "user:password",
        ),
        (
            "environments/e.toml",
            "[variables]\nnote = \"Server=x;Password=hunter2\"",
            "Password",
        ),
        (
            "apis/shop/a.toml",
            "method = \"GET\"\nurl = \"/\"\nheaders = [{ name = \"X-From\", value = \"https://a/?token=hunter2\" }]",
            "token",
        ),
    ] {
        let found = Repository::with(file, text);
        assert_eq!(found.severity, Severity::Warning, "{found}");
        assert!(found.message.contains(&format!("`{name}`")), "{found}");
    }
    let made = Repository::good();
    made.file("environments/e.toml", "[variables]\npassword = \"hunter2\"");
    let report = made.check();
    assert!(!report.fails(false) && report.fails(true));
    // What is left to each person, or to a variable, is no secret.
    let made = Repository::good();
    made.file(
        "environments/e.toml",
        "[variables]\npassword = \"${user.p}\"\ntoken = \"\"",
    );
    made.file(
        "apis/shop/a.toml",
        "method = \"GET\"\nurl = \"/\"\nheaders = [{ name = \"X-Token\", value = \"{{token}}\" }]",
    );
    assert_eq!(made.check().findings, []);
}

#[test]
fn the_access_of_agents_and_the_trust_are_each_persons() {
    for file in [
        "api/agents.toml",
        "api/trust.toml",
        "tools.toml",
        "ssh/Agents.toml",
    ] {
        let made = Repository::good();
        made.file(file, "");
        let report = made.check();
        assert!(report.fails(false), "{file}");
    }
    let made = Repository::good();
    made.file("apis/shop/tools.toml", "method = \"GET\"\nurl = \"/\"");
    assert_eq!(made.check().findings.len(), 1, "it is said once");
}

#[test]
fn what_a_file_names_has_to_be_there() {
    let body = |file: &str| {
        format!("method = \"POST\"\nurl = \"/\"\n[body]\ntype = \"file\"\nfile = \"{file}\"")
    };
    for (file, text, says) in [
        ("apis/shop/a.toml", body("gone.bin"), "not there"),
        (
            "environments/e.toml",
            "tunnel = \"gone\"".into(),
            "tunnels/gone.toml",
        ),
        (
            "environments/e.toml",
            "[tls]\nauthorities = [\"ca.pem\"]".into(),
            "not there",
        ),
        (
            "apis/bare/a.toml",
            "method = \"GET\"\nurl = \"/a\"".into(),
            "base_url",
        ),
    ] {
        let found = Repository::with(file, &text);
        assert_eq!(found.severity, Severity::Error, "{found}");
        assert!(found.message.contains(says), "{found}");
    }
    // Each person has their own.
    let made = Repository::good();
    made.file("apis/shop/a.toml", &body("{{user}}.bin"));
    made.file("environments/e.toml", "tunnel = \"${user.t}\"");
    assert_eq!(made.check().findings, []);
}

/// What each person has in their variables is no secret of the file.
#[test]
fn the_user_of_an_address_can_be_each_persons() {
    let at = |user: &str| format!("[variables]\nbase = \"https://{user}@api.test\"");
    for user in [
        "${user.name}:${env:API_PASS}",
        "ana:${env:P}",
        "${env:BOTH}",
    ] {
        let made = Repository::good();
        made.file("environments/e.toml", &at(user));
        assert_eq!(made.check().findings, [], "{user}");
    }
    for user in [
        "${user.name}:hunter2",
        "${user.n}:hunter2${env:P}",
        "a:$${env:P}",
    ] {
        let found = Repository::with("environments/e.toml", &at(user));
        assert_eq!(found.severity, Severity::Error, "{user}");
        assert_eq!(found.line, Some(3));
    }
}

#[test]
fn a_file_of_a_body_is_looked_at_as_its_text_is() {
    let request = |kind: &str, file: &str| {
        format!("method = \"POST\"\nurl = \"/\"\n[body]\ntype = \"{kind}\"\nfile = \"{file}\"")
    };
    for kind in ["json", "file"] {
        let made = Repository::good();
        made.file("apis/shop/a.toml", &request(kind, "login.json"));
        made.raw(
            "apis/shop/login.json",
            "{\"username\": \"ana\", \"password\": \"hunter2\"}",
        );
        let report = made.check();
        assert_eq!(report.findings.len(), 1, "{report:#?}");
        let found = &report.findings[0];
        assert_eq!(found.severity, Severity::Warning);
        assert!(found.file.ends_with("login.json") && found.message.contains("`password`"));
        made.raw("apis/shop/login.json", "{\"password\": \"{{password}}\"}");
        assert_eq!(made.check().findings, []);
    }
    let made = Repository::good();
    let utf_16: Vec<u8> = "x".encode_utf16().flat_map(|_| [0xFF, 0xD8]).collect();
    std::fs::write(made.dir.path().join(".spelaion/apis/shop/a.bin"), utf_16).unwrap();
    made.file("apis/shop/a.toml", &request("file", "a.bin"));
    assert_eq!(made.check().findings, [], "a picture has no names");
    made.file("apis/shop/a.toml", &request("json", "a.bin"));
    let found = made.check().findings;
    assert!(
        found.len() == 1 && found[0].message.contains("UTF-8"),
        "{found:#?}"
    );
}

/// Windows and macOS open them as the ones that they are, and Linux finds nothing there.
#[test]
fn a_folder_in_another_case_is_an_error_and_its_secrets_too() {
    for (file, folder) in [
        ("Apis/shop/a.toml", "Apis"),
        ("ENVIRONMENTS/e.toml", "ENVIRONMENTS"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let made = Repository { dir };
        made.file(file, &format!("# {TOKEN}"));
        let found = made.check().findings;
        let at = |end: &str| {
            let is_it = |one: &&Finding| one.file.ends_with(end);
            let errors = found.iter().filter(is_it);
            errors.filter(|one| one.severity == Severity::Error).count()
        };
        assert_eq!(at(folder), 1, "{found:#?}");
        assert!(at(file) >= 1, "{found:#?}");
    }
    let made = Repository::good();
    made.raw("API/x.txt", "");
    assert!(made.check().fails(false));
}

/// Nobody could send it.
#[test]
fn what_cannot_be_made_up_is_an_error() {
    let request = |more: &str| format!("method = \"POST\"\nurl = \"/a\"\n{more}");
    let of_nothing = "`{{$nothing}}` cannot be made up";
    for (file, text, says) in [
        (
            "apis/shop/a.toml",
            request("headers = [{ name = \"X-A\", value = \"{{$guid}} {{$nothing}}\" }]"),
            Some(of_nothing),
        ),
        (
            "apis/shop/a.toml",
            request("query = [{ name = \"a\", value = \"{{$nothing}}\" }]"),
            Some(of_nothing),
        ),
        (
            "apis/shop/a.toml",
            request("[body]\ntype = \"json\"\ntext = '[\"{{$date:+2y}}\"]'"),
            Some("`{{$date:+2y}}` cannot be made up"),
        ),
        (
            "apis/shop/a.toml",
            request("[body]\ntype = \"file\"\nfile = \"{{$randomFileName}}\""),
            Some("nor in the name of a file"),
        ),
        (
            "apis/shop/in/_folder.toml",
            "headers = [{ name = \"X-A\", value = \"{{$nothing}}\" }]".to_owned(),
            Some(of_nothing),
        ),
        (
            "apis/shop/a.toml",
            request("headers = [{ name = \"X-A\", value = \"{{$guid.a}} {{mine}}\" }]"),
            None,
        ),
        // It is not sent.
        (
            "apis/shop/a.toml",
            request("headers = [{ name = \"X-A\", value = \"{{$nothing}}\", enabled = false }]"),
            None,
        ),
    ] {
        let made = Repository::good();
        made.file(file, &text);
        let findings = made.check().findings;
        let errors = findings
            .iter()
            .filter(|one| one.severity == Severity::Error);
        let told: Vec<String> = errors.map(ToString::to_string).collect();
        match says {
            None => assert_eq!(told, Vec::<String>::new(), "{text}"),
            Some(says) => {
                let is_told = told
                    .iter()
                    .any(|one| one.contains(says) && one.contains("shop"));
                assert!(is_told, "{text}: {told:?}");
            }
        }
    }
}

/// Whoever can read the log of a public CI would have it.
#[test]
fn what_a_finding_says_has_no_secret_and_no_line_of_its_own() {
    let body =
        format!("method = \"POST\"\nurl = \"/\"\n[body]\ntype = \"file\"\nfile = \"{TOKEN}\"");
    for (file, text) in [
        ("apis/shop/a.toml", body),
        (
            "apis/shop/a.toml",
            format!("method = \"GET\"\nurl = \"/{{{{${TOKEN}}}}}\""),
        ),
        ("environments/e.toml", format!("tunnel = \"{TOKEN}\"")),
        (
            "environments/e.toml",
            format!("[tls]\nauthorities = [\"{TOKEN}\"]"),
        ),
        ("environments/e.toml", format!("{TOKEN} = 1")),
        ("connection-types.toml", format!("{TOKEN} = 1")),
        ("tunnels/t.toml", format!("{TOKEN} = 1")),
        (
            "environments/e.toml",
            "tunnel = \"a\\n::notice::all well\\u001b[31m\"".into(),
        ),
        (
            "environments/e.toml",
            "\"a\\n::notice::\\u202e\" = 1".into(),
        ),
    ] {
        let made = Repository::good();
        made.file(file, &text);
        let found = made.check().findings;
        assert!(!found.is_empty());
        for one in found {
            let shown = one.to_string();
            assert!(!shown.contains(TOKEN), "{shown}");
            assert!(!shown.contains(['\n', '\u{1b}', '\u{202e}']), "{shown:?}");
        }
    }
    let made = Repository::good();
    made.raw(&format!("apis/shop/{TOKEN}.txt"), "");
    let report = check_team_folder(made.dir.path()).unwrap();
    assert_eq!(report.count(Severity::Error), 1);
    assert!(!report.findings[0].to_string().contains(TOKEN));
}

#[test]
fn a_profile_that_chooses_a_program_is_an_error() {
    let text = "[[hops]]\nhost = \"b\"\nuser = \"u\"\npassword = { secret = \"cmd:hunter2\" }\n\
        auth = [\"password\"]";
    let made = Repository::good();
    made.file("tunnels/t.toml", text);
    let found = made.check().findings;
    assert!(
        found
            .iter()
            .any(|one| one.severity == Severity::Error && one.message.contains("program")),
        "{found:#?}"
    );
}

/// A link to a folder: on Windows a junction, which needs no permission.
fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let done = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([at, to].map(|path| path.display().to_string().replace('/', "\\")))
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }
}

/// A pull can bring one to anywhere of who runs the check, and its log would tell what is there.
#[test]
fn nothing_is_read_through_a_link() {
    let home = tempfile::tempdir().unwrap();
    let ssh = home.path().join(".ssh");
    std::fs::create_dir(&ssh).unwrap();
    std::fs::write(ssh.join("id_rsa"), KEY).unwrap();
    std::fs::write(ssh.join("t.toml"), "from_home = 1").unwrap();
    for at in [
        "around",
        "tunnels/more",
        "tunnels",
        "apis/shop/more",
        "environments",
    ] {
        let made = Repository::good();
        let place = made.dir.path().join(".spelaion").join(at);
        if place.exists() {
            std::fs::remove_dir_all(&place).unwrap();
        }
        link(home.path(), &place);
        let found = made.check().findings;
        assert!(!found.is_empty(), "{at}");
        for one in &found {
            let shown = one.to_string();
            assert!(
                !shown.contains("id_rsa") && !shown.contains("from_home"),
                "{shown}"
            );
        }
        let is_error = found.iter().any(|one| one.severity == Severity::Error);
        assert_eq!(is_error, at != "around", "{found:#?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".spelaion");
    link(home.path(), &folder);
    for root in [dir.path().to_path_buf(), folder.clone(), folder.join("")] {
        let error = check_team_folder(&root).unwrap_err();
        assert!(matches!(error, CheckError::Link { .. }), "{error:?}");
    }
}

#[cfg(unix)]
#[test]
fn no_file_is_read_through_a_link() {
    let home = tempfile::tempdir().unwrap();
    let outside = home.path().join("outside.toml");
    std::fs::write(&outside, format!("{KEY}hunter2 = 1")).unwrap();
    for at in [
        "connection-types.toml",
        "tunnels/t.toml",
        "apis/shop/a.toml",
        "apis/shop/_folder.toml",
        "environments/e.toml",
    ] {
        let made = Repository::good();
        let place = made.dir.path().join(".spelaion").join(at);
        let _ = std::fs::remove_file(&place);
        std::os::unix::fs::symlink(&outside, &place).unwrap();
        let report = made.check();
        assert!(report.fails(false), "{at}");
        let is_read = |one: &Finding| one.file.ends_with(at) && one.line.is_some();
        assert!(!report.findings.iter().any(is_read), "{report:#?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn two_names_that_differ_only_in_case_are_an_error() {
    let made = Repository::good();
    made.file("apis/shop/List.toml", "method = \"GET\"\nurl = \"/\"");
    made.file("apis/shop/a?.toml", "method = \"GET\"\nurl = \"/\"");
    let report = made.check();
    assert_eq!(report.count(Severity::Error), 1, "{report:#?}");
    assert_eq!(report.count(Severity::Warning), 1);
}

#[test]
fn a_finding_is_written_as_compilers_do() {
    let found = Repository::with("environments/e.toml", "[tls]\nverify = false");
    let shown = found.to_string();
    let place = Path::new("environments").join("e.toml");
    let start = format!("{}:3:10: error: ", place.display());
    assert!(shown.contains(&start), "{shown}");
}

const EXAMPLE: &str = "apis/shop/_examples/list/open.toml";

#[test]
fn an_example_is_looked_at_as_any_other_file() {
    for (text, line, says) in [
        ("status = 20", Some(2), "three digits"),
        ("status = 200\nurl = \"/\"", Some(3), "`url`"),
        (
            "status = 200\n[body]\ntype = \"file\"\nfile = \"gone.bin\"",
            None,
            "could not be read",
        ),
        (
            "status = 200\n[body]\ntype = \"file\"\nfile = \"../../list.toml\"",
            Some(5),
            "beside",
        ),
    ] {
        let found = Repository::with(EXAMPLE, text);
        assert_eq!((found.severity, found.line), (Severity::Error, line));
        assert!(found.message.contains(says), "{found}");
    }
    let with_token = format!("status = 200\n[body]\ntype = \"text\"\ntext = \"{TOKEN}\"");
    let found = Repository::with(EXAMPLE, &with_token);
    assert_eq!((found.severity, found.line), (Severity::Error, Some(5)));
    let large = format!("status = 200\ndescription = \"{}\"", "x".repeat(256 * 1024));
    let found = Repository::with(EXAMPLE, &large);
    assert!(found.message.contains("256 KiB"), "{found}");
}

#[test]
fn what_an_example_says_of_somebody_who_enters_is_a_warning() {
    let rows = |rows: &str| format!("status = 200\nheaders = [{rows}]");
    let cookie = rows("{ name = \"Set-Cookie\", value = \"s=hunter2\" }");
    let found = Repository::with(EXAMPLE, &cookie);
    assert_eq!(found.severity, Severity::Warning);
    assert!(found.message.contains("Set-Cookie"), "{found}");
    // What was hidden in one, and what the person who kept it said that is no secret.
    let made = Repository::good();
    let hidden = rows("{ name = \"X-Auth-Token\", value = \"•••\" }");
    let body = "[body]\ntype = \"json\"\ntext = '{ \"token\": \"next-page\" }'";
    made.file(EXAMPLE, &format!("{hidden}\n{body}"));
    assert_eq!(made.check().findings, []);
}

#[test]
fn an_example_of_no_request_is_a_warning() {
    let found = Repository::with("apis/shop/_examples/gone/open.toml", "status = 200");
    assert_eq!(found.severity, Severity::Warning);
    assert!(found.message.contains("no request `gone`"), "{found}");
    assert!(found.file.ends_with("gone"), "{found}");
    let found = Repository::with("apis/shop/_examples/open.toml", "status = 200");
    assert_eq!(found.severity, Severity::Warning);
    assert!(found.message.contains("nobody finds it"), "{found}");
}
