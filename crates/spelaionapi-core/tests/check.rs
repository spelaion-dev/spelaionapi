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

/// A folder of requests that is a link could be all of the person's disk.
#[cfg(unix)]
#[test]
fn nothing_is_read_through_a_link() {
    let made = Repository::good();
    std::fs::write(made.dir.path().join("outside.pem"), KEY).unwrap();
    let link = |to: &str, at: &str| {
        let at = made.dir.path().join(".spelaion").join(at);
        std::os::unix::fs::symlink(made.dir.path().join(to), at).unwrap();
    };
    link("outside.pem", "key.pem");
    link(".", "around");
    let found = made.check().findings;
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found.iter().all(|one| one.severity == Severity::Warning));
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
