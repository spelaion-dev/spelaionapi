//! XML laid out as it is read. A tag starts a line unless there is text beside it, whose spaces
//! may mean something. Only what the layout needs is checked: that every tag ends, and that each
//! thing that is opened is closed.

use super::{Layout, NotFormatted, Out};

/// The longest start that says what a `<` begins.
const CDATA: &[u8] = b"<![CDATA[";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Markup {
    /// `<a>`. Whether it closes itself is known at its end.
    Open {
        quote: Option<u8>,
    },
    /// `</a>`.
    Close,
    /// `<?xml …?>`.
    Instruction,
    Comment,
    /// Text, however it is written.
    Cdata,
    /// `<!DOCTYPE …>`, with how many `[` are open in it.
    Declaration {
        quote: Option<u8>,
        open: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inside {
    /// Between tags, with nothing but spaces so far: they are in `held`.
    Spaces,
    Text,
    /// A `<` and what follows it, in `held`, until they say what it is.
    Start,
    Markup(Markup),
}

/// What was written last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    Nothing,
    Open,
    /// The end of something, or something whole.
    Close,
    Text,
}

pub(super) struct Xml {
    depth: usize,
    inside: Inside,
    last: Last,
    held: Vec<u8>,
    /// The two bytes before this one, in a tag.
    before: [u8; 2],
}

impl Xml {
    pub fn new() -> Self {
        Self {
            depth: 0,
            inside: Inside::Spaces,
            last: Last::Nothing,
            held: Vec::new(),
            before: [0; 2],
        }
    }

    /// What `held` starts. `None`: more of it is needed.
    fn markup(&self) -> Option<Markup> {
        let held = &*self.held;
        let quote = None;
        match held {
            [b'<'] => None,
            [b'<', b'/', ..] => Some(Markup::Close),
            [b'<', b'?', ..] => Some(Markup::Instruction),
            [b'<', b'!', ..] if held == b"<!--" => Some(Markup::Comment),
            [b'<', b'!', ..] if held == CDATA => Some(Markup::Cdata),
            [b'<', b'!', ..] if b"<!--".starts_with(held) || CDATA.starts_with(held) => None,
            [b'<', b'!', ..] => Some(Markup::Declaration { quote, open: 0 }),
            _ => Some(Markup::Open { quote }),
        }
    }

    /// Puts `markup` in its place, and writes its start.
    fn place(&mut self, markup: Markup, to: &mut Out) -> Result<(), NotFormatted> {
        let own_line = match markup {
            Markup::Cdata => false,
            Markup::Close => {
                self.depth = self.depth.checked_sub(1).ok_or(NotFormatted::Malformed)?;
                self.last == Last::Close
            }
            Markup::Open { .. }
            | Markup::Instruction
            | Markup::Comment
            | Markup::Declaration { .. } => matches!(self.last, Last::Open | Last::Close),
        };
        if own_line {
            to.line(self.depth)?;
        }
        to.put(&self.held)?;
        self.inside = Inside::Markup(markup);
        // Nothing of its start can be a part of its end: `<!-->` is not whole.
        self.before = [0; 2];
        Ok(())
    }

    /// Whether `byte` ends `markup`.
    fn ends(&mut self, markup: Markup, byte: u8) -> bool {
        let before = self.before;
        self.before = [before[1], byte];
        let within = |quote: Option<u8>| match quote {
            Some(open) if open == byte => None,
            None if byte == b'"' || byte == b'\'' => Some(byte),
            quote => quote,
        };
        match markup {
            Markup::Close => byte == b'>',
            Markup::Instruction => byte == b'>' && before[1] == b'?',
            Markup::Comment => byte == b'>' && before == *b"--",
            Markup::Cdata => byte == b'>' && before == *b"]]",
            Markup::Open { quote } => {
                let quote = within(quote);
                self.inside = Inside::Markup(Markup::Open { quote });
                byte == b'>' && quote.is_none()
            }
            Markup::Declaration { quote, open } => {
                let quote = within(quote);
                let open = match byte {
                    b'[' if quote.is_none() => open + 1,
                    b']' if quote.is_none() => open.saturating_sub(1),
                    _ => open,
                };
                self.inside = Inside::Markup(Markup::Declaration { quote, open });
                byte == b'>' && quote.is_none() && open == 0
            }
        }
    }

    fn end_markup(&mut self, markup: Markup) {
        self.held.clear();
        self.inside = Inside::Spaces;
        self.last = match markup {
            // `<a/>`: the byte before its `>`.
            Markup::Open { .. } if self.before[0] != b'/' => {
                self.depth += 1;
                Last::Open
            }
            Markup::Cdata => {
                self.inside = Inside::Text;
                Last::Text
            }
            Markup::Open { .. }
            | Markup::Close
            | Markup::Instruction
            | Markup::Comment
            | Markup::Declaration { .. } => Last::Close,
        };
    }
}

impl Layout for Xml {
    fn read(&mut self, block: &[u8], to: &mut Out) -> Result<(), NotFormatted> {
        let mut at = 0;
        while at < block.len() {
            let rest = &block[at..];
            match self.inside {
                Inside::Spaces if rest[0].is_ascii_whitespace() => {
                    self.held.push(rest[0]);
                    at += 1;
                }
                Inside::Spaces if rest[0] == b'<' => {
                    self.held.clear();
                    self.inside = Inside::Start;
                }
                Inside::Spaces => {
                    // There is no text outside of everything.
                    if self.depth == 0 {
                        return Err(NotFormatted::Malformed);
                    }
                    to.put(&self.held)?;
                    self.held.clear();
                    self.inside = Inside::Text;
                    self.last = Last::Text;
                }
                Inside::Text => {
                    let end = memchr::memchr(b'<', rest).unwrap_or(rest.len());
                    to.put(&rest[..end])?;
                    at += end;
                    if end < rest.len() {
                        self.inside = Inside::Start;
                    }
                }
                Inside::Start => {
                    self.held.push(rest[0]);
                    at += 1;
                    if let Some(markup) = self.markup() {
                        self.place(markup, to)?;
                        // `<a>` and `<a/>` may be ending with this very byte.
                        let last = self.held[self.held.len() - 1];
                        match markup {
                            Markup::Open { .. } if last == b'>' || last == b'/' => {
                                return Err(NotFormatted::Malformed);
                            }
                            Markup::Declaration { .. } if self.ends(markup, last) => {
                                self.end_markup(markup);
                            }
                            Markup::Open { .. }
                            | Markup::Close
                            | Markup::Instruction
                            | Markup::Comment
                            | Markup::Cdata
                            | Markup::Declaration { .. } => {}
                        }
                    }
                }
                Inside::Markup(_) => {
                    let mut end = None;
                    for (n, &byte) in rest.iter().enumerate() {
                        let Inside::Markup(markup) = self.inside else {
                            break;
                        };
                        if self.ends(markup, byte) {
                            end = Some((n + 1, markup));
                            break;
                        }
                    }
                    let taken = end.map_or(rest.len(), |(taken, _)| taken);
                    to.put(&rest[..taken])?;
                    at += taken;
                    if let Some((_, markup)) = end {
                        self.end_markup(markup);
                    }
                }
            }
        }
        Ok(())
    }

    fn end(&mut self, _: &mut Out) -> Result<(), NotFormatted> {
        let whole = matches!(self.inside, Inside::Spaces | Inside::Text)
            && self.depth == 0
            && self.last != Last::Nothing;
        if whole {
            Ok(())
        } else {
            Err(NotFormatted::Malformed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{by_bytes, laid_out};
    use super::super::{Format, NotFormatted};
    use super::Xml;

    fn made(content: &str) -> Result<String, NotFormatted> {
        let made = laid_out(Format::Xml, content);
        assert_eq!(by_bytes(Xml::new(), content), made, "{content}");
        made
    }

    #[test]
    fn each_tag_has_its_line_unless_there_is_text_beside_it() {
        let content = "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY e \"]>\">]><a x='1>2'><!-- <b> -->\
                       <b/><c>  text </c>\n\n<d></d><e><f y=\"/\">1</f><f>2</f></e></a>\n";
        let expected = "<?xml version=\"1.0\"?>
<!DOCTYPE a [<!ENTITY e \"]>\">]>
<a x='1>2'>
  <!-- <b> -->
  <b/>
  <c>  text </c>
  <d></d>
  <e>
    <f y=\"/\">1</f>
    <f>2</f>
  </e>
</a>";
        assert_eq!(made(content).unwrap(), expected);
        assert_eq!(made(expected).unwrap(), expected, "again");
    }

    #[test]
    fn text_with_tags_in_it_keeps_its_spaces() {
        for content in [
            "<p>one <b>two</b> three <i/>\n four</p>",
            "<p><![CDATA[ <a> ]] ]]> after</p>",
            "<p>\n  a &amp; b\n</p>",
        ] {
            assert_eq!(made(content).unwrap(), content);
        }
    }

    #[test]
    fn what_is_not_xml_is_not_laid_out() {
        for content in [
            "",
            "text",
            "<a>",
            "</a>",
            "<a></a></a>",
            "<a",
            "<a x='></a>",
            "<!-->",
            "<!-- a --",
            "<a><![CDATA[ </a>",
            "<>",
            "<a/>text",
            "{\"a\": 1}",
        ] {
            assert_eq!(made(content), Err(NotFormatted::Malformed), "{content:?}");
        }
    }
}
