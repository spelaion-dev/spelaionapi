//! Which proxy is found for each server, with a system and variables of the test's own: the ones
//! of this machine are never read.

use std::collections::BTreeMap;
use std::sync::Mutex;

use spelaion_files::Secret;
use spelaion_files::keychain::KeychainError;

use super::*;
use crate::send::Way;

pub(crate) struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        false
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        panic!("a way is found without a secret");
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        panic!("nothing is kept");
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        panic!("nothing is deleted");
    }
}

/// A system that says the same of every server, and notes for which ones it was asked.
struct Says {
    proxies: Result<Vec<String>, SystemProxyError>,
    asked: Mutex<Vec<String>>,
}

impl SystemProxy for Says {
    fn proxies(&self, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        self.asked.lock().unwrap().push(to.url());
        self.proxies.clone()
    }
}

struct Case {
    settings: Option<ProxySettings>,
    system: Arc<Says>,
    variables: BTreeMap<&'static str, &'static str>,
}

fn case(mode: ProxyMode, variables: &[(&'static str, &'static str)]) -> Case {
    Case {
        settings: Some(ProxySettings {
            mode,
            ..ProxySettings::default()
        }),
        system: Arc::new(Says {
            proxies: Ok(vec!["http://system.test:3128".into()]),
            asked: Mutex::default(),
        }),
        variables: variables.iter().copied().collect(),
    }
}

impl Case {
    fn own(change: impl FnOnce(&mut ProxySettings)) -> Self {
        let mut case = case(ProxyMode::Own, &[("https_proxy", "http://variable.test")]);
        change(case.settings.as_mut().unwrap());
        case
    }

    fn says(self, proxies: Result<&[&str], SystemProxyError>) -> Self {
        let proxies = proxies.map(|all| all.iter().map(|one| (*one).to_owned()).collect());
        Self {
            system: Arc::new(Says {
                proxies,
                asked: Mutex::default(),
            }),
            ..self
        }
    }

    /// The way to `address`, as `Own http://proxy.test:8080`.
    fn way(&self, address: &str) -> Result<String, ProxyProblem> {
        let variables = self.variables.clone();
        let terms = ProxyTerms {
            persons: PersonsProxy::new(self.settings.clone(), self.system.clone()),
            environment: Arc::new(move |name| variables.get(name).map(|text| (*text).to_owned())),
            keychain: Arc::new(NoKeychain),
        };
        let outgoing = Outgoing::new("GET", address, &[], Vec::new()).unwrap();
        let to = ProxyFor::of(&outgoing);
        let route = match terms.find(&to)? {
            Found::Way(route) => route,
            Found::SystemSays => terms.ask_system(&to)?,
        };
        Ok(match route.as_ref().map(Route::way) {
            None | Some(Way::Directly) => "directly".to_owned(),
            Some(Way::Profile { .. }) => panic!("there is no profile"),
            Some(Way::Proxy {
                kind,
                host,
                port,
                from,
            }) => format!("{from:?} {kind}://{}", with_port(&host, port)),
        })
    }

    #[track_caller]
    fn goes(&self, address: &str, way: &str) {
        assert_eq!(self.way(address).as_deref(), Ok(way), "{address}");
    }
}

#[test]
fn with_none_everything_goes_directly_and_nobody_is_asked() {
    let case = case(ProxyMode::None, &[("https_proxy", "http://variable.test")]);
    case.goes("https://api.test/", "directly");
    assert!(case.system.asked.lock().unwrap().is_empty());
}

#[test]
fn the_persons_own_is_for_all_but_what_they_skip() {
    let own = Case::own(|says| says.host = "own.test".into());
    own.goes("https://api.test/", "Own http://own.test:8080");
    own.goes("http://localhost:3000/", "directly");
    own.goes("http://127.0.0.2/", "directly");
    own.goes("http://[::1]/", "directly");
    let own = Case::own(|says| {
        says.host = "::1".into();
        says.kind = ProxyType::Socks5;
        says.port = 1080;
        says.skip = vec!["corp.test".into()];
    });
    own.goes("http://localhost/", "Own socks5://[::1]:1080");
    own.goes("http://a.corp.test/", "directly");
    assert!(own.system.asked.lock().unwrap().is_empty());
}

#[test]
fn the_variables_go_before_the_system_as_for_every_tool() {
    let variables = case(
        ProxyMode::System,
        &[
            ("https_proxy", "http://secure.test:1"),
            ("HTTPS_PROXY", "http://capitals.test:1"),
            ("ALL_PROXY", "socks5h://all.test"),
            ("NO_PROXY", "corp.test,10.0.0.0/8"),
        ],
    );
    variables.goes("https://api.test/", "Variables http://secure.test:1");
    variables.goes("http://api.test/", "Variables socks5://all.test:1080");
    variables.goes("https://a.corp.test/", "directly");
    variables.goes("https://10.1.1.1/", "directly");
    assert!(variables.system.asked.lock().unwrap().is_empty());

    // What they do not say is the system's to say, but for their exceptions.
    let some = case(
        ProxyMode::System,
        &[
            ("HTTPS_PROXY", " "),
            ("http_proxy", "plain.test"),
            ("no_proxy", "corp.test"),
        ],
    );
    some.goes("http://api.test/", "Variables http://plain.test:80");
    some.goes("https://api.test/", "System http://system.test:3128");
    some.goes("https://corp.test/", "directly");
}

#[test]
fn the_system_is_told_the_server_and_nothing_of_what_is_asked() {
    let system = case(ProxyMode::System, &[]);
    system.goes(
        "https://Api.test/users/7?token=hunter2#x",
        "System http://system.test:3128",
    );
    system.goes(
        "http://api.test:8080/hunter2",
        "System http://system.test:3128",
    );
    system.goes("http://[fd00::1]/", "System http://system.test:3128");
    for here in [
        "http://localhost:3000/",
        "http://a.localhost/",
        "http://127.1/",
        "http://[::1]/",
    ] {
        system.goes(here, "directly");
    }
    let asked = system.system.asked.lock().unwrap();
    assert_eq!(
        *asked,
        [
            "https://api.test/",
            "http://api.test:8080/",
            "http://[fd00::1]/"
        ]
    );
}

#[test]
fn the_first_that_is_spoken_is_gone_through() {
    let says = |all: &[&str]| {
        case(ProxyMode::System, &[])
            .says(Ok(all))
            .way("https://api.test/")
    };
    let ok = |way: &str| Ok(way.to_owned());
    assert_eq!(says(&[]), ok("directly"));
    assert_eq!(says(&["direct://"]), ok("directly"));
    assert_eq!(says(&["direct://", "http://a.test"]), ok("directly"));
    assert_eq!(
        says(&["http://a.test:1", "direct://"]),
        ok("System http://a.test:1")
    );
    assert_eq!(
        says(&["https://a.test", "socks://b.test"]),
        ok("System socks5://b.test:1080")
    );
}

/// Nothing goes round a proxy because it could not be known, or gone through.
#[test]
fn what_is_not_known_is_an_error_and_never_directly() {
    let of = |case: &Case| case.way("https://api.test/").unwrap_err();
    let system = |says| of(&case(ProxyMode::System, &[]).says(says));
    let not_spoken = || ProxyProblem::NotSpoken {
        scheme: "https".into(),
    };
    assert_eq!(system(Ok(&["https://a.test"])), not_spoken());
    assert_eq!(system(Ok(&["https://a.test", "direct://"])), not_spoken());
    assert!(matches!(
        system(Ok(&["what?"])),
        ProxyProblem::NotRead { .. }
    ));
    assert_eq!(
        system(Err(SystemProxyError::Automatic)),
        ProxyProblem::Automatic
    );
    let not_read = SystemProxyError::NotRead("no bus".into());
    assert_eq!(
        system(Err(not_read)),
        ProxyProblem::NotRead {
            detail: "no bus".into()
        }
    );
    assert_eq!(of(&Case::own(|_| {})), ProxyProblem::NoHost);
    let unread = Case {
        settings: None,
        ..case(ProxyMode::System, &[])
    };
    assert_eq!(of(&unread), ProxyProblem::SettingsNotRead);
    unread.goes("http://localhost/", "directly");
    assert!(unread.system.asked.lock().unwrap().is_empty());

    let variable = case(
        ProxyMode::System,
        &[("ALL_PROXY", "http://me:hun/ter2@a.test")],
    );
    let problem = of(&variable);
    assert_eq!(
        problem,
        ProxyProblem::BadVariable {
            name: "ALL_PROXY".into()
        }
    );
    assert!(!format!("{problem} {problem:?}").contains("hun"));
    let variable = case(
        ProxyMode::System,
        &[("ALL_PROXY", "https://me:hunter2@a.test")],
    );
    assert_eq!(of(&variable), not_spoken());
}
