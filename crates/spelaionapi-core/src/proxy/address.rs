//! A proxy as a variable or a system writes it: `http://user:password@proxy.test:3128`.

use std::fmt;

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use spelaion_files::Secret;
use url::{Host, Url};

/// What is spoken with a proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyType {
    Http,
    Socks5,
    Socks4,
}

impl ProxyType {
    /// Where one of these is: `http://proxy.test:3128`.
    pub fn address(self, host: &str, port: u16) -> String {
        format!("{self}://{}", with_port(host, port))
    }

    /// Where it listens when nothing says it.
    const fn usual_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Socks5 | Self::Socks4 => 1080,
        }
    }
}

impl fmt::Display for ProxyType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
            Self::Socks4 => "socks4",
        })
    }
}

/// Where a proxy is, and who goes by it. `Debug` shows neither the user nor the password.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProxyAddress {
    pub kind: ProxyType,
    /// An IPv6 address without its brackets.
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<Secret>,
}

impl fmt::Debug for ProxyAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.kind.address(&self.host, self.port))
    }
}

/// `proxy.test:3128`, or `[::1]:3128`.
pub(crate) fn with_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Why it cannot be gone through. What was written is not repeated: it may have a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AddressProblem {
    /// It is a proxy, of a kind that is not spoken here.
    NotSpoken {
        scheme: String,
    },
    NotAddress,
}

impl ProxyAddress {
    /// Reads `text`, which with no scheme is an HTTP proxy's.
    pub fn read(text: &str) -> Result<Self, AddressProblem> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://").unwrap_or(("http", text));
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "http" => ProxyType::Http,
            // GNOME says `socks`, and curl says `socks5h` when the proxy looks the names up, which
            // is what is always done here.
            "socks" | "socks5" | "socks5h" => ProxyType::Socks5,
            "socks4" | "socks4a" => ProxyType::Socks4,
            scheme @ ("https" | "quic") => {
                return Err(AddressProblem::NotSpoken {
                    scheme: scheme.to_owned(),
                });
            }
            _ => return Err(AddressProblem::NotAddress),
        };
        // As HTTP whatever it is: the host of a scheme that `Url` does not know is not read.
        let read = Url::parse(&format!("http://{rest}")).map_err(|_| AddressProblem::NotAddress)?;
        // A `#`, a `?` or a `/` in a password ends what goes before it: the rest is not the host.
        if !matches!(read.path(), "" | "/") || read.query().is_some() || read.fragment().is_some() {
            return Err(AddressProblem::NotAddress);
        }
        let host = match read.host() {
            Some(Host::Domain(name)) => name.to_owned(),
            Some(Host::Ipv4(address)) => address.to_string(),
            Some(Host::Ipv6(address)) => address.to_string(),
            None => return Err(AddressProblem::NotAddress),
        };
        let decoded = |text: &str| {
            let text = percent_decode_str(text).decode_utf8();
            text.map(|text| text.into_owned())
                .map_err(|_| AddressProblem::NotAddress)
        };
        let user = Some(decoded(read.username())?).filter(|user| !user.is_empty());
        let password = read.password().map(decoded).transpose()?;
        // `Url` leaves out HTTP's own port, also when it was written.
        let is_80 = rest.trim_end_matches('/').ends_with(":80");
        let usual = if is_80 { 80 } else { kind.usual_port() };
        Ok(Self {
            kind,
            host,
            port: read.port().unwrap_or(usual),
            password: password
                // With nobody whose it is, it is of no use. SOCKS4 has none.
                .filter(|_| user.is_some() && kind != ProxyType::Socks4)
                .map(Secret::new),
            user,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        match ProxyAddress::read(text) {
            Ok(read) => {
                let password = read.password.as_ref().map(Secret::expose);
                format!("{read:?} {:?} {password:?}", read.user)
            }
            Err(problem) => format!("{problem:?}"),
        }
    }

    #[test]
    fn it_is_read_as_people_write_it() {
        for (text, expected) in [
            ("proxy.test", "http://proxy.test:80 None None"),
            ("proxy.test:3128", "http://proxy.test:3128 None None"),
            (
                " http://Proxy.test:3128/ ",
                "http://proxy.test:3128 None None",
            ),
            ("http://[::1]:3128", "http://[::1]:3128 None None"),
            ("socks://10.0.0.1", "socks5://10.0.0.1:1080 None None"),
            (
                "socks5h://proxy.test:80",
                "socks5://proxy.test:80 None None",
            ),
            (
                "SOCKS4a://proxy.test/",
                "socks4://proxy.test:1080 None None",
            ),
            (
                "http://me:p%40ss%3A1@proxy.test:3128",
                "http://proxy.test:3128 Some(\"me\") Some(\"p@ss:1\")",
            ),
            ("me@proxy.test", "http://proxy.test:80 Some(\"me\") None"),
            (
                "socks4://me:x@proxy.test",
                "socks4://proxy.test:1080 Some(\"me\") None",
            ),
            ("http://:x@proxy.test", "http://proxy.test:80 None None"),
            ("https://proxy.test", "NotSpoken { scheme: \"https\" }"),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
    }

    /// What would be the host is a piece of the password, or of the user.
    #[test]
    fn a_password_that_is_not_encoded_never_makes_another_host() {
        for text in [
            "http://me:12#3@proxy.test:80",
            "http://me:12/3@proxy.test:80",
            "http://me:12?3@proxy.test:80",
            "me:hunter2",
            "",
            "http://",
            "file:///etc/proxy",
            "http://a b",
        ] {
            assert_eq!(
                ProxyAddress::read(text),
                Err(AddressProblem::NotAddress),
                "{text}"
            );
        }
    }

    #[test]
    fn it_does_not_show_who_goes_by_it() {
        let address = ProxyAddress::read("http://me:hunter2@proxy.test").unwrap();
        assert_eq!(format!("{address:?}"), "http://proxy.test:80");
    }
}
