//! The cookies that servers set, and which of them go with a request (RFC 6265, and what browsers
//! do since). Each environment has its own, and none goes to another. They are only in memory:
//! one can be a session, and a secret is never written to a file. Kept apart so that a change here
//! needs a person (`.github/CODEOWNERS`).

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use url::Host;

use super::outgoing::Outgoing;

/// The longest name and value together: what browsers take.
const LONGEST: usize = 4096;
/// Of one domain, and of an environment. The oldest go first.
const MOST_OF_A_DOMAIN: usize = 100;
const MOST: usize = 1000;
/// No cookie lasts longer, whatever its server says.
const LONGEST_LIFE: Duration = Duration::from_secs(400 * 24 * 60 * 60);

/// It may be a session: it has no `Debug`.
#[derive(Clone)]
struct Cookie {
    id: u32,
    name: String,
    value: String,
    domain: Host<String>,
    /// Whether it goes to that host alone, and not to the ones below it.
    host_only: bool,
    path: String,
    secure: bool,
    http_only: bool,
    /// `None`: until the app ends.
    expires: Option<SystemTime>,
}

/// A cookie as it is shown: without its value, which is asked for apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieShown {
    pub id: u32,
    pub name: String,
    pub domain: String,
    /// Whether the hosts below `domain` have it too.
    pub and_below: bool,
    pub path: String,
    /// Whether it goes only by HTTPS, or to this machine.
    pub secure: bool,
    /// Whether its server keeps it from the scripts of its pages.
    pub http_only: bool,
    /// `None`: until the app ends.
    pub expires: Option<SystemTime>,
}

#[derive(Default)]
struct Jars {
    last: u32,
    by_environment: HashMap<Option<String>, Vec<Cookie>>,
}

/// The cookies of every environment, by its key.
#[derive(Default)]
pub(super) struct Cookies {
    jars: Mutex<Jars>,
}

/// The cookies that went with a send, to take them out of what came back before it is kept.
/// Its clones are of the same send.
#[derive(Clone, Default)]
pub(crate) struct SentCookies(Arc<Mutex<Vec<String>>>);

impl fmt::Debug for SentCookies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentCookies").finish_non_exhaustive()
    }
}

impl SentCookies {
    pub(super) fn note(&self, cookies: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push(cookies.to_owned());
    }

    /// Each as its `Cookie` header had them.
    pub fn all(&self) -> Vec<String> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.clone()
    }
}

impl Cookies {
    fn jars(&self) -> MutexGuard<'_, Jars> {
        self.jars.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what the answer to `asked` sets.
    pub fn take<'a>(
        &self,
        environment: &Option<String>,
        asked: &Outgoing,
        set: impl Iterator<Item = &'a [u8]>,
        now: SystemTime,
    ) {
        let Some(at) = Place::of(asked) else { return };
        let mut jars = self.jars();
        for text in set {
            let Some(mut cookie) = read(text, &at, now) else {
                continue;
            };
            jars.last = jars.last.wrapping_add(1);
            cookie.id = jars.last;
            let jar = jars.by_environment.entry(environment.clone()).or_default();
            put(jar, cookie, &at, now);
        }
    }

    /// The `Cookie` header of `asked`, if there is one for it.
    pub fn header_for(
        &self,
        environment: &Option<String>,
        asked: &Outgoing,
        now: SystemTime,
    ) -> Option<String> {
        let at = Place::of(asked)?;
        let mut jars = self.jars();
        let jar = jars.by_environment.get_mut(environment)?;
        jar.retain(|cookie| !cookie.is_over(now));
        let mut own: Vec<&Cookie> = jar.iter().filter(|cookie| cookie.is_for(&at)).collect();
        // The ones of the longest path first, and then as they came.
        own.sort_by_key(|cookie| std::cmp::Reverse(cookie.path.len()));
        let pairs: Vec<String> = own
            .into_iter()
            .map(|Cookie { name, value, .. }| format!("{name}={value}"))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    pub fn shown(&self, environment: &Option<String>, now: SystemTime) -> Vec<CookieShown> {
        let jars = self.jars();
        let jar = jars.by_environment.get(environment).into_iter().flatten();
        let mut all: Vec<CookieShown> = jar
            .filter(|cookie| !cookie.is_over(now))
            .map(Cookie::shown)
            .collect();
        all.sort_by(|a, b| (&a.domain, &a.path, &a.name).cmp(&(&b.domain, &b.path, &b.name)));
        all
    }

    pub fn value(&self, environment: &Option<String>, id: u32) -> Option<String> {
        let jars = self.jars();
        let mut jar = jars.by_environment.get(environment)?.iter();
        jar.find(|cookie| cookie.id == id)
            .map(|cookie| cookie.value.clone())
    }

    pub fn delete(&self, environment: &Option<String>, id: u32) {
        if let Some(jar) = self.jars().by_environment.get_mut(environment) {
            jar.retain(|cookie| cookie.id != id);
        }
    }

    pub fn clear(&self, environment: &Option<String>) {
        self.jars().by_environment.remove(environment);
    }
}

/// Where a request goes, as far as cookies care.
struct Place {
    host: Host<String>,
    path: String,
    /// Whether nobody on the way can read it: by TLS, or in this same machine.
    private: bool,
}

impl Place {
    /// `None` when its `Host` names another one than the address: what answers is not who the
    /// address says, and a cookie of one would go to the other.
    fn of(asked: &Outgoing) -> Option<Self> {
        let (host, _) = asked.sent_to();
        let (said, _) = asked.said_to()?;
        if host != said {
            return None;
        }
        let is_here = match &host {
            Host::Domain(name) => name == "localhost",
            Host::Ipv4(address) => address.is_loopback(),
            Host::Ipv6(address) => address.is_loopback(),
        };
        Some(Self {
            private: asked.is_secure() || is_here,
            path: asked.target.path().to_owned(),
            host,
        })
    }

    /// The path of a cookie that says none: the folder of what was asked for.
    fn folder(&self) -> String {
        match self.path.rfind('/') {
            None | Some(0) => "/".to_owned(),
            Some(end) => self.path[..end].to_owned(),
        }
    }
}

impl Cookie {
    fn shown(&self) -> CookieShown {
        CookieShown {
            id: self.id,
            name: self.name.clone(),
            domain: self.domain.to_string(),
            and_below: !self.host_only,
            path: self.path.clone(),
            secure: self.secure,
            http_only: self.http_only,
            expires: self.expires,
        }
    }

    fn is_over(&self, now: SystemTime) -> bool {
        self.expires.is_some_and(|end| end <= now)
    }

    fn is_for(&self, at: &Place) -> bool {
        let is_its_host = if self.host_only {
            self.domain == at.host
        } else {
            is_in(&at.host, &self.domain)
        };
        is_its_host && is_under(&at.path, &self.path) && (at.private || !self.secure)
    }

    fn is_same(&self, other: &Self) -> bool {
        self.name == other.name
            && self.domain == other.domain
            && self.host_only == other.host_only
            && self.path == other.path
    }
}

/// Whether `host` is `domain`, or is below it.
fn is_in(host: &Host<String>, domain: &Host<String>) -> bool {
    match (host, domain) {
        (Host::Domain(host), Host::Domain(domain)) => host
            .strip_suffix(domain.as_str())
            .is_some_and(|start| start.is_empty() || start.ends_with('.')),
        _ => host == domain,
    }
}

/// Whether `path` is `above`, or is under it: `/users` is not under `/use`.
fn is_under(path: &str, above: &str) -> bool {
    path.strip_prefix(above)
        .is_some_and(|rest| rest.is_empty() || above.ends_with('/') || rest.starts_with('/'))
}

fn put(jar: &mut Vec<Cookie>, cookie: Cookie, at: &Place, now: SystemTime) {
    jar.retain(|own| !own.is_over(now));
    // Whoever is on the way of what goes in clear cannot change one that was set by TLS.
    let is_guarded = |own: &Cookie| {
        own.secure
            && own.name == cookie.name
            && (is_in(&own.domain, &cookie.domain) || is_in(&cookie.domain, &own.domain))
            && is_under(&cookie.path, &own.path)
    };
    if !at.private && jar.iter().any(is_guarded) {
        return;
    }
    let was = jar.iter().position(|own| own.is_same(&cookie));
    match was {
        // This is how a server deletes one.
        Some(was) if cookie.is_over(now) => {
            jar.remove(was);
        }
        None if cookie.is_over(now) => {}
        // It keeps its place among the others.
        Some(was) => jar[was] = cookie,
        None => {
            let domain = cookie.domain.clone();
            jar.push(cookie);
            let of_it = |own: &Cookie| own.domain == domain;
            if jar.iter().filter(|own| of_it(own)).count() > MOST_OF_A_DOMAIN
                && let Some(first) = jar.iter().position(of_it)
            {
                jar.remove(first);
            }
            if jar.len() > MOST {
                jar.remove(0);
            }
        }
    }
}

/// What a `Set-Cookie` of an answer from `at` says. `None`: it cannot be set from there, or it is
/// not one.
fn read(text: &[u8], at: &Place, now: SystemTime) -> Option<Cookie> {
    let text = std::str::from_utf8(text).ok()?;
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let mut parts = text.split(';');
    let trimmed = |text: &str| text.trim_matches([' ', '\t']).to_owned();
    let (name, value) = parts.next()?.split_once('=')?;
    let (name, value) = (trimmed(name), trimmed(value));
    if name.is_empty() || name.len() + value.len() > LONGEST {
        return None;
    }

    let mut domain = String::new();
    let mut path = None;
    let mut max_age = None;
    let mut expires = None;
    let (mut secure, mut http_only) = (false, false);
    // Of one that is said twice, the last.
    for part in parts {
        let (what, says) = part.split_once('=').unwrap_or((part, ""));
        let says = trimmed(says);
        match &*trimmed(what).to_ascii_lowercase() {
            "domain" => domain = says,
            "path" => path = Some(says).filter(|path| path.starts_with('/')),
            "max-age" => max_age = seconds(&says).or(max_age),
            "expires" => expires = date(&says).or(expires),
            "secure" => secure = true,
            "httponly" => http_only = true,
            _ => {}
        }
    }

    let domain = domain.strip_prefix('.').unwrap_or(&domain);
    let (domain, host_only) = if domain.is_empty() {
        (at.host.clone(), true)
    } else {
        let domain = Host::parse(domain).ok()?;
        if !is_in(&at.host, &domain) {
            return None;
        }
        match &domain {
            // `co.uk` is of nobody: one for all of it would go to strangers.
            Host::Domain(name) if psl::domain_str(name).is_none() => {
                if domain != at.host {
                    return None;
                }
                (domain, true)
            }
            Host::Domain(_) => (domain, false),
            Host::Ipv4(_) | Host::Ipv6(_) => (domain, true),
        }
    };
    if secure && !at.private {
        return None;
    }
    // A name that promises something is not taken without it.
    let lower = name.to_ascii_lowercase();
    let is_of_the_host = secure && host_only && path.as_deref() == Some("/");
    let has_no_domain = !text.to_ascii_lowercase().contains("domain=");
    if (lower.starts_with("__secure-") && !secure)
        || (lower.starts_with("__host-") && !(is_of_the_host && has_no_domain))
    {
        return None;
    }

    let furthest = now.checked_add(LONGEST_LIFE);
    let end = match max_age {
        Some(0) => Some(UNIX_EPOCH),
        Some(seconds) => now.checked_add(Duration::from_secs(seconds)).or(furthest),
        None => expires,
    };
    Some(Cookie {
        id: 0,
        name,
        value,
        domain,
        host_only,
        path: path.unwrap_or_else(|| at.folder()),
        secure,
        http_only,
        expires: end.map(|end| furthest.map_or(end, |most| end.min(most))),
    })
}

/// A `Max-Age`. A negative one is over, as 0.
fn seconds(text: &str) -> Option<u64> {
    let (is_negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // One that does not fit is for ever.
    let seconds = digits.parse().unwrap_or(u64::MAX);
    Some(if is_negative { 0 } else { seconds })
}

/// An `Expires`, in any of the ways that servers write it (RFC 6265, 5.1.1).
fn date(text: &str) -> Option<SystemTime> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let is_between = |c: char| !(c.is_ascii_alphanumeric() || c == ':');
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for word in text.split(is_between).filter(|word| !word.is_empty()) {
        let digits = word.bytes().take_while(u8::is_ascii_digit).count();
        let number: Option<u64> = word[..digits].parse().ok();
        if time.is_none() && word.contains(':') {
            time = clock(word);
        } else if day.is_none() && (1..=2).contains(&digits) {
            day = number;
        } else if let (None, Some(start)) = (month, word.get(..3))
            && let Some(at) = MONTHS.iter().position(|m| start.eq_ignore_ascii_case(m))
        {
            month = Some(at);
        } else if year.is_none() && (2..=4).contains(&digits) {
            year = number;
        }
    }
    let year = match year? {
        year @ 0..=69 => year + 2000,
        year @ 70..=99 => year + 1900,
        year => year,
    };
    let (day, month) = (day?, u64::try_from(month?).ok()? + 1);
    if year < 1601 || !(1..=31).contains(&day) {
        return None;
    }
    // Whatever is before 1970 is as over as that.
    let Some(days) = days_since_1970(year, month, day) else {
        return Some(UNIX_EPOCH);
    };
    UNIX_EPOCH.checked_add(Duration::from_secs(days * 24 * 60 * 60 + time?))
}

/// `08:49:37`, in seconds.
fn clock(word: &str) -> Option<u64> {
    let mut parts = word.split(':').map(|part| part.parse::<u64>().ok());
    let (hour, minute, second) = (parts.next()??, parts.next()??, parts.next()??);
    let is_one = hour < 24 && minute < 60 && second < 60 && parts.next().is_none();
    is_one.then_some((hour * 60 + minute) * 60 + second)
}

/// `None` when it is before.
fn days_since_1970(year: u64, month: u64, day: u64) -> Option<u64> {
    // Years from March, so that a leap day is their last.
    let year = if month <= 2 { year - 1 } else { year };
    let of_the_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + of_the_year;
    days.checked_sub(719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    fn to(address: &str) -> Outgoing {
        Outgoing::new("GET", address, &[], "").unwrap()
    }

    fn set_in(cookies: &Cookies, environment: Option<&str>, from: &str, text: &str) {
        let environment = environment.map(str::to_owned);
        let set = [text.as_bytes()].into_iter();
        cookies.take(&environment, &to(from), set, now());
    }

    fn sent_in(cookies: &Cookies, environment: Option<&str>, address: &str) -> String {
        let environment = environment.map(str::to_owned);
        let header = cookies.header_for(&environment, &to(address), now());
        header.unwrap_or_default()
    }

    /// What goes to `address` of what `from` set as `text`.
    fn after(from: &str, text: &str, address: &str) -> String {
        let cookies = Cookies::default();
        set_in(&cookies, None, from, text);
        sent_in(&cookies, None, address)
    }

    #[test]
    fn one_goes_back_to_its_host_and_to_no_other() {
        for address in ["https://api.test/", "http://API.test:8080/x"] {
            assert_eq!(after("https://api.test/", "a=1", address), "a=1");
        }
        for address in [
            "https://eu.api.test/",
            "https://test/",
            "https://evil-api.test/",
            "https://api.test.evil.example/",
            "https://api.test./",
            "https://other.test/",
        ] {
            assert_eq!(after("https://api.test/", "a=1", address), "", "{address}");
        }
    }

    #[test]
    fn a_domain_is_for_what_is_below_it_if_it_is_of_who_says_it() {
        let from = "https://api.shop.test/";
        for (domain, address) in [
            ("shop.test", "https://shop.test/"),
            (".SHOP.test", "https://a.b.shop.test/"),
            ("api.shop.test", "https://eu.api.shop.test/"),
        ] {
            let text = format!("a=1; Domain={domain}");
            assert_eq!(after(from, &text, address), "a=1", "{domain}, {address}");
        }
        for (from, domain, address) in [
            (from, "shop.test", "https://evilshop.test/"),
            // Of another one, of one below, and of nobody.
            (from, "other.test", "https://other.test/"),
            (from, "eu.api.shop.test", "https://eu.api.shop.test/"),
            (from, "test", "https://other.test/"),
            ("https://a.co.uk/", "co.uk", "https://b.co.uk/"),
            ("https://a.github.io/", "github.io", "https://b.github.io/"),
            ("http://127.0.0.1/", "0.0.1", "http://127.0.0.1/"),
            (from, "shop.test:443", "https://shop.test/"),
        ] {
            let text = format!("a=1; Domain={domain}");
            assert_eq!(after(from, &text, address), "", "{domain}, {address}");
        }
        // Who is one of those has its own, and nobody else.
        let own = "a=1; Domain=github.io";
        assert_eq!(
            after("https://github.io/", own, "https://github.io/"),
            "a=1"
        );
        assert_eq!(after("https://github.io/", own, "https://b.github.io/"), "");
        let here = "a=1; Domain=localhost";
        assert_eq!(after("http://localhost/", here, "http://localhost/"), "a=1");
        let by_number = "a=1; Domain=127.0.0.1";
        assert_eq!(
            after("http://127.0.0.1/", by_number, "http://127.0.0.1:81/"),
            "a=1"
        );
    }

    #[test]
    fn a_path_is_for_what_is_under_it() {
        for (from, says, address, goes) in [
            ("/v1/login", "", "/v1/users", true),
            ("/v1/login", "", "/v1", true),
            ("/v1/login", "", "/v2", false),
            ("/v1/login", "; Path=/", "/v2", true),
            ("/", "; Path=/use", "/users", false),
            ("/", "; Path=/use", "/use/1?a=/", true),
            ("/", "; Path=/use/", "/use/1", true),
            ("/", "; Path=/use/", "/use", false),
            // One that does not start with `/` is none.
            ("/v1/a", "; Path=v2", "/v1/b", true),
        ] {
            let sent = after(
                &format!("http://a.test{from}"),
                &format!("a=1{says}"),
                &format!("http://a.test{address}"),
            );
            assert_eq!(!sent.is_empty(), goes, "{from}{says}, {address}");
        }
    }

    #[test]
    fn a_secure_one_goes_only_where_nobody_reads_it() {
        let set = "a=1; Secure";
        assert_eq!(after("https://a.test/", set, "https://a.test/"), "a=1");
        assert_eq!(after("https://a.test/", set, "http://a.test/"), "");
        // Nor is one taken from where anybody could have written it.
        assert_eq!(after("http://a.test/", set, "https://a.test/"), "");
        for here in [
            "http://localhost:3000/",
            "http://127.0.0.1/",
            "http://[::1]/",
        ] {
            assert_eq!(after(here, set, here), "a=1", "{here}");
        }
        assert_eq!(
            after(
                "http://localhost.evil.test/",
                set,
                "http://localhost.evil.test/"
            ),
            ""
        );

        // Who is on the way in clear neither changes nor hides it.
        let cookies = Cookies::default();
        set_in(&cookies, None, "https://a.test/", "a=1; Secure; Path=/");
        for text in ["a=2; Path=/", "a=2; Domain=a.test", "a=; Max-Age=0; Path=/"] {
            set_in(&cookies, None, "http://a.test/x/y", text);
            assert_eq!(sent_in(&cookies, None, "https://a.test/x/y"), "a=1");
        }
    }

    #[test]
    fn a_name_that_promises_something_keeps_it() {
        for (text, taken) in [
            ("__Secure-a=1; Secure", true),
            ("__Secure-a=1", false),
            ("__secure-a=1", false),
            ("__Host-a=1; Secure; Path=/", true),
            ("__Host-a=1; Secure", false),
            ("__Host-a=1; Path=/", false),
            ("__Host-a=1; Secure; Path=/; Domain=a.test", false),
        ] {
            let sent = after("https://a.test/", text, "https://a.test/");
            assert_eq!(!sent.is_empty(), taken, "{text}");
        }
    }

    #[test]
    fn one_that_is_over_does_not_go() {
        for (text, goes) in [
            ("a=1; Max-Age=60", true),
            ("a=1; Max-Age=0", false),
            ("a=1; Max-Age=-1", false),
            ("a=1; Max-Age=99999999999999999999999", true),
            // What cannot be read says nothing.
            ("a=1; Max-Age=soon", true),
            ("a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT", false),
            ("a=1; Expires=Fri, 15 Jan 2027 08:01:00 GMT", true),
            ("a=1; Expires=Fri, 15 Jan 2027 07:59:00 GMT", false),
            // It has the last word.
            (
                "a=1; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
                true,
            ),
        ] {
            let sent = after("http://a.test/", text, "http://a.test/");
            assert_eq!(!sent.is_empty(), goes, "{text}");
        }
        let cookies = Cookies::default();
        set_in(&cookies, None, "http://a.test/", "a=1; Max-Age=60");
        set_in(&cookies, None, "http://a.test/", "b=2; Max-Age=999999999");
        let later = |seconds| now() + Duration::from_secs(seconds);
        let at = |time| cookies.header_for(&None, &to("http://a.test/"), time);
        assert_eq!(at(later(59)).as_deref(), Some("a=1; b=2"));
        assert_eq!(cookies.shown(&None, later(60)).len(), 1);
        assert_eq!(at(later(60)).as_deref(), Some("b=2"));
        assert_eq!(at(later(400 * DAY)), None);
    }

    #[test]
    fn a_date_is_read_however_it_is_written() {
        let expected = UNIX_EPOCH + Duration::from_secs(784_111_777);
        for text in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
        ] {
            assert_eq!(date(text), Some(expected), "{text}");
        }
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400);
        assert_eq!(date("29 Feb 2000 00:00:00"), Some(leap));
        for text in [
            "",
            "tomorrow",
            "06 Nov 1994",
            "32 Nov 1994 08:49:37",
            "1 Jan 1500 0:0:0",
        ] {
            assert_eq!(date(text), None, "{text}");
        }
        assert_eq!(date("6 Nov 1994 25:00:00"), None);
    }

    #[test]
    fn what_is_not_a_cookie_is_not_taken() {
        let long = format!("a={}", "x".repeat(LONGEST));
        for text in ["", "a", "=1", "; a=1", "a=1\u{7f}", "a=\u{1}", &long] {
            assert_eq!(
                after("http://a.test/", text, "http://a.test/"),
                "",
                "{text}"
            );
        }
        assert_eq!(
            after("http://a.test/", " a = b=c ", "http://a.test/"),
            "a=b=c"
        );
        assert_eq!(
            after("http://a.test/", "a=\"x y\"", "http://a.test/"),
            "a=\"x y\""
        );
    }

    #[test]
    fn no_environment_has_the_ones_of_another() {
        let cookies = Cookies::default();
        let at = "https://a.test/";
        set_in(&cookies, Some("one"), at, "a=1");
        set_in(&cookies, None, at, "a=2");
        assert_eq!(sent_in(&cookies, Some("one"), at), "a=1");
        assert_eq!(sent_in(&cookies, None, at), "a=2");
        assert_eq!(sent_in(&cookies, Some("other"), at), "");
        assert!(cookies.shown(&Some("other".into()), now()).is_empty());
        // Nor by its number.
        let id = cookies.shown(&None, now())[0].id;
        assert_eq!(cookies.value(&Some("one".into()), id), None);
        cookies.delete(&Some("one".into()), id);
        assert_eq!(cookies.value(&None, id).as_deref(), Some("2"));
        cookies.clear(&None);
        assert_eq!(sent_in(&cookies, None, at), "");
        assert_eq!(sent_in(&cookies, Some("one"), at), "a=1");
    }

    #[test]
    fn a_host_that_the_address_does_not_say_has_none() {
        let cookies = Cookies::default();
        let said = |address: &str, host: &str| {
            let host = [("Host".to_owned(), host.to_owned())];
            Outgoing::new("GET", address, &host, "").unwrap()
        };
        let set = || [b"a=1".as_slice()].into_iter();
        cookies.take(&None, &said("http://127.0.0.1/", "a.test"), set(), now());
        assert!(cookies.shown(&None, now()).is_empty());
        set_in(&cookies, None, "http://a.test/", "a=1");
        for asked in [
            said("http://evil.test/", "a.test"),
            said("http://a.test/", "evil.test"),
        ] {
            assert_eq!(cookies.header_for(&None, &asked, now()), None);
        }
    }

    #[test]
    fn they_go_in_order_and_one_takes_the_place_of_itself() {
        let cookies = Cookies::default();
        let at = "http://a.test/v1/x";
        for text in ["a=1; Path=/", "b=2; Path=/v1", "c=3; Path=/", "a=4; Path=/"] {
            set_in(&cookies, None, at, text);
        }
        assert_eq!(sent_in(&cookies, None, at), "b=2; a=4; c=3");
        set_in(&cookies, None, at, "a=; Path=/; Max-Age=0");
        assert_eq!(sent_in(&cookies, None, at), "b=2; c=3");
    }

    #[test]
    fn a_server_cannot_fill_them() {
        let cookies = Cookies::default();
        set_in(&cookies, None, "http://b.test/", "mine=1");
        for at in 0..(MOST_OF_A_DOMAIN + 5) {
            set_in(&cookies, None, "http://a.test/", &format!("a{at}=1"));
        }
        let all = cookies.shown(&None, now());
        assert_eq!(all.len(), MOST_OF_A_DOMAIN + 1);
        assert!(!all.iter().any(|cookie| cookie.name == "a4"));
        assert_eq!(sent_in(&cookies, None, "http://b.test/"), "mine=1");
    }
}
