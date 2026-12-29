//! What macOS has set of proxies, as its property list, and what it means for one server. It is
//! apart from who asks for it so that every system tests it.

use plist::{Dictionary, Value};
use spelaionapi_core::proxy::{ProxyFor, Skips, SystemProxyError};

use super::DIRECTLY;

#[derive(Debug, Default)]
pub struct Settings(Dictionary);

impl Settings {
    pub fn read(says: &[u8]) -> Result<Self, String> {
        let says = Value::from_reader(std::io::Cursor::new(says));
        match says.map_err(|error| error.to_string())? {
            Value::Dictionary(all) => Ok(Self(all)),
            _ => Err("macOS says its proxies in another way".to_owned()),
        }
    }

    /// The exceptions go before everything, as in its settings: also before the automatic file,
    /// which goes before the proxies that are written.
    pub fn proxies(&self, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        if self.skips(to) {
            return Ok(vec![DIRECTLY.to_owned()]);
        }
        if self.is_on("ProxyAutoConfigEnable") || self.is_on("ProxyAutoDiscoveryEnable") {
            return Err(SystemProxyError::Automatic);
        }
        let own = if to.is_secure() { "HTTPS" } else { "HTTP" };
        let all = [
            self.proxy(own, "http", if to.is_secure() { 443 } else { 80 })?,
            self.proxy("SOCKS", "socks5", 1080)?,
        ];
        Ok(all.into_iter().flatten().collect())
    }

    fn skips(&self, to: &ProxyFor) -> bool {
        let written = self.0.get("ExceptionsList").and_then(Value::as_array);
        let written = written.into_iter().flatten().filter_map(Value::as_string);
        let plain = self.is_on("ExcludeSimpleHostnames").then_some("<local>");
        Skips::of_macos(written.chain(plain)).have(to)
    }

    fn is_on(&self, what: &str) -> bool {
        let value = self.0.get(what);
        value.is_some_and(|on| on.as_boolean() == Some(true) || on.as_signed_integer() == Some(1))
    }

    /// The one of `kind`, which is said to be on with nothing else when it was never written.
    fn proxy(
        &self,
        kind: &str,
        scheme: &str,
        usual: u16,
    ) -> Result<Option<String>, SystemProxyError> {
        if !self.is_on(&format!("{kind}Enable")) {
            return Ok(None);
        }
        let host = self.0.get(&format!("{kind}Proxy"));
        let host = host.and_then(Value::as_string).unwrap_or_default().trim();
        if host.is_empty() {
            return Ok(None);
        }
        let port = match self.0.get(&format!("{kind}Port")) {
            None => usual,
            Some(port) => {
                let port = port
                    .as_unsigned_integer()
                    .and_then(|port| port.try_into().ok());
                port.filter(|port| *port != 0).ok_or_else(|| {
                    SystemProxyError::NotRead("macOS says a port that is not one".to_owned())
                })?
            }
        };
        let is_ipv6 = host.contains(':') && !host.starts_with('[');
        Ok(Some(if is_ipv6 {
            format!("{scheme}://[{host}]:{port}")
        } else {
            format!("{scheme}://{host}:{port}")
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `scutil --proxy` shows it, in XML.
    fn settings(says: &str) -> Settings {
        let says = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\
             <plist version=\"1.0\"><dict>{says}</dict></plist>"
        );
        Settings::read(says.as_bytes()).unwrap()
    }

    fn set(kind: &str, host: &str, port: u16) -> String {
        format!(
            "<key>{kind}Enable</key><integer>1</integer>\
             <key>{kind}Proxy</key><string>{host}</string>\
             <key>{kind}Port</key><integer>{port}</integer>"
        )
    }

    const USUAL: &str = "<key>ExceptionsList</key>\
        <array><string>*.local</string><string>169.254/16</string></array>\
        <key>FTPPassive</key><integer>1</integer>";

    #[track_caller]
    fn says(settings: &Settings, address: &str, expected: &[&str]) {
        let to = ProxyFor::read(address).unwrap();
        let expected: Vec<_> = expected.iter().map(|one| (*one).to_owned()).collect();
        assert_eq!(settings.proxies(&to), Ok(expected), "{address}");
    }

    #[test]
    fn one_with_nothing_set_says_none() {
        says(&settings(""), "https://api.test/", &[]);
        says(&settings(USUAL), "https://api.test/", &[]);
        says(&settings(USUAL), "http://printer.local/", &[DIRECTLY]);
        // What was written once, and is off now.
        let off = "<key>HTTPSEnable</key><integer>0</integer>\
            <key>HTTPSProxy</key><string>old.test</string>";
        says(&settings(off), "https://api.test/", &[]);
        let empty = "<key>HTTPSEnable</key><integer>1</integer>";
        says(&settings(empty), "https://api.test/", &[]);
    }

    #[test]
    fn each_kind_of_server_has_its_proxy_and_socks_is_for_all() {
        let all = [
            set("HTTP", "plain.test", 8080),
            set("HTTPS", "secure.test", 8443),
            set("SOCKS", "::1", 1080),
        ];
        let all = settings(&all.concat());
        let socks = "socks5://[::1]:1080";
        // The proxy of what goes by TLS is itself spoken to in the clear.
        says(
            &all,
            "https://api.test/",
            &["http://secure.test:8443", socks],
        );
        says(&all, "http://api.test/", &["http://plain.test:8080", socks]);
        let only = settings(&set("HTTP", "plain.test", 8080));
        says(&only, "https://api.test/", &[]);
        let port = "<key>HTTPEnable</key><integer>1</integer>\
            <key>HTTPProxy</key><string>a.test</string><key>HTTPPort</key><integer>99999</integer>";
        let refused = settings(port).proxies(&ProxyFor::read("http://api.test/").unwrap());
        assert!(matches!(refused, Err(SystemProxyError::NotRead(_))));
    }

    #[test]
    fn the_exceptions_go_directly() {
        let exceptions = "<key>ExcludeSimpleHostnames</key><integer>1</integer>\
            <key>ExceptionsList</key><array><string>*.corp.test</string>\
            <string>only.test</string><string>10/8</string></array>";
        let own = settings(&(set("HTTPS", "secure.test", 8443) + exceptions));
        for skipped in ["a.corp.test", "only.test", "intranet", "10.1.2.3"] {
            says(&own, &format!("https://{skipped}/"), &[DIRECTLY]);
        }
        for not in ["corp.test", "a.only.test", "11.1.2.3"] {
            says(
                &own,
                &format!("https://{not}/"),
                &["http://secure.test:8443"],
            );
        }
    }

    /// Never "none", nor the proxy that is written behind.
    #[test]
    fn an_automatic_one_is_said_to_be_so() {
        for on in ["ProxyAutoConfigEnable", "ProxyAutoDiscoveryEnable"] {
            let on = format!(
                "<key>{on}</key><integer>1</integer>\
                 <key>ProxyAutoConfigURLString</key><string>http://wpad.test/wpad.dat</string>"
            );
            let own = settings(&(set("HTTPS", "secure.test", 8443) + &on + USUAL));
            let to = ProxyFor::read("https://api.test/").unwrap();
            assert_eq!(own.proxies(&to), Err(SystemProxyError::Automatic));
            says(&own, "https://printer.local/", &[DIRECTLY]);
        }
    }

    #[test]
    fn what_is_not_a_property_list_is_an_error() {
        assert!(Settings::read(b"").is_err());
        assert!(Settings::read(b"bplist00\xff\xff").is_err());
        assert!(Settings::read(b"<plist><array/></plist>").is_err());
    }
}
