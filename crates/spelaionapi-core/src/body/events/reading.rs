//! Reading events out of bytes, however they are cut on their way.

use memchr::memchr2;

use super::super::look::essence;

/// The most that is kept of an event, in bytes. The body has the rest.
pub(super) const MOST: usize = 1024 * 1024;

/// The same of its name and of its id, which go in one row with the start of its data.
const MOST_NAME: usize = 200;

/// What a server calls an event when it does not say.
const UNNAMED: &str = "message";

/// The ways that events come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `text/event-stream`, as browsers read it (the HTML standard, 9.2).
    ServerSent,
    /// A JSON on each line.
    Lines,
}

impl Kind {
    /// The one that a `Content-Type` says, if it is one.
    pub fn of(content_type: &str) -> Option<Self> {
        match &*essence(content_type) {
            "text/event-stream" => Some(Self::ServerSent),
            "application/x-ndjson"
            | "application/ndjson"
            | "application/jsonl"
            | "application/x-jsonl"
            | "application/jsonlines"
            | "application/x-jsonlines"
            | "application/stream+json" => Some(Self::Lines),
            _ => None,
        }
    }
}

pub(super) struct Event {
    /// `None`: this kind has none.
    pub name: Option<String>,
    /// Its own. One that it takes from the event before is not said.
    pub id: Option<String>,
    /// Its lines, with a `\n` between them.
    pub data: Vec<u8>,
    /// Whether it had more.
    pub is_cut: bool,
}

/// Bytes that are kept up to `MOST`.
#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    is_cut: bool,
}

impl Kept {
    fn add(&mut self, bytes: &[u8]) {
        if self.is_cut {
            return;
        }
        let room = MOST.saturating_sub(self.bytes.len());
        let mut taken = bytes.len().min(room);
        self.is_cut = taken < bytes.len();
        // Not in the middle of a character, if it is one.
        while self.is_cut && taken > 0 && bytes[taken] & 0b1100_0000 == 0b1000_0000 {
            taken -= 1;
        }
        self.bytes.extend_from_slice(&bytes[..taken]);
    }
}

/// The event that is being read.
#[derive(Default)]
struct Block {
    name: Option<String>,
    id: Option<String>,
    data: Option<Kept>,
}

pub(super) struct Reader {
    kind: Kind,
    /// The line that has not ended.
    line: Kept,
    /// The last byte was a `\r`: a `\n` now is of the same line end.
    after_return: bool,
    /// Whether no line has ended yet: the first one may have a mark of its encoding.
    is_first: bool,
    block: Block,
}

impl Reader {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            line: Kept::default(),
            after_return: false,
            is_first: true,
            block: Block::default(),
        }
    }

    /// Reads what follows, and gives each event that ends in it.
    pub fn read(&mut self, mut bytes: &[u8], mut each: impl FnMut(Event)) {
        while !bytes.is_empty() {
            if std::mem::take(&mut self.after_return) && bytes[0] == b'\n' {
                bytes = &bytes[1..];
                continue;
            }
            let Some(end) = memchr2(b'\n', b'\r', bytes) else {
                self.line.add(bytes);
                return;
            };
            self.line.add(&bytes[..end]);
            self.after_return = bytes[end] == b'\r';
            bytes = &bytes[end + 1..];
            if let Some(event) = self.line_ended() {
                each(event);
            }
        }
    }

    /// The answer ended. A line of JSON needs no line end; server-sent events that were not ended
    /// are not ones, for a browser either.
    pub fn end(&mut self) -> Option<Event> {
        match self.kind {
            Kind::ServerSent => None,
            Kind::Lines => self.line_ended(),
        }
    }

    fn line_ended(&mut self) -> Option<Event> {
        let mut line = std::mem::take(&mut self.line);
        if std::mem::take(&mut self.is_first) && line.bytes.starts_with(b"\xef\xbb\xbf") {
            line.bytes.drain(..3);
        }
        match self.kind {
            Kind::Lines => (!line.bytes.trim_ascii().is_empty()).then_some(Event {
                name: None,
                id: None,
                data: line.bytes,
                is_cut: line.is_cut,
            }),
            Kind::ServerSent if line.bytes.is_empty() => self.block_ended(),
            Kind::ServerSent => {
                self.field(line);
                None
            }
        }
    }

    fn field(&mut self, line: Kept) {
        let Kept { bytes, is_cut } = line;
        let (name, value) = match memchr::memchr(b':', &bytes) {
            Some(at) => (&bytes[..at], &bytes[at + 1..]),
            None => (&bytes[..], &[][..]),
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match name {
            b"event" => self.block.name = Some(shown(value)),
            // As the standard says, one with a zero is no id.
            b"id" if !value.contains(&0) => self.block.id = Some(shown(value)),
            b"data" => {
                match &mut self.block.data {
                    Some(data) => data.add(b"\n"),
                    None => self.block.data = Some(Kept::default()),
                }
                if let Some(data) = &mut self.block.data {
                    data.add(value);
                    data.is_cut |= is_cut;
                }
            }
            // `retry`, a comment (which starts with the colon), and what nobody knows.
            _ => {}
        }
    }

    /// A browser says nothing of an event without data. Here it is listed: whoever looks for why
    /// theirs does not arrive sees it.
    fn block_ended(&mut self) -> Option<Event> {
        let Block { name, id, data } = std::mem::take(&mut self.block);
        if name.is_none() && id.is_none() && data.is_none() {
            return None;
        }
        let name = name.filter(|name| !name.is_empty());
        let data = data.unwrap_or_default();
        Some(Event {
            name: Some(name.unwrap_or_else(|| UNNAMED.to_owned())),
            id: id.filter(|id| !id.is_empty()),
            data: data.bytes,
            is_cut: data.is_cut,
        })
    }
}

/// A name as it is listed: in its row, and not longer than what leaves room for the data.
fn shown(value: &[u8]) -> String {
    let text = String::from_utf8_lossy(value);
    let mut end = text.len().min(MOST_NAME);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = if end < text.len() { "…" } else { "" };
    format!("{}{cut}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Name, id and data.
    type Told = (Option<String>, Option<String>, String);

    fn read(kind: Kind, content: &[u8], piece: usize) -> Vec<Told> {
        let mut reader = Reader::new(kind);
        let mut told = Vec::new();
        for piece in content.chunks(piece) {
            reader.read(piece, |event| {
                let data = String::from_utf8(event.data).unwrap();
                told.push((event.name, event.id, data));
            });
        }
        told
    }

    fn event(name: &str, id: Option<&str>, data: &str) -> Told {
        (
            Some(name.to_owned()),
            id.map(str::to_owned),
            data.to_owned(),
        )
    }

    /// The examples of the HTML standard, and what servers do besides.
    #[test]
    fn events_are_read_as_a_browser_does_however_they_are_cut() {
        for (content, expected) in [
            (
                "data: YHOO\ndata: +2\ndata: 10\n\n",
                vec![event("message", None, "YHOO\n+2\n10")],
            ),
            (
                ": test stream\n\ndata: first event\nid: 1\n\ndata:second event\nid\n\ndata:  third event\n\n",
                vec![
                    event("message", Some("1"), "first event"),
                    event("message", None, "second event"),
                    event("message", None, " third event"),
                ],
            ),
            (
                "data\n\ndata\ndata\n\ndata:",
                vec![event("message", None, ""), event("message", None, "\n")],
            ),
            // Its three line ends, and the mark of an encoding.
            (
                "\u{feff}data: a\r\n\r\ndata: b\r\rdata: c\n\n\r\n",
                vec![
                    event("message", None, "a"),
                    event("message", None, "b"),
                    event("message", None, "c"),
                ],
            ),
            (
                "event: add\ndata: {\"a\": 1}\nretry: 10\nnothing: x\n\nevent:\ndata:: b\n\n",
                vec![
                    event("add", None, "{\"a\": 1}"),
                    event("message", None, ": b"),
                ],
            ),
            // No data: a browser says nothing.
            (
                "event: ping\n\n: only a comment\n\nretry: 5\n\n",
                vec![event("ping", None, "")],
            ),
            ("id: a\0b\ndata: x\n\n", vec![event("message", None, "x")]),
            ("data: half\n", vec![]),
            ("", vec![]),
        ] {
            for piece in [1, 2, 3, 5, 1000] {
                let told = read(Kind::ServerSent, content.as_bytes(), piece);
                assert_eq!(told, expected, "{content:?} in pieces of {piece}");
            }
        }
    }

    #[test]
    fn a_long_name_leaves_room_for_the_data() {
        let name = "é".repeat(150);
        let content = format!("event: {name}\ndata: x\n\n");
        let told = read(Kind::ServerSent, content.as_bytes(), 1000);
        assert_eq!(told, [event(&format!("{}…", "é".repeat(100)), None, "x")]);
    }

    #[test]
    fn a_content_type_says_the_kind() {
        for (content_type, kind) in [
            ("text/event-stream", Some(Kind::ServerSent)),
            ("Text/Event-Stream; charset=utf-8", Some(Kind::ServerSent)),
            ("application/x-ndjson", Some(Kind::Lines)),
            ("application/jsonl;charset=utf-8", Some(Kind::Lines)),
            ("application/json", None),
            ("text/plain", None),
            ("", None),
        ] {
            assert_eq!(Kind::of(content_type), kind, "{content_type}");
        }
    }
}
