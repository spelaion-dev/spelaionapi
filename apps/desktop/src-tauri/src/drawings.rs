//! An answer as it is drawn: a page, an SVG, a page of a PDF, a sound or a video. What a server sends is hostile:
//! the core says what may be drawn of it, and another process reads what is not safe to read
//! here (`spelaionapi_core::drawer`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::body::{Drawing, NotShown};
use spelaionapi_core::drawer::Drawer;
use spelaionapi_desktop_macros::command;
use tauri::{AppHandle, State};

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::page_window;
use crate::sends::Sends;
use crate::window::refused;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DrawingItem {
    Page,
    Svg,
    Pdf,
    Sound,
    Video,
}

impl From<Drawing> for DrawingItem {
    fn from(drawing: Drawing) -> Self {
        match drawing {
            Drawing::Page => Self::Page,
            Drawing::Svg => Self::Svg,
            Drawing::Pdf => Self::Pdf,
            Drawing::Media(media) if media.is_video() => Self::Video,
            Drawing::Media(_) => Self::Sound,
        }
    }
}

fn not_shown(problem: NotShown) -> CommandError {
    CommandError::NotShown {
        problem: problem.into(),
    }
}

/// This same program: `main` does nothing but draw when it is asked to.
fn drawer() -> CmdResult<Drawer> {
    let program = std::env::current_exe().map_err(|error| {
        let detail = error.to_string();
        not_shown(NotShown::NotRead { detail })
    })?;
    Ok(Drawer::new(program))
}

fn address(media_type: &str, bytes: &[u8]) -> String {
    let mut address = format!("data:{media_type};base64,");
    STANDARD.encode_string(bytes, &mut address);
    address
}

/// Opens an answer's page of HTML in a window of its own, with this title and with nothing that
/// runs, goes out or leaves.
#[command]
pub async fn open_page(
    send: u32,
    title: String,
    app: AppHandle,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let answer = sends.answer(send)?;
    let page = blocking(move || answer.body.page_bytes().map_err(not_shown)).await?;
    let page = drawer()?.page(page).await.map_err(not_shown)?;
    let opened = blocking(move || page_window::open(&app, page, &title).map_err(refused));
    if opened.await? {
        Ok(())
    } else {
        Err(not_shown(NotShown::TooLong))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SvgItem {
    /// How large it says that it is, in pixels of a page.
    pub width: u32,
    pub height: u32,
    /// The picture of it, as a `data:` address.
    pub address: String,
}

/// An answer's SVG as a picture, for a screen with `density` pixels in each one of the page. The
/// SVG itself never gets to a window.
#[command]
pub async fn read_svg(send: u32, density: f32, sends: State<'_, Sends>) -> CmdResult<SvgItem> {
    let answer = sends.answer(send)?;
    let svg = blocking(move || answer.body.svg_bytes().map_err(not_shown)).await?;
    let drawn = drawer()?.svg(svg, density).await.map_err(not_shown)?;
    let pixels = |side: f32| side.round().max(1.0) as u32;
    Ok(SvgItem {
        width: pixels(drawn.width),
        height: pixels(drawn.height),
        address: address("image/png", &drawn.png),
    })
}

/// An answer's sound or video as a `data:` address, the only kind that the page's policy lets it
/// play. Its type is what its bytes are, never what the server says.
#[command]
pub async fn read_media(send: u32, sends: State<'_, Sends>) -> CmdResult<String> {
    let answer = sends.answer(send)?;
    blocking(move || {
        let (media, bytes) = answer.media().map_err(not_shown)?;
        Ok(address(media.media_type(), &bytes))
    })
    .await
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PdfPageItem {
    /// How many the PDF has.
    #[specta(type = Number)]
    pub pages: usize,
    /// The picture of this one, as a `data:` address.
    pub address: String,
}

/// The page `page`, from 0, of an answer's PDF, as wide as `width` pixels if it can be.
#[command]
pub async fn read_pdf_page(
    send: u32,
    page: u32,
    width: u16,
    sends: State<'_, Sends>,
) -> CmdResult<PdfPageItem> {
    let answer = sends.answer(send)?;
    let pdf = blocking(move || answer.body.pdf_bytes().map_err(not_shown)).await?;
    let drawn = drawer()?.pdf(pdf, page as usize, width).await;
    let drawn = drawn.map_err(not_shown)?;
    Ok(PdfPageItem {
        pages: drawn.pages,
        address: address("image/png", &drawn.png),
    })
}
