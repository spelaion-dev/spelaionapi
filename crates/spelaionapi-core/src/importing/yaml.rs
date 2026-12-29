//! YAML that comes from anybody: as what it says, or where it stops being one. An
//! alias names what is already there, so a short text can say more than fits in a computer:
//! there is a limit to all that it grows to.

use serde::de::DeserializeOwned;
use serde_saphyr::{DuplicateKeyPolicy, MergeKeyPolicy, NonFiniteFloatPolicy};

/// More values than these are no collection that somebody wrote.
const MOST_VALUES: usize = 2_000_000;
/// Those that are there only because an alias names them.
const MOST_AGAIN: usize = 100_000;

/// What `text` says. The error is the place where it cannot be read, and never what is there: it
/// may be a secret.
pub(crate) fn read<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_nodes: MOST_VALUES,
            max_events: MOST_VALUES * 2,
            max_depth: 64,
        },
        alias_limits: serde_saphyr::alias_limits! {
            max_total_replayed_events: MOST_AGAIN,
        },
        duplicate_keys: DuplicateKeyPolicy::LastWins,
        // As the programs that write them read them: `no` and `007` are texts, and `<<` a name.
        merge_keys: MergeKeyPolicy::AsOrdinary,
        strict_booleans: true,
        leading_zero_numbers_as_strings: true,
        non_finite_float_policy: NonFiniteFloatPolicy::AsString,
        with_snippet: false,
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|error| {
        error.location().map_or_else(
            || "it says too much, or nothing".to_owned(),
            |at| format!("line {}, column {}", at.line(), at.column()),
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    fn read(text: &str) -> Result<Value, String> {
        super::read(text)
    }

    #[test]
    fn it_says_what_is_written() {
        let text = "a: 1\nb: no\nc: 'true'\nd: true\ne: 007\nf: |-\n  one\n  two\ng: ~\nh: [1.5, x]\n200: y\ni: .nan\n<<: z\na: 2\n";
        assert_eq!(
            read(text).unwrap(),
            json!({
                "a": 2, "b": "no", "c": "true", "d": true, "e": "007", "f": "one\ntwo", "g": null,
                "h": [1.5, "x"], "200": "y", "i": ".nan", "<<": "z",
            })
        );
    }

    #[test]
    fn an_error_says_where_and_never_what() {
        for text in [
            "a: [1, 2\nb: hunter2-the-secret",
            "a: \"hunter2-the-secret",
            "a: *hunter2-the-secret",
            "a: b: hunter2-the-secret",
        ] {
            let error = read(text).unwrap_err();
            assert!(!error.contains("hunter2"), "{error}");
        }
        assert_eq!(read("a: 1\nb: [").unwrap_err().find("line "), Some(0));
    }

    /// Nine names, each worth nine of the one before: a thousand million values in ten lines.
    #[test]
    fn what_grows_without_end_is_refused() {
        let mut text = "a0: &a0 [x, x, x, x, x, x, x, x, x]\n".to_owned();
        for n in 1..10 {
            let nine = vec![format!("*a{}", n - 1); 9].join(", ");
            text.push_str(&format!("a{n}: &a{n} [{nine}]\n"));
        }
        assert!(read(&text).is_err());
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(read(&deep).is_err());
        let deep = (0..100).map(|n| format!("{}a:\n", " ".repeat(n)));
        assert!(read(&deep.collect::<String>()).is_err());
    }

    /// Neither a file nor a variable of the system gets in.
    #[test]
    fn nothing_from_outside_gets_in() {
        let says = read("a: !include C:/Users/x/.ssh/id_ed25519\nb: ${PATH}\n");
        if let Ok(says) = says {
            assert_eq!(
                says,
                json!({ "a": "C:/Users/x/.ssh/id_ed25519", "b": "${PATH}" })
            );
        }
    }
}
