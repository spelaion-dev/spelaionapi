//! What a body can be shown as, besides the text it is: said by its `Content-Type`, or by how it
//! starts when that says nothing. A page of HTML is text, and so is an SVG, which can hold one:
//! drawing them is another thing (`drawing`), only for who asks for it.

use std::io;

use super::Body;
use super::format::Format;

/// How much of a body's start says what it is.
pub(super) const START: usize = 512;

/// What a picture may weigh, and how many pixels it may have, to be shown. A few bytes can hold
/// more pixels than a window has memory for.
pub(crate) const MOST_BYTES: u64 = 16 * 1024 * 1024;
const MOST_PIXELS: usize = 64_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Text,
    /// Text that can be laid out again (`Answer::formatted`).
    Formatted(Format),
    /// Text that is a table (`Body::csv_table`).
    Csv,
    Picture(Picture),
}

/// A picture, by how it starts: never by what the server says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Png,
    Jpeg,
    Gif,
    Webp,
    Ico,
}

/// Why a picture, or what is drawn, is not shown. It can still be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotShown {
    #[error("it is not a picture")]
    NotPicture,
    #[error("the picture is too large to be shown")]
    TooLarge,
    #[error("the picture does not say its size: it may be cut")]
    Broken,
    #[error("the picture could not be read: {detail}")]
    NotRead { detail: String },
    #[error("it took too long to be drawn")]
    TooLong,
    #[error("it needs a password")]
    Locked,
}

impl Picture {
    fn of(start: &[u8]) -> Option<Self> {
        let is = |bytes: &[u8]| start.starts_with(bytes);
        if is(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if is(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else if is(b"GIF87a") || is(b"GIF89a") {
            Some(Self::Gif)
        } else if is(b"RIFF") && start.get(8..12) == Some(b"WEBP") {
            Some(Self::Webp)
        } else if is(b"\x00\x00\x01\x00") {
            Some(Self::Ico)
        } else {
            None
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Ico => "image/x-icon",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Ico => "ico",
        }
    }
}

/// A media type without its parameters, in lower case. Empty: there is none.
pub(super) fn essence(content_type: &str) -> String {
    let essence = content_type.split(';').next().unwrap_or_default();
    essence.trim().to_ascii_lowercase()
}

impl Look {
    pub(super) fn of(content_type: &str, start: &[u8]) -> Self {
        if let Some(picture) = Picture::of(start) {
            return Self::Picture(picture);
        }
        let essence = essence(content_type);
        match &*essence {
            "application/json" | "text/json" => Self::Formatted(Format::Json),
            "application/xml" | "text/xml" => Self::Formatted(Format::Xml),
            "text/csv" | "application/csv" | "text/tab-separated-values" => Self::Csv,
            // What a server says when it does not know.
            "" | "text/plain" | "application/octet-stream" => {
                let start = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
                let start = start.trim_ascii_start();
                if start.starts_with(b"{") || start.starts_with(b"[") {
                    Self::Formatted(Format::Json)
                } else if start.starts_with(b"<?xml") {
                    Self::Formatted(Format::Xml)
                } else {
                    Self::Text
                }
            }
            other if other.ends_with("+json") => Self::Formatted(Format::Json),
            other if other.ends_with("+xml") => Self::Formatted(Format::Xml),
            _ => Self::Text,
        }
    }
}

/// The end of the name of a file with this body, its dot included; empty when nothing says it.
pub(crate) fn extension(content_type: &str, look: Look) -> String {
    let known = match look {
        Look::Picture(picture) => picture.extension(),
        Look::Formatted(Format::Json) => "json",
        Look::Text | Look::Csv | Look::Formatted(Format::Xml) => match &*essence(content_type) {
            "application/x-ndjson" | "application/jsonl" => "jsonl",
            "text/html" => "html",
            "text/css" => "css",
            "text/csv" | "application/csv" => "csv",
            "text/tab-separated-values" => "tsv",
            "text/javascript" | "application/javascript" => "js",
            "text/markdown" => "md",
            "image/svg+xml" => "svg",
            "application/pdf" => "pdf",
            "application/zip" => "zip",
            "application/gzip" => "gz",
            _ if look == Look::Formatted(Format::Xml) => "xml",
            other if other.starts_with("text/") => "txt",
            _ => return String::new(),
        },
    };
    format!(".{known}")
}

impl Body {
    pub fn look(&self, content_type: &str) -> Look {
        Look::of(content_type, &self.stored.start)
    }

    /// The whole of a picture that a window can show, and what it is.
    pub fn picture(&self) -> Result<(Picture, Vec<u8>), NotShown> {
        Picture::of(&self.stored.start).ok_or(NotShown::NotPicture)?;
        if self.len() > MOST_BYTES {
            return Err(NotShown::TooLarge);
        }
        let not_read = |error: io::Error| NotShown::NotRead {
            detail: error.to_string(),
        };
        // It fits: it is no more than `MOST_BYTES`.
        let bytes = self.bytes(0, self.len() as usize).map_err(not_read)?;
        picture_in(&bytes).map(|picture| (picture, bytes))
    }
}

/// What picture `bytes`, a whole one, are, if a window can show it.
pub(crate) fn picture_in(bytes: &[u8]) -> Result<Picture, NotShown> {
    let picture = Picture::of(bytes).ok_or(NotShown::NotPicture)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(NotShown::TooLarge);
    }
    let size = imagesize::blob_size(bytes).map_err(|_| NotShown::Broken)?;
    if size.width.saturating_mul(size.height) > MOST_PIXELS {
        return Err(NotShown::TooLarge);
    }
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::super::tests::every_way;
    use super::*;

    const JSON: Look = Look::Formatted(Format::Json);
    const XML: Look = Look::Formatted(Format::Xml);

    /// A PNG's start, which says how many pixels it has.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    #[test]
    fn a_body_looks_as_its_type_says_or_as_it_starts() {
        for (content_type, start, look) in [
            ("application/json; charset=utf-8", "nonsense", JSON),
            ("Application/Problem+JSON", "{", JSON),
            ("", " \r\n[1]", JSON),
            ("text/plain", "\u{feff}{}", JSON),
            ("application/octet-stream", "<?xml version", XML),
            ("application/soap+xml", "<a/>", XML),
            ("application/x-ndjson", "{}\n{}", Look::Text),
            ("text/plain", "hello", Look::Text),
            ("text/css", "[a] {}", Look::Text),
            ("text/csv; header=present", "[a],b", Look::Csv),
            ("", "", Look::Text),
        ] {
            assert_eq!(Look::of(content_type, start.as_bytes()), look, "{start}");
        }
    }

    #[test]
    fn a_page_is_never_shown_as_anything_but_text() {
        let page = b"<!doctype html><script>alert(1)</script>";
        for content_type in ["text/html", "image/png", "", "image/gif"] {
            assert_eq!(Look::of(content_type, page), Look::Text, "{content_type}");
        }
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><foreignObject/></svg>";
        assert_eq!(Look::of("image/svg+xml", svg), XML);
        assert_eq!(
            every_way(svg)[0].picture().unwrap_err(),
            NotShown::NotPicture
        );
    }

    #[test]
    fn a_picture_is_what_it_starts_as_and_not_what_is_said() {
        for (start, picture) in [
            (&*png(1, 1), Picture::Png),
            (b"\xff\xd8\xff\xe0", Picture::Jpeg),
            (b"GIF89a", Picture::Gif),
            (b"RIFF\x00\x00\x00\x00WEBPVP8 ", Picture::Webp),
            (b"\x00\x00\x01\x00\x01\x00", Picture::Ico),
        ] {
            assert_eq!(Look::of("text/html", start), Look::Picture(picture));
        }
    }

    #[test]
    fn a_picture_that_a_window_cannot_hold_is_not_given() {
        for body in every_way(&png(8000, 8000)) {
            let (picture, bytes) = body.picture().unwrap();
            assert_eq!((picture, bytes), (Picture::Png, png(8000, 8000)));
        }
        for (width, height) in [(8000, 8001), (u32::MAX, u32::MAX)] {
            let body = every_way(&png(width, height)).remove(0);
            assert_eq!(body.picture().unwrap_err(), NotShown::TooLarge);
        }
        let mut heavy = png(1, 1);
        heavy.resize(MOST_BYTES as usize + 1, 0);
        let mut writer = super::super::Writer::new();
        writer.write(&heavy).unwrap();
        assert_eq!(writer.finish().picture().unwrap_err(), NotShown::TooLarge);
        let cut = every_way(&png(1, 1)[..12]).remove(0);
        assert_eq!(cut.picture().unwrap_err(), NotShown::Broken);
    }

    #[test]
    fn a_file_is_named_by_what_it_is() {
        for (content_type, look, expected) in [
            ("text/plain", JSON, ".json"),
            ("text/xml", XML, ".xml"),
            ("image/svg+xml", XML, ".svg"),
            ("text/html; charset=utf-8", Look::Text, ".html"),
            ("text/csv", Look::Csv, ".csv"),
            ("text/tab-separated-values", Look::Csv, ".tsv"),
            ("text/x-anything", Look::Text, ".txt"),
            ("text/html", Look::Picture(Picture::Jpeg), ".jpg"),
            ("application/pdf", Look::Text, ".pdf"),
            ("application/x-msdownload", Look::Text, ""),
            ("../../evil", Look::Text, ""),
        ] {
            assert_eq!(extension(content_type, look), expected, "{content_type}");
        }
    }
}
