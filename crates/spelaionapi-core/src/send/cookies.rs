//! The cookies that servers set, and which of them go with a request (RFC 6265, and what browsers
//! do since). Each environment has its own, and none goes to another. They are only in memory, unless
//! the person chose to keep the ones of an environment (ADR-018), which `kept_cookies.rs` encrypts.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use spelaion_files::keychain::Keychain;
use url::Host;

use super::kept_cookies::{Files, Kept, KeptProblem, UNUSED};
use super::outgoing::Outgoing;

/// The longest name and value together: what browsers take.
const LONGEST: usize = 4096;
/// In bytes, of its path. A browser does not look at a longer one that a server says.
const LONGEST_PATH: usize = 1024;
/// Of one domain, and of an environment. The oldest go first.
const MOST_OF_A_DOMAIN: usize = 100;
const MOST: usize = 1000;
/// No cookie lasts longer, whatever its server says.
const LONGEST_LIFE: Duration = Duration::from_secs(400 * 24 * 60 * 60);
/// That one was used is noted once in this time, for its file not to be written with each send.
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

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
    /// `None`: until the app ends, or until nobody uses it where they are kept.
    expires: Option<SystemTime>,
    /// When it was set or sent, or up to a day before.
    used: SystemTime,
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

/// A cookie as the person writes it. It has no `Debug`: its value may be a session.
#[derive(Clone, PartialEq, Eq)]
pub struct CookieWritten {
    pub name: String,
    pub value: String,
    /// The host that it goes to. Empty in a pasted `Set-Cookie` that names none.
    pub domain: String,
    pub and_below: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// `None`: until the app ends.
    pub expires: Option<SystemTime>,
}

/// Why a cookie that the person writes is not kept. None says its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CookieProblem {
    #[error("what was pasted is not a `Set-Cookie`")]
    NotSetCookie,
    #[error("the name of a cookie is not empty, and has no `=`, `;` or line break")]
    NotName,
    #[error("the value of a cookie has no `;` or line break")]
    NotValue,
    #[error("the name and the value of a cookie have {LONGEST} bytes at most")]
    TooLong,
    #[error("a cookie goes to a host, as `api.example.com`")]
    NotDomain,
    #[error("what is below that host is of others")]
    OfOthers,
    #[error(
        "the path of a cookie starts with `/`, has no `;` or line break, and has {LONGEST_PATH} bytes at most"
    )]
    NotPath,
    #[error("a name that starts with `__Secure-` is of a cookie that goes only by HTTPS")]
    SecurePrefix,
    #[error(
        "a name that starts with `__Host-` is of a cookie of one host, for all of its paths, that goes only by HTTPS"
    )]
    HostPrefix,
    #[error("it would be over already")]
    Over,
    #[error("there is one with that name, host and path")]
    Repeated,
    #[error("it is not there any more")]
    Gone,
}

#[derive(Default)]
struct Jars {
    last: u32,
    by_environment: HashMap<Option<String>, Vec<Cookie>>,
    /// The environments whose file was looked for, and of those the ones that keep theirs.
    looked: HashSet<String>,
    kept: HashSet<String>,
}

/// A cookie in its file.
#[derive(Serialize, Deserialize)]
struct Written {
    name: String,
    value: String,
    domain: String,
    host_only: bool,
    path: String,
    secure: bool,
    http_only: bool,
    /// In seconds since 1970, as `used`.
    expires: Option<u64>,
    used: u64,
}

/// The cookies of every environment, by its key.
#[derive(Default)]
pub(super) struct Cookies {
    jars: Mutex<Jars>,
    /// `None`: none is ever kept, nor read from where the app keeps them.
    files: Option<Files>,
}

impl Cookies {
    fn jars(&self) -> MutexGuard<'_, Jars> {
        self.jars.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same, that keeps in `folder` the ones of the environments that the person chooses. No
    /// clock is right that says a time before `built`.
    pub fn kept_in(folder: PathBuf, keychain: Arc<dyn Keychain>, built: SystemTime) -> Self {
        Self {
            jars: Mutex::default(),
            files: Some(Files::new(folder, keychain, built)),
        }
    }

    /// Whether [`Cookies::open`] has something to do.
    pub fn is_to_be_opened(&self, environment: &Option<String>) -> bool {
        let is_new = |own: &String| !self.jars().looked.contains(own);
        self.files.is_some() && environment.as_ref().is_some_and(is_new)
    }

    /// Reads the ones that were kept of an environment, the first time that it is asked. It can wait
    /// for the keychain: not on an async runtime's thread, as all that has to do with the file.
    pub fn open(&self, environment: &Option<String>, now: SystemTime) {
        let (Some(files), Some(own)) = (&self.files, environment) else {
            return;
        };
        let mut is_from_later = false;
        files.open(own, |is_kept, text| {
            let kept = text.and_then(|text| serde_json::from_slice::<Vec<Written>>(&text).ok());
            let kept = kept.unwrap_or_default();
            let today = seconds_since_1970(now);
            is_from_later = kept.iter().any(|one| one.used > today);
            let kept = kept.into_iter();
            let mut jars = self.jars();
            for mut cookie in kept.filter_map(|one| Cookie::kept(one, now)) {
                jars.last = jars.last.wrapping_add(1);
                cookie.id = jars.last;
                let jar = jars.by_environment.entry(environment.clone()).or_default();
                if !jar.iter().any(|own| own.is_same(&cookie)) {
                    add(jar, cookie);
                }
            }
            jars.looked.insert(own.clone());
            if is_kept {
                jars.kept.insert(own.clone());
            }
        });
        // Its days count from now, which has to be written: each time that the app opens would be
        // the first one. Not with a clock that is behind: once it is right they would be over.
        if is_from_later && !files.is_behind(now) {
            self.save(environment, now);
        }
    }

    fn is_kept(&self, environment: &Option<String>) -> bool {
        let jars = self.jars();
        environment
            .as_ref()
            .is_some_and(|own| jars.kept.contains(own))
    }

    /// Writes the file of an environment, if its cookies are kept.
    pub fn save(&self, environment: &Option<String>, now: SystemTime) {
        if let (Some(files), Some(own)) = (&self.files, environment) {
            files.save(own, || self.text_of(environment, now));
        }
    }

    /// `None`: there is nothing to keep.
    fn text_of(&self, environment: &Option<String>, now: SystemTime) -> Option<Vec<u8>> {
        let jars = self.jars();
        let jar = jars.by_environment.get(environment)?;
        let kept: Vec<Written> = (jar.iter())
            .filter(|cookie| !cookie.is_over(now) && !cookie.is_unused(now))
            .map(Cookie::written)
            .collect();
        (!kept.is_empty())
            .then(|| serde_json::to_vec(&kept).ok())
            .flatten()
    }

    /// Whether they are kept, and what is wrong with it.
    pub fn kept(&self, environment: &Option<String>) -> Kept {
        match (&self.files, environment) {
            (Some(files), Some(own)) => files.kept(own),
            (None, _) | (_, None) => Kept::default(),
        }
    }

    /// Keeps from now on the ones of `environment`, with the ones that there are.
    pub fn keep(&self, environment: String, now: SystemTime) -> Result<(), KeptProblem> {
        let Some(files) = &self.files else {
            return Err(KeptProblem::NoPlace);
        };
        let own = Some(environment.clone());
        self.open(&own, now);
        files.turn_on(&environment, || self.text_of(&own, now))?;
        self.jars().kept.insert(environment);
        Ok(())
    }

    /// Deletes what was kept of `environment`. The ones that there are go on until the app closes.
    pub fn keep_no_more(&self, environment: &str) -> Result<(), KeptProblem> {
        let Some(files) = &self.files else {
            return Ok(());
        };
        files.turn_off(environment)?;
        let mut jars = self.jars();
        jars.looked.insert(environment.to_owned());
        jars.kept.remove(environment);
        Ok(())
    }

    /// Leaves the files to the next program. Nothing is kept from here on: the ones that there are
    /// go on in memory. It waits for what is being written, for `most` at most. Whether it did.
    pub fn let_go(&self, most: Duration) -> bool {
        self.files.as_ref().is_none_or(|files| files.let_go(most))
    }

    pub fn forget_old(&self, now: SystemTime) {
        if let Some(files) = &self.files {
            files.forget_old(now);
        }
    }

    /// Notes that the ones of `asked` are used. Whether its file has to be written.
    pub fn use_for(&self, environment: &Option<String>, asked: &Outgoing, now: SystemTime) -> bool {
        let is_kept = self.is_kept(environment);
        let mut jars = self.jars();
        let jar = jars.by_environment.get_mut(environment);
        let (Some(at), Some(jar)) = (Place::of(asked), jar) else {
            return false;
        };
        let mut is_noted = false;
        for cookie in jar.iter_mut().filter(|cookie| cookie.is_for(&at)) {
            if now
                .duration_since(cookie.used)
                .map_or(true, |since| since >= A_DAY)
            {
                cookie.used = now;
                is_noted = true;
            }
        }
        is_kept && is_noted
    }

    /// Keeps what the answer to `asked` sets. Whether its file has to be written.
    pub fn take<'a>(
        &self,
        environment: &Option<String>,
        asked: &Outgoing,
        set: impl Iterator<Item = &'a [u8]>,
        now: SystemTime,
    ) -> bool {
        let Some(at) = Place::of(asked) else {
            return false;
        };
        let is_kept = self.is_kept(environment);
        let mut is_changed = false;
        let mut jars = self.jars();
        for text in set {
            let Some(mut cookie) = read(text, &at, now) else {
                continue;
            };
            jars.last = jars.last.wrapping_add(1);
            cookie.id = jars.last;
            let jar = jars.by_environment.entry(environment.clone()).or_default();
            put(jar, cookie, &at, now);
            is_changed = true;
        }
        is_kept && is_changed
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

    /// Keeps what the person wrote: a new one, or in the place of `id`. One is never written over
    /// another by its name alone.
    pub fn write(
        &self,
        environment: &Option<String>,
        id: Option<u32>,
        written: CookieWritten,
        now: SystemTime,
    ) -> Result<(), CookieProblem> {
        let mut cookie = written.checked(now)?;
        let mut jars = self.jars();
        jars.last = jars.last.wrapping_add(1);
        // Also when it is changed: whoever has the old number does not get the new value.
        cookie.id = jars.last;
        let jar = jars.by_environment.entry(environment.clone()).or_default();
        jar.retain(|own| !own.is_over(now));
        let is_another = |own: &Cookie| Some(own.id) != id && own.is_same(&cookie);
        if jar.iter().any(is_another) {
            return Err(CookieProblem::Repeated);
        }
        match id {
            None => add(jar, cookie),
            Some(id) => {
                let own = jar.iter_mut().find(|own| own.id == id);
                *own.ok_or(CookieProblem::Gone)? = cookie;
            }
        }
        Ok(())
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

impl CookieWritten {
    /// What a pasted `Set-Cookie` says, with its name or without it, to be looked at before it is
    /// kept. Only an answer says which host it is of when it names none.
    pub fn pasted(text: &str, now: SystemTime) -> Result<Self, CookieProblem> {
        let text = text.trim();
        let said = match text.split_once(':') {
            Some((name, rest)) if name.trim_end().eq_ignore_ascii_case("set-cookie") => rest,
            _ => text,
        };
        let said = Said::read(said, now).ok_or(CookieProblem::NotSetCookie)?;
        let domain = said.domain.strip_prefix('.').unwrap_or(&said.domain);
        let is_name = matches!(Host::parse(domain), Ok(Host::Domain(_)));
        Ok(Self {
            name: said.name,
            value: said.value,
            and_below: is_name,
            domain: domain.to_owned(),
            path: said.path.unwrap_or_else(|| "/".to_owned()),
            secure: said.secure,
            http_only: said.http_only,
            expires: said.expires,
        })
    }

    /// The same as is asked of a server, but for where it comes from: the person says it.
    fn checked(self, now: SystemTime) -> Result<Cookie, CookieProblem> {
        let has =
            |text: &str, some: &[char]| text.contains(some) || text.contains(char::is_control);
        let name = self.name.trim().to_owned();
        let value = self.value.trim().to_owned();
        let path = self.path.trim().to_owned();
        if name.is_empty() || has(&name, &['=', ';']) {
            return Err(CookieProblem::NotName);
        }
        if has(&value, &[';']) {
            return Err(CookieProblem::NotValue);
        }
        if name.len() + value.len() > LONGEST {
            return Err(CookieProblem::TooLong);
        }
        let domain = Host::parse(self.domain.trim()).map_err(|_| CookieProblem::NotDomain)?;
        // An address may have others, as the braces of a variable, and here none is replaced.
        let is_of_a_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        if matches!(&domain, Host::Domain(name) if !name.chars().all(is_of_a_name)) {
            return Err(CookieProblem::NotDomain);
        }
        if self.and_below && !has_own_below(&domain) {
            return Err(CookieProblem::OfOthers);
        }
        if !path.starts_with('/') || has(&path, &[';']) || path.len() > LONGEST_PATH {
            return Err(CookieProblem::NotPath);
        }
        let host_only = !self.and_below;
        if let Some(problem) = broken_promise(&name, self.secure, host_only && path == "/") {
            return Err(problem);
        }
        let furthest = now.checked_add(LONGEST_LIFE);
        let cookie = Cookie {
            id: 0,
            name,
            value,
            domain,
            host_only,
            path,
            secure: self.secure,
            http_only: self.http_only,
            expires: self
                .expires
                .map(|end| furthest.map_or(end, |most| end.min(most))),
            used: now,
        };
        if cookie.is_over(now) {
            return Err(CookieProblem::Over);
        }
        Ok(cookie)
    }
}

/// Whether what is below `domain` is of who has it: `co.uk` is of nobody, and an address has
/// nothing below.
fn has_own_below(domain: &Host<String>) -> bool {
    match domain {
        Host::Domain(name) => psl::domain_str(name).is_some(),
        Host::Ipv4(_) | Host::Ipv6(_) => false,
    }
}

/// What a name promises and its cookie does not keep.
fn broken_promise(name: &str, secure: bool, is_of_the_host: bool) -> Option<CookieProblem> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("__secure-") && !secure {
        Some(CookieProblem::SecurePrefix)
    } else if lower.starts_with("__host-") && !(secure && is_of_the_host) {
        Some(CookieProblem::HostPrefix)
    } else {
        None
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

    /// For so long that it is not kept.
    fn is_unused(&self, now: SystemTime) -> bool {
        let since = now.duration_since(self.used);
        since.is_ok_and(|since| since >= UNUSED)
    }

    fn written(&self) -> Written {
        Written {
            name: self.name.clone(),
            value: self.value.clone(),
            domain: self.domain.to_string(),
            host_only: self.host_only,
            path: self.path.clone(),
            secure: self.secure,
            http_only: self.http_only,
            expires: self.expires.map(seconds_since_1970),
            used: seconds_since_1970(self.used),
        }
    }

    /// One of a file, if it is still to be used.
    fn kept(written: Written, now: SystemTime) -> Option<Self> {
        let at = |seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds));
        let expires = match written.expires {
            Some(end) => Some(at(end)?),
            None => None,
        };
        let cookie = Self {
            id: 0,
            name: written.name,
            value: written.value,
            domain: Host::parse(&written.domain).ok()?,
            host_only: written.host_only,
            path: written.path,
            secure: written.secure,
            http_only: written.http_only,
            expires,
            // With a clock that was wrong it would never be over.
            used: at(written.used)?.min(now),
        };
        (!cookie.is_over(now) && !cookie.is_unused(now)).then_some(cookie)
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

fn seconds_since_1970(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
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
        None => add(jar, cookie),
    }
}

/// One that is not there. When there are too many, the oldest goes.
fn add(jar: &mut Vec<Cookie>, cookie: Cookie) {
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

/// What the text of a `Set-Cookie` says, whoever it is of.
struct Said {
    name: String,
    value: String,
    /// Empty when it names none.
    domain: String,
    names_domain: bool,
    /// `None` when it names none, or one that is not a path.
    path: Option<String>,
    secure: bool,
    http_only: bool,
    expires: Option<SystemTime>,
}

impl Said {
    /// `None`: it is not one.
    fn read(text: &str, now: SystemTime) -> Option<Self> {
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
        let mut said = Self {
            name,
            value,
            domain: String::new(),
            names_domain: text.to_ascii_lowercase().contains("domain="),
            path: None,
            secure: false,
            http_only: false,
            expires: None,
        };
        let mut max_age = None;
        // Of one that is said twice, the last.
        for part in parts {
            let (what, says) = part.split_once('=').unwrap_or((part, ""));
            let says = trimmed(says);
            match &*trimmed(what).to_ascii_lowercase() {
                "domain" => said.domain = says,
                "path" => {
                    let is_one =
                        |path: &String| path.starts_with('/') && path.len() <= LONGEST_PATH;
                    said.path = Some(says).filter(is_one);
                }
                "max-age" => max_age = seconds(&says).or(max_age),
                "expires" => said.expires = date(&says).or(said.expires),
                "secure" => said.secure = true,
                "httponly" => said.http_only = true,
                _ => {}
            }
        }
        let furthest = now.checked_add(LONGEST_LIFE);
        let end = match max_age {
            Some(0) => Some(UNIX_EPOCH),
            Some(seconds) => now.checked_add(Duration::from_secs(seconds)).or(furthest),
            None => said.expires,
        };
        said.expires = end.map(|end| furthest.map_or(end, |most| end.min(most)));
        Some(said)
    }
}

/// What a `Set-Cookie` of an answer from `at` says. `None`: it cannot be set from there, or it is
/// not one.
fn read(text: &[u8], at: &Place, now: SystemTime) -> Option<Cookie> {
    let said = Said::read(std::str::from_utf8(text).ok()?, now)?;
    let domain = said.domain.strip_prefix('.').unwrap_or(&said.domain);
    let (domain, host_only) = if domain.is_empty() {
        (at.host.clone(), true)
    } else {
        let domain = Host::parse(domain).ok()?;
        if !is_in(&at.host, &domain) {
            return None;
        }
        let is_for_below = has_own_below(&domain);
        // One for all of `co.uk` would go to strangers.
        if !is_for_below && domain != at.host {
            return None;
        }
        (domain, !is_for_below)
    };
    if said.secure && !at.private {
        return None;
    }
    // A name that promises something is not taken without it.
    let is_of_the_host = host_only && said.path.as_deref() == Some("/") && !said.names_domain;
    if broken_promise(&said.name, said.secure, is_of_the_host).is_some() {
        return None;
    }
    // The one of the address can be longer too.
    let path = said.path.unwrap_or_else(|| at.folder());
    if path.len() > LONGEST_PATH {
        return None;
    }
    Some(Cookie {
        id: 0,
        name: said.name,
        value: said.value,
        domain,
        host_only,
        path,
        secure: said.secure,
        http_only: said.http_only,
        expires: said.expires,
        used: now,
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
#[path = "kept_cookies_tests.rs"]
mod kept_tests;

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

    fn written(text: &str) -> CookieWritten {
        CookieWritten::pasted(text, now()).unwrap()
    }

    fn of(domain: &str) -> CookieWritten {
        CookieWritten {
            domain: domain.into(),
            ..written("a=1")
        }
    }

    #[test]
    fn what_is_pasted_is_read_as_a_server_says_it() {
        let read = written(
            " Set-Cookie: sid=a=b; Domain=.Shop.test; Path=/v1; Secure; HttpOnly; Max-Age=60 ",
        );
        assert!(
            read == CookieWritten {
                name: "sid".into(),
                value: "a=b".into(),
                domain: "Shop.test".into(),
                and_below: true,
                path: "/v1".into(),
                secure: true,
                http_only: true,
                expires: Some(now() + Duration::from_secs(60)),
            }
        );
        // It names no host: the person has to say it.
        let bare = written("a=1");
        assert!(bare.domain.is_empty() && !bare.and_below && bare.path == "/");
        let kept = Cookies::default().write(&None, None, bare, now());
        assert_eq!(kept, Err(CookieProblem::NotDomain));
        assert!(!written("a=1; Domain=127.0.0.1").and_below);
        // A name with a colon is no header.
        assert!(written("a:b=1").name == "a:b");
        for text in ["", "a", "=1", "Cookie", "Set-Cookie:", "a=1\nb=2"] {
            let read = CookieWritten::pasted(text, now());
            assert_eq!(read.err(), Some(CookieProblem::NotSetCookie), "{text}");
        }
    }

    #[test]
    fn one_that_is_written_goes_where_it_says_and_nowhere_else() {
        let cookies = Cookies::default();
        let one = Some("one".to_owned());
        cookies.write(&one, None, of("API.test"), now()).unwrap();
        assert_eq!(sent_in(&cookies, Some("one"), "http://api.test/x"), "a=1");
        for address in ["http://eu.api.test/", "http://test/", "http://other.test/"] {
            assert_eq!(sent_in(&cookies, Some("one"), address), "", "{address}");
        }
        assert_eq!(sent_in(&cookies, None, "http://api.test/"), "");

        let secure = CookieWritten {
            secure: true,
            and_below: true,
            ..of("shop.test")
        };
        cookies.write(&None, None, secure, now()).unwrap();
        assert_eq!(sent_in(&cookies, None, "https://eu.shop.test/"), "a=1");
        assert_eq!(sent_in(&cookies, None, "http://eu.shop.test/"), "");
    }

    #[test]
    fn what_cannot_be_a_cookie_is_not_kept() {
        let past = now() - Duration::from_secs(1);
        let with = |change: &dyn Fn(&mut CookieWritten)| {
            let mut cookie = of("a.test");
            change(&mut cookie);
            cookie
        };
        let cookies = Cookies::default();
        for (cookie, problem) in [
            (with(&|c| c.name = " ".into()), CookieProblem::NotName),
            (with(&|c| c.name = "a=b".into()), CookieProblem::NotName),
            (with(&|c| c.name = "a;b".into()), CookieProblem::NotName),
            // Neither another cookie nor another header goes inside one.
            (
                with(&|c| c.value = "1; b=2".into()),
                CookieProblem::NotValue,
            ),
            (
                with(&|c| c.value = "1\r\nX: 2".into()),
                CookieProblem::NotValue,
            ),
            (
                with(&|c| c.value = "x".repeat(LONGEST)),
                CookieProblem::TooLong,
            ),
            (of(""), CookieProblem::NotDomain),
            (of("a.test:80"), CookieProblem::NotDomain),
            (of("https://a.test"), CookieProblem::NotDomain),
            (of("{{host}}"), CookieProblem::NotDomain),
            (
                with(&|c| (c.domain, c.and_below) = ("co.uk".into(), true)),
                CookieProblem::OfOthers,
            ),
            (
                with(&|c| (c.domain, c.and_below) = ("127.0.0.1".into(), true)),
                CookieProblem::OfOthers,
            ),
            (with(&|c| c.path = "x".into()), CookieProblem::NotPath),
            (with(&|c| c.path = "/;x".into()), CookieProblem::NotPath),
            (
                with(&|c| c.path = "/".repeat(LONGEST_PATH + 1)),
                CookieProblem::NotPath,
            ),
            (
                with(&|c| c.name = "__Secure-a".into()),
                CookieProblem::SecurePrefix,
            ),
            (
                with(&|c| c.name = "__host-a".into()),
                CookieProblem::HostPrefix,
            ),
            (
                with(&|c| (c.name, c.secure, c.and_below) = ("__Host-a".into(), true, true)),
                CookieProblem::HostPrefix,
            ),
            (with(&|c| c.expires = Some(past)), CookieProblem::Over),
        ] {
            let name = cookie.name.clone();
            let kept = cookies.write(&None, None, cookie, now());
            assert_eq!(kept, Err(problem), "{name}");
        }
        assert!(cookies.shown(&None, now()).is_empty());
        // None lasts longer than one of a server.
        let long = with(&|c| c.expires = Some(now() + 2 * LONGEST_LIFE));
        cookies.write(&None, None, long, now()).unwrap();
        let end = cookies.shown(&None, now())[0].expires;
        assert_eq!(end, Some(now() + LONGEST_LIFE));
    }

    #[test]
    fn one_is_changed_in_its_place_and_over_no_other() {
        let cookies = Cookies::default();
        let at = "http://a.test/";
        for text in ["a=1", "b=2"] {
            set_in(&cookies, None, at, text);
        }
        let id_of = |name: &str| {
            let all = cookies.shown(&None, now());
            all.iter().find(|one| one.name == name).unwrap().id
        };
        let named = |name: &str, value: &str| CookieWritten {
            name: name.into(),
            value: value.into(),
            ..of("a.test")
        };
        let id = id_of("a");
        let changed = named("a", "3");
        cookies
            .write(&None, Some(id), changed.clone(), now())
            .unwrap();
        assert_eq!(sent_in(&cookies, None, at), "a=3; b=2");
        assert_eq!(cookies.value(&None, id), None);

        let to_write = |id, cookie| cookies.write(&None, id, cookie, now());
        assert_eq!(
            to_write(None, named("b", "4")),
            Err(CookieProblem::Repeated)
        );
        assert_eq!(
            to_write(Some(id_of("a")), named("b", "4")),
            Err(CookieProblem::Repeated)
        );
        // Its number changed, or it is of another environment.
        assert_eq!(
            to_write(Some(id), changed.clone()),
            Err(CookieProblem::Repeated)
        );
        assert_eq!(
            to_write(Some(id), named("c", "4")),
            Err(CookieProblem::Gone)
        );
        let other = Some("other".to_owned());
        let elsewhere = cookies.write(&other, Some(id_of("a")), changed, now());
        assert_eq!(elsewhere, Err(CookieProblem::Gone));
        assert_eq!(sent_in(&cookies, None, at), "a=3; b=2");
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
