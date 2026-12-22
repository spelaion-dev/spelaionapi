//! The options cURL has, from its own table (`src/tool_getparam.c`, 8.17): with which of them the
//! next word is a value. Without that, the value of an option there is no place for here would
//! be taken for the address.

/// Each with its letter, when it has one.
const WITH_A_VALUE: &str = "
abstract-unix-socket alt-svc aws-sigv4 cacert capath cert/E cert-type ciphers config/K
connect-timeout connect-to continue-at/C cookie/b cookie-jar/c create-file-mode crlfile curves
data/d data-ascii data-binary data-raw data-urlencode delegation dns-interface dns-ipv4-addr
dns-ipv6-addr dns-servers doh-url dump-header/D ech egd-file engine etag-compare etag-save
expect100-timeout form/F form-string ftp-account ftp-alternative-to-user ftp-method ftp-port/P
ftp-ssl-ccc-mode happy-eyeballs-timeout-ms haproxy-clientip header/H help/h hostpubmd5
hostpubsha256 hsts httpsig-algo httpsig-headers httpsig-key httpsig-keyid interface ip-tos
ipfs-gateway json keepalive-cnt keepalive-time key key-type knownhosts krb krb4 libcurl
limit-rate local-port login-options mail-auth mail-from mail-rcpt max-filesize max-redirs
max-time/m netrc-file noproxy oauth2-bearer output/o output-dir parallel-max parallel-max-host
pass pinnedpubkey preproxy proto proto-default proto-redir proxy/x proxy-cacert proxy-capath
proxy-cert proxy-cert-type proxy-ciphers proxy-crlfile proxy-header proxy-key proxy-key-type
proxy-pass proxy-pinnedpubkey proxy-service-name proxy-tls13-ciphers proxy-tlsauthtype
proxy-tlspassword proxy-tlsuser proxy-user/U proxy1.0 pubkey quote/Q random-file range/r rate
referer/e request/X request-target resolve retry retry-delay retry-max-time sasl-authzid
service-name sigalgs socks4 socks4a socks5 socks5-gssapi-service socks5-hostname speed-limit/Y
speed-time/y ssl-sessions stderr telnet-option/t tftp-blksize time-cond/z tls-max tls13-ciphers
tlsauthtype tlspassword tlsuser trace trace-ascii trace-config unix-socket upload-file/T
upload-flags url url-query user/u user-agent/A variable vlan-priority write-out/w";

const ALONE: &str = "
alpn anyauth append/a basic buffer ca-native cert-status clobber compressed compressed-ssh
create-dirs crlf digest disable/q disable-eprt disable-epsv disallow-username-in-url
doh-cert-status doh-insecure dump-ca-embed eprt epsv fail/f fail-early fail-with-body false-start
follow form-escape ftp-create-dirs ftp-pasv ftp-pret ftp-skip-pasv-ip ftp-ssl ftp-ssl-ccc
ftp-ssl-control ftp-ssl-reqd get/G globoff/g haproxy-protocol head/I http0.9 http1.0/0 http1.1
http2 http2-prior-knowledge http3 http3-only ignore-content-length include insecure/k ipv4/4
ipv6/6 junk-session-cookies/j keepalive list-only/l location/L location-trusted
mail-rcpt-allowfails manual/M metalink mptcp negotiate netrc/n netrc-optional next/: no-buffer/N
npn ntlm ntlm-wb out-null parallel/Z parallel-immediate path-as-is post301 post302 post303
progress-bar/# progress-meter proxy-anyauth proxy-basic proxy-ca-native proxy-digest proxy-http2
proxy-http3 proxy-insecure proxy-negotiate proxy-ntlm proxy-ssl-allow-beast
proxy-ssl-auto-client-cert proxy-tlsv1 proxytunnel/p raw remote-header-name/J remote-name/O
remote-name-all remote-time/R remove-on-error retry-all-errors retry-connrefused sasl-ir
sessionid show-error/S show-headers/i silent/s skip-existing socks5-basic socks5-gssapi
socks5-gssapi-nec ssl ssl-allow-beast ssl-auto-client-cert ssl-no-revoke ssl-reqd
ssl-revoke-best-effort sslv2/2 sslv3/3 styled-output suppress-connect-headers tcp-fastopen
tcp-nodelay test-duphandle test-event tftp-no-options tls-earlydata tlsv1/1 tlsv1.0 tlsv1.1
tlsv1.2 tlsv1.3 tr-encoding trace-ids trace-time use-ascii/B verbose/v version/V wdebug xattr";

/// The ones that say what cURL shows, what it keeps on the disk or how it talks to whoever runs
/// it, and the ones that ask for what is done here anyway. The request is the same without them.
const NOT_OF_THE_REQUEST: &str = "
basic buffer clobber compressed cookie-jar create-dirs create-file-mode disable dump-header fail
fail-early fail-with-body globoff include keepalive libcurl no-buffer no-progress-meter out-null
output output-dir progress-bar progress-meter remote-header-name remote-name remote-name-all
remote-time remove-on-error show-error show-headers silent skip-existing stderr styled-output
suppress-connect-headers tcp-nodelay trace trace-ascii trace-config trace-ids trace-time verbose
write-out xattr";

/// An option of cURL's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Known {
    /// Its long name.
    pub name: &'static str,
    pub takes_a_value: bool,
}

fn all() -> impl Iterator<Item = (Known, Option<char>)> {
    let each = |names: &'static str, takes_a_value: bool| {
        names.split_whitespace().map(move |written| {
            let (name, letter) = match written.split_once('/') {
                Some((name, letter)) => (name, letter.chars().next()),
                None => (written, None),
            };
            let known = Known {
                name,
                takes_a_value,
            };
            (known, letter)
        })
    };
    each(WITH_A_VALUE, true).chain(each(ALONE, false))
}

/// The option `--name`: whole, or as much of it as no other one starts with.
pub(super) fn by_name(name: &str) -> Option<Known> {
    if let Some((known, _)) = all().find(|(known, _)| known.name == name) {
        return Some(known);
    }
    let mut starting = all().filter(|(known, _)| !name.is_empty() && known.name.starts_with(name));
    match (starting.next(), starting.next()) {
        (Some((known, _)), None) => Some(known),
        (Some(_) | None, _) => None,
    }
}

pub(super) fn by_letter(letter: char) -> Option<Known> {
    let mut all = all();
    all.find(|(_, own)| *own == Some(letter))
        .map(|(known, _)| known)
}

/// Whether the request is the same without the option.
pub(super) fn is_not_of_the_request(name: &str) -> bool {
    NOT_OF_THE_REQUEST.split_whitespace().any(|one| one == name)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_option_is_there_once_and_is_found_by_its_letter() {
        let mut names = HashSet::new();
        let mut letters = HashSet::new();
        for (known, letter) in all() {
            assert!(names.insert(known.name), "{}", known.name);
            assert_eq!(by_name(known.name), Some(known));
            if let Some(letter) = letter {
                assert!(letters.insert(letter), "{letter}");
                assert_eq!(by_letter(letter), Some(known));
            }
        }
        for name in NOT_OF_THE_REQUEST.split_whitespace() {
            let own = name.strip_prefix("no-").unwrap_or(name);
            assert!(names.contains(name) || names.contains(own), "{name}");
        }
        assert_eq!(by_name("data-bin").map(|k| k.name), Some("data-binary"));
        assert_eq!(by_name("data-").map(|k| k.name), None, "several");
        assert_eq!(by_name("").map(|k| k.name), None);
    }
}
