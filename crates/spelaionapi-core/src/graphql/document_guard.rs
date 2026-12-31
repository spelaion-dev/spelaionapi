//! What a GraphQL document does, read as a server reads it: which operations it has, and whether
//! one of them can change something. Of what does not read as a document nothing is said to be
//! only a query. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

/// The operations of a document.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Operations {
    /// In their order. `None`: it has no name.
    pub names: Vec<Option<String>>,
    /// Whether one of them is a mutation.
    pub has_mutation: bool,
}

/// The word cannot be written in any other way.
const MUTATION: &str = "mutation";

/// Whether a server that is given `document` could run a mutation: it has one, whichever is the
/// operation to run, or it does not read as a document and starts one somewhere.
pub(crate) fn may_have_mutation(document: &str) -> bool {
    document.contains(MUTATION)
        && operations(document).map_or_else(|| starts_mutation(document), |all| all.has_mutation)
}

/// Whether `text`, which is not read as a document, has the start of a mutation: the word, alone,
/// and what goes after it, with a name or not, with a `{` somewhere after. What is sought in
/// another kind of server, as a metric that is called so, is none.
pub(crate) fn starts_mutation(text: &str) -> bool {
    starts_mutation_before(text, &SIGNS)
}

/// The same, in a body in parts. Some servers read as one those that are repeated, so it can go on
/// in the next one, whatever that is called: `--` is what is between two, and is in no document.
pub(crate) fn starts_mutation_in_parts(body: &str) -> bool {
    starts_mutation_before(body, &SIGNS) || starts_mutation_before(body, &["--"])
}

/// What goes after `mutation` or its name. Where a comment ends is not the same for everybody.
const SIGNS: [&str; 4] = ["(", "@", "{", "#"];

fn starts_mutation_before(text: &str, signs: &[&str]) -> bool {
    let is_of_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    // More than what is a space there: not every server says the same.
    let is_space = |c: char| c.is_whitespace() || c.is_control() || matches!(c, ',' | '\u{feff}');
    // Every mutation asks for something.
    let Some(last) = text.rfind('{') else {
        return false;
    };
    text[..last].match_indices(MUTATION).any(|(at, word)| {
        let after = &text[at + word.len()..];
        if text[..at].ends_with(is_of_name) || after.starts_with(is_of_name) {
            return false;
        }
        let name = after.trim_start_matches(is_space);
        let after = name.trim_start_matches(is_of_name);
        let after = after.trim_start_matches(is_space);
        let is_before = |rest: &str| signs.iter().any(|sign| rest.starts_with(sign));
        is_before(name) || is_before(after)
    })
}

/// The operations of `document`. `None`: a server would not run it, or could read it in another
/// way than this.
pub(crate) fn operations(document: &str) -> Option<Operations> {
    let mut reader = Reader { rest: document };
    let mut found = Operations::default();
    let mut open: Vec<char> = Vec::new();
    let mut at = Place::Outside;
    while let Some(token) = reader.token().ok()? {
        if let Token::Sign(sign) = token
            && let Some(closes) = closing(sign)
        {
            match (at, sign) {
                _ if !open.is_empty() => {}
                (Place::Outside, '{') => {
                    found.names.push(None);
                    at = Place::Start;
                }
                (Place::Named | Place::Start, '{' | '(') => at = Place::Start,
                (Place::Outside | Place::Named | Place::Start, _) => return None,
            }
            open.push(closes);
            continue;
        }
        if let Token::Sign(sign @ ('}' | ')' | ']')) = token {
            if open.pop() != Some(sign) {
                return None;
            }
            // What is asked for is the last thing of an operation.
            if open.is_empty() && sign == '}' {
                at = Place::Outside;
            }
            continue;
        }
        if !open.is_empty() {
            continue;
        }
        at = match (at, token) {
            // What describes the operation that comes next.
            (Place::Outside, Token::Text) => Place::Outside,
            (Place::Outside, Token::Name(kind @ ("query" | "mutation" | "subscription"))) => {
                found.names.push(None);
                found.has_mutation |= kind == "mutation";
                Place::Named
            }
            (Place::Outside, Token::Name("fragment")) => Place::Start,
            (Place::Named, Token::Name(name)) => {
                if let Some(own) = found.names.last_mut() {
                    *own = Some(name.to_owned());
                }
                Place::Start
            }
            (Place::Named | Place::Start, Token::Sign('@')) => Place::Start,
            (Place::Start, Token::Name(_)) => Place::Start,
            (
                Place::Outside | Place::Named | Place::Start,
                Token::Name(_) | Token::Sign(_) | Token::Text | Token::Number,
            ) => return None,
        };
    }
    (open.is_empty() && at == Place::Outside).then_some(found)
}

/// Where in a document, out of any bracket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Before an operation or a fragment.
    Outside,
    /// After the word that says what an operation is: its name goes here.
    Named,
    /// In the rest of what is before its `{`.
    Start,
}

fn closing(sign: char) -> Option<char> {
    match sign {
        '{' => Some('}'),
        '(' => Some(')'),
        '[' => Some(']'),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    /// `...` is one `.`.
    Sign(char),
    Text,
    Number,
}

/// It is not written as a document, or not every server would read it as this does.
#[derive(Debug)]
struct NotRead;

struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    /// The next one. `None`: there are no more.
    fn token(&mut self) -> Result<Option<Token<'a>>, NotRead> {
        self.skip()?;
        let rest = self.rest;
        let Some(first) = rest.chars().next() else {
            return Ok(None);
        };
        let (token, len) = match first {
            '"' => (Token::Text, end_of_text(rest).ok_or(NotRead)?),
            '.' if rest.starts_with("...") => (Token::Sign('.'), 3),
            '{' | '}' | '(' | ')' | '[' | ']' | ':' | '=' | '!' | '|' | '&' | '$' | '@' => {
                (Token::Sign(first), 1)
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let goes_on = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let len = rest.find(|c| !goes_on(c)).unwrap_or(rest.len());
                (Token::Name(&rest[..len]), len)
            }
            '0'..='9' | '-' => {
                let goes_on = |c: char| c.is_ascii_alphanumeric() || "+-._".contains(c);
                let len = rest.find(|c| !goes_on(c)).unwrap_or(rest.len());
                (Token::Number, len)
            }
            _ => return Err(NotRead),
        };
        self.rest = &rest[len..];
        Ok(Some(token))
    }

    /// Goes past the spaces, the commas and the comments.
    fn skip(&mut self) -> Result<(), NotRead> {
        loop {
            self.rest = (self.rest).trim_start_matches([' ', '\t', '\n', '\r', ',', '\u{feff}']);
            if !self.rest.starts_with('#') {
                return Ok(());
            }
            let (comment, after) = self
                .rest
                .split_at(self.rest.find('\n').unwrap_or(self.rest.len()));
            let comment = comment.strip_suffix('\r').unwrap_or(comment);
            // Not everybody ends a line in these, and what is after one would be hidden here.
            let ends = ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
            if comment.contains(ends) {
                return Err(NotRead);
            }
            self.rest = after;
        }
    }
}

/// Past the text between quotes that `rest` starts with. `None`: nothing ends it.
fn end_of_text(rest: &str) -> Option<usize> {
    const LONG: &str = "\"\"\"";
    if rest.starts_with(LONG) {
        let mut at = LONG.len();
        loop {
            at += rest[at..].find(LONG)?;
            let is_said = rest[..at].ends_with('\\');
            at += LONG.len();
            if !is_said {
                return Some(at);
            }
        }
    }
    let mut letters = rest.char_indices().skip(1);
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some(at + 1),
            '\n' | '\r' => return None,
            '\\' => {
                letters.next().filter(|(_, c)| !matches!(c, '\n' | '\r'))?;
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(document: &str) -> Vec<Option<String>> {
        let found = operations(document);
        found.unwrap_or_else(|| panic!("{document}")).names
    }

    #[test]
    fn the_operations_of_a_document_are_told_by_their_names() {
        let named = |all: &[Option<&str>]| -> Vec<Option<String>> {
            all.iter().map(|one| one.map(str::to_owned)).collect()
        };
        for (document, all) in [
            ("", &[][..]),
            ("# nothing\n", &[]),
            ("{ a }", &[None]),
            ("query { a }", &[None]),
            ("query A { a }", &[Some("A")]),
            (
                "query A($a: [Int!]! = [1, 2]) @b(c: {d: 1}) { a(b: $a) { ...F } } fragment F on T { c }",
                &[Some("A")],
            ),
            ("query @a { a }", &[None]),
            (
                "subscription S { a }\r\nmutation M { b }",
                &[Some("S"), Some("M")],
            ),
            (
                "query query { a } query mutation { b }",
                &[Some("query"), Some("mutation")],
            ),
            (
                "\"\"\"What \\\"\"\" it is\"\"\" query A { a }",
                &[Some("A")],
            ),
            ("{ a(b: \"} mutation { \\\" \") }", &[None]),
            ("fragment F on T { a }", &[]),
            ("\u{feff}{ a, b,, c }", &[None]),
        ] {
            assert_eq!(names(document), named(all), "{document}");
        }
        for document in [
            "{ a",
            "a }",
            "{ a )",
            "query",
            "query A",
            "query A B",
            "{ a } }",
            "{ a(b: \"c) }",
            "{ a(b: \"\n\") }",
            "\"\"\" { a }",
            "type T { a: Int }",
            "schema { query: Q }",
            "{ a; }",
            "query [ a ]",
            "[ { a } ]",
            "hello",
            "{ a } 1",
            "{ a } : ",
            "query A = { a }",
            "{ {{a}} } . ",
            "query \"A\" { a }",
            "extend type T { a: Int }",
        ] {
            assert_eq!(operations(document), None, "{document}");
        }
    }

    #[test]
    fn a_mutation_is_found_wherever_it_is() {
        for document in [
            "mutation { a }",
            "mutation{a}",
            "mutation M($a: Int) { a }",
            "mutation @a { a }",
            "\n,, \u{feff}mutation { a }",
            "# query\nmutation { a }",
            "query A { a } mutation B { b }",
            "query A { a }mutation B { b }",
            "mutation B { b } query A { a }",
            "mutation B { b } fragment F on T { a } subscription A { a }",
            "fragment F on T { a } mutation { ...F }",
            "{ a(b: \"\\\"\") } mutation { a }",
            "{ a(b: \"\"\"\\\"\"\"\"\"\") } mutation { a }",
            "{ a(b: \"\") } mutation { a }",
            "{ a(b: \"#\") } mutation { a }",
            "\"\"\"it reads\"\"\" mutation { a }",
        ] {
            assert!(may_have_mutation(document), "{document}");
            let found = operations(document).unwrap_or_else(|| panic!("{document}"));
            assert!(found.has_mutation, "{document}");
        }
    }

    /// What this does not read as a document is not said to be a query either.
    #[test]
    fn what_may_hide_a_mutation_is_taken_for_one() {
        for document in [
            // Where a line of a comment ends is not the same for everybody.
            "# a\rmutation { a }",
            "{ a } # b\u{2028}mutation { a }",
            "{ a } # b\u{2029}mutation { a }",
            "{ a } # b\u{85}mutation { a }",
            "# \r { a(b: \"\"\" \n mutation { x } #\"\"\") }",
            // Nothing closes it here, and somebody could read it.
            "{ a(b: \"\"\" ) } mutation { a }",
            "{ a(b: \"c\n) } mutation { a } #\"",
            "{ a } } mutation { a }",
            "{ a mutation { a }",
            "{ a }; mutation { a }",
            "{ a }\u{a0}mutation { a }",
            "{ a }\0mutation { a }",
            "{ a }; mutation A($b: Int) { a }",
            "{ a }; mutation,A\n@b { a }",
            "{ a }; mutation # b\n { a }",
            "{ a }; mutation A # b\n { a }",
            "{ a }; mutation\u{a0}{ a }",
            "{ a }; mutation\0{ a }",
            "{ a }; mutation: 1, mutation { a }",
            "\u{e9}mutation { a }",
            "{ a }; mutation (failed) mutation{ a }",
            "{ a }; mutation A($b: Int) # {\u{2028} @c { a",
        ] {
            assert!(may_have_mutation(document), "{document:?}");
        }
        // However far what it asks for is.
        let far = format!(
            "{{ a }}; mutation A($b: Int) #{}\n{{ a }}",
            " b".repeat(5000)
        );
        assert!(may_have_mutation(&far));
    }

    /// Other servers have a `query` too.
    #[test]
    fn what_is_sought_in_another_server_is_no_mutation() {
        for query in [
            "graphql_mutation_duration_seconds_count{env=\"prod\"}",
            "sum(rate(apollo_requests_total{type=\"mutation\"}[5m]))",
            "{app=\"api\"} |= \"mutation\"",
            "SELECT ?m WHERE { ?g wdt:mutation ?m }",
            "mutations{a=\"b\"}",
            "mutation_count{a=\"b\"}",
            "schema { mutation: M }",
            "level: {error} mutation",
            "SELECT mutation, count(*) FROM variants GROUP BY mutation",
            "mutation AND (organism_id:9606)",
            "{app=\"api\"} |~ \"mutation (failed|timeout)\"",
        ] {
            assert_eq!(operations(query), None, "{query}");
            assert!(!may_have_mutation(query), "{query}");
        }
    }

    #[test]
    fn a_word_is_not_a_mutation() {
        for document in [
            "",
            "{ a }",
            "query mutation { a }",
            "{ mutation }",
            "{ mutation(id: 1) { mutation } }",
            "{ a: mutation { b } }",
            "query A($mutation: Int) { a(mutation: $mutation) }",
            "# mutation { a }\n{ a }",
            "# mutation { a }\r\n{ a }",
            "{ a(b: \"mutation { a }\") }",
            "{ a(b: \"\"\"\nmutation { a }\n\"\"\") }",
            "fragment mutation on Mutation { a } { ...mutation }",
            // What is sought in any other server.
            "mutation testing",
            "how to run a mutation",
            "Mutation { a }",
        ] {
            assert!(!may_have_mutation(document), "{document}");
        }
    }
}
