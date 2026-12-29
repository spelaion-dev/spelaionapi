//! Whether an XPath 1.0 is well written, and where it is not: the library that runs it only says
//! that something is wrong. Nothing is run here.

use std::ops::Range;

use super::{Mistake, PathProblem};

/// How many expressions can be one inside another. The library stops there too.
const DEEPEST: usize = 32;

/// What can be called, with how many things at the least and at the most.
const FUNCTIONS: [(&str, usize, usize); 27] = [
    ("last", 0, 0),
    ("position", 0, 0),
    ("count", 1, 1),
    ("id", 1, 1),
    ("local-name", 0, 1),
    ("namespace-uri", 0, 1),
    ("name", 0, 1),
    ("string", 0, 1),
    ("concat", 2, usize::MAX),
    ("starts-with", 2, 2),
    ("contains", 2, 2),
    ("substring-before", 2, 2),
    ("substring-after", 2, 2),
    ("substring", 2, 3),
    ("string-length", 0, 1),
    ("normalize-space", 0, 1),
    ("translate", 3, 3),
    ("boolean", 1, 1),
    ("not", 1, 1),
    ("true", 0, 0),
    ("false", 0, 0),
    ("lang", 1, 1),
    ("number", 0, 1),
    ("sum", 1, 1),
    ("floor", 1, 1),
    ("ceiling", 1, 1),
    ("round", 1, 1),
];

const AXES: [&str; 13] = [
    "ancestor",
    "ancestor-or-self",
    "attribute",
    "child",
    "descendant",
    "descendant-or-self",
    "following",
    "following-sibling",
    "namespace",
    "parent",
    "preceding",
    "preceding-sibling",
    "self",
];

/// What asks for a kind of node, and is no function.
const NODES: [&str; 4] = ["comment", "text", "processing-instruction", "node"];

/// The longest of those that start the same goes first.
const SIGNS: [&str; 10] = ["!=", "<=", ">=", "=", "<", ">", "+", "-", "*", "|"];
const WORDS: [&str; 4] = ["and", "or", "div", "mod"];

/// A prefix that the path uses, and where: only a body says whether it has it.
pub(super) type Prefix = (String, usize);

/// A path that starts from what is between brackets, or from a function: `(//a)[1]/b`. Each part
/// is a place in its text.
#[derive(Debug, Clone, Default)]
pub(super) struct Parts {
    pub from: Range<usize>,
    /// Without their brackets.
    pub predicates: Vec<Range<usize>>,
    /// From its first `/`.
    pub steps: Option<Range<usize>>,
}

/// A path that is well written.
pub(super) struct Checked {
    /// The same, as the library takes it.
    pub text: String,
    /// Each once.
    pub prefixes: Vec<Prefix>,
    /// When all of it is one of those, and has something after its start.
    pub parts: Option<Parts>,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
    prefixes: Vec<Prefix>,
    parts: Option<Parts>,
    /// What the library does not take, and what says the same.
    instead: Vec<(Range<usize>, String)>,
}

type Read = Result<(), PathProblem>;

pub(super) fn check(text: &str) -> Result<Checked, PathProblem> {
    let read = read(text)?;
    if read.instead.is_empty() {
        return Ok(Checked {
            text: text.to_owned(),
            prefixes: read.prefixes,
            parts: read.parts,
        });
    }
    let (mut said, mut from) = (String::new(), 0);
    for (place, instead) in read.instead {
        said.push_str(&text[from..place.start]);
        said.push_str(&instead);
        from = place.end;
    }
    said.push_str(&text[from..]);
    // The places are of what is said now, but where the person wrote a prefix.
    let parts = self::read(&said).map_err(|problem| PathProblem {
        at: None,
        ..problem
    });
    Ok(Checked {
        parts: parts?.parts,
        text: said,
        prefixes: read.prefixes,
    })
}

fn read(text: &str) -> Result<Reader<'_>, PathProblem> {
    let mut reader = Reader {
        text,
        at: 0,
        depth: 0,
        prefixes: Vec::new(),
        parts: None,
        instead: Vec::new(),
    };
    reader.expression()?;
    reader.spaces();
    if reader.at < text.len() {
        return Err(reader.wrong());
    }
    Ok(reader)
}

fn is_name_start(letter: char) -> bool {
    letter.is_alphabetic() || letter == '_'
}

fn is_name(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.' | '\u{b7}')
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn spaces(&mut self) {
        let rest = self.rest();
        let spaces = [' ', '\t', '\r', '\n'];
        self.at += rest.len() - rest.trim_start_matches(spaces).len();
    }

    fn problem(&self, at: usize, mistake: Mistake) -> PathProblem {
        PathProblem {
            at: Some(at),
            mistake,
        }
    }

    fn wrong(&self) -> PathProblem {
        self.problem(self.at, Mistake::Written)
    }

    /// Takes `sign`, spaces before it apart, if it is what follows.
    fn takes(&mut self, sign: &str) -> bool {
        self.spaces();
        let is_next = self.rest().starts_with(sign);
        if is_next {
            self.at += sign.len();
        }
        is_next
    }

    fn needs(&mut self, sign: &str) -> Read {
        if self.takes(sign) {
            Ok(())
        } else {
            Err(self.wrong())
        }
    }

    /// The name that follows, without its prefix, and without taking it.
    fn name(&self) -> Option<&'a str> {
        let rest = self.rest();
        rest.starts_with(is_name_start).then(|| {
            let end = rest.find(|letter| !is_name(letter));
            &rest[..end.unwrap_or(rest.len())]
        })
    }

    fn deeper(&mut self, inside: impl FnOnce(&mut Self) -> Read) -> Read {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(self.problem(self.at, Mistake::TooDeep));
        }
        inside(self)?;
        self.depth -= 1;
        Ok(())
    }

    fn expression(&mut self) -> Read {
        self.deeper(|it| {
            it.operand(true)?;
            while let Some(sign) = it.operator() {
                // What is on both sides of a `|` is nodes, and nodes have no sign.
                it.operand(sign != "|")?;
                if it.depth == 1 {
                    it.parts = None;
                }
            }
            Ok(())
        })
    }

    fn operator(&mut self) -> Option<&'static str> {
        self.spaces();
        let word = self.name();
        let is_next = |sign: &&&str| match word {
            Some(word) => **sign == word,
            None => self.rest().starts_with(**sign),
        };
        let sign = SIGNS.iter().chain(&WORDS).find(is_next)?;
        self.at += sign.len();
        Some(sign)
    }

    fn operand(&mut self, with_sign: bool) -> Read {
        let mut signs = 0;
        while with_sign && self.takes("-") {
            signs += 1;
            if signs + self.depth > DEEPEST {
                return Err(self.problem(self.at, Mistake::TooDeep));
            }
        }
        self.spaces();
        let (from, rest) = (self.at, self.rest());
        let is_call = self.name().is_some_and(|name| {
            let after = rest[name.len()..].trim_start();
            after.starts_with('(') && !NODES.contains(&name)
        });
        let mut letters = rest.chars();
        let is_filter = match (letters.next(), letters.next()) {
            (Some('$'), _) => return Err(self.problem(self.at, Mistake::Variable)),
            (Some('('), _) => {
                self.at += 1;
                self.expression()?;
                self.needs(")")?;
                true
            }
            (Some('"' | '\''), _) => {
                self.literal()?;
                true
            }
            (Some('0'..='9'), _) | (Some('.'), Some('0'..='9')) => {
                let is_digit = |letter: char| letter.is_ascii_digit();
                let whole = rest.trim_start_matches(is_digit);
                let part = whole.strip_prefix('.').unwrap_or(whole);
                self.at += rest.len() - part.trim_start_matches(is_digit).len();
                true
            }
            _ if is_call => {
                self.call()?;
                true
            }
            _ => false,
        };
        if is_filter {
            let start = from..self.at;
            let predicates = self.predicates()?;
            self.spaces();
            let after = self.at;
            let has_steps = self.takes("//") || self.takes("/");
            if has_steps {
                self.steps()?;
            }
            let has_more = has_steps || !predicates.is_empty();
            if self.depth == 1 && signs == 0 && has_more {
                self.parts = Some(Parts {
                    from: start,
                    predicates,
                    steps: has_steps.then_some(after..self.at),
                });
            }
            return Ok(());
        }
        if self.takes("//") {
            return self.steps();
        }
        if self.takes("/") {
            self.spaces();
            let has_step = self
                .rest()
                .starts_with(|letter| is_name_start(letter) || matches!(letter, '*' | '@' | '.'));
            // Alone, it is the whole document.
            return if has_step { self.steps() } else { Ok(()) };
        }
        self.steps()
    }

    fn literal(&mut self) -> Read {
        self.spaces();
        let from = self.at;
        let rest = self.rest();
        let quote = rest.chars().next().filter(|it| matches!(it, '"' | '\''));
        let quote = quote.ok_or_else(|| self.wrong())?;
        let end = rest[1..].find(quote);
        let end = end.ok_or_else(|| self.problem(from, Mistake::Written))?;
        self.at += end + 2;
        Ok(())
    }

    fn call(&mut self) -> Read {
        let from = self.at;
        let name = self.name().unwrap_or_default();
        let known = FUNCTIONS.iter().find(|(known, ..)| *known == name);
        let Some((_, least, most)) = known else {
            let name = name.to_owned();
            return Err(self.problem(from, Mistake::Function { name }));
        };
        self.at += name.len();
        self.needs("(")?;
        let mut given = 0;
        if !self.takes(")") {
            loop {
                self.expression()?;
                given += 1;
                if !self.takes(",") {
                    break;
                }
            }
            self.needs(")")?;
        }
        if given < *least || given > *most {
            return Err(self.problem(from, Mistake::Written));
        }
        Ok(())
    }

    fn predicates(&mut self) -> Result<Vec<Range<usize>>, PathProblem> {
        let mut predicates = Vec::new();
        while self.takes("[") {
            let from = self.at;
            self.expression()?;
            predicates.push(from..self.at);
            self.needs("]")?;
        }
        Ok(predicates)
    }

    fn steps(&mut self) -> Read {
        loop {
            self.step()?;
            if !self.takes("//") && !self.takes("/") {
                return Ok(());
            }
        }
    }

    fn step(&mut self) -> Read {
        if self.takes("..") || self.takes(".") {
            return Ok(());
        }
        if !self.takes("@")
            && let Some(name) = self.name()
            && self.rest()[name.len()..].trim_start().starts_with("::")
        {
            if !AXES.contains(&name) {
                return Err(self.wrong());
            }
            self.at += name.len();
            self.needs("::")?;
        }
        self.spaces();
        if self.takes("*") {
            return self.predicates().map(|_| ());
        }
        let from = self.at;
        let name = self.name().ok_or_else(|| self.wrong())?;
        self.at += name.len();
        if NODES.contains(&name) && self.takes("(") {
            if name == "processing-instruction" && !self.takes(")") {
                self.spaces();
                let name = self.at;
                self.literal()?;
                let name = &self.text[name..self.at];
                self.needs(")")?;
                let instead = format!("processing-instruction()[name()={name}]");
                self.instead.push((from..self.at, instead));
            } else if name != "processing-instruction" {
                self.needs(")")?;
            }
        } else if self.rest().starts_with(':') && !self.rest().starts_with("::") {
            self.at += 1;
            if !self.prefixes.iter().any(|(known, _)| known == name) {
                self.prefixes.push((name.to_owned(), from));
            }
            if self.rest().starts_with('*') {
                self.at += 1;
            } else {
                let local = self.name().ok_or_else(|| self.wrong())?;
                self.at += local.len();
            }
        } else if WORDS.contains(&name) {
            // To the library it is an operator wherever it is, and `div` is a usual name.
            let instead = format!("*[local-name()='{name}' and namespace-uri()='']");
            self.instead.push((from..self.at, instead));
        }
        self.predicates().map(|_| ())
    }
}
