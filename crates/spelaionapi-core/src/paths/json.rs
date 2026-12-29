//! JSONPath, as RFC 9535 has it. `jsonpath-rust` reads the path; what the path finds is looked for
//! here, over the text as it came (`tree`), because it has to be quick with a long body and to stop
//! when it is told to.

use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

use jsonpath_rust::parser::errors::JsonPathError;
use jsonpath_rust::parser::model::{
    Comparable, Comparison, Filter, FilterAtom, FnArg, JpQuery, Literal, Segment, Selector,
    SingularQuery, SingularQuerySegment, Test, TestFunction,
};
use jsonpath_rust::parser::parse_json_path;
use pest::error::InputLocation;
use regex::Regex;

use super::tree::{Id, Kind, Tree};
use super::{Mistake, NotFound, PathProblem, Watch};

/// How many values a path can find on its way: `$..*..*` finds each one many times.
const MOST_FOUND: usize = 20_000_000;

#[derive(Debug, Clone)]
pub(super) struct JsonPath {
    query: JpQuery,
}

impl JsonPath {
    pub fn read(text: &str) -> Result<Self, PathProblem> {
        let query = parse_json_path(text).map_err(|error| problem(text, error))?;
        if let Some(misuse) = misuse(&query.segments) {
            let (name, mistake) = match misuse {
                Misuse::Unknown(name) => {
                    let name = name.to_owned();
                    (name.clone(), Mistake::Function { name })
                }
                Misuse::Given(name) => (name.to_owned(), Mistake::Written),
            };
            let at = call_of(text, &name);
            return Err(PathProblem { at, mistake });
        }
        Ok(Self { query })
    }

    pub fn finds_one(&self) -> bool {
        finds_one(&self.query.segments)
    }

    pub fn find(&self, tree: &Tree<'_>, watch: &Watch) -> Result<Vec<Id>, NotFound> {
        let mut found = Vec::new();
        for root in &tree.roots {
            let finder = Finder {
                tree,
                watch,
                root: *root,
                absolute: RefCell::default(),
                regexes: RefCell::default(),
            };
            found.extend(finder.select(&self.query.segments, *root)?);
        }
        Ok(found)
    }
}

/// Where the mistake is, counted in bytes.
fn problem(text: &str, error: JsonPathError) -> PathProblem {
    let written = |at| PathProblem {
        at,
        mistake: Mistake::Written,
    };
    match error {
        JsonPathError::PestError(error) => written(Some(match error.location {
            InputLocation::Pos(at) | InputLocation::Span((at, _)) => at,
        })),
        JsonPathError::MaxNestingDepthExceeded(_) => PathProblem {
            at: None,
            mistake: Mistake::TooDeep,
        },
        // What the grammar takes and means nothing: `length(1)`, or the wrong number of things
        // given to a function. The library does not say where.
        JsonPathError::UnexpectedRuleLogicError(..)
        | JsonPathError::UnexpectedNoneLogicError(..)
        | JsonPathError::UnexpectedPestOutput
        | JsonPathError::NoRulePath
        | JsonPathError::NoJsonPathDescent
        | JsonPathError::NoJsonPathField
        | JsonPathError::InvalidNumber(_)
        | JsonPathError::InvalidTopLevelRule(_)
        | JsonPathError::EmptyInner(_)
        | JsonPathError::InvalidJsonPath(_) => {
            let functions = ["length", "count", "value", "match", "search"];
            let calls = functions.iter().filter_map(|name| call_of(text, name));
            written(calls.min())
        }
    }
}

/// Where `name(` is in a path, out of its texts.
fn call_of(path: &str, name: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (at, letter) in path.char_indices() {
        match quote {
            Some(_) if escaped => escaped = false,
            Some(_) if letter == '\\' => escaped = true,
            Some(open) if letter == open => quote = None,
            Some(_) => {}
            None if letter == '\'' || letter == '"' => quote = Some(letter),
            None => {
                let after = path[at..].strip_prefix(name);
                if after.is_some_and(|after| after.trim_start().starts_with('(')) {
                    return Some(at);
                }
            }
        }
    }
    None
}

/// What is wrong with a function of a path that the library takes.
enum Misuse<'a> {
    /// The library has functions of its own, which other programs do not know.
    Unknown(&'a str),
    /// It is given what it does not take, or is where what it gives means nothing.
    Given(&'a str),
}

fn misuse(segments: &[Segment]) -> Option<Misuse<'_>> {
    fn in_segment(segment: &Segment) -> Option<Misuse<'_>> {
        match segment {
            Segment::Descendant(segment) => in_segment(segment),
            Segment::Selector(selector) => in_selector(selector),
            Segment::Selectors(selectors) => selectors.iter().find_map(in_selector),
        }
    }
    fn in_selector(selector: &Selector) -> Option<Misuse<'_>> {
        match selector {
            Selector::Filter(filter) => in_filter(filter),
            Selector::Name(_) | Selector::Wildcard | Selector::Index(_) | Selector::Slice(..) => {
                None
            }
        }
    }
    fn in_filter(filter: &Filter) -> Option<Misuse<'_>> {
        match filter {
            Filter::Or(filters) | Filter::And(filters) => filters.iter().find_map(in_filter),
            Filter::Atom(FilterAtom::Filter { expr, .. }) => in_filter(expr),
            Filter::Atom(FilterAtom::Test { expr, .. }) => match &**expr {
                Test::Function(function) => in_function(function, false),
                Test::RelQuery(_) | Test::AbsQuery(_) => in_query(expr),
            },
            Filter::Atom(FilterAtom::Comparison(comparison)) => {
                let (left, right) = comparison.vals();
                in_comparable(left).or_else(|| in_comparable(right))
            }
        }
    }
    fn in_comparable(comparable: &Comparable) -> Option<Misuse<'_>> {
        match comparable {
            Comparable::Function(function) => in_function(function, true),
            Comparable::Literal(_) | Comparable::SingularQuery(_) => None,
        }
    }
    fn in_query(test: &Test) -> Option<Misuse<'_>> {
        match test {
            Test::RelQuery(segments) => misuse(segments),
            Test::AbsQuery(query) => misuse(&query.segments),
            Test::Function(_) => None,
        }
    }
    /// `is_value`: it is where a value goes, and not where a yes or a no does.
    fn in_function(function: &TestFunction, is_value: bool) -> Option<Misuse<'_>> {
        let (name, gives_value) = match function {
            TestFunction::Custom(name, _) => return Some(Misuse::Unknown(name)),
            TestFunction::Length(_) => ("length", true),
            TestFunction::Value(_) => ("value", true),
            TestFunction::Count(_) => ("count", true),
            TestFunction::Search(..) => ("search", false),
            TestFunction::Match(..) => ("match", false),
        };
        if gives_value != is_value {
            return Some(Misuse::Given(name));
        }
        match function {
            TestFunction::Custom(..) => None,
            TestFunction::Length(given) => in_value(name, given),
            TestFunction::Value(given) | TestFunction::Count(given) => match given {
                FnArg::Test(test) if !matches!(**test, Test::Function(_)) => in_query(test),
                FnArg::Test(_) | FnArg::Literal(_) | FnArg::Filter(_) => Some(Misuse::Given(name)),
            },
            TestFunction::Search(one, other) | TestFunction::Match(one, other) => {
                in_value(name, one).or_else(|| in_value(name, other))
            }
        }
    }
    /// What is given to `name`, which takes one value.
    fn in_value<'a>(name: &'a str, given: &'a FnArg) -> Option<Misuse<'a>> {
        let segments = match given {
            FnArg::Literal(_) => return None,
            FnArg::Filter(_) => return Some(Misuse::Given(name)),
            FnArg::Test(test) => match &**test {
                Test::Function(function) => return in_function(function, true),
                Test::RelQuery(segments) => segments,
                Test::AbsQuery(query) => &query.segments,
            },
        };
        (!finds_one(segments)).then_some(Misuse::Given(name))
    }
    segments.iter().find_map(in_segment)
}

/// Whether a path can only ever find one value: it only has names and positions.
fn finds_one(segments: &[Segment]) -> bool {
    segments.iter().all(|segment| {
        matches!(
            segment,
            Segment::Selector(Selector::Name(_) | Selector::Index(_))
        )
    })
}

/// A number of the body or of the path. A whole one is compared by every digit.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Number {
    Whole(i128),
    Other(f64),
}

impl Number {
    pub fn of(raw: &[u8]) -> Self {
        let text = str::from_utf8(raw).unwrap_or_default();
        match text.parse() {
            Ok(whole) => Self::Whole(whole),
            Err(_) => Self::Other(text.parse().unwrap_or(f64::NAN)),
        }
    }

    fn float(self) -> f64 {
        match self {
            Self::Whole(whole) => whole as f64,
            Self::Other(other) => other,
        }
    }

    fn compared(self, other: Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Whole(one), Self::Whole(other)) => Some(one.cmp(&other)),
            (one, other) => one.float().partial_cmp(&other.float()),
        }
    }

    /// The order to sort by. `compared` is not one: two whole numbers can be different, and both
    /// the same as a third that has less digits.
    pub fn in_order(self, other: Self) -> Ordering {
        let same = || match (self, other) {
            (Self::Whole(one), Self::Whole(other)) => one.cmp(&other),
            (Self::Whole(_), Self::Other(_)) => Ordering::Less,
            (Self::Other(_), Self::Whole(_)) => Ordering::Greater,
            (Self::Other(_), Self::Other(_)) => Ordering::Equal,
        };
        self.float().total_cmp(&other.float()).then_with(same)
    }
}

/// What is compared.
#[derive(Debug, Clone)]
enum Compared<'a> {
    /// What is not there. It is equal to nothing else.
    Nothing,
    Null,
    Bool(bool),
    Number(Number),
    Text(Cow<'a, str>),
    /// An object or an array of the body.
    Whole(Id),
}

struct Finder<'a> {
    tree: &'a Tree<'a>,
    watch: &'a Watch,
    root: Id,
    /// What each `$…` inside a filter found: it is the same for every value. By where it is in the
    /// path, which does not move meanwhile.
    absolute: RefCell<HashMap<usize, Vec<Id>>>,
    regexes: RefCell<HashMap<(String, bool), Option<Regex>>>,
}

impl<'a> Finder<'a> {
    fn select(&self, segments: &[Segment], from: Id) -> Result<Vec<Id>, NotFound> {
        let mut now = vec![from];
        for segment in segments {
            let mut next = Vec::new();
            for id in now {
                match segment {
                    Segment::Descendant(inner) => {
                        for id in self.tree.whole(id) {
                            self.step(inner, id, &mut next)?;
                        }
                    }
                    Segment::Selector(_) | Segment::Selectors(_) => {
                        self.step(segment, id, &mut next)?;
                    }
                }
            }
            now = next;
        }
        Ok(now)
    }

    fn step(&self, segment: &Segment, id: Id, found: &mut Vec<Id>) -> Result<(), NotFound> {
        match segment {
            // One inside another is not something that a path can say.
            Segment::Descendant(inner) => self.step(inner, id, found),
            Segment::Selector(selector) => self.choose(selector, id, found),
            Segment::Selectors(selectors) => selectors
                .iter()
                .try_for_each(|selector| self.choose(selector, id, found)),
        }
    }

    fn choose(&self, selector: &Selector, id: Id, found: &mut Vec<Id>) -> Result<(), NotFound> {
        self.watch.look()?;
        let tree = self.tree;
        let is_array = tree.kind(id) == Kind::Array;
        match selector {
            Selector::Name(name) => found.extend(tree.named(id, name)),
            Selector::Wildcard => found.extend(tree.children(id)),
            Selector::Index(index) if is_array => found.extend(self.at(id, *index)),
            Selector::Slice(start, end, step) if is_array => {
                let all: Vec<Id> = tree.children(id).collect();
                sliced(&all, *start, *end, step.unwrap_or(1), found);
            }
            Selector::Index(_) | Selector::Slice(..) => {}
            Selector::Filter(filter) => {
                for child in tree.children(id) {
                    if self.passes(filter, child)? {
                        found.push(child);
                    }
                }
            }
        }
        if found.len() > MOST_FOUND {
            return Err(NotFound::TooMany);
        }
        Ok(())
    }

    fn at(&self, id: Id, index: i64) -> Option<Id> {
        if self.tree.kind(id) != Kind::Array {
            return None;
        }
        let from_end = usize::try_from(index.unsigned_abs()).ok()?;
        let index = if index < 0 {
            self.tree.children(id).count().checked_sub(from_end)?
        } else {
            from_end
        };
        self.tree.children(id).nth(index)
    }

    fn passes(&self, filter: &Filter, id: Id) -> Result<bool, NotFound> {
        self.watch.look()?;
        match filter {
            Filter::Or(filters) => {
                for filter in filters {
                    if self.passes(filter, id)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Filter::And(filters) => {
                for filter in filters {
                    if !self.passes(filter, id)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Filter::Atom(FilterAtom::Filter { expr, not }) => Ok(self.passes(expr, id)? != *not),
            Filter::Atom(FilterAtom::Test { expr, not }) => Ok(self.holds(expr, id)? != *not),
            Filter::Atom(FilterAtom::Comparison(comparison)) => self.compares(comparison, id),
        }
    }

    fn holds(&self, test: &Test, id: Id) -> Result<bool, NotFound> {
        match test {
            Test::RelQuery(segments) => Ok(!self.select(segments, id)?.is_empty()),
            Test::AbsQuery(query) => Ok(!self.selected_from_root(&query.segments)?.is_empty()),
            Test::Function(function) => match &**function {
                TestFunction::Match(text, pattern) => self.matches(text, pattern, true, id),
                TestFunction::Search(text, pattern) => self.matches(text, pattern, false, id),
                // They give a value, which is no answer to whether something holds.
                TestFunction::Length(_)
                | TestFunction::Value(_)
                | TestFunction::Count(_)
                | TestFunction::Custom(..) => Ok(false),
            },
        }
    }

    /// What a path that starts at the root finds, once for all the values.
    fn selected_from_root(&self, segments: &[Segment]) -> Result<Vec<Id>, NotFound> {
        let key = segments.as_ptr() as usize;
        if let Some(found) = self.absolute.borrow().get(&key) {
            return Ok(found.clone());
        }
        let found = self.select(segments, self.root)?;
        self.absolute.borrow_mut().insert(key, found.clone());
        Ok(found)
    }

    fn singular(&self, query: &SingularQuery, id: Id) -> Option<Id> {
        let follow = |from: Id, segments: &[SingularQuerySegment]| {
            segments.iter().try_fold(from, |id, segment| match segment {
                SingularQuerySegment::Name(name) => self.tree.named(id, name),
                SingularQuerySegment::Index(index) => self.at(id, *index),
            })
        };
        match query {
            SingularQuery::Current(segments) => follow(id, segments),
            SingularQuery::Root(segments) => {
                let key = segments.as_ptr() as usize;
                if let Some(found) = self.absolute.borrow().get(&key) {
                    return found.first().copied();
                }
                let found = follow(self.root, segments);
                let kept = found.into_iter().collect();
                self.absolute.borrow_mut().insert(key, kept);
                found
            }
        }
    }

    fn compared(&self, id: Id) -> Compared<'a> {
        match self.tree.kind(id) {
            Kind::Object | Kind::Array => Compared::Whole(id),
            Kind::Text => Compared::Text(self.tree.text(id)),
            Kind::Number => Compared::Number(Number::of(self.tree.raw(id))),
            Kind::True => Compared::Bool(true),
            Kind::False => Compared::Bool(false),
            Kind::Null => Compared::Null,
        }
    }

    fn comparable(&self, comparable: &Comparable, id: Id) -> Result<Compared<'a>, NotFound> {
        match comparable {
            Comparable::Literal(literal) => Ok(written(literal)),
            Comparable::SingularQuery(query) => {
                let found = self.singular(query, id);
                Ok(found.map_or(Compared::Nothing, |id| self.compared(id)))
            }
            Comparable::Function(function) => self.given_by(function, id),
        }
    }

    fn given_by(&self, function: &TestFunction, id: Id) -> Result<Compared<'a>, NotFound> {
        let whole = |number: usize| Compared::Number(Number::Whole(number as i128));
        match function {
            TestFunction::Length(given) => Ok(match self.value(given, id)? {
                Compared::Text(text) => whole(text.chars().count()),
                Compared::Whole(id) => whole(self.tree.children(id).count()),
                Compared::Nothing | Compared::Null | Compared::Bool(_) | Compared::Number(_) => {
                    Compared::Nothing
                }
            }),
            TestFunction::Count(given) => Ok(whole(self.nodes(given, id)?.len())),
            TestFunction::Value(given) => self.value(given, id),
            TestFunction::Search(..) | TestFunction::Match(..) | TestFunction::Custom(..) => {
                Ok(Compared::Nothing)
            }
        }
    }

    fn nodes(&self, given: &FnArg, id: Id) -> Result<Vec<Id>, NotFound> {
        match given {
            FnArg::Test(test) => match &**test {
                Test::RelQuery(segments) => self.select(segments, id),
                Test::AbsQuery(query) => self.selected_from_root(&query.segments),
                Test::Function(_) => Ok(Vec::new()),
            },
            FnArg::Literal(_) | FnArg::Filter(_) => Ok(Vec::new()),
        }
    }

    /// The one value of what is given to a function.
    fn value(&self, given: &FnArg, id: Id) -> Result<Compared<'a>, NotFound> {
        match given {
            FnArg::Literal(literal) => Ok(written(literal)),
            FnArg::Test(test) => match &**test {
                Test::Function(function) => self.given_by(function, id),
                Test::RelQuery(_) | Test::AbsQuery(_) => Ok(match *self.nodes(given, id)? {
                    [one] => self.compared(one),
                    _ => Compared::Nothing,
                }),
            },
            FnArg::Filter(_) => Ok(Compared::Nothing),
        }
    }

    fn matches(
        &self,
        text: &FnArg,
        pattern: &FnArg,
        whole: bool,
        id: Id,
    ) -> Result<bool, NotFound> {
        let (Compared::Text(text), Compared::Text(pattern)) =
            (self.value(text, id)?, self.value(pattern, id)?)
        else {
            return Ok(false);
        };
        let key = (pattern.into_owned(), whole);
        if let Some(regex) = self.regexes.borrow().get(&key) {
            return Ok(regex.as_ref().is_some_and(|regex| regex.is_match(&text)));
        }
        let regex = Regex::new(&for_regex(&key.0, whole)).ok();
        let is_match = regex.as_ref().is_some_and(|regex| regex.is_match(&text));
        self.regexes.borrow_mut().insert(key, regex);
        Ok(is_match)
    }

    fn compares(&self, comparison: &Comparison, id: Id) -> Result<bool, NotFound> {
        let (left, right) = comparison.vals();
        let (left, right) = (self.comparable(left, id)?, self.comparable(right, id)?);
        Ok(match comparison {
            Comparison::Eq(..) => self.is_equal(&left, &right)?,
            Comparison::Ne(..) => !self.is_equal(&left, &right)?,
            Comparison::Lt(..) => ordered(&left, &right) == Some(Ordering::Less),
            Comparison::Gt(..) => ordered(&left, &right) == Some(Ordering::Greater),
            Comparison::Lte(..) => {
                ordered(&left, &right) == Some(Ordering::Less) || self.is_equal(&left, &right)?
            }
            Comparison::Gte(..) => {
                ordered(&left, &right) == Some(Ordering::Greater) || self.is_equal(&left, &right)?
            }
        })
    }

    fn is_equal(&self, one: &Compared<'a>, other: &Compared<'a>) -> Result<bool, NotFound> {
        let mut left = Vec::new();
        if !self.is_like(one, other, &mut left) {
            return Ok(false);
        }
        // What is inside of both, without calling itself: a body can have any depth.
        while let Some((one, other)) = left.pop() {
            self.watch.look()?;
            if !self.is_like(&self.compared(one), &self.compared(other), &mut left) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether they are the same, as far as what is right inside them, which goes to `left`.
    fn is_like(&self, one: &Compared<'a>, other: &Compared<'a>, left: &mut Vec<(Id, Id)>) -> bool {
        let tree = self.tree;
        match (one, other) {
            (Compared::Nothing, Compared::Nothing) | (Compared::Null, Compared::Null) => true,
            (Compared::Bool(one), Compared::Bool(other)) => one == other,
            (Compared::Text(one), Compared::Text(other)) => one == other,
            (Compared::Number(_), Compared::Number(_)) => {
                ordered(one, other) == Some(Ordering::Equal)
            }
            (Compared::Whole(one), Compared::Whole(other)) => {
                let (one, other) = (*one, *other);
                if tree.kind(one) != tree.kind(other)
                    || tree.children(one).count() != tree.children(other).count()
                {
                    return false;
                }
                if tree.kind(one) == Kind::Array {
                    left.extend(tree.children(one).zip(tree.children(other)));
                    return true;
                }
                tree.children(one).all(|child| {
                    let same = tree.named(other, &tree.name(child));
                    left.extend(same.map(|same| (child, same)));
                    same.is_some()
                })
            }
            (
                Compared::Nothing
                | Compared::Null
                | Compared::Bool(_)
                | Compared::Number(_)
                | Compared::Text(_)
                | Compared::Whole(_),
                _,
            ) => false,
        }
    }
}

fn ordered(one: &Compared<'_>, other: &Compared<'_>) -> Option<Ordering> {
    match (one, other) {
        (Compared::Number(one), Compared::Number(other)) => one.compared(*other),
        // By their characters, which is the order of their bytes too.
        (Compared::Text(one), Compared::Text(other)) => Some(one.cmp(other)),
        _ => None,
    }
}

fn written<'a>(literal: &Literal) -> Compared<'a> {
    match literal {
        Literal::Int(whole) => Compared::Number(Number::Whole((*whole).into())),
        Literal::Float(other) => Compared::Number(Number::Other(*other)),
        Literal::String(text) => Compared::Text(Cow::Owned(text.clone())),
        Literal::Bool(is) => Compared::Bool(*is),
        Literal::Null => Compared::Null,
    }
}

/// `[start:end:step]`, as RFC 9535 has it in 2.3.4.2.2.
fn sliced(all: &[Id], start: Option<i64>, end: Option<i64>, step: i64, found: &mut Vec<Id>) {
    let length = all.len() as i64;
    let from_start = |at: i64| {
        if at < 0 {
            at.saturating_add(length)
        } else {
            at
        }
    };
    let id = |at: i64| usize::try_from(at).ok().and_then(|at| all.get(at));
    if step > 0 {
        let end = from_start(end.unwrap_or(length)).clamp(0, length);
        let mut at = from_start(start.unwrap_or(0)).clamp(0, length);
        while at < end {
            found.extend(id(at));
            at = at.saturating_add(step);
        }
    } else if step < 0 {
        let end = end.map_or(-1, |end| from_start(end).clamp(-1, length - 1));
        let mut at = start.map_or(length - 1, |start| from_start(start).clamp(-1, length - 1));
        while at > end {
            found.extend(id(at));
            at = at.saturating_add(step);
        }
    }
}

/// A pattern of RFC 9485 as the `regex` crate writes it: there, a `.` is no line end of any
/// kind, and `^` and `$` are only themselves.
fn for_regex(pattern: &str, whole: bool) -> String {
    let mut now = String::with_capacity(pattern.len() + 8);
    let (mut escaped, mut in_class) = (false, false);
    for letter in pattern.chars() {
        match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '.' if !in_class => {
                now.push_str(r"[^\n\r]");
                continue;
            }
            '^' | '$' if !in_class => now.push('\\'),
            _ => {}
        }
        now.push(letter);
    }
    if whole {
        format!(r"\A(?:{now})\z")
    } else {
        now
    }
}

/// The way from the root to what is at `offset` of the text: `$`, `.users`, `[3]`. Together they
/// are a path that finds it, in a body with one value.
pub(super) fn steps_to(tree: &Tree<'_>, offset: usize) -> Option<Vec<String>> {
    let has = |id: &Id| (tree.start_with_name(*id)..tree.place(*id).end).contains(&offset);
    let mut id = tree.roots.iter().copied().find(has)?;
    let mut steps = vec!["$".to_owned()];
    // Each one is after the one that has it: this ends.
    while let Some((index, child)) = tree.children(id).enumerate().find(|(_, id)| has(id)) {
        steps.push(match tree.kind(id) {
            Kind::Object => step_of_name(&tree.name(child)),
            _ => format!("[{index}]"),
        });
        id = child;
    }
    Some(steps)
}

fn step_of_name(name: &str) -> String {
    let is_first =
        |letter: char| letter.is_ascii_alphabetic() || letter == '_' || !letter.is_ascii();
    let is_short = name.starts_with(is_first)
        && name
            .chars()
            .all(|letter| is_first(letter) || letter.is_ascii_digit());
    if is_short {
        return format!(".{name}");
    }
    let mut step = String::from("['");
    for letter in name.chars() {
        match letter {
            '\'' | '\\' => step.extend(['\\', letter]),
            '\n' => step.push_str("\\n"),
            '\r' => step.push_str("\\r"),
            '\t' => step.push_str("\\t"),
            '\u{0}'..'\u{20}' => step.push_str(&format!("\\u{:04x}", u32::from(letter))),
            letter => step.push(letter),
        }
    }
    step + "']"
}
