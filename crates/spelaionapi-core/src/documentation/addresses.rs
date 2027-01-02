//! What a link or a picture of a documentation names. Somebody else wrote it, maybe to be taken
//! for another: what opens or is asked for is what is shown, letter by letter.

use percent_encoding::percent_decode_str;
use url::{ParseError, Url};

use crate::unseen::is_unseen;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// A page or a picture of a server, whole and in ASCII, as it would be asked for.
    Web(String),
    /// Maybe a file of the repository, beside what has the documentation.
    File {
        file: String,
        /// As it is shown.
        shown: String,
    },
    /// Anything else. It is shown, and is good for nothing.
    Other { shown: String },
}

impl Address {
    pub fn of(written: &str) -> Self {
        let other = || Self::Other {
            shown: shown(written),
        };
        match Url::parse(written) {
            Ok(url) if is_web(&url) => Self::Web(url.into()),
            Ok(_) => other(),
            Err(ParseError::RelativeUrlWithoutBase) => match percent_decode_str(written)
                .decode_utf8()
            {
                // `//server/a` is on a server, and a `#part` is of the same text.
                Ok(file) if !file.is_empty() && !file.starts_with(['/', '\\', '#']) => Self::File {
                    file: file.into_owned(),
                    shown: shown(written),
                },
                Ok(_) | Err(_) => other(),
            },
            // Not our enum: each of the others is a wrong address.
            Err(_) => other(),
        }
    }
}

/// `address`, if it is whole and of a server.
pub fn web_address(address: &str) -> Option<String> {
    match Address::of(address) {
        Address::Web(address) => Some(address),
        Address::File { .. } | Address::Other { .. } => None,
    }
}

/// A user in it would look like the server: `https://github.com@other.example`.
fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

fn shown(written: &str) -> String {
    let mut shown = String::with_capacity(written.len());
    for c in written.chars() {
        if is_unseen(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_of_a_server_is_of_the_web_and_it_is_shown_as_it_is_asked_for() {
        for (written, address) in [
            ("https://a.example/b?c=1#d", "https://a.example/b?c=1#d"),
            ("HTTP://A.example", "http://a.example/"),
            // Letters of another alphabet that look the same, and one that turns the rest.
            ("https://\u{430}pple.com/", "https://xn--pple-43d.com/"),
            (
                "https://a.example/\u{202e}gnp.b",
                "https://a.example/%E2%80%AEgnp.b",
            ),
        ] {
            assert_eq!(Address::of(written), Address::Web(address.into()));
            assert_eq!(web_address(address).as_deref(), Some(address));
        }
        for written in [
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "C:/Windows/System32/calc.exe",
            "data:text/html,a",
            "ms-settings:",
            "mailto:a@b.example",
            "https://github.com@a.example/",
            "https://u:p@a.example/",
            "https://",
            "//a.example/b",
            "/etc/passwd",
            "\\\\a.example\\b",
            "%5C%5Ca.example%5Cb",
            "#part",
            "%FF",
            "",
        ] {
            let other = Address::Other {
                shown: written.into(),
            };
            assert_eq!(Address::of(written), other);
            assert_eq!(web_address(written), None);
        }
    }

    #[test]
    fn a_file_is_named_as_in_an_address_and_shows_what_is_not_drawn() {
        let file = |file: &str, shown: &str| Address::File {
            file: file.into(),
            shown: shown.into(),
        };
        let of = Address::of("../pictures/a%20b.png");
        assert_eq!(of, file("../pictures/a b.png", "../pictures/a%20b.png"));
        let of = Address::of("\u{202e}a.png");
        assert_eq!(of, file("\u{202e}a.png", "\\u{202e}a.png"));
    }
}
