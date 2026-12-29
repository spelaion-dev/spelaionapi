//! The `[proxy]` of the person's settings, and what it cannot say. A password has no place in it:
//! one that is pasted with the host or the user is refused, and so never written.

use serde::{Deserialize, Serialize};
use url::Host;

use super::{ProxyType, Skips};
use crate::settings::SettingProblem;

/// Which proxy goes what is sent by no network profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// The variables' (`HTTPS_PROXY`), or else the one that the system says.
    System,
    /// The one that these settings say.
    Own,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    #[serde(rename = "type")]
    pub kind: ProxyType,
    /// Of the person's own. `""`: it is not said yet, and nothing goes anywhere.
    pub host: String,
    pub port: u16,
    /// Who goes by the person's own, or by the system's when it does not say who. `""`: nobody is
    /// named.
    pub user: String,
    /// The hosts that go without the person's own. The system has its own.
    pub skip: Vec<String>,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mode: ProxyMode::System,
            kind: ProxyType::Http,
            host: String::new(),
            port: 8080,
            user: String::new(),
            skip: ["localhost", "127.0.0.0/8", "::1"].map(Into::into).into(),
        }
    }
}

impl ProxySettings {
    /// The first value it cannot have, and its field.
    pub(crate) fn invalid(&self) -> Option<(&'static str, SettingProblem)> {
        if !self.host.is_empty() && !is_host(&self.host) {
            return Some(("proxy.host", SettingProblem::NotProxyHost));
        }
        if self.port == 0 {
            return Some(("proxy.port", SettingProblem::NotProxyPort));
        }
        // A `:` ends the user in what is sent, and what goes after it is the password.
        if self.user.contains(|c: char| c == ':' || c.is_control()) || self.user.len() > 255 {
            return Some(("proxy.user", SettingProblem::NotProxyUser));
        }
        let skips = Skips::read(self.skip.iter().map(String::as_str));
        let number = skips.err()? + 1;
        Some(("proxy.skip", SettingProblem::NotProxySkip { number }))
    }
}

/// Whether `text` is the name or the address of a host, and nothing else.
fn is_host(text: &str) -> bool {
    if text.parse::<std::net::Ipv6Addr>().is_ok() {
        return true;
    }
    let is_usual = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    text.chars().all(is_usual) && Host::parse(text).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_in_the_wrong_place_is_refused_and_never_told() {
        let with = |change: &dyn Fn(&mut ProxySettings)| {
            let mut settings = ProxySettings::default();
            change(&mut settings);
            settings.invalid()
        };
        assert_eq!(with(&|_| {}), None);
        for host in ["proxy.test", "10.0.0.1", "::1", "proxy_1", "españa.test"] {
            assert_eq!(with(&|own| own.host = host.into()), None, "{host}");
        }
        for host in [
            "me:hunter2@proxy.test",
            "me@proxy.test",
            "http://proxy.test",
            "proxy.test:3128",
            "proxy.test/hunter2",
            "proxy test",
            "[::1]",
            "${PROXY}",
            " ",
        ] {
            let (field, problem) = with(&|own| own.host = host.into()).unwrap();
            assert_eq!(
                (field, &problem),
                ("proxy.host", &SettingProblem::NotProxyHost)
            );
            assert!(!format!("{problem} {problem:?}").contains("hunter2"));
        }
        for user in ["me:hunter2", "me\nhunter2"] {
            let (field, problem) = with(&|own| own.user = user.into()).unwrap();
            assert_eq!(field, "proxy.user");
            assert!(!format!("{problem} {problem:?}").contains("hunter2"));
        }
        assert_eq!(with(&|own| own.port = 0).unwrap().0, "proxy.port");
        let (field, problem) = with(&|own| own.skip.push("me:hunter2@corp.test".into())).unwrap();
        assert_eq!(field, "proxy.skip");
        assert_eq!(problem, SettingProblem::NotProxySkip { number: 4 });
    }
}
