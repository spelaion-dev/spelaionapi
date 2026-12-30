//! `{{name}}`, a variable of the active environment, in the values of requests and folders
//! (ADR-002). Here it is only found; what it is worth is the environment's. And `{{$name}}`, a
//! value that is made up when it is sent (ADR-008): which ones there are, `made_up` says.

/// A stretch of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    /// `{{name}}`, without its braces.
    Variable(&'a str),
    /// `{{$name}}`, without its braces and with its `$`. There may be none that is called so.
    MadeUp(&'a str),
    /// A `{{` that starts no variable. It is never sent as text: a mistyped variable would be.
    /// It holds the `{{` alone, and what follows is read as usual.
    Mistyped,
}

/// The pieces of `value`, in order.
pub(crate) fn pieces(value: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            found.push(Piece::Text(&rest[..start]));
        }
        let after = &rest[start + 2..];
        // Not until any `}}`: each `{{` of a long text would look at all of it.
        let name = &after[..after.find(['{', '}']).unwrap_or(after.len())];
        match after[name.len()..].strip_prefix("}}") {
            Some(left) if is_variable_name(name) => {
                found.push(Piece::Variable(name));
                rest = left;
            }
            Some(left) if is_made_up(name) => {
                found.push(Piece::MadeUp(name));
                rest = left;
            }
            _ => {
                found.push(Piece::Mistyped);
                rest = after;
            }
        }
    }
    if !rest.is_empty() {
        found.push(Piece::Text(rest));
    }
    found
}

pub(super) fn has_variable(value: &str) -> bool {
    pieces(value)
        .iter()
        .any(|piece| matches!(piece, Piece::Variable(_)))
}

/// Whether `value` has a `{{` that starts no variable.
pub(crate) fn has_mistyped(value: &str) -> bool {
    pieces(value).contains(&Piece::Mistyped)
}

/// Whether `value` has a `{{$name}}`.
pub(crate) fn has_made_up(value: &str) -> bool {
    let is_one = |piece: &Piece<'_>| matches!(piece, Piece::MadeUp(_));
    pieces(value).iter().any(is_one)
}

/// How many variables `value` has, with the ones that are made up, and the rest of it.
pub(crate) fn variables_in(value: &str) -> (usize, String) {
    let mut variables = 0;
    let mut rest = String::new();
    for piece in pieces(value) {
        match piece {
            Piece::Text(text) => rest.push_str(text),
            Piece::Variable(_) | Piece::MadeUp(_) => variables += 1,
            Piece::Mistyped => rest.push_str("{{"),
        }
    }
    (variables, rest)
}

/// `value` with all but its variables, and what is made up, as `write` leaves it: what each one is
/// worth is written when it is known.
pub(crate) fn around_variables(value: &str, mut write: impl FnMut(&str) -> String) -> String {
    let one = |piece: Piece<'_>| match piece {
        Piece::Text(text) => write(text),
        Piece::Variable(name) | Piece::MadeUp(name) => format!("{{{{{name}}}}}"),
        Piece::Mistyped => write("{{"),
    };
    pieces(value).into_iter().map(one).collect()
}

/// Why a value is not sent: it is never sent with a `{{` that was not replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unreplaced {
    /// It is worth nothing.
    Variable(String),
    /// With its `$`. What can be made up is before this: it cannot be, or not there.
    MadeUp(String),
    /// A `{{` that starts no variable.
    Mistyped,
}

/// `value` with what `worth` gives for each of its variables. Once: what a variable is worth is
/// never read again.
pub(crate) fn replaced(
    value: &str,
    worth: impl Fn(&str) -> Option<String>,
) -> Result<String, Unreplaced> {
    let mut whole = String::with_capacity(value.len());
    for piece in pieces(value) {
        match piece {
            Piece::Text(text) => whole.push_str(text),
            Piece::Variable(name) => {
                let worth = worth(name).ok_or_else(|| Unreplaced::Variable(name.to_owned()))?;
                whole.push_str(&worth);
            }
            Piece::MadeUp(name) => return Err(Unreplaced::MadeUp(name.to_owned())),
            Piece::Mistyped => return Err(Unreplaced::Mistyped),
        }
    }
    Ok(whole)
}

/// The names of the variables of `value`, in order.
pub(crate) fn variable_names(value: &str) -> Vec<&str> {
    let name = |piece| match piece {
        Piece::Variable(name) => Some(name),
        Piece::Text(_) | Piece::MadeUp(_) | Piece::Mistyped => None,
    };
    pieces(value).into_iter().filter_map(name).collect()
}

/// Letters, digits, `_`, `-` and `.`.
pub(crate) fn is_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// A `$`, and then what a name has or `:` and `+`: `$isoTimestamp:+2d`, `$guid.order`.
fn is_made_up(name: &str) -> bool {
    let is_of_it = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '+');
    let name = name.strip_prefix('$');
    name.is_some_and(|name| !name.is_empty() && name.chars().all(is_of_it))
}

/// `value` with each `{{$name}}` as `make` gives it. One that it does not give stays as it is, as
/// all the rest does.
pub(crate) fn with_made_up(value: &str, mut make: impl FnMut(&str) -> Option<String>) -> String {
    let mut whole = String::with_capacity(value.len());
    for piece in pieces(value) {
        match piece {
            Piece::Text(text) => whole.push_str(text),
            Piece::Variable(name) => whole.push_str(&format!("{{{{{name}}}}}")),
            Piece::MadeUp(name) => {
                let made = make(name).unwrap_or_else(|| format!("{{{{{name}}}}}"));
                whole.push_str(&made);
            }
            Piece::Mistyped => whole.push_str("{{"),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::Piece::{MadeUp, Mistyped, Text, Variable};
    use super::*;

    #[test]
    fn a_value_is_text_and_variables() {
        for (value, expected) in [
            ("", vec![]),
            ("plain $ {x} }}", vec![Text("plain $ {x} }}")]),
            ("{{a}}", vec![Variable("a")]),
            (
                "https://{{host.eu-1}}/v{{n}}",
                vec![
                    Text("https://"),
                    Variable("host.eu-1"),
                    Text("/v"),
                    Variable("n"),
                ],
            ),
            ("{{a}}{{b}}", vec![Variable("a"), Variable("b")]),
            ("{{$guid.order}}", vec![MadeUp("$guid.order")]),
            ("{{$date:+2d}}", vec![MadeUp("$date:+2d")]),
        ] {
            assert_eq!(pieces(value), expected, "{value}");
        }
    }

    #[test]
    fn what_is_not_a_variable_is_said_to_be_mistyped() {
        for (value, expected) in [
            ("{{", vec![Mistyped]),
            ("{{a", vec![Mistyped, Text("a")]),
            ("{{}}", vec![Mistyped, Text("}}")]),
            ("{{ a }}", vec![Mistyped, Text(" a }}")]),
            ("{{ñ}}", vec![Mistyped, Text("ñ}}")]),
            ("{{$}}", vec![Mistyped, Text("$}}")]),
            ("{{$a b}}", vec![Mistyped, Text("$a b}}")]),
            ("{{a$b}}", vec![Mistyped, Text("a$b}}")]),
            ("{{a:b}}", vec![Mistyped, Text("a:b}}")]),
            // The first `{{` starts nothing, and the second one does.
            ("{{a b {{c}}", vec![Mistyped, Text("a b "), Variable("c")]),
            // A JSON body: three braces are one more than a variable's.
            ("{{{a}}}", vec![Mistyped, Text("{a}}}")]),
        ] {
            assert_eq!(pieces(value), expected, "{value}");
        }
    }
}
