//! `{name}` in the path of an address (ADR-002). Its value is one segment of the path, whatever
//! it holds: it never adds another, nor goes up to the one before.

use std::collections::BTreeMap;

use super::reading::split_address;
use super::template::{Unreplaced, is_variable_name, replaced, variable_names};

/// A stretch of a path that has no variables, or none any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PathPiece<'a> {
    Text(&'a str),
    /// `{name}`, without its braces.
    Name(&'a str),
}

/// The pieces of `text`, in order. `None`: it has a brace that is not a name's.
pub(super) fn path_pieces(text: &str) -> Option<Vec<PathPiece<'_>>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        if at > 0 {
            found.push(PathPiece::Text(&rest[..at]));
        }
        let (name, left) = rest[at..].strip_prefix('{')?.split_once('}')?;
        if !is_variable_name(name) {
            return None;
        }
        found.push(PathPiece::Name(name));
        rest = left;
    }
    if !rest.is_empty() {
        found.push(PathPiece::Text(rest));
    }
    Some(found)
}

/// Why the path of an address cannot be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathProblem {
    #[error("the address has a brace that is not part of a value of its path")]
    Braces,
    #[error("`{{{name}}}` has no value")]
    NoValue { name: String },
    #[error("with the value of `{{{name}}}`, a part of the path is `.` or `..`")]
    Dots { name: String },
}

/// `address`, with neither query nor variables, with each `{name}` of its path as `values` says.
/// One that is not an address is given back as it is.
pub(crate) fn fill_path(
    address: &str,
    values: &BTreeMap<String, String>,
) -> Result<String, PathProblem> {
    let Some((authority, path)) = split_address(address) else {
        return Ok(address.to_owned());
    };
    if authority.contains(['{', '}']) {
        return Err(PathProblem::Braces);
    }
    let mut filled = address[..address.len() - path.len()].to_owned();
    // Whoever reads an address takes a `\` for a `/` too.
    for segment in path.split_inclusive(['/', '\\']) {
        let start = filled.len();
        let mut last = None;
        for piece in path_pieces(segment).ok_or(PathProblem::Braces)? {
            match piece {
                PathPiece::Text(text) => filled.push_str(text),
                PathPiece::Name(name) => {
                    let no_value = || PathProblem::NoValue { name: name.into() };
                    let value = values.get(name).filter(|value| !value.is_empty());
                    push_encoded(&mut filled, value.ok_or_else(no_value)?);
                    last = Some(name);
                }
            }
        }
        if let Some(name) = last
            && is_dots(filled[start..].trim_end_matches(['/', '\\']))
        {
            return Err(PathProblem::Dots { name: name.into() });
        }
    }
    Ok(filled)
}

/// What `address`, which has no query, has before its path. Each value there is written as it is
/// (`replace_in_address`), and one that is long enough says the path too.
pub(crate) fn before_path(address: &str) -> &str {
    let path = split_address(address).map_or("", |(_, path)| path);
    &address[..address.len() - path.len()]
}

/// `address`, which has no query, with each of its variables as `worth` says. Before the path a
/// value is what it says: it may be the whole start of an address. In the path it is one segment,
/// as a `{name}` is.
pub(crate) fn replace_in_address(
    address: &str,
    worth: impl Fn(&str) -> Option<String>,
) -> Result<String, NotReplaced> {
    let start = before_path(address);
    let path = &address[start.len()..];
    // Its braces are of no `{name}`.
    let as_it_is = |name: &str| {
        let value = worth(name)?;
        Some(value.replace('{', "%7B").replace('}', "%7D"))
    };
    let mut whole = replaced(start, as_it_is)?;
    // `https://host/` and `/orders`.
    if path.starts_with('/') && start.ends_with("}}") {
        whole.truncate(whole.trim_end_matches('/').len());
    }
    for segment in path.split_inclusive(['/', '\\']) {
        // With nothing there, `/orders/{{id}}` would be every order.
        let one = |name: &str| {
            let value = worth(name).filter(|value| !value.is_empty())?;
            Some(encoded_in_path(&value))
        };
        let written = replaced(segment, one)?;
        if let Some(name) = variable_names(segment).last()
            && is_dots(written.trim_end_matches(['/', '\\']))
        {
            return Err(PathProblem::Dots {
                name: (*name).into(),
            }
            .into());
        }
        whole.push_str(&written);
    }
    Ok(whole)
}

/// Why the variables of an address were not replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotReplaced {
    Left(Unreplaced),
    Path(PathProblem),
}

impl From<Unreplaced> for NotReplaced {
    fn from(left: Unreplaced) -> Self {
        Self::Left(left)
    }
}

impl From<PathProblem> for NotReplaced {
    fn from(problem: PathProblem) -> Self {
        Self::Path(problem)
    }
}

/// `.` and `..`, which say another place and are not sent. Encoding a dot does not help: they
/// are read before they are looked at. Nor does what is taken out of an address, as a tab is.
fn is_dots(segment: &str) -> bool {
    let read = segment.replace(['\t', '\n', '\r'], "");
    let read = read.to_ascii_lowercase().replace("%2e", ".");
    read == "." || read == ".."
}

/// `value` as one segment of a path has it.
pub(crate) fn encoded_in_path(value: &str) -> String {
    let mut encoded = String::new();
    push_encoded(&mut encoded, value);
    encoded
}

/// `value` with everything that means something in an address encoded.
fn push_encoded(to: &mut String, value: &str) {
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            to.push(byte.into());
        } else {
            to.push_str(&format!("%{byte:02X}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(address: &str, values: &[(&str, &str)]) -> Result<String, PathProblem> {
        let own = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        fill_path(address, &values.iter().map(own).collect())
    }

    #[test]
    fn a_value_is_one_segment_whatever_it_holds() {
        for (value, sent) in [
            ("42", "42"),
            ("a b", "a%20b"),
            ("ñ", "%C3%B1"),
            ("../admin", "..%2Fadmin"),
            ("..\\admin", "..%5Cadmin"),
            ("a?b=c#d", "a%3Fb%3Dc%23d"),
            ("50%", "50%25"),
            ("%2e%2e", "%252e%252e"),
            ("{id}", "%7Bid%7D"),
            ("...", "..."),
        ] {
            assert_eq!(
                filled("http://a/users/{id}/x", &[("id", value)]).unwrap(),
                format!("http://a/users/{sent}/x"),
                "{value}"
            );
        }
        assert_eq!(
            filled(
                "https://a:1/{a}-{b}/{a}",
                &[("a", "1"), ("b", "2"), ("c", "")]
            ),
            Ok("https://a:1/1-2/1".into())
        );
    }

    #[test]
    fn a_value_never_goes_up_the_path() {
        for (path, a, b) in [
            ("{a}", "..", ""),
            ("{a}", ".", ""),
            ("{a}/", "..", ""),
            ("x\\{a}\\y", "..", ""),
            ("{a}{b}", ".", "."),
            (".{a}", ".", ""),
            ("%2E{a}", ".", ""),
            ("{a}\t.", ".", ""),
        ] {
            let address = format!("http://a/users/{path}");
            let told = filled(&address, &[("a", a), ("b", b)]);
            assert!(
                matches!(told, Err(PathProblem::Dots { .. })),
                "{path}: {told:?}"
            );
        }
        // Written by the person in the address, it is what they want.
        assert_eq!(
            filled("http://a/x/../{a}", &[("a", "1")]).unwrap(),
            "http://a/x/../1"
        );
    }

    #[test]
    fn a_name_without_a_value_and_any_other_brace_stop_it() {
        let no_value = |name: &str| Err(PathProblem::NoValue { name: name.into() });
        assert_eq!(filled("http://a/{id}", &[]), no_value("id"));
        assert_eq!(filled("http://a/{id}", &[("id", "")]), no_value("id"));
        for address in [
            "http://a/{id",
            "http://a/id}",
            "http://a/{}",
            "http://a/{a b}",
            "http://{id}/x",
            "http://a\\{id}",
        ] {
            assert_eq!(filled(address, &[("id", "1")]), Err(PathProblem::Braces));
        }
        assert_eq!(filled("localhost/{id}", &[]).unwrap(), "localhost/{id}");
    }
}
