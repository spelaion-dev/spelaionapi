//! The proxy of what is sent by no network profile: the system's, with its exceptions, the
//! person's own, or none, as their settings say. A team's file has no word in it: it can neither
//! choose one nor take it away.
//!
//! It is found for each server, before anything is asked of the network, and what cannot be known
//! is an error: nothing goes directly because its proxy was not found. Its password is asked for,
//! and kept in the keychain by the proxy that it is for (`send/route.rs`).

mod address;
mod settings;
mod skips;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spelaion_files::keychain::Keychain;
use spelaion_files::keychain_names::KeychainScope;
use spelaion_files::secret_reading::{Environment, SecretSources};
use url::{Host, Url};

pub use address::ProxyType;
pub(crate) use address::with_port;
use address::{AddressProblem, ProxyAddress};
pub use settings::{ProxyMode, ProxySettings};
pub use skips::Skips;

use crate::send::{Outgoing, ProxyPart, Route};

/// The server that a proxy is looked for. It is all that anybody is told: the system may have a
/// program of the company's choose, and what is asked of a server is none of its business.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyFor {
    secure: bool,
    host: Host<String>,
    port: u16,
}

impl ProxyFor {
    /// Of an address, `https://api.test/x`, whatever is asked there. `None`: it is not one that a
    /// request goes to.
    pub fn read(address: &str) -> Option<Self> {
        let address = Url::parse(address).ok()?;
        let secure = match address.scheme() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        Some(Self {
            secure,
            host: address.host()?.to_owned(),
            port: address.port_or_known_default()?,
        })
    }

    pub(crate) fn of(outgoing: &Outgoing) -> Self {
        let (host, port) = outgoing.sent_to();
        Self {
            secure: outgoing.is_secure(),
            host,
            port,
        }
    }

    /// Whether what goes there goes by TLS.
    pub fn is_secure(&self) -> bool {
        self.secure
    }

    /// `https://api.test/`, or `http://10.0.0.1:8080/`.
    pub fn url(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        let usual = if self.secure { 443 } else { 80 };
        if self.port == usual {
            format!("{scheme}://{}/", self.host)
        } else {
            format!("{scheme}://{}:{}/", self.host, self.port)
        }
    }

    /// Its name, or its address without brackets.
    fn name(&self) -> String {
        match &self.host {
            Host::Domain(name) => skips::without_last_dot(name).to_lowercase(),
            Host::Ipv4(_) | Host::Ipv6(_) => self
                .address()
                .map(|one| one.to_string())
                .unwrap_or_default(),
        }
    }

    fn address(&self) -> Option<IpAddr> {
        match &self.host {
            Host::Domain(_) => None,
            Host::Ipv4(address) => Some((*address).into()),
            Host::Ipv6(address) => Some(IpAddr::from(*address).to_canonical()),
        }
    }

    /// Whether it is this machine, which no system goes to by a proxy.
    fn is_here(&self) -> bool {
        let name = self.name();
        name == "localhost"
            || name.ends_with(".localhost")
            || self.address().is_some_and(|address| address.is_loopback())
    }
}

/// Who knows the proxy that the system says, which is of each one.
pub trait SystemProxy: Send + Sync {
    /// The proxies to go `to` a server by, in the order that the system says, as
    /// `http://proxy.test:3128`, with `direct://` for none. With nothing, there is none. It is
    /// asked each time, since it can change, and may block.
    fn proxies(&self, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError>;
}

/// Why the system does not say it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SystemProxyError {
    /// A script chooses it, or the network says which one, and here there is nobody to run it.
    #[error("it is chosen by an automatic configuration, which cannot be run here")]
    Automatic,
    #[error("{0}")]
    NotRead(String),
}

/// A system that says none.
struct NoSystem;

impl SystemProxy for NoSystem {
    fn proxies(&self, _: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        Ok(Vec::new())
    }
}

/// Why nothing is sent: which proxy to go by is not known, or it does not take who asks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum ProxyProblem {
    /// The person's settings do not load, and they may say one.
    #[error("the settings do not load, so whether there is a proxy is not known")]
    SettingsNotRead,
    #[error("the settings say to go through a proxy, and not which one")]
    NoHost,
    #[error(
        "the system chooses its proxy with an automatic configuration (PAC), which cannot be run \
         here: its address can be written in the app, in Settings, under Proxy"
    )]
    Automatic,
    #[error(
        "the system's proxy could not be read: {detail}. Whether to go by one can be chosen in the \
         app, in Settings, under Proxy"
    )]
    NotRead { detail: String },
    #[error("the system's proxy is of a kind that is not spoken here ({scheme})")]
    NotSpoken { scheme: String },
    /// It is not repeated: it may have a password.
    #[error("the variable {name} does not have the address of a proxy")]
    BadVariable { name: String },
    #[error("the proxy {proxy} asks who goes by it, and no user is said")]
    AsksWho { proxy: String },
    /// It is not told the password: it would go as it is to who has not asked for it.
    #[error("the proxy {proxy} asks who goes by it, and only takes {}", said(ways))]
    AsksOtherwise {
        proxy: String,
        /// As it calls them: `NTLM`, `Negotiate`. None, if it does not say.
        ways: Vec<String>,
    },
    #[error("the proxy {proxy} did not take the password of {user}")]
    NotLetIn { proxy: String, user: String },
}

fn said(ways: &[String]) -> String {
    if ways.is_empty() {
        "a way that it does not say".to_owned()
    } else {
        format!("{}, which is not spoken here", ways.join(" or "))
    }
}

impl ProxyProblem {
    pub(crate) fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        match self {
            Self::NotRead { detail: text }
            | Self::NotSpoken { scheme: text }
            | Self::BadVariable { name: text }
            | Self::AsksWho { proxy: text } => change(text),
            Self::AsksOtherwise { proxy, ways } => {
                change(proxy);
                ways.iter_mut().for_each(change);
            }
            Self::NotLetIn { proxy, user } => {
                change(proxy);
                change(user);
            }
            Self::SettingsNotRead | Self::NoHost | Self::Automatic => {}
        }
    }
}

/// Who says that a proxy is gone through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxySource {
    /// The person's settings.
    Own,
    System,
    /// `HTTPS_PROXY` and the like.
    Variables,
}

/// What the person's settings say of the proxy, with who knows the system's. It has no default:
/// one that was written without thinking would go by no proxy at all.
#[derive(Clone)]
pub struct PersonsProxy {
    /// `None`: their file does not load.
    says: Option<ProxySettings>,
    system: Arc<dyn SystemProxy>,
}

impl PersonsProxy {
    /// Nobody's: it goes directly, whatever the person's settings say. For tests, and for what is
    /// never sent.
    pub fn directly() -> Self {
        let says = ProxySettings {
            mode: ProxyMode::None,
            ..ProxySettings::default()
        };
        Self::new(Some(says), Arc::new(NoSystem))
    }

    /// `says` is `None` when the settings do not load.
    pub fn new(says: Option<ProxySettings>, system: Arc<dyn SystemProxy>) -> Self {
        Self { says, system }
    }

    pub(crate) fn with(self, sources: &SecretSources) -> ProxyTerms {
        ProxyTerms {
            persons: self,
            environment: sources.environment.clone(),
            keychain: sources.keychain.clone(),
        }
    }
}

/// The same, with what else it takes to find one.
#[derive(Clone)]
pub struct ProxyTerms {
    persons: PersonsProxy,
    environment: Environment,
    keychain: Arc<dyn Keychain>,
}

impl fmt::Debug for ProxyTerms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let says = self.persons.says.as_ref();
        f.debug_tuple("ProxyTerms")
            .field(&says.map(|says| says.mode))
            .finish()
    }
}

/// What is known without asking the system.
pub(crate) enum Found {
    /// `None`: it goes directly.
    Way(Option<Route>),
    SystemSays,
}

impl ProxyTerms {
    /// The way `to` a server, if it is known here.
    pub(crate) fn find(&self, to: &ProxyFor) -> Result<Found, ProxyProblem> {
        let directly = Ok(Found::Way(None));
        let Some(says) = &self.persons.says else {
            // What stays in this machine is told to nobody.
            return if to.is_here() {
                directly
            } else {
                Err(ProxyProblem::SettingsNotRead)
            };
        };
        match says.mode {
            ProxyMode::None => directly,
            ProxyMode::Own => {
                let skips = Skips::read(says.skip.iter().map(String::as_str));
                // They were checked when the settings were read.
                if skips.is_ok_and(|skips| skips.have(to)) {
                    return directly;
                }
                if says.host.is_empty() {
                    return Err(ProxyProblem::NoHost);
                }
                let address = ProxyAddress {
                    kind: says.kind,
                    host: says.host.clone(),
                    port: says.port,
                    user: None,
                    password: None,
                };
                Ok(Found::Way(Some(self.route(address, ProxySource::Own))))
            }
            ProxyMode::System => {
                let skipped = self.variable(&["no_proxy", "NO_PROXY"]);
                let is_skipped =
                    skipped.is_some_and(|(_, text)| Skips::of_variable(&text).have(to));
                if to.is_here() || is_skipped {
                    return directly;
                }
                let names: &[&'static str] = if to.is_secure() {
                    &["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
                } else {
                    &["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"]
                };
                let Some((name, text)) = self.variable(names) else {
                    return Ok(Found::SystemSays);
                };
                let address = ProxyAddress::read(&text).map_err(|problem| match problem {
                    AddressProblem::NotSpoken { scheme } => ProxyProblem::NotSpoken { scheme },
                    AddressProblem::NotAddress => ProxyProblem::BadVariable {
                        name: name.to_owned(),
                    },
                })?;
                Ok(Found::Way(Some(
                    self.route(address, ProxySource::Variables),
                )))
            }
        }
    }

    /// The way that the system says `to` a server. It may block.
    pub(crate) fn ask_system(&self, to: &ProxyFor) -> Result<Option<Route>, ProxyProblem> {
        let proxies = self.persons.system.proxies(to);
        let proxies = proxies.map_err(|error| match error {
            SystemProxyError::Automatic => ProxyProblem::Automatic,
            SystemProxyError::NotRead(detail) => ProxyProblem::NotRead { detail },
        })?;
        let first = first_of(&proxies)?;
        Ok(first.map(|address| self.route(address, ProxySource::System)))
    }

    /// The first of `names` that says something, and what.
    fn variable(&self, names: &[&'static str]) -> Option<(&'static str, String)> {
        names.iter().find_map(|name| {
            let text = (self.environment)(name)?;
            (!text.trim().is_empty()).then_some((*name, text))
        })
    }

    /// The way through the proxy of `address`.
    fn route(&self, address: ProxyAddress, from: ProxySource) -> Route {
        let persons = self.persons.says.as_ref().map(|says| says.user.clone());
        let user = address.user.or(persons).filter(|user| !user.is_empty());
        let ProxyAddress {
            kind,
            host,
            port,
            password,
            ..
        } = address;
        // Its name has all that says which proxy it is: another one never gets it.
        let entry = match (&user, &password, kind) {
            (Some(user), None, ProxyType::Http | ProxyType::Socks5) => {
                Some(KeychainScope::Person.entry(&format!(
                    "proxy/{kind}/{}/{user}/password",
                    with_port(&host, port)
                )))
            }
            (Some(_), Some(_), _) | (Some(_), None, ProxyType::Socks4) | (None, _, _) => None,
        };
        Route::by_proxy(ProxyPart {
            kind,
            host,
            port,
            from,
            user,
            password,
            entry,
            keychain: self.keychain.clone(),
        })
    }
}

/// The first that can be gone through, of the ones that the system says. Going directly in the
/// place of one that is not spoken would be to go round it.
fn first_of(proxies: &[String]) -> Result<Option<ProxyAddress>, ProxyProblem> {
    let mut not_spoken = None;
    for proxy in proxies {
        if proxy.starts_with("direct:") {
            break;
        }
        match ProxyAddress::read(proxy) {
            Ok(address) => return Ok(Some(address)),
            Err(AddressProblem::NotSpoken { scheme }) => {
                not_spoken.get_or_insert(ProxyProblem::NotSpoken { scheme });
            }
            Err(AddressProblem::NotAddress) => {
                let detail = "what it says is not the address of a proxy".to_owned();
                not_spoken.get_or_insert(ProxyProblem::NotRead { detail });
            }
        }
    }
    not_spoken.map_or(Ok(None), Err)
}
