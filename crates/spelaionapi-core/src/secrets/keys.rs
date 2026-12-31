//! What may be a key in the path of an address: `https://a.test/bot123:x/getMe`, or the hook of a
//! chat. An agent is not told it, nor who reviews a variable that is called as a secret. It errs on
//! the side of hiding: to send a request its id is enough. What is surely an identifier is told, so
//! that one answer can be matched with another.

use percent_encoding::percent_decode_str;

use crate::collections::around_variables;
use crate::known_secrets::HIDDEN;

/// `address` without what may be a key in its path.
pub(crate) fn without_keys(address: &str) -> String {
    with_no_key(address, HIDDEN)
}

/// The same, with `instead` in the place of each one.
pub(crate) fn with_no_key(address: &str, instead: &str) -> String {
    in_path(address, |text, place| {
        let is_key = is_a_key(&percent_decode_str(text).decode_utf8_lossy(), place);
        if is_key { instead } else { text }.to_owned()
    })
}

/// `without_keys` of what a header says, which can have no server: `x/y` is a path there.
pub(crate) fn without_keys_in_header(value: &str) -> String {
    if start_of_server(value) > 0 {
        without_keys(value)
    } else {
        without_keys(&format!("/{value}"))[1..].to_owned()
    }
}

/// `keys_in` of what a header says.
pub(crate) fn keys_in_header(value: &str) -> Vec<String> {
    if start_of_server(value) > 0 {
        keys_in(value)
    } else {
        keys_in(&format!("/{value}"))
    }
}

/// What `without_keys` hides of `address`, to look for it in what comes back. Also what a key is
/// made of: a server can say `bot123:x` or only `x`, and `x.json` or only `x`.
pub(crate) fn keys_in(address: &str) -> Vec<String> {
    let mut keys = Vec::new();
    in_path(address, |text, place| {
        let says = percent_decode_str(text).decode_utf8_lossy();
        if is_a_key(&says, place) {
            keys.push(text.to_owned());
            keys.push(says.clone().into_owned());
            keys.extend(says.rsplit_once('.').map(|(stem, _)| stem.to_owned()));
            let parts = says.split([':', '=', ';', ',', '.']);
            keys.extend(parts.filter(|one| is_a_key(one, place)).map(str::to_owned));
        }
        String::new()
    });
    keys.retain(|key| key.chars().count() >= SHORTEST);
    keys
}

/// Shorter ones cannot be told from a word.
const SHORTEST: usize = 10;
/// From here on, a digit is enough.
const LONG: usize = 16;
/// No word has as many letters together.
const NO_WORD: usize = 24;

/// Where a part of a path is, for what an identifier is worth there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Right after the server, or after a part that says that what follows is called by whoever
    /// knows it: an identifier may be the only key that there is.
    MayBeCalled,
    Other,
}

/// The parts of a path that say so.
const CALLED: [&str; 11] = [
    "hook",
    "hooks",
    "webhook",
    "webhooks",
    "webhook-test",
    "ping",
    "invite",
    "join",
    "reset",
    "verify",
    "coupon",
];

fn is_a_key(text: &str, place: Place) -> bool {
    // `<id>.json`: what it is, is what is before.
    if let Some((stem, kind)) = text.rsplit_once('.')
        && (1..=5).contains(&kind.len())
        && kind.chars().all(|c| c.is_ascii_lowercase())
    {
        return is_a_key(stem, place);
    }
    let has = |is_one: fn(&char) -> bool| text.chars().any(|c| is_one(&c));
    if is_uuid(text) {
        place == Place::MayBeCalled
    } else if text.chars().all(|c| c.is_ascii_digit()) || is_of_words(text) {
        false
    } else if text.chars().count() >= LONG {
        has(char::is_ascii_digit)
            || has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase)
            || text.len() >= NO_WORD && text.chars().all(|c| c.is_ascii_alphabetic())
    } else {
        let is_known = place == Place::Other
            && (is_product(text) || is_reference(text) || is_word_and_year(text));
        text.chars().count() >= SHORTEST && (is_hexadecimal(text) || is_jumbled(text)) && !is_known
    }
}

/// `123e4567-e89b-12d3-a456-426614174000`. Nearly always what something is called. One that is a
/// key in another place goes in a variable that is a secret.
fn is_uuid(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `B07XJ8C8F5`: the number that many shops give to a product. A key made at random starts so once
/// in more than a thousand.
fn is_product(text: &str) -> bool {
    text.len() == 10
        && text.starts_with("B0")
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `ORD-2026-A1B2`: capitals, and then capitals or numbers. Only one part has both, and it is
/// short: `A1B2-C3D4-E5F6` is what a licence looks like.
fn is_reference(text: &str) -> bool {
    const LONGEST_MIXED: usize = 4;
    let is_of = |part: &str, is_one: fn(u8) -> bool| !part.is_empty() && part.bytes().all(is_one);
    let is_capitals = |part: &str| is_of(part, |c| c.is_ascii_uppercase());
    let is_number = |part: &str| is_of(part, |c| c.is_ascii_digit());
    let is_either = |part: &str| is_of(part, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
    let parts: Vec<&str> = text.split(['-', '_']).collect();
    let mixed = parts
        .iter()
        .copied()
        .filter(|part| !is_capitals(part) && !is_number(part));
    let is_mixed_right = match *mixed.collect::<Vec<_>>() {
        [] => true,
        [one] => one.len() <= LONGEST_MIXED && is_either(one),
        _ => false,
    };
    parts.len() > 2 && is_capitals(parts[0]) && is_mixed_right
}

/// `facade2026`: a word that is also hexadecimal. One of these made at random is less than one in ten
/// thousand.
fn is_word_and_year(text: &str) -> bool {
    const SHORTEST_WORD: usize = 4;
    let word = ["19", "20"].iter().find_map(|century| {
        let (word, year) = text.split_at_checked(text.len().checked_sub(4)?)?;
        let is_year = year.starts_with(century) && year.bytes().all(|b| b.is_ascii_digit());
        is_year.then_some(word)
    });
    word.is_some_and(|word| {
        word.len() >= SHORTEST_WORD
            && word.bytes().all(|b| b.is_ascii_alphabetic())
            && word.bytes().skip(1).all(|b| b.is_ascii_lowercase())
    })
}

/// `123456abcdef`: what is made of bytes has letters and digits, that may change few times.
fn is_hexadecimal(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_hexdigit())
        && text.chars().any(|c| c.is_ascii_digit())
        && text.chars().any(|c| c.is_ascii_alphabetic())
}

/// `how-to-build-2026`: words with something between them, and few digits. Not
/// `Correct-Horse-Battery-Staple-42`: three words or more that all start with a capital are how a
/// manager of passwords writes a phrase. `United_States_Senate` is hidden too: nothing tells one from
/// the other, and a phrase that is told cannot be taken back.
fn is_of_words(text: &str) -> bool {
    const LONGEST_WORD: usize = 15;
    const PHRASE: usize = 3;
    let is_word = |part: &str| {
        part.chars().count() <= LONGEST_WORD
            && part.chars().all(char::is_alphabetic)
            // `ABCD-EFGH-1234` is what a licence looks like.
            && part.chars().skip(1).all(|c| !c.is_uppercase())
    };
    let is_number = |part: &str| part.len() <= 8 && part.chars().all(|c| c.is_ascii_digit());
    let parts = || text.split(['-', '_', '.', ' ']);
    let count = |is_one: fn(&char) -> bool| text.chars().filter(is_one).count();
    let starts_with = |is_one: fn(char) -> bool| {
        let words = parts().filter(move |part| part.starts_with(is_one));
        words.count()
    };
    let is_phrase = starts_with(char::is_uppercase) >= PHRASE
        && starts_with(char::is_uppercase) == starts_with(char::is_alphabetic);
    parts().all(|part| is_word(part) || is_number(part))
        && count(|c| c.is_alphabetic()) >= 2 * count(char::is_ascii_digit)
        && !is_phrase
}

/// Letters and digits that change from one kind to another all the time, as in `dQw4w9WgXcQ`.
fn is_jumbled(text: &str) -> bool {
    const MOST_CHANGES: usize = 4;
    let kind = |c: char| match c {
        '0'..='9' => Some(0),
        'A'..='Z' => Some(1),
        'a'..='z' => Some(2),
        _ => None,
    };
    let kinds: Vec<_> = text.chars().filter_map(kind).collect();
    let changes = kinds.windows(2).filter(|two| two[0] != two[1]).count();
    kinds.contains(&0) && changes > MOST_CHANGES
}

/// Where who `address` is for starts. 0: it says none. A path can have another address in it.
fn start_of_server(address: &str) -> usize {
    address
        .find("://")
        .filter(|at| !address[..*at].contains(['/', '\\', '?', '#']))
        .map_or(0, |at| at + 3)
}

/// `address` with each part of its path, but its variables, as `write` leaves it.
fn in_path(address: &str, mut write: impl FnMut(&str, Place) -> String) -> String {
    let (path, query) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
    // Its server is no secret.
    let start = start_of_server(path);
    let start = path[start..]
        .find(['/', '\\'])
        .map_or(path.len(), |at| start + at);
    let mut now = path[..start].to_owned();
    let mut place = Place::MayBeCalled;
    let mut is_called = false;
    for part in path[start..].split_inclusive(['/', '\\']) {
        let own = part.trim_end_matches(['/', '\\']);
        now.push_str(&around_variables(own, |text| write(text, place)));
        now.push_str(&part[own.len()..]);
        let says = percent_decode_str(own).decode_utf8_lossy();
        if CALLED.iter().any(|one| says.eq_ignore_ascii_case(one)) {
            is_called = true;
        }
        // Of `//x`, `x` is the first.
        place = if is_called || own.is_empty() && place == Place::MayBeCalled {
            Place::MayBeCalled
        } else {
            Place::Other
        };
    }
    now + query
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_told_from_what_something_is_called() {
        for key in [
            "bot123456:AAHk-x_9ZqLmNoPqRs",
            "aBcDeFgHiJkLmNoPqRsTuVwX",
            "session0123456789abc",
            // Of 32 and of 12 hexadecimal digits, and of letters alone.
            "0123456789abcdef0123456789abcdef",
            "a3f9c2e1b4d7",
            "dQw4w9WgXcQ",
            "abcdefghijklmnopqrstuvwxyz",
            "ABCD-EFGH-IJKL-1234",
            "abcd-1234-efgh-5678",
            "sk-live-4829104829104829",
            // A UUID with something else is none.
            "123e4567-e89b-12d3-a456-426614174000-x9",
            "123e4567e89b12d3a456426614174000",
            "0123456789abcdef.json",
            // As short as these, a hexadecimal one has few changes as often as many.
            "123456abcdef",
            "123456abcdef.json",
            "123456ABCDEF",
            // How a manager of passwords writes a phrase.
            "Correct-Horse-Battery-Staple-42",
            "Correct-Horse-Battery-Staple",
            "Correct_Horse_Battery_Staple_42",
            "Red-Blue-Go-42",
            "United_States_Senate",
            // Nearly a word with a year.
            "facade2126",
            "faCade2026",
            "abcde12026",
            "facade20260",
            "report-2026-12-29.pdf",
            // Nearly a reference, or the number of a product.
            "A1B2-C3D4-E5F6",
            "ORD-2026-A1B2C3",
            "ORD-A1B2-C3D4",
            "ord-2026-a1b2",
            "ORDER-2026-000123",
            "X7K9Q2M4P8",
            "B07XJ8C8F5Q",
            "b07xj8c8f5",
        ] {
            assert!(is_a_key(key, Place::Other), "{key}");
        }
        for name in [
            "123e4567-e89b-12d3-a456-426614174000",
            "123E4567-E89B-12D3-A456-426614174000",
            "123e4567-e89b-12d3-a456-426614174000.json",
            "1234567890123456",
            "how-to-build-a-house-2026",
            "Annual_report_of_2026.pdf",
            "Administración-general",
            "internationalization",
            "Orders2026",
            "facade2026",
            "Decade1999",
            "B07XJ8C8F5",
            "B07XJ8C8F5.json",
            "ORD-2026-A1B2",
            "ORD-2026-A1B2.pdf",
            "INV_X9Y8_2026",
            "Battle-of-the-Atlantic",
            "Annual-Report-2026",
            "T00000000",
            "getMe",
            "",
        ] {
            assert!(!is_a_key(name, Place::Other), "{name}");
        }
    }

    #[test]
    fn what_is_written_with_percents_is_looked_at_as_what_it_says() {
        for address in [
            "https://a.test/Administraci%C3%B3n/x",
            "/Administraci%C3%B3n",
            "{{base}}/users/123e4567%2De89b%2D12d3%2Da456%2D426614174000",
        ] {
            assert_eq!(without_keys(address), address);
            assert!(keys_in(address).is_empty(), "{address}");
        }
        assert_eq!(without_keys("/%61Bc4eFgH9jKl/x"), "/***/x");
    }

    #[test]
    fn an_identifier_that_is_all_that_a_call_needs_is_a_key() {
        for id in ["B07XJ8C8F5", "ORD-2026-A1B2"] {
            for start in ["https://a.test/", "{{base}}/", "https://a.test/hooks/"] {
                assert_eq!(without_keys(&format!("{start}{id}")), format!("{start}***"));
            }
            for says in ["invite", "reset", "join", "verify", "coupon"] {
                let start = format!("https://a.test/{says}/");
                assert_eq!(without_keys(&format!("{start}{id}")), format!("{start}***"));
            }
            let address = format!("https://a.test/products/{id}");
            assert_eq!(without_keys(&address), address);
            assert!(keys_in(&address).is_empty(), "{address}");
        }
        for address in [
            "https://a.test/reset/ABCD-1234-X9Y8",
            "https://a.test/invite/ABC-123-X9Y8",
        ] {
            assert!(without_keys(address).ends_with("/***"), "{address}");
        }
        // They are told there too: nothing says that they are more than a name.
        for id in [
            "ORD-2026-ABCD",
            "ORD-2026-AB12",
            "B07ABCDEFG",
            "Red-Blue-Green",
        ] {
            for start in [
                "https://a.test/",
                "https://a.test/hook/",
                "https://a.test/a/",
            ] {
                let address = format!("{start}{id}");
                assert_eq!(without_keys(&address), address);
            }
        }
        let id = "123e4567-e89b-12d3-a456-426614174000";
        for start in [
            "https://hc-ping.com/",
            "https://hc-ping.com//",
            "{{base}}/",
            "/",
            "https://a.test/webhook/",
            "https://a.test/v1/Hooks/",
            "https://a.test/hooks/catch/12/",
            "https://a.test/web%68ook-test/",
            "https://a.test/ping/",
            "https://a.test/invite/",
            "https://a.test/team/12/join/",
            "https://a.test/v1/reset/",
            "https://a.test/Verify/",
            "https://a.test/coupon/",
        ] {
            for end in ["", "/fail", ".json", "?x=1"] {
                let address = format!("{start}{id}{end}");
                assert!(!without_keys(&address).contains(id), "{address}");
                assert!(keys_in(&address).contains(&id.to_owned()), "{address}");
            }
        }
        for start in [
            "https://a.test/users/",
            "{{base}}/orders/12/",
            "/hooked/",
            "/shipping/",
            "https://a.test/joined/",
            "https://ping.test/a/",
        ] {
            let address = format!("{start}{id}");
            assert_eq!(without_keys(&address), address);
            assert!(keys_in(&address).is_empty(), "{address}");
        }
        assert_eq!(
            without_keys("https://a.test/hooks/list"),
            "https://a.test/hooks/list"
        );
    }

    #[test]
    fn only_what_starts_an_address_is_its_server() {
        let key = "session0123456789abc";
        for (address, told) in [
            (
                format!("{{{{base}}}}/{key}/https://b.test"),
                "{{base}}/***/https://b.test",
            ),
            (format!("/{key}/https://b.test"), "/***/https://b.test"),
            (
                format!("{{{{scheme}}}}://{key}.test/{key}"),
                "{{scheme}}://session0123456789abc.test/***",
            ),
            (
                format!("https://a.test?to=x://{key}"),
                "https://a.test?to=x://session0123456789abc",
            ),
        ] {
            assert_eq!(without_keys(&address), told);
        }
    }

    #[test]
    fn a_key_is_looked_for_without_the_kind_of_its_file() {
        let keys = keys_in("https://a.test/a3f9c2e1b4d7.json");
        assert!(keys.contains(&"a3f9c2e1b4d7".to_owned()), "{keys:?}");
        assert!(keys_in("/ab.json").is_empty());
    }
}
