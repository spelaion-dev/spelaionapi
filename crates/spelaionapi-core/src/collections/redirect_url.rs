//! Where the browser comes back to with the code of an OAuth 2.0 login: this computer and nothing
//! else (RFC 8252, 7.3). Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

/// What every one starts with. `localhost` can be another computer by whoever answers for names,
/// and `0.0.0.0` is every network.
const HERE: &str = "http://127.0.0.1";

/// Where one goes when the file says none.
const USUAL_PATH: &str = "/callback";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RedirectUrl {
    /// `None`: any that is free when it is asked for.
    pub port: Option<u16>,
    /// As it is written: it may be empty, and the server compares it letter by letter.
    path: String,
}

impl Default for RedirectUrl {
    fn default() -> Self {
        Self {
            port: None,
            path: USUAL_PATH.to_owned(),
        }
    }
}

impl RedirectUrl {
    /// `None`: it is not one of this computer, or has something that a browser would write in
    /// another way.
    pub fn read(text: &str) -> Option<Self> {
        let rest = text.strip_prefix(HERE)?;
        let (port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let port = match port.strip_prefix(':') {
            Some(digits) => {
                let is_plain =
                    digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
                Some(digits.parse().ok().filter(|_| is_plain)?)
            }
            None if port.is_empty() => None,
            // `http://127.0.0.1.evil.example`, `http://127.0.0.1@evil.example`.
            None => return None,
        };
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-._~/".contains(c);
        let goes_back = path.split('/').any(|part| matches!(part, "." | ".."));
        (path.chars().all(is_plain) && !goes_back).then(|| Self {
            port,
            path: path.to_owned(),
        })
    }

    /// The path that the browser asks for.
    pub fn asked_path(&self) -> &str {
        if self.path.is_empty() {
            "/"
        } else {
            &self.path
        }
    }

    /// The whole of it, once it is known which port listens.
    pub fn at(&self, port: u16) -> String {
        format!("{HERE}:{port}{}", self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_comes_back_to_this_computer_alone() {
        for (text, port, path, whole) in [
            ("http://127.0.0.1", None, "/", "http://127.0.0.1:9"),
            ("http://127.0.0.1/", None, "/", "http://127.0.0.1:9/"),
            (
                "http://127.0.0.1:8765/a/b_c",
                Some(8765),
                "/a/b_c",
                "http://127.0.0.1:9/a/b_c",
            ),
        ] {
            let read = RedirectUrl::read(text).unwrap();
            assert_eq!((read.port, read.asked_path()), (port, path), "{text}");
            assert_eq!(read.at(9), whole);
        }
        let usual = RedirectUrl::default();
        assert_eq!(usual.at(9), "http://127.0.0.1:9/callback");
        for text in [
            "",
            "https://127.0.0.1/callback",
            "HTTP://127.0.0.1/callback",
            "http://localhost:8765/callback",
            "http://0.0.0.0:8765/",
            "http://127.0.0.2/",
            "http://[::1]:8765/",
            "http://127.0.0.1.evil.example/",
            "http://127.0.0.1@evil.example/",
            "http://127.0.0.1:8765@evil.example/",
            "http://127.0.0.1:8765.evil.example/",
            "http://127.0.0.1:0/",
            "http://127.0.0.1:/",
            "http://127.0.0.1:+80/",
            "http://127.0.0.1:080/",
            "http://127.0.0.1:99999/",
            "http://127.0.0.1\\@evil.example/",
            "http://127.0.0.1/a?b=c",
            "http://127.0.0.1/a#b",
            "http://127.0.0.1/a/../b",
            "http://127.0.0.1/a b",
            "http://127.0.0.1/%61",
            "http://127.0.0.1/{{path}}",
            "http://127.0.0.1:{{port}}/",
            " http://127.0.0.1/",
        ] {
            assert_eq!(RedirectUrl::read(text), None, "{text}");
        }
    }
}
