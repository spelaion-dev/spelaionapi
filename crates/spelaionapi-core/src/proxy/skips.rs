//! The hosts that go without a proxy, as people write them in every system: a name (which is also
//! what is below it), an address, a network, or a pattern with `*`. No name is looked up to know
//! whether it is one: that would say to this network where the person goes.

use std::net::IpAddr;

use ipnet::{IpNet, Ipv4Net};
use url::Host;

use super::ProxyFor;

/// Hosts that go without a proxy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skips(Vec<Skip>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Skip {
    what: What,
    /// `None`: whatever it is.
    port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// `*`
    All,
    /// `<local>`: a name with no dot.
    Plain,
    Network(IpNet),
    Name {
        name: String,
        /// Whether it is also what is below it.
        and_below: bool,
    },
    /// With some `*`, each for any text.
    Pattern(String),
}

impl Skips {
    /// `entries` as the person writes them. Where the first that is not one is, from 0, if there
    /// is one.
    pub fn read<'a>(entries: impl IntoIterator<Item = &'a str>) -> Result<Self, usize> {
        let read = entries.into_iter().enumerate();
        read.map(|(at, entry)| Skip::read(entry, true).ok_or(at))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The entries of a variable such as `NO_PROXY`. What is not one says nothing, as for every
    /// other program that reads it.
    pub fn of_variable(text: &str) -> Self {
        let entries = text.split([',', ';']).flat_map(str::split_whitespace);
        Self(entries.filter_map(|one| Skip::read(one, true)).collect())
    }

    /// The entries of macOS, where a name is only itself.
    pub fn of_macos<'a>(entries: impl IntoIterator<Item = &'a str>) -> Self {
        let entries = entries.into_iter();
        Self(entries.filter_map(|one| Skip::read(one, false)).collect())
    }

    /// Whether what goes `to` a host goes without a proxy.
    pub fn have(&self, to: &ProxyFor) -> bool {
        self.0.iter().any(|skip| skip.is_for(to))
    }
}

impl Skip {
    fn read(entry: &str, and_below: bool) -> Option<Self> {
        let entry = entry.trim().to_lowercase();
        let of = |what| Some(Self { what, port: None });
        match entry.as_str() {
            "*" => return of(What::All),
            "<local>" => return of(What::Plain),
            _ => {}
        }
        if let Some((address, bits)) = entry.split_once('/') {
            return of(What::Network(network(address, bits)?));
        }
        if let Ok(address) = entry.parse::<IpAddr>() {
            return of(What::Network(alone(address)));
        }
        let (host, port) = match entry.rsplit_once(':') {
            Some((host, port)) => (host, Some(port.parse().ok().filter(|port| *port != 0)?)),
            None => (entry.as_str(), None),
        };
        let what = if host.contains('*') {
            let is_usual = |c: char| c.is_alphanumeric() || matches!(c, '*' | '.' | '-' | '_');
            if !host.chars().all(is_usual) {
                return None;
            }
            What::Pattern(host.to_owned())
        } else {
            let below = host.strip_prefix('.');
            match Host::parse(below.unwrap_or(host)).ok()? {
                Host::Domain(name) => {
                    let name = without_last_dot(&name).to_owned();
                    if name.is_empty() || name.contains('%') {
                        return None;
                    }
                    let and_below = and_below || below.is_some();
                    What::Name { name, and_below }
                }
                Host::Ipv4(address) => What::Network(alone(address.into())),
                Host::Ipv6(address) => What::Network(alone(address.into())),
            }
        };
        Some(Self { what, port })
    }

    fn is_for(&self, to: &ProxyFor) -> bool {
        if self.port.is_some_and(|port| port != to.port) {
            return false;
        }
        let name = to.name();
        match &self.what {
            What::All => true,
            What::Plain => to.address().is_none() && !name.contains('.'),
            What::Network(network) => to.address().is_some_and(|one| network.contains(&one)),
            What::Name {
                name: own,
                and_below,
            } => {
                to.address().is_none()
                    && name.strip_suffix(own.as_str()).is_some_and(|before| {
                        before.is_empty() || (*and_below && before.ends_with('.'))
                    })
            }
            What::Pattern(pattern) => is_like(&name, pattern),
        }
    }
}

pub(super) fn without_last_dot(name: &str) -> &str {
    name.strip_suffix('.').unwrap_or(name)
}

fn alone(address: IpAddr) -> IpNet {
    IpNet::from(address.to_canonical())
}

/// `10.0.0.0/8`, or without the zeros at its end, as macOS writes it: `169.254/16`.
fn network(address: &str, bits: &str) -> Option<IpNet> {
    let bits = bits.parse().ok()?;
    let unbracketed = address
        .strip_prefix('[')
        .and_then(|address| address.strip_suffix(']'))
        .unwrap_or(address);
    if let Ok(address) = unbracketed.parse::<IpAddr>() {
        return IpNet::new(address, bits).ok();
    }
    let mut bytes = [0; 4];
    let mut parts = address.split('.');
    for (byte, part) in bytes.iter_mut().zip(&mut parts) {
        *byte = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(Ipv4Net::new(bytes.into(), bits).ok()?.into())
}

/// Whether `text` is as `pattern`, where each `*` is any text.
fn is_like(text: &str, pattern: &str) -> bool {
    let mut pieces = pattern.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let Some(last) = pieces.next_back() else {
        return rest.is_empty();
    };
    for piece in pieces {
        let Some(at) = rest.find(piece) else {
            return false;
        };
        rest = &rest[at + piece.len()..];
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(address: &str) -> ProxyFor {
        ProxyFor::read(address).unwrap()
    }

    #[test]
    fn a_host_is_skipped_as_everywhere() {
        for (skip, skipped, not) in [
            (
                "corp.test",
                &[
                    "http://corp.test",
                    "https://a.b.corp.test:8443",
                    "http://corp.test./",
                ][..],
                &[
                    "http://notcorp.test",
                    "http://corp.test.evil.test",
                    "http://test",
                ][..],
            ),
            (
                ".corp.test",
                &["http://a.corp.test", "http://corp.test"],
                &["http://xcorp.test"],
            ),
            (
                "*.corp.test",
                &["http://a.corp.test"],
                &["http://corp.test", "http://a.corp.testx"],
            ),
            (
                "intra*",
                &["http://intranet", "http://intra.test"],
                &["http://an-intranet"],
            ),
            (
                "a*b*c",
                &["http://a1b2c", "http://abc"],
                &["http://acb", "http://ab"],
            ),
            ("10.*", &["http://10.1.2.3"], &["http://110.1.2.3"]),
            (
                "10.0.0.0/8",
                &["http://10.1.2.3"],
                &["http://11.1.2.3", "http://10.0.0.0.test"],
            ),
            (
                "169.254/16",
                &["http://169.254.1.1"],
                &["http://169.253.1.1"],
            ),
            (
                "10.1.2.3",
                &["http://10.1.2.3:81", "http://[::ffff:10.1.2.3]"],
                &["http://10.1.2.4"],
            ),
            ("fd00::/8", &["http://[fd12::1]"], &["http://[fe80::1]"]),
            ("::1", &["http://[::1]:3000"], &["http://127.0.0.1"]),
            ("[::1]:3000", &["http://[::1]:3000"], &["http://[::1]:3001"]),
            (
                "corp.test:8080",
                &["http://corp.test:8080"],
                &["http://corp.test"],
            ),
            (
                "corp.test:443",
                &["https://corp.test"],
                &["http://corp.test"],
            ),
            (
                "<local>",
                &["http://intranet", "http://localhost"],
                &["http://a.b", "http://10.0.0.1"],
            ),
            ("*", &["http://a.b", "http://10.0.0.1"], &[]),
            ("CORP.Test", &["http://corp.test"], &[]),
            ("españa.test", &["http://www.xn--espaa-rta.test"], &[]),
        ] {
            let skips = Skips::read([skip]).unwrap();
            for address in skipped {
                assert!(skips.have(&to(address)), "{skip}: {address}");
            }
            for address in not {
                assert!(!skips.have(&to(address)), "{skip}: {address}");
            }
        }
    }

    #[test]
    fn what_is_no_host_is_told_by_its_place() {
        for bad in [
            "",
            "http://corp.test",
            "corp test",
            "corp.test:0",
            "corp.test:port",
            "10.0.0.0/33",
            "corp.test/8",
            "1.2.3.4.5/8",
            "a*b?",
            "<-loopback>",
            "me:hunter2@corp.test",
        ] {
            assert_eq!(Skips::read(["localhost", bad]), Err(1), "{bad}");
        }
    }

    #[test]
    fn a_variable_and_macos_leave_out_what_they_do_not_understand() {
        let skips = Skips::of_variable("corp.test, <-loopback>;10.0.0.0/8 other.test,,");
        assert_eq!(skips.0.len(), 3);
        assert!(skips.have(&to("http://a.other.test")));
        let skips = Skips::of_macos(["*.local", "169.254/16", "corp.test", "http://x"]);
        assert_eq!(skips.0.len(), 3);
        assert!(skips.have(&to("http://printer.local")));
        assert!(skips.have(&to("http://corp.test")));
        assert!(!skips.have(&to("http://a.corp.test")));
    }
}
