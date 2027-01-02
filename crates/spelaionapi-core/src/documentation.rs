//! The documentation of a request or a folder: its `description`, read as Markdown (ADR-015), CommonMark with
//! tables. A team's text is somebody else's, so what it says is given as parts that whoever shows
//! them draws, and never as HTML: that of the text is text too. What a link or a picture names is
//! only its address, and nothing here asks for it.
//!
//! How deep the parts go and how many they are have a limit, whatever the text says.

mod addresses;
mod pictures;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag};

pub use addresses::{Address, web_address};
pub use pictures::{NoPicture, of_a_server, of_the_repository};

/// How many bytes of a text are read, and how many parts are made of them: a page that draws more
/// does not answer.
const LONGEST: usize = 256 * 1024;
const MOST: usize = 20_000;
/// How many parts are inside one another. What is deeper is in the last of them.
const DEEPEST: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documentation {
    pub blocks: Vec<Block>,
    /// Whether it says more than what is in them.
    pub is_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        /// From 1 to 6.
        level: u8,
        inside: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Quote(Vec<Block>),
    List {
        /// The number of the first one; `None` when they have no numbers.
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Code(String),
    Table {
        sides: Vec<Side>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Rule,
}

/// Where the text of a column goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Usual,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Link {
        /// As it is written, whatever it is.
        address: String,
        inside: Vec<Inline>,
    },
    Picture {
        address: String,
        /// What it says instead of it.
        text: String,
    },
    LineEnd,
}

/// What `text` says.
pub fn read(text: &str) -> Documentation {
    let end = text.floor_char_boundary(LONGEST);
    let mut is_cut = end < text.len();
    let mut open = vec![Open::new(What::Plain)];
    for (at, event) in Parser::new_ext(&text[..end], Options::ENABLE_TABLES).enumerate() {
        if at == MOST {
            is_cut = true;
            break;
        }
        match event {
            Event::Start(tag) => {
                let is_deep = open.len() >= DEEPEST;
                let what = open.last().map(|into| What::of(tag, &into.what, is_deep));
                open.extend(what.map(Open::new));
            }
            Event::End(_) => close(&mut open),
            event => {
                if let Some(now) = open.last_mut() {
                    now.add(event);
                }
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    let all = open.pop();
    Documentation {
        blocks: all.map(Open::into_blocks).unwrap_or_default(),
        is_cut,
    }
}

/// What a part that is not closed yet is.
enum What {
    /// What is in it goes as it is: a paragraph, and what is too deep to be anything else.
    Plain,
    /// The same in a line.
    PlainInLine,
    Heading(u8),
    Quote,
    List(Option<u64>),
    Item,
    Code,
    Table(Vec<Side>),
    Head,
    Row,
    Cell,
    Emphasis,
    Strong,
    Link(String),
    Picture(String),
}

impl What {
    /// `into` is what it is in.
    fn of(tag: Tag<'_>, into: &Self, is_deep: bool) -> Self {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => Self::Plain,
            Tag::Heading { level, .. } => Self::Heading(level as u8),
            Tag::CodeBlock(CodeBlockKind::Fenced(_) | CodeBlockKind::Indented) => Self::Code,
            Tag::Link { dest_url, .. } => Self::Link(dest_url.into_string()),
            Tag::Image { dest_url, .. } => Self::Picture(dest_url.into_string()),
            // What is part of another one goes with it, however deep.
            Tag::Item if matches!(into, Self::List(_)) => Self::Item,
            Tag::TableHead if matches!(into, Self::Table(_)) => Self::Head,
            Tag::TableRow if matches!(into, Self::Table(_)) => Self::Row,
            Tag::TableCell if matches!(into, Self::Head | Self::Row) => Self::Cell,
            Tag::BlockQuote(_) if !is_deep => Self::Quote,
            Tag::List(start) if !is_deep => Self::List(start),
            Tag::Table(sides) if !is_deep => {
                Self::Table(sides.into_iter().map(Side::from).collect())
            }
            Tag::Emphasis if !is_deep => Self::Emphasis,
            Tag::Strong if !is_deep => Self::Strong,
            Tag::BlockQuote(_)
            | Tag::List(_)
            | Tag::Item
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableRow
            | Tag::TableCell => Self::Plain,
            Tag::Emphasis | Tag::Strong => Self::PlainInLine,
            // None of these is read: each is an extension.
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_) => Self::Plain,
            Tag::Strikethrough | Tag::Superscript | Tag::Subscript => Self::PlainInLine,
        }
    }
}

impl From<Alignment> for Side {
    fn from(side: Alignment) -> Self {
        match side {
            Alignment::None => Self::Usual,
            Alignment::Left => Self::Left,
            Alignment::Center => Self::Center,
            Alignment::Right => Self::Right,
        }
    }
}

/// A part that is not closed yet, and what is in it.
struct Open {
    what: What,
    blocks: Vec<Block>,
    inlines: Vec<Inline>,
    /// Of a list.
    items: Vec<Vec<Block>>,
    /// Of a row, and of a table those of its head.
    cells: Vec<Vec<Inline>>,
    rows: Vec<Vec<Vec<Inline>>>,
}

impl Open {
    fn new(what: What) -> Self {
        Self {
            what,
            blocks: Vec::new(),
            inlines: Vec::new(),
            items: Vec::new(),
            cells: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn add(&mut self, event: Event<'_>) {
        match event {
            Event::Text(text) | Event::InlineHtml(text) => self.add_text(&text),
            // Each line of it is one.
            Event::Html(text) => {
                for line in text.split_inclusive('\n') {
                    self.add_text(line.trim_end_matches(['\r', '\n']));
                    if line.ends_with('\n') {
                        self.inlines.push(Inline::LineEnd);
                    }
                }
            }
            Event::Code(text) => self.inlines.push(Inline::Code(text.into_string())),
            Event::SoftBreak => self.add_text("\n"),
            Event::HardBreak => self.inlines.push(Inline::LineEnd),
            Event::Rule => self.add_block(Block::Rule),
            // `read` has the first two, and the others are extensions that are not read.
            Event::Start(_)
            | Event::End(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_) => {}
        }
    }

    fn add_text(&mut self, text: &str) {
        if let Some(Inline::Text(before)) = self.inlines.last_mut() {
            before.push_str(text);
        } else if !text.is_empty() {
            self.inlines.push(Inline::Text(text.to_owned()));
        }
    }

    fn add_block(&mut self, block: Block) {
        self.end_paragraph();
        self.blocks.push(block);
    }

    /// The text of an item of a list may be in no paragraph.
    fn end_paragraph(&mut self) {
        let mut inlines = std::mem::take(&mut self.inlines);
        while matches!(inlines.last(), Some(Inline::LineEnd)) {
            inlines.pop();
        }
        if !inlines.is_empty() {
            self.blocks.push(Block::Paragraph(inlines));
        }
    }

    fn into_blocks(mut self) -> Vec<Block> {
        self.end_paragraph();
        self.blocks
    }
}

/// Closes the last one, which goes in the one before.
fn close(open: &mut Vec<Open>) {
    let Some(part) = open.pop() else {
        return;
    };
    let Some(into) = open.last_mut() else {
        open.push(part);
        return;
    };
    match part.what {
        What::Plain => {
            into.end_paragraph();
            into.blocks.extend(part.into_blocks());
        }
        What::PlainInLine => into.inlines.extend(part.inlines),
        What::Heading(level) => into.add_block(Block::Heading {
            level,
            inside: part.inlines,
        }),
        What::Quote => into.add_block(Block::Quote(part.into_blocks())),
        What::List(start) => into.add_block(Block::List {
            start,
            items: part.items,
        }),
        What::Item => into.items.push(part.into_blocks()),
        What::Code => {
            let text = plain(&part.inlines);
            let text = text.strip_suffix('\n').unwrap_or(&text);
            into.add_block(Block::Code(text.to_owned()));
        }
        What::Table(sides) => into.add_block(Block::Table {
            sides,
            head: part.cells,
            rows: part.rows,
        }),
        What::Head => into.cells = part.cells,
        What::Row => into.rows.push(part.cells),
        What::Cell => into.cells.push(part.inlines),
        What::Emphasis => into.inlines.push(Inline::Emphasis(part.inlines)),
        What::Strong => into.inlines.push(Inline::Strong(part.inlines)),
        What::Link(address) => into.inlines.push(Inline::Link {
            address,
            inside: part.inlines,
        }),
        What::Picture(address) => into.inlines.push(Inline::Picture {
            address,
            text: plain(&part.inlines),
        }),
    }
}

/// `inlines` with nothing of how they look.
fn plain(inlines: &[Inline]) -> String {
    let text = |inline: &Inline| match inline {
        Inline::Text(text) | Inline::Code(text) | Inline::Picture { text, .. } => text.clone(),
        Inline::Emphasis(inside) | Inline::Strong(inside) | Inline::Link { inside, .. } => {
            plain(inside)
        }
        Inline::LineEnd => "\n".to_owned(),
    };
    inlines.iter().map(text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Inline {
        Inline::Text(text.to_owned())
    }

    fn paragraph(says: &str) -> Block {
        Block::Paragraph(vec![text(says)])
    }

    fn blocks(text: &str) -> Vec<Block> {
        let read = read(text);
        assert!(!read.is_cut, "{text}");
        read.blocks
    }

    /// How many parts are inside one another.
    fn depth(blocks: &[Block]) -> usize {
        let inside = |block: &Block| match block {
            Block::Quote(blocks) => depth(blocks),
            Block::List { items, .. } => items.iter().map(|one| depth(one)).max().unwrap_or(0),
            Block::Heading { inside, .. } | Block::Paragraph(inside) => depth_in_line(inside),
            Block::Table { .. } | Block::Code(_) | Block::Rule => 0,
        };
        1 + blocks.iter().map(inside).max().unwrap_or(0)
    }

    fn depth_in_line(inlines: &[Inline]) -> usize {
        let inside = |inline: &Inline| match inline {
            Inline::Emphasis(inside) | Inline::Strong(inside) | Inline::Link { inside, .. } => {
                depth_in_line(inside)
            }
            Inline::Text(_) | Inline::Code(_) | Inline::Picture { .. } | Inline::LineEnd => 0,
        };
        1 + inlines.iter().map(inside).max().unwrap_or(0)
    }

    /// The example of ADR-015.
    #[test]
    fn a_description_is_read_with_its_table_and_its_picture() {
        let says = "Creates an order and **charges it**. Send the same `Idempotency-Key`.\n\n\
                    | Status | Means |\n|---|:-:|\n| 201 | Created |\n| 409 |\n\n\
                    ![How an *order* moves](../pictures/order-states.png)\n";
        let expected = [
            Block::Paragraph(vec![
                text("Creates an order and "),
                Inline::Strong(vec![text("charges it")]),
                text(". Send the same "),
                Inline::Code("Idempotency-Key".into()),
                text("."),
            ]),
            Block::Table {
                sides: vec![Side::Usual, Side::Center],
                head: vec![vec![text("Status")], vec![text("Means")]],
                rows: vec![
                    vec![vec![text("201")], vec![text("Created")]],
                    vec![vec![text("409")], vec![]],
                ],
            },
            Block::Paragraph(vec![Inline::Picture {
                address: "../pictures/order-states.png".into(),
                text: "How an order moves".into(),
            }]),
        ];
        assert_eq!(blocks(says), expected);
    }

    #[test]
    fn each_part_is_what_it_is() {
        let says = "## Two *b*\n\n3. one\n4. two\n\n   more\n\n- a\n  - b\n\n> said\n\n\
                    ```json\n{\n  \"a\": 1\n}\n```\n\n---\n\na  \nb\nc &amp; {{base_url}}\n";
        let list = |start, items| Block::List { start, items };
        let expected = [
            Block::Heading {
                level: 2,
                inside: vec![text("Two "), Inline::Emphasis(vec![text("b")])],
            },
            list(
                Some(3),
                vec![
                    vec![paragraph("one")],
                    vec![paragraph("two"), paragraph("more")],
                ],
            ),
            list(
                None,
                vec![vec![paragraph("a"), list(None, vec![vec![paragraph("b")]])]],
            ),
            Block::Quote(vec![paragraph("said")]),
            Block::Code("{\n  \"a\": 1\n}".into()),
            Block::Rule,
            Block::Paragraph(vec![
                text("a"),
                Inline::LineEnd,
                text("b\nc & {{base_url}}"),
            ]),
        ];
        assert_eq!(blocks(says), expected);
        assert_eq!(blocks(""), []);
    }

    /// It is given as text: whoever shows it has nothing that could run.
    #[test]
    fn html_is_text() {
        let html = "<script>alert(1)</script>\n\n<div onclick=x>\n<img src=x onerror=alert(1)>\n";
        let lines = vec![
            text("<div onclick=x>"),
            Inline::LineEnd,
            text("<img src=x onerror=alert(1)>"),
        ];
        let expected = [
            paragraph("<script>alert(1)</script>"),
            Block::Paragraph(lines),
        ];
        assert_eq!(blocks(html), expected);
        let in_a_line = "a <b onclick=x>b</b> c";
        assert_eq!(blocks(in_a_line), [paragraph(in_a_line)]);
    }

    #[test]
    fn a_link_has_its_address_as_it_is_written() {
        for (says, address) in [
            ("[a](https://a.test/?b=1&c=2)", "https://a.test/?b=1&c=2"),
            ("[a](javascript:alert(1))", "javascript:alert(1)"),
            ("[a](<{{base_url}}/x y>)", "{{base_url}}/x y"),
            ("[a][1]\n\n[1]: file:///etc/passwd", "file:///etc/passwd"),
        ] {
            let link = Inline::Link {
                address: address.into(),
                inside: vec![text("a")],
            };
            assert_eq!(blocks(says), [Block::Paragraph(vec![link])], "{says}");
        }
    }

    #[test]
    fn a_text_written_to_fill_the_memory_has_an_end() {
        let many = 20_000;
        let steps: String = (0..300)
            .map(|n| format!("{}- a\n", " ".repeat(n * 2)))
            .collect();
        for deep in [
            format!("{}a", ">".repeat(many)),
            format!("{}a", "- ".repeat(many)),
            format!(
                "{}a{}",
                "*a **b ".repeat(many / 10),
                "***".repeat(many / 10)
            ),
            format!("{}a{}", "![".repeat(many), "](b)".repeat(many)),
            steps,
        ] {
            let read = read(&deep);
            assert!(depth(&read.blocks) <= 2 * DEEPEST, "{}", &deep[..20]);
        }
        // Each row would have as many cells as the head has.
        let (head, line) = ("|a".repeat(5_000), "|-".repeat(5_000));
        let wide = read(&format!("{head}|\n{line}|\n{}", "|b\n".repeat(5_000)));
        assert!(wide.is_cut);
        let Some(Block::Table { rows, .. }) = wide.blocks.first() else {
            panic!("it is no table");
        };
        assert!(rows.iter().map(Vec::len).sum::<usize>() < MOST);
    }

    #[test]
    fn what_is_too_deep_is_still_there() {
        let read = read(&format!("{0}- one\n{0}- *two*\n", "> ".repeat(DEEPEST + 5)));
        let all = format!("{read:?}");
        assert!(all.contains("one") && all.contains("two"), "{all}");
        assert!(!all.contains("List"), "{all}");
    }

    #[test]
    fn of_a_long_text_only_the_start_is_read() {
        let long = "ñ".repeat(LONGEST);
        let read = read(&long);
        assert!(read.is_cut);
        assert_eq!(read.blocks, [paragraph(&long[..LONGEST])]);
    }
}
