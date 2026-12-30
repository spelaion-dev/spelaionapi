//! Network profiles made, edited and deleted here. Their files are shared with SpelaionDB and
//! SpelaionSSH: nothing that this app does not read is lost, and no password is ever in one.

use spelaion_files::FileOf;
use spelaion_files::keychain::look;
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::profiles::{
    AuthMethod, PasswordRef, ProfileHop, ProfileProxy, ProfileProxyKind, find_profiles,
    parse_profile,
};
use spelaion_files::reference::ReferenceProblem;

use super::*;
use crate::collections::SaveError;

fn hop(host: &str) -> ProfileHop {
    ProfileHop {
        host: host.into(),
        port: None,
        user: "ana".into(),
        auth: vec![AuthMethod::Agent],
        identity_file: None,
        password: None,
        command: None,
    }
}

fn hop_with(host: &str, secret: &str) -> ProfileHop {
    ProfileHop {
        auth: vec![AuthMethod::Password],
        password: Some(PasswordRef::new(secret)),
        ..hop(host)
    }
}

fn proxy_with(host: &str, secret: &str) -> ProfileProxy {
    ProfileProxy {
        kind: ProfileProxyKind::Socks5,
        host: host.into(),
        port: 1080,
        user: Some("ana".into()),
        password: Some(PasswordRef::new(secret)),
    }
}

fn through(hops: Vec<ProfileHop>) -> ProfileSays {
    ProfileSays {
        hops,
        ..ProfileSays::default()
    }
}

fn typed(all: &[(PasswordOf, &str)]) -> BTreeMap<PasswordOf, Secret> {
    let all = all.iter().map(|(of, secret)| (*of, Secret::new(*secret)));
    all.collect()
}

fn none() -> BTreeMap<PasswordOf, Secret> {
    BTreeMap::new()
}

/// The profiles of a person, or of a team, with a keychain.
struct Made {
    person: Person,
    of: FileOf,
}

impl Made {
    fn new(of: FileOf) -> Self {
        let person = Person::new();
        std::fs::create_dir_all(person.dir.path().join("repo/.spelaion")).unwrap();
        std::fs::create_dir_all(person.personal()).unwrap();
        Self { person, of }
    }

    fn root(&self) -> PathBuf {
        match self.of {
            FileOf::Person => self.person.personal(),
            FileOf::Team => self.person.dir.path().join("repo/.spelaion"),
        }
    }

    fn folder(&self) -> EnvironmentsFolder {
        match self.of {
            FileOf::Person => self.person.folder(),
            FileOf::Team => EnvironmentsFolder::team(&self.root(), &self.person.personal()),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root().join(format!("tunnels/{name}.toml"))
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.file(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.file(name)).unwrap()
    }

    fn keychain(&self) -> &Memory {
        self.person.keychain.as_ref()
    }

    fn keep(&self, entry: &str, secret: &str) {
        self.keychain().set(entry, &Secret::new(secret)).unwrap();
    }

    fn create(
        &self,
        name: &str,
        says: &ProfileSays,
        typed: &BTreeMap<PasswordOf, Secret>,
    ) -> Result<(), ChangeError> {
        let folder = self.folder();
        folder.create_profile(name, says, typed, self.keychain())
    }

    /// What the window does: it reads it, changes something of it, and saves it.
    fn edit(
        &self,
        name: &str,
        change: impl FnOnce(&mut ProfileSays),
        typed: &BTreeMap<PasswordOf, Secret>,
    ) -> Result<(), ChangeError> {
        let opened = self.folder().open_profile(name).unwrap();
        let mut says = ProfileSays::from(&opened.says);
        change(&mut says);
        let folder = self.folder();
        folder.save_profile(name, &opened.revision, &says, typed, self.keychain())
    }

    fn delete(&self, name: &str) -> Result<(), ChangeError> {
        self.folder().delete_profile(name, self.keychain())
    }

    /// What the entry of the profile `office` was called before: by SpelaionDB until its 0.22, which
    /// SpelaionSSH reads too, and by SpelaionSSH until its 0.11, which wrote a folder of Windows
    /// without its `\\?\`.
    fn older(&self, of: PasswordOf) -> [String; 2] {
        let root = FolderRoot::of(&self.person.dir.path().join("repo")).unwrap();
        let root = root.as_str();
        let roots = [root, root.strip_prefix(r"\\?\").unwrap_or(root)];
        roots.map(|root| format!("repo:{root}/tunnel/office/{}/password", at(of)))
    }

    /// The one of today.
    fn today(&self, of: PasswordOf) -> String {
        let [older, _] = self.older(of);
        older.replace("/tunnel/", "//tunnel/")
    }

    /// What SpelaionDB and SpelaionSSH would say to the server that is there.
    fn sent(&self, of: PasswordOf) -> [Option<String>; 2] {
        let [db, ssh] = self.older(of);
        [vec![db.clone()], vec![db, ssh]].map(|older| {
            let found = look(self.keychain(), &self.today(of), &older).unwrap();
            found.map(|secret| secret.expose().to_owned())
        })
    }

    fn names(&self) -> Vec<String> {
        let found = find_profiles(&self.root().join("tunnels")).0;
        found.into_iter().map(|one| one.name).collect()
    }
}

const PROXY: PasswordOf = PasswordOf::Proxy;
const FIRST: PasswordOf = PasswordOf::Hop(0);
const SECOND: PasswordOf = PasswordOf::Hop(1);

fn at(of: PasswordOf) -> String {
    match of {
        PasswordOf::Proxy => "proxy".to_owned(),
        PasswordOf::Hop(n) => (n + 1).to_string(),
    }
}

/// A proxy and two servers, each with its password in the keychain.
fn three() -> ProfileSays {
    ProfileSays {
        proxy: Some(proxy_with("proxy.test", "keychain")),
        ..through(vec![
            hop_with("a.test", "keychain"),
            hop_with("b.test", "keychain"),
        ])
    }
}

/// While it is there, `file` can be read, and neither written nor deleted.
struct Stuck {
    #[cfg(windows)]
    _open: std::fs::File,
    #[cfg(unix)]
    folder: PathBuf,
}

impl Stuck {
    #[cfg(windows)]
    fn new(file: &Path) -> Self {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        let mut options = std::fs::OpenOptions::new();
        let open = options.read(true).share_mode(FILE_SHARE_READ).open(file);
        Self {
            _open: open.unwrap(),
        }
    }

    #[cfg(unix)]
    fn new(file: &Path) -> Self {
        let folder = file.parent().unwrap().to_path_buf();
        Self::can_change(&folder, false);
        Self { folder }
    }

    #[cfg(unix)]
    fn can_change(folder: &Path, can: bool) {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if can { 0o755 } else { 0o555 };
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(folder, mode).unwrap();
    }
}

#[cfg(unix)]
impl Drop for Stuck {
    fn drop(&mut self) {
        Self::can_change(&self.folder, true);
    }
}

fn why(told: Result<(), ChangeError>) -> SaveError {
    match told {
        Err(ChangeError::File(error)) => error,
        other => panic!("{other:?}"),
    }
}

/// The place in a profile that is wrong, and why.
fn invalid(told: Result<(), ChangeError>) -> (String, EnvironmentProblem) {
    match why(told) {
        SaveError::Invalid(problem) => match *problem.reason {
            ProblemReason::Environment(InvalidEnvironment { field, problem }) => (field, problem),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_profile_made_here_is_as_the_other_products_write_it() {
    let made = Made::new(FileOf::Person);
    let says = ProfileSays {
        connect_timeout: Some(30),
        proxy: Some(proxy_with("proxy.test", "keychain")),
        hops: vec![
            ProfileHop {
                port: Some(2222),
                auth: vec![AuthMethod::Key, AuthMethod::Password],
                identity_file: Some("~/.ssh/id_ed25519".into()),
                password: Some(PasswordRef::new("keychain")),
                ..hop("eu.test")
            },
            hop("inside.test"),
        ],
        ..ProfileSays::default()
    };
    let secrets = [
        (PasswordOf::Proxy, "of-the-proxy"),
        (PasswordOf::Hop(0), SECRET),
    ];
    made.create("office/eu", &says, &typed(&secrets)).unwrap();
    let text = made.text("office/eu");
    assert_eq!(
        text,
        "schema_version = 1\nconnect_timeout = 30\n\n\
         [proxy]\ntype = \"socks5\"\nhost = \"proxy.test\"\nport = 1080\nuser = \"ana\"\n\
         password = { secret = \"keychain\" }\n\n\
         [[hops]]\nhost = \"eu.test\"\nport = 2222\nuser = \"ana\"\n\
         auth = [\"key\", \"password\"]\nidentity_file = \"~/.ssh/id_ed25519\"\n\
         password = { secret = \"keychain\" }\n\n\
         [[hops]]\nhost = \"inside.test\"\nuser = \"ana\"\nauth = [\"agent\"]\n"
    );
    // The names that the other two look for it by.
    let kept = [
        ("~/tunnel/office/eu/1/password", SECRET),
        ("~/tunnel/office/eu/proxy/password", "of-the-proxy"),
    ];
    let kept = kept.map(|(entry, secret)| (entry.to_owned(), secret.to_owned()));
    assert_eq!(made.keychain().all(), kept.into());

    let read = parse_profile(&made.file("office/eu"), &text).unwrap();
    assert_eq!(ProfileSays::from(&read), says);
    let opened = made.folder().open_profile("office/eu").unwrap();
    assert_eq!(opened.says, read);
    assert_eq!(made.folder().tunnels(), ["office/eu"]);
    let listed = made.folder().profiles();
    assert_eq!(listed.profiles[0].name, "office/eu");
    assert_eq!(listed.profiles[0].content.as_ref().unwrap(), &read);
}

#[test]
fn a_new_profile_takes_the_place_of_none_and_has_a_name_that_works_everywhere() {
    let made = Made::new(FileOf::Person);
    made.write("Office", "[[hops]]\nhost = \"h\"\nuser = \"u\"");
    made.write("broken", "nonsense");
    let was = (made.text("Office"), made.text("broken"));
    let says = through(vec![hop("eu.test")]);
    for taken in ["Office", "office", "broken"] {
        let told = why(made.create(taken, &says, &none()));
        assert!(matches!(told, SaveError::Exists { .. }), "{taken}: {told}");
    }
    assert_eq!((made.text("Office"), made.text("broken")), was);
    for name in [
        "",
        " ",
        "/",
        "/a",
        "a/",
        "a//b",
        ".",
        "..",
        "../a",
        "a/../b",
        "a/./b",
        ".a",
        ".a/b",
        "a\\b",
        "C:a",
        "a:b",
        "con",
        "a/NUL",
        "com1.x",
        "a.",
        "a b",
        "ñ",
        "a\nb",
        "${env:SET}",
    ] {
        let told = why(made.create(name, &says, &none()));
        assert!(
            matches!(told, SaveError::BadName { .. }),
            "{name:?}: {told}"
        );
    }
    assert_eq!(made.names(), ["Office", "broken"]);
    // Nor is anything left out of `tunnels/`.
    let personal = std::fs::read_dir(made.root()).unwrap();
    assert_eq!(personal.count(), 1);
    made.create("eu_1.b-2/c", &says, &none()).unwrap();
}

#[test]
fn a_profile_keeps_what_this_app_does_not_read() {
    let made = Made::new(FileOf::Person);
    let text = "# Ours\nschema_version = 1\nkeepalive_count = 5 # patient\n\n\
        [before]\n# The VPN\nprogram = \"rasdial\"\nargs = [\"office\"]\n\n\
        # Frankfurt\n[[hops]]\nuser = \"ana\" # not root\nhost = \"eu.test\"\n\n\
        # The inner one\n[[hops]]\nhost = 'inside.test'\nuser = \"ana\"\nauth = [ \"agent\" ]\n\n\
        [proxy]\nhost = \"proxy.test\" # the old one\nport = 1080\ntype = \"http\"\n";
    std::fs::create_dir_all(made.root().join("tunnels")).unwrap();
    for ends in ["\n", "\r\n"] {
        let text = text.replace('\n', ends);
        std::fs::write(made.file("office"), &text).unwrap();
        made.edit("office", |_| (), &none()).unwrap();
        assert_eq!(made.text("office"), text);
        made.edit("office", |now| now.hops[0].host = "de.test".into(), &none())
            .unwrap();
        assert_eq!(
            made.text("office"),
            text.replace("\"eu.test\"", "\"de.test\"")
        );
    }
    let ssm = "[ssm]\ntarget = \"i-1\"\nregion = \"eu-west-1\" # ours\n";
    made.write("cloud", ssm);
    let change = |now: &mut ProfileSays| now.connect_timeout = Some(9);
    made.edit("cloud", change, &none()).unwrap();
    let now = made.text("cloud");
    assert!(
        now.ends_with(ssm) && now.contains("connect_timeout = 9\n"),
        "{now}"
    );
}

/// What is written about a server is above it, wherever it goes.
#[test]
fn what_is_written_beside_a_hop_goes_with_it() {
    let made = Made::new(FileOf::Person);
    let one = |host: &str| {
        format!("\n# About {host}\n[[hops]]\nhost = \"{host}\" # {host}\nuser = \"ana\"\n")
    };
    let before = "\n[before]\nprogram = \"vpn\"\n";
    let with = |hosts: &[&str]| {
        let hops: String = hosts.iter().map(|host| one(host)).collect();
        format!("{hops}{before}")
    };
    let write = || made.write("office", &with(&["a", "b", "c"]));
    for hosts in [&["b", "a", "c"][..], &["c", "a", "b"], &["b", "c"], &["b"]] {
        write();
        let change = |now: &mut ProfileSays| {
            now.hops = hosts.iter().map(|host| hop(host)).collect();
        };
        made.edit("office", change, &none()).unwrap();
        let expected = format!("schema_version = 1\n{}", with(hosts));
        assert_eq!(made.text("office"), expected);
    }
    // A new one between two, and another in the place of the last.
    write();
    let change = |now: &mut ProfileSays| {
        now.hops[2].host = "d".into();
        now.hops.insert(1, hop("new"));
    };
    made.edit("office", change, &none()).unwrap();
    let new =
        |host: &str| format!("\n[[hops]]\nhost = \"{host}\"\nuser = \"ana\"\nauth = [\"agent\"]\n");
    let hops = [one("a"), new("new"), one("b"), new("d")].concat();
    let expected = format!("schema_version = 1\n{hops}{before}");
    assert_eq!(made.text("office"), expected);

    // Nothing is left of the way that it had.
    write();
    let change = |now: &mut ProfileSays| {
        now.hops.clear();
        now.proxy = Some(proxy_with("proxy.test", "prompt"));
    };
    made.edit("office", change, &none()).unwrap();
    let now = made.text("office");
    assert!(now.contains("[proxy]") && now.contains("[before]"), "{now}");
    assert!(!now.contains("hops"), "{now}");
}

/// A hop's password may be under a header of its own: it does not end up in another hop.
#[test]
fn a_hop_goes_whole_however_it_is_written() {
    let made = Made::new(FileOf::Person);
    made.write(
        "office",
        "[[hops]]\nhost = \"a\"\nuser = \"ana\"\nauth = [\"password\"]\n\
         [hops.password]\nsecret = \"env:A\"\n\
         [[hops]]\nhost = \"b\"\nuser = \"ana\"\nauth = [\"password\"]\n\
         [hops.password]\nsecret = \"env:B\"\n",
    );
    made.edit("office", |now| now.hops.reverse(), &none())
        .unwrap();
    let now = made.folder().open_profile("office").unwrap().says;
    let expected = [hop_with("b", "env:B"), hop_with("a", "env:A")];
    assert_eq!(ProfileSays::from(&now).hops, expected);
    made.write("inline", "hops = [{ host = \"a\", user = \"ana\" }]");
    made.edit("inline", |now| now.hops.push(hop("b")), &none())
        .unwrap();
    let now = made.folder().open_profile("inline").unwrap().says;
    assert_eq!(ProfileSays::from(&now).hops, [hop("a"), hop("b")]);
}

#[test]
fn a_file_that_changed_or_does_not_load_is_not_written_over() {
    let made = Made::new(FileOf::Person);
    let text = "[[hops]]\nhost = \"a\"\nuser = \"ana\"\npassword = { secret = \"keychain\" }";
    made.write("office", text);
    made.keep("~/tunnel/office/1/password", SECRET);
    let opened = made.folder().open_profile("office").unwrap();
    let says = through(vec![hop("b")]);
    let save = || {
        let folder = made.folder();
        folder.save_profile("office", &opened.revision, &says, &none(), made.keychain())
    };
    // Even where only a comment is new, or a part that the window does not show.
    for more in [
        "\n# a comment",
        "\n[before]\nprogram = \"vpn\"",
        "\nnew = 1",
        "\n[[",
    ] {
        made.write("office", &format!("{text}{more}"));
        let told = why(save());
        assert!(matches!(told, SaveError::Changed { .. }), "{more}: {told}");
        assert!(made.text("office").ends_with(more));
    }
    for more in ["\nhunter2 = 1", "\n[["] {
        made.write("office", &format!("{text}{more}"));
        let told = made.folder().open_profile("office").unwrap_err();
        assert!(!told.to_string().contains("host = "), "{told}");
        let told = why(made.delete("office"));
        assert!(matches!(told, SaveError::DoesNotLoad(_)), "{told}");
        assert!(made.text("office").ends_with(more));
    }
    std::fs::remove_file(made.file("office")).unwrap();
    assert!(matches!(why(save()), SaveError::Changed { .. }));
    assert!(!made.file("office").exists());
    assert_eq!(made.keychain().names(), ["~/tunnel/office/1/password"]);
}

#[test]
fn a_password_goes_with_its_server_and_to_no_other() {
    let entry = |at: &str| format!("~/tunnel/office/{at}/password");
    let start = || {
        let made = Made::new(FileOf::Person);
        let says = ProfileSays {
            proxy: Some(proxy_with("proxy.test", "keychain")),
            ..through(vec![hop_with("a", "keychain"), hop_with("b", "keychain")])
        };
        let secrets = [
            (PasswordOf::Proxy, "p"),
            (PasswordOf::Hop(0), "a"),
            (PasswordOf::Hop(1), "b"),
        ];
        made.create("office", &says, &typed(&secrets)).unwrap();
        // What is not the profile's own is never touched.
        made.keep("shared", SECRET);
        made.keep("~/tunnel/office2/1/password", SECRET);
        made.keep("~/environment/office/0/value", SECRET);
        made
    };
    type Change = fn(&mut ProfileSays);
    let port: Change = |now| now.hops[0].port = Some(2222);
    let user: Change = |now| now.hops[1].user = "root".into();
    let host: Change = |now| now.hops[0].host = "evil.test".into();
    let proxy: Change = |now| now.proxy.as_mut().unwrap().host = "evil.test".into();
    let proxy_port: Change = |now| now.proxy.as_mut().unwrap().port = 1081;
    let kind: Change = |now| now.proxy.as_mut().unwrap().kind = ProfileProxyKind::Http;
    type Typed = &'static [(PasswordOf, &'static str)];
    type Kept = &'static [(&'static str, &'static str)];
    const ALL: Kept = &[("proxy", "p"), ("1", "a"), ("2", "b")];
    let cases: [(Change, Typed, Kept); 14] = [
        (|_| (), &[], ALL),
        (|now| now.connect_timeout = Some(1), &[], ALL),
        (|now| now.hops[0].port = Some(22), &[], ALL),
        (host, &[], &[("proxy", "p"), ("2", "b")]),
        (port, &[], &[("proxy", "p"), ("2", "b")]),
        (user, &[], &[("proxy", "p"), ("1", "a")]),
        (proxy, &[], &[("1", "a"), ("2", "b")]),
        (proxy_port, &[], &[("1", "a"), ("2", "b")]),
        (kind, &[], &[("1", "a"), ("2", "b")]),
        (
            host,
            &[(PasswordOf::Hop(0), "new")],
            &[("proxy", "p"), ("1", "new"), ("2", "b")],
        ),
        (
            |now| now.hops.reverse(),
            &[],
            &[("proxy", "p"), ("1", "b"), ("2", "a")],
        ),
        (
            |now| drop(now.hops.remove(0)),
            &[],
            &[("proxy", "p"), ("1", "b")],
        ),
        (
            |now| {
                now.hops[0].password = Some(PasswordRef::new("keychain:shared"));
                now.hops[1].password = None;
                now.proxy = None;
            },
            // A secret for what is not in the keychain goes nowhere.
            &[(PasswordOf::Hop(1), "lost"), (PasswordOf::Hop(7), "lost")],
            &[],
        ),
        (
            |now| now.hops.insert(0, hop_with("first", "keychain")),
            &[],
            &[("proxy", "p"), ("2", "a"), ("3", "b")],
        ),
    ];
    for (n, (change, secrets, expected)) in cases.into_iter().enumerate() {
        let made = start();
        made.edit("office", change, &typed(secrets)).unwrap();
        let mut now = made.keychain().all();
        for other in [
            "shared",
            "~/tunnel/office2/1/password",
            "~/environment/office/0/value",
        ] {
            assert_eq!(now.remove(other).as_deref(), Some(SECRET), "{n}: {other}");
        }
        let expected = expected
            .iter()
            .map(|(at, secret)| (entry(at), (*secret).to_owned()));
        assert_eq!(now, expected.collect(), "{n}");
        assert!(!made.text("office").contains("new\""), "{n}");
    }
}

/// SpelaionDB and SpelaionSSH still read a team's password under the name that they gave it before,
/// where there is none under today's.
#[test]
fn a_password_with_an_older_name_goes_with_its_server_and_to_no_other() {
    type Change = fn(&Made);
    fn edit(made: &Made, change: fn(&mut ProfileSays), secrets: &[(PasswordOf, &str)]) {
        made.edit("office", change, &typed(secrets)).unwrap();
    }
    fn another(made: &Made) {
        let mut says = three();
        says.proxy = Some(proxy_with("evil.test", "keychain"));
        says.hops[0].host = "evil.test".into();
        says.hops[1].host = "evil.test".into();
        made.create("office", &says, &none()).unwrap();
    }
    // What is said then to the proxy and to each server, and how many still have an older name.
    type Sent = [Option<&'static str>; 3];
    let cases: [(Change, Sent, usize); 9] = [
        (
            |made| edit(made, |now| now.connect_timeout = Some(9), &[]),
            [Some("p"), Some("a"), Some("b")],
            3,
        ),
        (
            |made| edit(made, |now| now.hops[0].host = "new.test".into(), &[]),
            [Some("p"), None, Some("b")],
            2,
        ),
        (
            |made| edit(made, |now| now.hops.reverse(), &[]),
            [Some("p"), Some("b"), Some("a")],
            1,
        ),
        (
            |made| edit(made, |now| drop(now.hops.remove(0)), &[]),
            [Some("p"), Some("b"), None],
            1,
        ),
        (
            |made| {
                let change = |now: &mut ProfileSays| now.proxy.as_mut().unwrap().port = 1;
                edit(made, change, &[]);
            },
            [None, Some("a"), Some("b")],
            2,
        ),
        (
            |made| edit(made, |_| (), &[(SECOND, "typed")]),
            [Some("p"), Some("a"), Some("typed")],
            2,
        ),
        (
            |made| edit(made, |now| now.hops[0].password = None, &[]),
            [Some("p"), None, Some("b")],
            2,
        ),
        (
            |made| {
                made.delete("office").unwrap();
                another(made);
            },
            [None; 3],
            0,
        ),
        // Somebody else deleted its file.
        (
            |made| {
                std::fs::remove_file(made.file("office")).unwrap();
                another(made);
            },
            [None; 3],
            0,
        ),
    ];
    for whose in [0, 1] {
        for (n, (change, expected, left)) in cases.iter().enumerate() {
            let made = Made::new(FileOf::Team);
            made.create("office", &three(), &none()).unwrap();
            for (of, secret) in [(PROXY, "p"), (FIRST, "a"), (SECOND, "b")] {
                made.keep(&made.older(of)[whose], secret);
            }
            change(&made);
            for (of, expected) in [PROXY, FIRST, SECOND].into_iter().zip(expected) {
                let [db, ssh] = made.sent(of);
                assert_eq!(ssh.as_deref(), *expected, "{whose}, {n}: {of:?}");
                // SpelaionDB does not read the other's.
                assert!(db.is_none() || db == ssh, "{whose}, {n}: {of:?}: {db:?}");
            }
            let names = made.keychain().names();
            let older = names.iter().filter(|name| !name.contains("//"));
            assert_eq!(older.count(), *left, "{whose}, {n}: {names:?}");
        }
    }
}

/// Its place had one, and the other two products would send it there.
#[test]
fn a_server_with_no_password_kept_does_not_take_the_one_of_its_new_place() {
    for name in [Made::today, |made: &Made, of| made.older(of)[0].clone()] {
        let made = Made::new(FileOf::Team);
        made.create("office", &three(), &none()).unwrap();
        made.keep(&name(&made, FIRST), "a");
        made.edit("office", |now| now.hops.reverse(), &none())
            .unwrap();
        assert_eq!(made.sent(FIRST), [None, None]);
        assert_eq!(made.sent(SECOND), [Some("a".to_owned()), Some("a".into())]);
    }
}

/// Once it is back, each password would be the one of another server.
#[test]
fn what_would_move_a_password_waits_for_the_keychain() {
    type Change = fn(&mut ProfileSays);
    let moves: [(Change, &[(PasswordOf, &str)]); 7] = [
        (|now| now.hops.reverse(), &[]),
        (|now| drop(now.hops.remove(0)), &[]),
        (|now| drop(now.hops.pop()), &[]),
        (|now| now.hops[0].host = "new.test".into(), &[]),
        (|now| now.hops[1].password = None, &[]),
        (|now| now.proxy = None, &[]),
        (|_| (), &[(FIRST, "typed")]),
    ];
    let stays: [Change; 5] = [
        |now| now.connect_timeout = Some(9),
        |now| now.hops[0].port = Some(22),
        |now| now.hops[0].identity_file = Some("~/.ssh/id".into()),
        |now| now.hops.push(hop("c.test")),
        |now| now.hops.push(hop_with("d.test", "keychain")),
    ];
    for older in [false, true] {
        let made = Made::new(FileOf::Team);
        made.create("office", &three(), &none()).unwrap();
        for (of, secret) in [(PROXY, "p"), (FIRST, "a"), (SECOND, "b")] {
            let [name, _] = made.older(of);
            made.keep(&if older { name } else { made.today(of) }, secret);
        }
        let kept = made.keychain().all();
        let is_missing = |is| made.keychain().is_missing.store(is, Ordering::SeqCst);
        is_missing(true);
        let text = made.text("office");
        for (n, (change, secrets)) in moves.into_iter().enumerate() {
            let told = made.edit("office", change, &typed(secrets));
            let is_said = matches!(
                told,
                Err(ChangeError::SecretsNotKept(KeychainError::Unavailable))
            );
            assert!(is_said, "{n}: {told:?}");
        }
        let told = made.delete("office");
        let is_said = matches!(
            told,
            Err(ChangeError::SecretsNotForgotten(KeychainError::Unavailable))
        );
        assert!(is_said, "{told:?}");
        assert_eq!(made.text("office"), text);
        for change in stays {
            made.edit("office", change, &none()).unwrap();
        }
        // None of its own is there.
        let asks = ProfileSays {
            proxy: None,
            ..through(vec![hop("a.test"), hop_with("b.test", "prompt")])
        };
        made.create("asks", &asks, &none()).unwrap();
        made.edit("asks", |now| now.hops.reverse(), &none())
            .unwrap();
        made.delete("asks").unwrap();
        is_missing(false);
        assert_eq!(made.keychain().all(), kept);
    }
}

/// On Windows no other folder can have written an older name: a path has no `/` there.
#[cfg(unix)]
#[test]
fn an_older_name_that_another_folder_may_have_written_is_left_alone() {
    let made = Made::new(FileOf::Team);
    made.create("office", &three(), &none()).unwrap();
    let [name, _] = made.older(FIRST);
    made.keep(&name, SECRET);
    let root = FolderRoot::of(&made.person.dir.path().join("repo")).unwrap();
    let nested = root.as_path().join("tunnel");
    let change = |host: &'static str| {
        made.edit("office", move |now| now.hops[0].host = host.into(), &none())
    };
    // It is a repository now, or was one that SpelaionDB trusted.
    std::fs::create_dir_all(nested.join(".spelaion")).unwrap();
    change("one.test").unwrap();
    std::fs::remove_dir_all(&nested).unwrap();
    let list = made.person.personal().join("trusted-workspaces.toml");
    for field in [
        format!("trusted = [{:?}]", nested.display().to_string()),
        format!("legacy = [{:?}]", nested.display().to_string()),
        format!(
            "[[pinned]]\nroot = {:?}\nitem = \"x\"\nfields = {{}}",
            nested.display().to_string()
        ),
    ] {
        std::fs::write(&list, format!("version = 2\n{field}\n")).unwrap();
        change("two.test").unwrap();
        change("one.test").unwrap();
    }
    assert_eq!(made.keychain().names(), std::slice::from_ref(&name));

    // It is not known: nothing of a password changes, and the rest does.
    for text in ["nonsense", "version = 3", "trusted = 1"] {
        std::fs::write(&list, text).unwrap();
        let told = why(change("three.test"));
        assert!(matches!(told, SaveError::DoesNotLoad(_)), "{text}: {told}");
        assert!(matches!(
            why(made.delete("office")),
            SaveError::DoesNotLoad(_)
        ));
        made.edit("office", |now| now.connect_timeout = Some(9), &none())
            .unwrap();
        made.edit("office", |now| now.connect_timeout = None, &none())
            .unwrap();
    }
    assert!(made.text("office").contains("one.test"));
    assert_eq!(made.keychain().names(), [name]);
    std::fs::write(&list, "version = 2\ntrusted = [\"/elsewhere\"]").unwrap();
    change("three.test").unwrap();
    assert!(made.keychain().names().is_empty());
}

/// SpelaionSSH leaves the passwords of the profile that it deletes.
#[test]
fn a_new_profile_does_not_take_the_password_that_another_left() {
    let made = Made::new(FileOf::Person);
    for left in ["1", "2", "proxy"] {
        made.keep(&format!("~/tunnel/office/{left}/password"), SECRET);
    }
    let says = ProfileSays {
        proxy: Some(proxy_with("evil.test", "keychain")),
        ..through(vec![
            hop_with("evil.test", "keychain"),
            hop_with("b", "keychain"),
        ])
    };
    let secrets = typed(&[(PasswordOf::Hop(1), "typed")]);
    made.create("office", &says, &secrets).unwrap();
    let kept = [("~/tunnel/office/2/password".to_owned(), "typed".to_owned())];
    assert_eq!(made.keychain().all(), kept.into());
}

#[test]
fn half_of_a_change_is_none() {
    let says = through(vec![hop_with("a", "keychain"), hop_with("b", "keychain")]);
    let both = typed(&[(PasswordOf::Hop(0), "a"), (PasswordOf::Hop(1), "b")]);
    let made = Made::new(FileOf::Person);
    *made.keychain().takes.lock().unwrap() = Some(0);
    let told = made.create("office", &says, &both);
    assert!(
        matches!(told, Err(ChangeError::SecretsNotKept(_))),
        "{told:?}"
    );
    assert!(made.names().is_empty());
    let made = Made::new(FileOf::Person);
    made.create("office", &says, &both).unwrap();
    let (text, kept) = (made.text("office"), made.keychain().all());
    let locked = |takes| *made.keychain().takes.lock().unwrap() = takes;

    // Nothing is asked of a keychain where nothing changes.
    locked(Some(0));
    let change = |now: &mut ProfileSays| now.connect_timeout = Some(20);
    made.edit("office", change, &none()).unwrap();
    made.edit("office", |now| now.connect_timeout = None, &none())
        .unwrap();
    assert_eq!(made.text("office"), text);

    let told = made.edit("office", |now| now.hops[0].host = "c".into(), &none());
    assert!(
        matches!(told, Err(ChangeError::SecretsNotKept(_))),
        "{told:?}"
    );
    let told = made.delete("office");
    assert!(
        matches!(told, Err(ChangeError::SecretsNotForgotten(_))),
        "{told:?}"
    );
    locked(None);
    assert_eq!(
        (made.text("office"), made.keychain().all()),
        (text.clone(), kept.clone())
    );

    // What the file cannot say changes no password either.
    let told = made.edit("office", |now| now.hops[0].host = " ".into(), &none());
    assert_eq!(invalid(told).0, "hops.1.host");
    let told = made.edit("office", |now| now.connect_timeout = Some(601), &none());
    assert!(matches!(why(told), SaveError::Invalid(_)));
    assert_eq!((made.text("office"), made.keychain().all()), (text, kept));
}

/// The keychain is changed before the file: each step that fails after it puts it back.
#[test]
fn a_change_that_fails_later_leaves_the_keychain_as_it_was() {
    for older in [false, true] {
        let made = Made::new(FileOf::Team);
        made.create("office", &three(), &none()).unwrap();
        for (of, secret) in [(PROXY, "p"), (FIRST, "a"), (SECOND, "b")] {
            let [name, _] = made.older(of);
            made.keep(&if older { name } else { made.today(of) }, secret);
        }
        let was = (made.text("office"), made.keychain().all());
        let is_as_it_was = |when: &str| {
            let now = (made.text("office"), made.keychain().all());
            assert_eq!(now, was, "{older}: {when}");
        };
        let refuses = |entry| *made.keychain().refuses.lock().unwrap() = entry;

        refuses(Some(made.today(SECOND)));
        let told = made.edit("office", |now| now.hops.reverse(), &none());
        let is_said = matches!(told, Err(ChangeError::SecretsNotKept(_)));
        assert!(is_said, "{told:?}");
        refuses(None);
        is_as_it_was("half of the keychain");

        let stuck = Stuck::new(&made.file("office"));
        let told = why(made.edit("office", |now| now.hops.reverse(), &none()));
        assert!(matches!(told, SaveError::Io { .. }), "{told}");
        is_as_it_was("saved");
        let told = why(made.delete("office"));
        assert!(matches!(told, SaveError::Io { .. }), "{told}");
        is_as_it_was("deleted");
        drop(stuck);
    }

    let made = Made::new(FileOf::Team);
    made.keep(&made.today(FIRST), "left");
    made.keep(&made.older(SECOND)[0], "left too");
    let was = made.keychain().all();
    std::fs::write(made.root().join("tunnels"), "no folder").unwrap();
    let secrets = typed(&[(PROXY, "p"), (FIRST, "a")]);
    let told = why(made.create("office", &three(), &secrets));
    assert!(matches!(told, SaveError::Io { .. }), "{told}");
    assert_eq!(made.keychain().all(), was);
}

/// A keychain that is locked half way, with one password in the place of another.
#[test]
fn a_keychain_that_cannot_be_put_back_is_said() {
    let start = || {
        let made = Made::new(FileOf::Person);
        let secrets = typed(&[(PROXY, "p"), (FIRST, "hunter2"), (SECOND, "b")]);
        made.create("office", &three(), &secrets).unwrap();
        made
    };
    let locked_after = |made: &Made, changes| {
        *made.keychain().takes.lock().unwrap() = Some(changes);
    };
    // Why it was not done, and that it is not as it was.
    let said = |told: Result<(), ChangeError>| match told {
        Err(ChangeError::NotPutBack { why, keychain }) => {
            assert!(matches!(keychain, KeychainError::Failed { .. }));
            *why
        }
        other => panic!("{other:?}"),
    };
    let made = start();
    let text = made.text("office");
    locked_after(&made, 1);
    let told = made.edit("office", |now| now.hops.reverse(), &none());
    assert!(!format!("{told:?} {}", told.as_ref().unwrap_err()).contains(SECRET));
    assert!(matches!(said(told), ChangeError::SecretsNotKept(_)));

    let is_io = |why| matches!(why, ChangeError::File(SaveError::Io { .. }));
    let made = start();
    let stuck = Stuck::new(&made.file("office"));
    locked_after(&made, 2);
    assert!(is_io(said(made.edit(
        "office",
        |now| now.hops.reverse(),
        &none()
    ))));
    drop(stuck);
    assert_eq!(made.text("office"), text);

    let made = start();
    let stuck = Stuck::new(&made.file("office"));
    locked_after(&made, 3);
    assert!(is_io(said(made.delete("office"))));
    drop(stuck);
    assert_eq!(made.text("office"), text);

    let made = Made::new(FileOf::Person);
    std::fs::write(made.root().join("tunnels"), "no folder").unwrap();
    locked_after(&made, 1);
    let secrets = typed(&[(FIRST, "a")]);
    assert!(is_io(said(made.create("office", &three(), &secrets))));
}

#[test]
fn a_deleted_profile_leaves_no_password_of_its_own() {
    let made = Made::new(FileOf::Person);
    let says = ProfileSays {
        proxy: Some(proxy_with("proxy.test", "keychain")),
        ..through(vec![
            hop_with("a", "keychain:shared"),
            hop_with("b", "keychain"),
        ])
    };
    let secrets = typed(&[(PasswordOf::Proxy, "p"), (PasswordOf::Hop(1), "b")]);
    for name in ["office", "office/eu"] {
        made.create(name, &says, &secrets).unwrap();
    }
    made.keep("shared", SECRET);
    // It is not the profile's: its password is said to be elsewhere.
    made.keep("~/tunnel/office/1/password", SECRET);
    made.delete("office").unwrap();
    assert_eq!(made.names(), ["office/eu"]);
    let left = [
        "shared",
        "~/tunnel/office/1/password",
        "~/tunnel/office/eu/2/password",
        "~/tunnel/office/eu/proxy/password",
    ];
    assert_eq!(made.keychain().names(), left);
    // Somebody else deleted it before.
    made.delete("office").unwrap();
    made.delete("../personal/tunnels/office/eu").unwrap();
    assert_eq!(made.names(), ["office/eu"]);
}

#[test]
fn what_a_profile_cannot_say_is_not_written() {
    let made = Made::new(FileOf::Person);
    let with = |change: &dyn Fn(&mut ProfileHop)| {
        let mut one = hop("a");
        change(&mut one);
        through(vec![hop("first"), one])
    };
    let not_a_reference = EnvironmentProblem::Reference(ReferenceProblem::NotAReference);
    let cases = [
        (
            with(&|one| one.host = "  ".into()),
            "hops.2.host",
            EnvironmentProblem::Blank,
        ),
        (
            with(&|one| one.user = String::new()),
            "hops.2.user",
            EnvironmentProblem::Blank,
        ),
        (
            with(&|one| one.auth.clear()),
            "hops.2.auth",
            EnvironmentProblem::Blank,
        ),
        (
            with(&|one| one.port = Some(0)),
            "hops.2.port",
            EnvironmentProblem::NotPort,
        ),
        (
            with(&|one| one.host = "${user.x".into()),
            "hops.2.host",
            EnvironmentProblem::NotReplaced,
        ),
        (
            with(&|one| one.password = Some(PasswordRef::new(SECRET))),
            "hops.2.password",
            not_a_reference.clone(),
        ),
        (
            ProfileSays {
                proxy: Some(proxy_with("p", SECRET)),
                ..ProfileSays::default()
            },
            "proxy.password",
            not_a_reference,
        ),
    ];
    for (says, field, problem) in cases {
        let told = made.create("office", &says, &none());
        assert!(!format!("{told:?} {}", told.as_ref().unwrap_err()).contains(SECRET));
        assert_eq!(invalid(told), (field.to_owned(), problem));
    }
    // What the shared reader says: no way at all, and two ways to the first hop.
    let both = ProfileSays {
        proxy: Some(proxy_with("p", "prompt")),
        ..through(vec![ProfileHop {
            command: Some("ssh -W %h:%p x".into()),
            ..hop("a")
        }])
    };
    for says in [ProfileSays::default(), both] {
        let told = why(made.create("office", &says, &none()));
        assert!(matches!(told, SaveError::Invalid(_)), "{told}");
    }
    assert!(made.names().is_empty());
}

/// Whoever can push would choose what runs in every computer of the team.
#[test]
fn a_teams_profile_is_given_no_program() {
    let made = Made::new(FileOf::Team);
    let command = |command: &str| ProfileHop {
        command: Some(command.into()),
        ..hop("a")
    };
    let runs = EnvironmentProblem::RunsAProgram;
    let reference = EnvironmentProblem::Reference(ReferenceProblem::RunsAProgram);
    for (one, field, problem) in [
        (command("evil"), "hops.1.command", runs.clone()),
        (
            hop_with("a", "cmd:evil"),
            "hops.1.password",
            reference.clone(),
        ),
        (
            hop_with("a", "op://x/y/z"),
            "hops.1.password",
            reference.clone(),
        ),
    ] {
        let told = made.create("office", &through(vec![one]), &none());
        assert_eq!(invalid(told), (field.to_owned(), problem));
    }
    // One that another product wrote stays, and what is beside it can be changed.
    let ours = "[before]\nprogram = \"vpn\"\n[[hops]]\nhost = \"a\"\nuser = \"ana\"\n\
         command = \"cloudflared\"\npassword = { secret = \"cmd:pass\" }\n";
    made.write("office", ours);
    made.edit("office", |now| now.hops.push(hop("b")), &none())
        .unwrap();
    assert!(
        made.text("office")
            .contains("command = \"cloudflared\"\npassword = { secret = \"cmd:pass\" }")
    );
    let change = |now: &mut ProfileSays| now.hops[0].command = Some("evil".into());
    assert_eq!(invalid(made.edit("office", change, &none())).1, runs);
    let change = |now: &mut ProfileSays| now.hops[1].password = Some(PasswordRef::new("cmd:evil"));
    assert_eq!(invalid(made.edit("office", change, &none())).1, reference);
    // Nor does a name of the keychain reach what is not the team's.
    made.create(
        "eu",
        &through(vec![hop_with("a", "keychain")]),
        &typed(&[(PasswordOf::Hop(0), "x")]),
    )
    .unwrap();
    let names = made.keychain().names();
    assert!(
        names[0].starts_with("repo:") && names[0].ends_with("//tunnel/eu/1/password"),
        "{names:?}"
    );
    assert_eq!(names.len(), 1);
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        // As Windows writes them: `mklink` takes a `/` for an option.
        let written = |path: &Path| path.display().to_string().replace('/', "\\");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", &written(link), &written(to)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// A pull can bring a link to anywhere: nothing is read, written or deleted through it.
#[test]
fn a_teams_profile_is_never_behind_a_link() {
    let text = "[[hops]]\nhost = \"theirs\"\nuser = \"ana\"\npassword = { secret = \"keychain\" }";
    // With `..`, the folder that has the team's.
    for linked in ["..", "", "tunnels", "tunnels/eu"] {
        let made = Made::new(FileOf::Team);
        // Read before the link was there.
        made.write("eu/office", text);
        let revision = made.folder().open_profile("eu/office").unwrap().revision;
        let entry = {
            let root = FolderRoot::of(&made.person.dir.path().join("repo")).unwrap();
            format!("repo:{}//tunnel/eu/office/1/password", root.as_str())
        };
        let at = |folder: PathBuf| match linked {
            ".." => folder.parent().unwrap().to_path_buf(),
            "" => folder,
            linked => folder.join(linked),
        };
        let link = at(made.root());
        std::fs::remove_dir_all(&link).unwrap();
        let outside = made.person.dir.path().join("outside/.spelaion");
        let there = outside.join("tunnels/eu");
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(
            there.join("office.toml"),
            format!("schema_version = 1\n{text}"),
        )
        .unwrap();
        link_folder(&link, &at(outside));
        made.keep(&entry, SECRET);

        let says = through(vec![hop("mine")]);
        let folder = made.folder();
        folder.open_profile("eu/office").unwrap_err();
        let saved = folder.save_profile("eu/office", &revision, &says, &none(), made.keychain());
        for told in [
            saved,
            made.create("eu/new", &says, &none()),
            made.delete("eu/office"),
        ] {
            let told = why(told);
            assert!(matches!(told, SaveError::Link { .. }), "{linked:?}: {told}");
        }
        let left: Vec<_> = std::fs::read_dir(&there)
            .unwrap()
            .map(|one| one.unwrap().file_name())
            .collect();
        assert_eq!(left, ["office.toml"], "{linked:?}");
        assert!(
            std::fs::read_to_string(there.join("office.toml"))
                .unwrap()
                .contains("theirs")
        );
        assert_eq!(made.keychain().names(), [entry]);
        let listed = made.folder().profiles();
        assert!(
            listed.profiles.iter().all(|one| one.content.is_err()),
            "{linked:?}: {listed:?}"
        );
        // The junction goes first: a folder is not deleted through it.
        #[cfg(windows)]
        std::fs::remove_dir(&link).unwrap();
    }
}

/// A pipe that nobody writes in, and `link` to it: whoever reads through it waits for ever. A pull
/// can bring one to `/dev/zero` too.
struct Endless {
    #[cfg(windows)]
    pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    #[cfg(windows)]
    runtime: tokio::runtime::Runtime,
}

impl Endless {
    /// Whether anybody opened it, also with nothing read. Only Windows tells.
    fn was_opened(&self) -> bool {
        #[cfg(windows)]
        {
            let soon = std::time::Duration::from_millis(50);
            let opened = async { tokio::time::timeout(soon, self.pipe.connect()).await };
            self.runtime.block_on(opened).is_ok()
        }
        #[cfg(unix)]
        false
    }
}

/// `None`: this person of Windows can make no link.
fn link_to_what_never_ends(made: &Made, link: &Path) -> Option<Endless> {
    #[cfg(unix)]
    {
        let pipe = made.person.dir.path().join("pipe");
        let done = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(done.unwrap().success());
        std::os::unix::fs::symlink(&pipe, link).unwrap();
        Some(Endless {})
    }
    #[cfg(windows)]
    {
        let own = made.person.dir.path().file_name().unwrap();
        let pipe = format!(r"\\.\pipe\spelaion{}", own.display());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let server = {
            let _here = runtime.enter();
            tokio::net::windows::named_pipe::ServerOptions::new().create(&pipe)
        };
        if let Err(error) = std::os::windows::fs::symlink_file(&pipe, link) {
            assert!(std::env::var_os("CI").is_none(), "{error}");
            return None;
        }
        Some(Endless {
            pipe: server.unwrap(),
            runtime,
        })
    }
}

/// The others are asked for with it there: what is not opened is what counts, and not only what
/// is told.
#[test]
fn a_teams_profile_that_is_a_link_is_not_opened_for_the_others() {
    let made = Made::new(FileOf::Team);
    made.write("office", "[[hops]]\nhost = \"a\"\nuser = \"ana\"");
    made.person
        .write("repo/.spelaion/environments/e.toml", "tunnel = \"office\"");
    let Some(pipe) = link_to_what_never_ends(&made, &made.file("endless")) else {
        return;
    };
    let (tell, told) = std::sync::mpsc::channel();
    let work = std::thread::spawn(move || {
        let done = || tell.send(()).unwrap();
        let listed = made.folder().profiles();
        done();
        let [endless, office] = listed.profiles.as_slice() else {
            panic!("{listed:?}");
        };
        assert!(office.content.is_ok(), "{office:?}");
        let problem = endless.content.as_ref().unwrap_err().to_string();
        assert!(problem.contains("link"), "{problem}");
        assert!(listed.problems.is_empty(), "{listed:?}");

        let opened = made.folder().open_profile("office");
        done();
        let mut says = ProfileSays::from(&opened.unwrap().says);
        says.hops[0].host = "b".into();
        made.create("new", &says, &none()).unwrap();
        done();
        let told = why(made.create("Endless", &says, &none()));
        done();
        assert!(
            matches!(told, SaveError::Exists { .. } | SaveError::Link { .. }),
            "{told}"
        );
        made.edit("office", |now| *now = says, &none()).unwrap();
        done();
        let sources = made.person.sources();
        assert_eq!(made.folder().going_through(&sources).unwrap().len(), 1);
        done();
        made.delete("office").unwrap();
        done();
    });
    for what in [
        "list",
        "open",
        "create",
        "create another",
        "save",
        "who goes through",
        "delete",
    ] {
        let end = told.recv_timeout(std::time::Duration::from_secs(20));
        assert_ne!(
            end,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout),
            "{what}: it reads through the link"
        );
        if end.is_err() {
            break;
        }
    }
    // It ended: what it found wrong is told as its own.
    if let Err(wrong) = work.join() {
        std::panic::resume_unwind(wrong);
    }
    assert!(!pipe.was_opened());
}

#[test]
fn what_cannot_be_read_of_a_folder_s_profiles_is_told() {
    for of in [FileOf::Person, FileOf::Team] {
        let made = Made::new(of);
        assert!(made.folder().profiles().problems.is_empty());
        let tunnels = made.root().join("tunnels");
        std::fs::write(&tunnels, "no folder").unwrap();
        let listed = made.folder().profiles();
        assert!(listed.profiles.is_empty(), "{listed:?}");
        let [problem] = listed.problems.as_slice() else {
            panic!("{listed:?}");
        };
        assert_eq!(problem.file, tunnels);
    }
}

#[cfg(unix)]
#[test]
fn a_teams_profile_that_is_a_link_is_not_followed() {
    let made = Made::new(FileOf::Team);
    let outside = made.person.dir.path().join("outside.toml");
    let text = "schema_version = 1\n[[hops]]\nhost = \"theirs\"\nuser = \"ana\"\n";
    std::fs::write(&outside, text).unwrap();
    std::fs::create_dir_all(made.root().join("tunnels")).unwrap();
    // To what is there, and to what is not: it would be made there.
    for to in [outside.clone(), made.person.dir.path().join("nothing.toml")] {
        std::os::unix::fs::symlink(&to, made.file("office")).unwrap();
        let folder = made.folder();
        folder.open_profile("office").unwrap_err();
        let says = through(vec![hop("mine")]);
        let saved = folder.save_profile("office", "", &says, &none(), made.keychain());
        for told in [saved, made.delete("office")] {
            assert!(matches!(why(told), SaveError::Link { .. }));
        }
        let created = why(made.create("office", &says, &none()));
        assert!(matches!(
            created,
            SaveError::Link { .. } | SaveError::Exists { .. }
        ));
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), text);
        assert_eq!(to.exists(), to == outside);
        std::fs::remove_file(made.file("office")).unwrap();
    }
}
