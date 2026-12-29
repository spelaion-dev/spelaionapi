//! Where an environment's secrets may go: its `hosts` (ADR-002). Kept apart so that a change here
//! needs a person (`.github/CODEOWNERS`).

use url::Host;

use crate::send::Outgoing;

/// One of `hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HostRule {
    /// `host`, at any port, or `host:port`.
    One {
        host: Host<String>,
        port: Option<u16>,
    },
    /// `*.domain`: what is below it at any depth, and not the domain itself.
    Below(String),
}

impl HostRule {
    /// `None`: it is written in no way that says a host.
    pub fn read(text: &str) -> Option<Self> {
        if let Some(domain) = text.strip_prefix("*.") {
            return match read_host(domain)? {
                Host::Domain(domain) => Some(Self::Below(domain)),
                Host::Ipv4(_) | Host::Ipv6(_) => None,
            };
        }
        if let Some(host) = read_host(text) {
            return Some(Self::One { host, port: None });
        }
        let (host, port) = text.rsplit_once(':')?;
        // `+80` is a number too.
        let port = port.bytes().all(|b| b.is_ascii_digit()).then_some(port)?;
        Some(Self::One {
            host: read_host(host)?,
            port: Some(port.parse().ok().filter(|port| *port != 0)?),
        })
    }

    pub fn allows(&self, host: &Host<String>, port: u16) -> bool {
        match self {
            Self::One {
                host: own,
                port: at,
            } => own == host && at.is_none_or(|at| at == port),
            Self::Below(domain) => match host {
                Host::Domain(host) => host
                    .strip_suffix(domain.as_str())
                    .and_then(|start| start.strip_suffix('.'))
                    .is_some_and(|start| !start.is_empty()),
                Host::Ipv4(_) | Host::Ipv6(_) => false,
            },
        }
    }
}

/// All the `hosts` of an environment, with nothing left to replace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HostRules(Vec<HostRule>);

impl HostRules {
    pub(super) fn new(rules: Vec<HostRule>) -> Self {
        Self(rules)
    }

    /// Whether both the server that `outgoing` is sent to and the one that its `Host` names are
    /// one of them.
    pub fn allow(&self, outgoing: &Outgoing) -> bool {
        let allowed = |(host, port): (Host<String>, u16)| {
            let mut rules = self.0.iter();
            rules.any(|rule| rule.allows(&host, port))
        };
        allowed(outgoing.sent_to()) && outgoing.said_to().is_some_and(allowed)
    }
}

/// As an address's host is read, so that the two are written the same.
fn read_host(text: &str) -> Option<Host<String>> {
    // An address reads these as something else, or drops them.
    let is_strange = |c: char| c == '*' || c.is_whitespace() || c.is_control();
    if text.is_empty() || text.contains(is_strange) {
        return None;
    }
    Host::parse(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(rule: &str, address: &str) -> bool {
        let address = url::Url::parse(address).unwrap();
        let host = address.host().unwrap().to_owned();
        let port = address.port_or_known_default().unwrap();
        HostRule::read(rule).unwrap().allows(&host, port)
    }

    #[test]
    fn a_secret_goes_to_its_hosts_alone() {
        for (rule, address) in [
            ("api.test", "https://api.test/"),
            ("API.test", "http://api.TEST:8080/"),
            ("api.test:8443", "https://api.test:8443/"),
            ("api.test:443", "https://api.test/"),
            ("*.api.test", "https://eu.api.test/"),
            ("*.api.test", "https://a.b.api.test:1/"),
            ("127.0.0.1", "http://127.1/"),
            ("[::1]:80", "http://[0:0::1]/"),
            ("ñandú.test", "https://xn--and-6ma2c.test/"),
        ] {
            assert!(allows(rule, address), "{rule}, {address}");
        }
        for (rule, address) in [
            ("api.test", "https://api.test.evil.example/"),
            ("api.test", "https://evil.example/api.test"),
            ("api.test", "https://evil-api.test/"),
            ("api.test", "https://eu.api.test/"),
            ("api.test", "https://api.test./"),
            ("api.test", "https://api.test@evil.example/"),
            ("api.test:443", "http://api.test/"),
            ("*.api.test", "https://api.test/"),
            ("*.api.test", "https://evilapi.test/"),
            ("*.api.test", "https://.api.test/"),
            ("*.0.0.1.test", "http://127.0.0.1/"),
        ] {
            assert!(!allows(rule, address), "{rule}, {address}");
        }
    }

    #[test]
    fn what_says_no_host_is_not_taken_for_one() {
        for text in [
            "",
            "*",
            "*.",
            "*.*.test",
            "a.*.test",
            "https://api.test",
            "api.test/",
            "a b",
            " a",
            "api.test:",
            "api.test:0",
            "api.test:+80",
            "api.test:99999",
            "*.api.test:443",
            "*.127.0.0.1",
            "u@api.test",
            "api.test\n",
        ] {
            assert_eq!(HostRule::read(text), None, "{text:?}");
        }
    }
}
