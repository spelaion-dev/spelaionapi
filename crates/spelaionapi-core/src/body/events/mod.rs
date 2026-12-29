//! An answer that comes as a stream, one event at a time: server-sent events, or a JSON on each
//! line. What has come is read here while the rest comes. Besides the body as it came there are
//! two texts, which are bodies too: the list of the events, each with when it came and its name,
//! and the text that a language model says in them, joined.

mod joined;
mod reading;

use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{Body, Found, SearchText, Start, WINDOW, Writer};
use joined::piece_of;
use reading::{Event, Reader};

pub(crate) use reading::Kind;

/// What the list keeps of each event, in the order they are in: where its rows start, and how
/// much of the first one is not its data. In a body as any other, so that a long stream does not
/// fill the memory.
const ENTRY: usize = 12;

/// The widest that the names are lined up at. A longer one moves its own data.
const WIDEST: usize = 28;

/// How many events are looked at before giving up on a text in them.
const LOOKED_AT: u64 = 500;

/// The events of an answer, as they come and once they have. Its clones are the same ones.
#[derive(Clone)]
pub struct Events {
    so_far: Arc<Mutex<SoFar>>,
}

struct SoFar {
    reader: Reader,
    /// When the answer started. `None`: it is not known when each event came.
    since: Option<Instant>,
    /// As it came, out of its encoding.
    raw: Writer,
    list: Writer,
    entries: Writer,
    count: u64,
    /// The widest name until now.
    width: usize,
    joined: Joined,
    /// Whether nothing more is taken.
    is_closed: bool,
}

/// The text of a language model's answer.
enum Joined {
    /// Nothing says yet that it is one.
    LookedFor,
    Found(Writer),
    /// It is not one, or nobody asked for it.
    None,
}

/// How long a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub length: u64,
    pub rows: u64,
}

/// How much has come, all of it at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// How many events.
    pub count: u64,
    /// The body as it came.
    pub raw: Size,
    /// The list of the events.
    pub list: Size,
    /// The text of a language model. `None`: there is nothing of one.
    pub joined: Option<Size>,
}

/// A row of the list of events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRow {
    /// The event's number, from 1. `None`: it goes on with the one of the row before it.
    pub number: Option<u64>,
    /// How much of the text is when it came, its name and its id, as UTF-16 counts it. The rest
    /// is its data.
    pub heading: usize,
    pub text: String,
}

/// What it holds may be secret: `Debug` counts it.
impl fmt::Debug for Events {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Events")
            .field("count", &self.so_far().count)
            .finish_non_exhaustive()
    }
}

impl Events {
    /// The ones of an answer that has just started.
    pub(crate) fn new(kind: Kind) -> Self {
        Self::with(kind, Some(Instant::now()), Joined::LookedFor)
    }

    /// The ones of an answer that came some other time, and is all here. It is not known when each
    /// one came. The text in them is not joined: what is kept of an answer has its secrets taken
    /// out piece by piece, and one that was cut into several events would be whole again.
    pub(crate) fn past(kind: Kind, body: &Body) -> io::Result<Self> {
        let events = Self::with(kind, None, Joined::None);
        let mut at = 0;
        while at < body.len() {
            let block = body.bytes(at, super::BLOCK)?;
            at += block.len() as u64;
            events.write(&block)?;
        }
        events.end()?;
        Ok(events)
    }

    fn with(kind: Kind, since: Option<Instant>, joined: Joined) -> Self {
        let so_far = SoFar {
            reader: Reader::new(kind),
            since,
            raw: Writer::new(),
            list: Writer::new(),
            entries: Writer::new(),
            count: 0,
            width: 0,
            joined,
            is_closed: false,
        };
        Self {
            so_far: Arc::new(Mutex::new(so_far)),
        }
    }

    fn so_far(&self) -> MutexGuard<'_, SoFar> {
        self.so_far.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes what has just come. Once it is closed, nothing.
    pub(super) fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut so_far = self.so_far();
        if so_far.is_closed {
            return Ok(());
        }
        so_far.raw.write(bytes)?;
        let mut events = Vec::new();
        so_far.reader.read(bytes, |event| events.push(event));
        so_far.add(events)
    }

    /// The server ended it: what it left without its end may be one more.
    pub(crate) fn end(&self) -> io::Result<()> {
        let mut so_far = self.so_far();
        if so_far.is_closed {
            return Ok(());
        }
        so_far.is_closed = true;
        let last = so_far.reader.end();
        so_far.add(last)
    }

    /// Nothing more is taken: it is left as it is.
    pub(crate) fn close(&self) {
        self.so_far().is_closed = true;
    }

    pub fn sizes(&self) -> Sizes {
        let so_far = self.so_far();
        Sizes {
            count: so_far.count,
            raw: so_far.raw.size(),
            list: so_far.list.size(),
            joined: match &so_far.joined {
                Joined::Found(text) => Some(text.size()),
                Joined::LookedFor | Joined::None => None,
            },
        }
    }

    /// The body as it came, until now.
    pub fn raw(&self) -> Body {
        self.so_far().raw.so_far()
    }

    /// What a language model says in them until now, joined. `None`: there is nothing of one.
    pub fn joined(&self) -> Option<Body> {
        match &self.so_far().joined {
            Joined::Found(text) => Some(text.so_far()),
            Joined::LookedFor | Joined::None => None,
        }
    }

    /// Looks for a text in the list.
    pub fn find(&self, text: &SearchText, start: Start) -> io::Result<Option<Found>> {
        let list = self.so_far().list.so_far();
        list.find(text, start)
    }

    /// Up to `count` rows of the list from the row `first`, counted from 0. Fewer at the end.
    pub fn window(&self, first: u64, count: usize) -> io::Result<Vec<EventRow>> {
        let (list, entries) = {
            let so_far = self.so_far();
            (so_far.list.so_far(), so_far.entries.so_far())
        };
        let spans = list.spans(first, count.min(WINDOW))?;
        let Some(start) = spans.first().map(|span| span.start) else {
            return Ok(Vec::new());
        };
        let rows = list.window(first, count)?;
        let mut at = first_entry(&entries, start)?;
        let mut next = entry(&entries, at)?;
        let mut told = Vec::with_capacity(rows.len());
        for (span, row) in spans.iter().zip(rows) {
            let starts = next.filter(|(start, _)| *start == span.start);
            if let Some((_, heading)) = starts {
                at += 1;
                next = entry(&entries, at)?;
                told.push(EventRow {
                    number: Some(at),
                    heading: heading as usize,
                    text: row.text,
                });
            } else {
                told.push(EventRow {
                    number: None,
                    heading: 0,
                    text: row.text,
                });
            }
        }
        Ok(told)
    }
}

/// The entry `at`, from 0: where its rows start, and how long its heading is.
fn entry(entries: &Body, at: u64) -> io::Result<Option<(u64, u32)>> {
    let bytes = entries.bytes(at * ENTRY as u64, ENTRY)?;
    let Some((start, heading)) = bytes.split_first_chunk::<8>() else {
        return Ok(None);
    };
    let heading = heading.first_chunk::<4>().copied().unwrap_or_default();
    Ok(Some((
        u64::from_le_bytes(*start),
        u32::from_le_bytes(heading),
    )))
}

/// The first entry that does not start before `offset`.
fn first_entry(entries: &Body, offset: u64) -> io::Result<u64> {
    let (mut from, mut to) = (0, entries.len() / ENTRY as u64);
    while from < to {
        let middle = from + (to - from) / 2;
        if entry(entries, middle)?.is_some_and(|(start, _)| start < offset) {
            from = middle + 1;
        } else {
            to = middle;
        }
    }
    Ok(from)
}

impl SoFar {
    /// The ones that came together are written together: each may go to a file, and there can be
    /// very many.
    fn add(&mut self, events: impl IntoIterator<Item = Event>) -> io::Result<()> {
        let at = self.since.map(|since| since.elapsed());
        let (mut list, mut entries) = (Vec::new(), Vec::new());
        for event in events {
            self.count += 1;
            self.join(&event)?;
            let heading = self.heading(&event, at);
            let units = heading.encode_utf16().count();
            // A heading has what its row can hold at the most.
            let units = u32::try_from(units).unwrap_or(u32::MAX);
            let start = self.list.length + list.len() as u64;
            entries.extend_from_slice(&start.to_le_bytes());
            entries.extend_from_slice(&units.to_le_bytes());
            list.extend_from_slice(heading.as_bytes());
            list.extend_from_slice(&event.data);
            if event.is_cut {
                list.extend_from_slice("…".as_bytes());
            }
            list.push(b'\n');
        }
        if list.is_empty() {
            return Ok(());
        }
        self.list.write(&list)?;
        self.entries.write(&entries)
    }

    /// `0:01.204  message  id 7  `
    fn heading(&mut self, event: &Event, at: Option<Duration>) -> String {
        let mut heading = String::new();
        if let Some(at) = at {
            let (minutes, seconds) = (at.as_secs() / 60, at.as_secs() % 60);
            let thousandths = at.subsec_millis();
            heading += &format!("{minutes}:{seconds:02}.{thousandths:03}  ");
        }
        if let Some(name) = &event.name {
            let width = name.chars().count();
            self.width = self.width.max(width.min(WIDEST));
            heading += &format!("{name:<0$}  ", self.width);
        }
        if let Some(id) = &event.id {
            heading += &format!("id {id}  ");
        }
        heading
    }

    fn join(&mut self, event: &Event) -> io::Result<()> {
        let text = match &self.joined {
            Joined::None => return Ok(()),
            Joined::LookedFor if self.count > LOOKED_AT => {
                self.joined = Joined::None;
                return Ok(());
            }
            Joined::LookedFor | Joined::Found(_) if event.is_cut => return Ok(()),
            Joined::LookedFor | Joined::Found(_) => piece_of(&event.data),
        };
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return Ok(());
        };
        if let Joined::LookedFor = self.joined {
            self.joined = Joined::Found(Writer::of_prose());
        }
        match &mut self.joined {
            Joined::Found(joined) => joined.write(text.as_bytes()),
            Joined::LookedFor | Joined::None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(kind: Kind, content: &str, piece: usize) -> Events {
        let events = Events::new(kind);
        for piece in content.as_bytes().chunks(piece) {
            events.write(piece).unwrap();
        }
        events
    }

    /// Each row, without when it came.
    fn rows(events: &Events) -> Vec<(Option<u64>, String, String)> {
        let rows = events.window(0, 1000).unwrap();
        let shown = rows.into_iter().map(|row| {
            let units: Vec<u16> = row.text.encode_utf16().collect();
            let (heading, data) = units.split_at(row.heading);
            let heading = String::from_utf16(heading).unwrap();
            let heading = heading.split_once("  ").map_or("", |(_, rest)| rest);
            (
                row.number,
                heading.to_owned(),
                String::from_utf16(data).unwrap(),
            )
        });
        shown.collect()
    }

    #[test]
    fn each_event_is_listed_with_its_name_its_id_and_all_its_data() {
        let long = "x".repeat(1500);
        let content = format!(
            "event: greeting\nid: 1\ndata: Hello\n\ndata: a\ndata:\ndata: ñ\n\n\
             event: é\ndata: {long}\n\nevent: last\n\ndata: half"
        );
        for piece in [1, 7, 10_000] {
            let events = of(Kind::ServerSent, &content, piece);
            let sizes = events.sizes();
            assert_eq!(sizes.count, 4);
            let rows = rows(&events);
            assert_eq!(rows.len() as u64, sizes.list.rows);
            let short: Vec<_> = rows
                .iter()
                .map(|(number, heading, data)| (*number, &**heading, data.len()))
                .collect();
            let first = 1024 - "0:00.000  é         ".len();
            assert_eq!(
                short,
                [
                    (Some(1), "greeting  id 1  ", 5),
                    (Some(2), "message   ", 1),
                    (None, "", 0),
                    (None, "", 2),
                    (Some(3), "é         ", first),
                    (None, "", 1500 - first),
                    (Some(4), "last      ", 0),
                ]
            );
        }
    }

    #[test]
    fn a_window_of_a_long_list_is_that_part_of_it() {
        let mut content = String::new();
        for number in 0..3000 {
            content += &format!("id: {number}\n");
            for line in 0..=number % 3 {
                content += &format!("data: {number}.{line}\n");
            }
            content += "\n";
        }
        let events = of(Kind::ServerSent, &content, 5000);
        assert_eq!(events.sizes().count, 3000);
        let listed = events.sizes().list.rows;
        assert_eq!(listed, 6000);
        let mut whole = Vec::new();
        while (whole.len() as u64) < listed {
            whole.extend(events.window(whole.len() as u64, 1000).unwrap());
        }
        let numbers: Vec<u64> = whole.iter().filter_map(|row| row.number).collect();
        assert!(numbers.into_iter().eq(1..=3000));
        for first in [0, 1, 2, 255, 256, 257, 3001, 5990] {
            let end = (first + 20).min(whole.len());
            assert_eq!(events.window(first as u64, 20).unwrap(), whole[first..end]);
        }
        assert!(events.window(6000, 20).unwrap().is_empty());

        let text = SearchText::new("2999.2", false).unwrap();
        let found = events.find(&text, Start::Top).unwrap().unwrap();
        assert_eq!(found.row, 5999);
    }

    #[test]
    fn a_json_on_each_line_is_an_event_and_the_last_one_may_have_no_end() {
        let content = "{\"a\":1}\r\n\n  \n{\"a\":2}\n{\"a\":3}";
        for piece in [1, 1000] {
            let events = of(Kind::Lines, content, piece);
            assert_eq!(events.sizes().count, 2);
            events.end().unwrap();
            let data: Vec<String> = rows(&events).into_iter().map(|row| row.2).collect();
            assert_eq!(data, ["{\"a\":1}", "{\"a\":2}", "{\"a\":3}"]);
            assert_eq!(events.raw().bytes(0, 100).unwrap(), content.as_bytes());
        }
    }

    #[test]
    fn what_is_closed_takes_nothing_more() {
        let events = of(Kind::ServerSent, "data: 1\n\ndata: 2\n", 100);
        let same = events.clone();
        events.close();
        same.write(b"\n\ndata: 3\n\n").unwrap();
        same.end().unwrap();
        assert_eq!(same.sizes().count, 1);
        assert_eq!(events.raw().len(), 17);
    }

    #[test]
    fn one_from_before_does_not_say_when_nor_joins_what_was_cut() {
        let chunk = |text: &str| {
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n")
        };
        let content = chunk("sec") + &chunk("ret");
        let live = of(Kind::ServerSent, &content, 100);
        let joined = live.joined().unwrap();
        assert_eq!(joined.bytes(0, 100).unwrap(), b"secret");

        let body = Body::of(content.as_bytes()).unwrap();
        let past = Events::past(Kind::ServerSent, &body).unwrap();
        assert_eq!(past.sizes().count, 2);
        assert!(past.joined().is_none());
        let first = &past.window(0, 1).unwrap()[0];
        assert!(first.text.starts_with("message  {"), "{}", first.text);
    }

    #[test]
    fn a_text_is_not_looked_for_for_ever() {
        let content = "data: {}\n\n".repeat(600)
            + "data: {\"choices\":[{\"delta\":{\"content\":\"late\"}}]}\n\n";
        assert!(of(Kind::ServerSent, &content, 5000).joined().is_none());
    }

    /// Its data is not kept in memory until its end, whatever it weighs.
    #[test]
    fn an_event_that_is_too_long_is_listed_cut_and_is_whole_in_the_body() {
        let long = "x".repeat(reading::MOST + 10);
        let content = format!("data: {long}\ndata: more\n\ndata: next\n\n");
        let events = of(Kind::ServerSent, &content, 64 * 1024);
        assert_eq!(events.sizes().count, 2);
        let listed = events.sizes().list.rows;
        let end = rows_from(&events, listed - 2);
        assert!(end[0].text.ends_with("x…"), "{:?}", end[0]);
        assert!(end[1].text.ends_with("next"));
        assert_eq!(events.raw().len(), content.len() as u64);
    }

    fn rows_from(events: &Events, first: u64) -> Vec<EventRow> {
        events.window(first, 10).unwrap()
    }
}
