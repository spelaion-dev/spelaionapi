//! What a body is drawn as, besides the text it is: a page, a picture written as text, or a PDF.
//! What a server sends is hostile, so none of them goes to a window as it came: `drawer` makes of
//! it what does.

use std::borrow::Cow;
use std::sync::LazyLock;

use ammonia::{Builder, UrlRelative};

use super::Body;
use super::look::{MOST_BYTES, NotShown, essence};

/// What a page may weigh to be drawn. It is text, and a window draws all of it at once.
const MOST_PAGE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawing {
    Page,
    Svg,
    Pdf,
}

impl Drawing {
    pub(super) fn of(content_type: &str, start: &[u8]) -> Option<Self> {
        if start.starts_with(b"%PDF-") {
            return Some(Self::Pdf);
        }
        let start = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
        let start = String::from_utf8_lossy(start.trim_ascii_start()).to_ascii_lowercase();
        match &*essence(content_type) {
            "text/html" => Some(Self::Page),
            "image/svg+xml" => Some(Self::Svg),
            // What a server says when it does not know.
            "" | "text/plain" | "application/octet-stream" | "application/xml" | "text/xml" => {
                if start.starts_with("<!doctype html") || start.starts_with("<html") {
                    Some(Self::Page)
                } else if start.starts_with("<svg")
                    || (start.starts_with("<?xml") && start.contains("<svg"))
                {
                    Some(Self::Svg)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// What a page has of its own: how it looks, and nothing that asks for anything. A window that
/// draws it lets no script run nor anything be loaded, but one still connects to the server that
/// a `link` or an `iframe` names: so what is not known here is taken out.
static CLEAN: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut clean = Builder::default();
    clean
        .rm_clean_content_tags(["style"])
        .add_clean_content_tags(["title", "noscript", "template", "iframe", "object"])
        .add_tags([
            "style", "main", "section", "address", "big", "font", "form", "fieldset", "legend",
            "label", "input", "button", "select", "option", "optgroup", "textarea", "meter",
            "progress",
        ])
        .add_generic_attributes([
            "class",
            "id",
            "style",
            "dir",
            "hidden",
            "align",
            "valign",
            "bgcolor",
            "color",
            "width",
            "height",
            "border",
            "cellpadding",
            "cellspacing",
            "size",
            "face",
            "nowrap",
        ])
        .add_tag_attributes(
            "input",
            ["type", "value", "placeholder", "checked", "disabled"],
        )
        .add_tag_attributes("option", ["selected", "label"])
        .add_tag_attributes("textarea", ["rows", "cols", "placeholder"])
        .add_tag_attributes("progress", ["value", "max"])
        .add_tag_attributes("meter", ["value", "min", "max"])
        .link_rel(None)
        // The only pictures are the ones that it brings inside.
        .url_schemes(["data"].into())
        .url_relative(UrlRelative::Deny)
        .attribute_filter(|_, name, value| {
            // With nowhere to go, a link is not one.
            (name != "href").then_some(Cow::Borrowed(value))
        });
    clean
});

/// Says again, in the page itself, what the window that draws it does not let it do.
const HEAD: &str = "<!doctype html><meta http-equiv=\"Content-Security-Policy\" \
     content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; form-action 'none'; \
     base-uri 'none'\"><meta name=\"color-scheme\" content=\"light\">\
     <style>a{color:#00e;text-decoration:underline}</style>";

impl Body {
    /// What it can be drawn as, if it is not a picture.
    pub fn drawing(&self, content_type: &str) -> Option<Drawing> {
        Drawing::of(content_type, &self.stored.start)
    }

    fn at_most(&self, most: u64) -> Result<Vec<u8>, NotShown> {
        if self.len() > most {
            return Err(NotShown::TooLarge);
        }
        let not_read = |error: std::io::Error| NotShown::NotRead {
            detail: error.to_string(),
        };
        // It fits: it is no more than `most`.
        self.bytes(0, self.len() as usize).map_err(not_read)
    }

    /// The whole of a page, to be cleaned (`Drawer::page`).
    pub fn page_bytes(&self) -> Result<Vec<u8>, NotShown> {
        self.at_most(MOST_PAGE_BYTES)
    }

    /// The whole of an SVG, to be drawn (`Drawer::svg`).
    pub fn svg_bytes(&self) -> Result<Vec<u8>, NotShown> {
        self.at_most(MOST_BYTES)
    }

    /// The whole of a PDF, to be drawn (`Drawer::pdf`).
    pub fn pdf_bytes(&self) -> Result<Vec<u8>, NotShown> {
        self.at_most(MOST_BYTES)
    }
}

/// A page that shows what this one says, and does nothing: with no scripts, no links and nothing
/// from outside. How long it takes grows with the square of how deep the page is, so only
/// `drawer` calls it.
pub(crate) fn clean(page: &str) -> String {
    format!("{HEAD}{}", CLEAN.clean(page))
}

#[cfg(test)]
mod tests {
    use super::super::tests::every_way;
    use super::*;

    fn page(text: &str) -> String {
        clean(text).strip_prefix(HEAD).unwrap().to_owned()
    }

    #[test]
    fn a_body_is_drawn_as_its_type_says_or_as_it_starts() {
        for (content_type, start, drawing) in [
            ("text/html; charset=utf-8", "hello", Some(Drawing::Page)),
            ("", "\u{feff}\n<!DOCTYPE HTML>", Some(Drawing::Page)),
            ("text/plain", "<html lang=en>", Some(Drawing::Page)),
            ("image/svg+xml", "", Some(Drawing::Svg)),
            ("", "<svg xmlns=", Some(Drawing::Svg)),
            ("text/xml", "<?xml version='1.0'?><svg>", Some(Drawing::Svg)),
            ("application/xml", "<?xml version='1.0'?><a>", None),
            ("text/html", "%PDF-1.7", Some(Drawing::Pdf)),
            ("application/pdf", "<html>", None),
            ("application/json", "<html>", None),
            ("text/plain", "hello", None),
        ] {
            let found = Drawing::of(content_type, start.as_bytes());
            assert_eq!(found, drawing, "{content_type} {start}");
        }
    }

    #[test]
    fn a_page_keeps_how_it_looks() {
        for kept in [
            "<h1 class=\"a\" style=\"color:red\">Tea &amp; cake</h1>",
            "<style>h1 > b { color: red }</style><h1><b>x</b></h1>",
            "<table border=\"1\"><tbody><tr><td bgcolor=\"red\">x</td></tr></tbody></table>",
            "<img src=\"data:image/png;base64,AAAA\" alt=\"a\">",
            "<form><input type=\"text\" placeholder=\"Name\"><button>Send</button></form>",
        ] {
            assert_eq!(page(kept), kept);
        }
        assert_eq!(page("<title>no</title><body><p>one"), "<p>one</p>");
    }

    #[test]
    fn a_page_has_nothing_that_runs_goes_out_or_leaves() {
        let far = "http://far.example";
        for hostile in [
            format!("<script src={far}></script><script>go('{far}')</script>"),
            format!("<img src={far}/a.png srcset='{far} 2x' onerror=\"go('{far}')\">"),
            "<img src=//far.example/a.png><img src=far.example.png>".to_owned(),
            format!("<form action={far}><button formaction={far}>x</button></form>"),
            format!("<meta http-equiv=refresh content='0;url={far}'>"),
            format!("<link rel=preconnect href={far}><link rel=dns-prefetch href={far}>"),
            format!("<base href={far}><iframe src={far}></iframe><frameset><frame src={far}>"),
            format!("<iframe srcdoc='<link rel=preconnect href={far}>'></iframe>"),
            format!("<object data={far}></object><embed src={far}><applet code={far}>"),
            format!("<video src={far} poster={far}></video><audio src={far}></audio>"),
            format!("<a href={far} ping={far} target=_top>x</a><a href='javascript:{far}'>y</a>"),
            format!("<map><area href={far}></map><table background={far}></table>"),
            format!("<svg><a xlink:href={far}><image href={far} /><use href={far} /></a></svg>"),
            format!("<svg><style><link rel=preconnect href={far}></style></svg>"),
            format!("<math><mtext><style><!--</style><link href={far} rel=preconnect>--></math>"),
            format!(
                "<noscript><p title=\"</noscript><link rel=preconnect href={far}>\"></noscript>"
            ),
            format!("<template><link rel=preconnect href={far}></template>"),
            format!("<input type=image src={far}><blockquote cite={far}></blockquote>"),
        ] {
            let clean = page(&hostile).to_ascii_lowercase();
            // As text it does nothing: what counts is what is inside a tag.
            for tag in clean.split('<').skip(1) {
                let tag = tag.split('>').next().unwrap_or_default();
                assert!(!tag.contains("far.example"), "{hostile}\n{clean}");
                for never in [
                    "script", "link", "iframe", "frame", "meta", "base", "object",
                ] {
                    assert!(!tag.starts_with(never), "{hostile}\n{clean}");
                }
            }
        }
    }

    #[test]
    fn a_page_says_first_what_it_may_do() {
        let page = clean("<meta http-equiv=Content-Security-Policy content=''>x");
        assert!(page.starts_with("<!doctype html><meta http-equiv=\"Content-Security-Policy\""));
        assert_eq!(page.matches("Content-Security-Policy").count(), 1);
    }

    #[test]
    fn what_is_too_long_is_not_drawn() {
        let heavy = Body::of(&vec![b'a'; MOST_PAGE_BYTES as usize + 1]).unwrap();
        assert_eq!(heavy.page_bytes().unwrap_err(), NotShown::TooLarge);
        for body in every_way(b"%PDF-1.7") {
            assert_eq!(body.pdf_bytes().unwrap(), b"%PDF-1.7");
            assert_eq!(body.svg_bytes().unwrap(), b"%PDF-1.7");
        }
        let heavy = Body::of(&vec![b'a'; MOST_BYTES as usize + 1]).unwrap();
        assert_eq!(heavy.pdf_bytes().unwrap_err(), NotShown::TooLarge);
        assert_eq!(heavy.svg_bytes().unwrap_err(), NotShown::TooLarge);
    }
}
