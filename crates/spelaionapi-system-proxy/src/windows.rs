//! Windows' answer for one server, with the person's settings, the exceptions and the automatic
//! file, which a service of the system runs.

use spelaionapi_core::proxy::{ProxyFor, SystemProxyError};
use windows::Foundation::Uri;
use windows::Networking::Connectivity::NetworkInformation;
use windows::core::{HSTRING, Result};

use super::DIRECTLY;

pub fn proxies(to: &ProxyFor) -> std::result::Result<Vec<String>, SystemProxyError> {
    let (mut proxies, directly) =
        ask(to).map_err(|error| SystemProxyError::NotRead(error.message()))?;
    if directly {
        proxies.push(DIRECTLY.to_owned());
    } else if proxies.is_empty() {
        let detail = "Windows says neither a proxy nor to go without one";
        return Err(SystemProxyError::NotRead(detail.to_owned()));
    }
    Ok(proxies)
}

/// A SOCKS proxy comes as `socks:proxy.test:1080`, with no version: Windows' own browsers take it
/// for the fourth, and so does this.
fn with_its_kind(proxy: String) -> String {
    match proxy.strip_prefix("socks:") {
        Some(place) => format!("socks4://{}", place.trim_start_matches('/')),
        None => proxy,
    }
}

/// The proxies, and whether it can go with none.
fn ask(to: &ProxyFor) -> Result<(Vec<String>, bool)> {
    let address = Uri::CreateUri(&HSTRING::from(to.url()))?;
    let says = NetworkInformation::GetProxyConfigurationAsync(&address)?.join()?;
    let mut proxies = Vec::new();
    for proxy in says.ProxyUris()? {
        proxies.push(with_its_kind(proxy.AbsoluteUri()?.to_string()));
    }
    Ok((proxies, says.CanConnectDirectly()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socks_proxy_says_its_version() {
        for (says, expected) in [
            ("socks:proxy.test:1080", "socks4://proxy.test:1080"),
            ("socks://proxy.test:1080/", "socks4://proxy.test:1080/"),
            ("http://proxy.test:3128/", "http://proxy.test:3128/"),
        ] {
            assert_eq!(with_its_kind(says.to_owned()), expected);
        }
    }
}
