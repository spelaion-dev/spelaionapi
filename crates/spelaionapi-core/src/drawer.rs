//! Draws what a server sent and is not safe to read here: a page of HTML is cleaned, and an SVG
//! and a page of a PDF are made pictures. All of them can be written to take for ever, or all the memory there is.
//! So another process does it, which has nothing of the person's and is ended when it takes too
//! long: whatever happens to it, the app goes on.
//!
//! That process is the same program, called with `ARGUMENT`, which must do nothing but `serve`.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{ExitCode, Stdio};
use std::sync::Arc;
use std::time::Duration;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use resvg::tiny_skia::{Color, Pixmap, Transform};
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::body::{NotShown, clean};

/// The first argument of the program that draws.
pub const ARGUMENT: &str = "--draw-for-the-app";

/// How long it is waited for.
const LONGEST: Duration = Duration::from_secs(10);

/// The most that is taken of what it answers.
const MOST_ANSWERED: u64 = 64 * 1024 * 1024;

/// The most pixels of a picture, and how wide a page of a PDF is asked for at the most.
const MOST_PIXELS: f32 = 16_000_000.0;
const WIDEST: u16 = 4096;

/// What a deep document needs to be read.
const STACK: usize = 64 * 1024 * 1024;

/// What is asked of the process, in its first line. What to draw comes after it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum Asked {
    Page,
    /// An SVG, with `density` pixels in each of its own.
    Svg {
        density: f32,
    },
    /// The page `page` of a PDF, from 0, as wide as `width` pixels.
    Pdf {
        page: usize,
        width: u16,
    },
}

/// What it answers, in its first line. What it drew comes after it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum Answered {
    Page,
    Svg { width: f32, height: f32 },
    Pdf { pages: usize },
    Broken,
    Locked,
}

/// An SVG as a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgPicture {
    /// How large it says that it is. The picture has more pixels, or fewer if they are too many.
    pub width: f32,
    pub height: f32,
    pub png: Vec<u8>,
}

/// A page of a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfPage {
    /// How many the PDF has.
    pub pages: usize,
    pub png: Vec<u8>,
}

/// Draws what it is asked by its standard input, and answers by its output: what a program does
/// when its first argument is `ARGUMENT`.
pub fn serve() -> ExitCode {
    let drawing = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(answer_one);
    match drawing.map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(()))) => ExitCode::SUCCESS,
        Ok(Ok(Err(_)) | Err(_)) | Err(_) => ExitCode::FAILURE,
    }
}

fn answer_one() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut asked = String::new();
    input.read_line(&mut asked)?;
    let asked: Asked = serde_json::from_str(&asked)?;
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    let (answered, drawn) = match asked {
        Asked::Page => {
            let page = clean(&String::from_utf8_lossy(&bytes));
            (Answered::Page, page.into_bytes())
        }
        Asked::Svg { density } => {
            draw_svg(&bytes, density).unwrap_or((Answered::Broken, Vec::new()))
        }
        Asked::Pdf { page, width } => draw_pdf(bytes, page, width),
    };
    let mut output = io::stdout().lock();
    writeln!(output, "{}", serde_json::to_string(&answered)?)?;
    output.write_all(&drawn)?;
    output.flush()
}

/// It runs nothing: what draws it does not know how to. Nor does it load anything, not even from
/// this disk: a picture is seen only when the SVG brings it inside.
fn draw_svg(bytes: &[u8], density: f32) -> Option<(Answered, Vec<u8>)> {
    let fonts = FontdbResolver::system();
    let inside = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &fonts,
    };
    let tree = Tree::from_data(bytes, &Options::default(), &inside).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let most = (MOST_PIXELS / (width * height)).sqrt();
    let limit = f32::from(u16::MAX) / width.max(height);
    let scale = density.clamp(1.0, 8.0).min(most).min(limit);
    // It fits: `limit` is of 16 bits.
    let pixels = |side: f32| (side * scale).ceil().max(1.0) as u32;
    let mut picture = Pixmap::new(pixels(width), pixels(height))?;
    picture.fill(Color::WHITE);
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut picture.as_mut(),
    );
    let png = picture.encode_png().ok()?;
    Some((Answered::Svg { width, height }, png))
}

fn draw_pdf(bytes: Vec<u8>, page: usize, width: u16) -> (Answered, Vec<u8>) {
    let pdf = match Pdf::new(Arc::new(bytes)) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(_)) => return (Answered::Locked, Vec::new()),
        Err(LoadPdfError::Invalid) => return (Answered::Broken, Vec::new()),
    };
    let pages = pdf.pages();
    let Some(page) = pages.get(page) else {
        return (Answered::Broken, Vec::new());
    };
    let (wide, high) = page.render_dimensions();
    if !(wide >= 1.0 && high >= 1.0) {
        return (Answered::Broken, Vec::new());
    }
    let most = (MOST_PIXELS / (wide * high)).sqrt();
    let limit = f32::from(u16::MAX) / wide.max(high);
    let scale = (f32::from(width.clamp(1, WIDEST)) / wide)
        .min(most)
        .min(limit);
    let size = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let drawn = render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &size,
    );
    match drawn.into_png() {
        Ok(png) => (Answered::Pdf { pages: pages.len() }, png),
        Err(_) => (Answered::Broken, Vec::new()),
    }
}

/// Asks another process to draw, each time a new one.
#[derive(Debug, Clone)]
pub struct Drawer {
    program: PathBuf,
}

fn not_read(error: impl std::fmt::Display) -> NotShown {
    let detail = error.to_string();
    NotShown::NotRead { detail }
}

impl Drawer {
    /// `program` calls `serve` when its first argument is `ARGUMENT`.
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    /// What `Body::page_bytes` gives, as a page that shows what it says and does nothing: with no
    /// scripts, no links and nothing from outside. It is still only for a window that lets none
    /// of it.
    pub async fn page(&self, body: Vec<u8>) -> Result<String, NotShown> {
        match self.ask(Asked::Page, body).await? {
            (Answered::Page, page) => String::from_utf8(page).map_err(not_read),
            (
                Answered::Svg { .. } | Answered::Pdf { .. } | Answered::Broken | Answered::Locked,
                _,
            ) => Err(NotShown::Broken),
        }
    }

    /// An SVG that `Body::svg_bytes` gives, as a picture for a screen with `density` pixels in
    /// each one of a page.
    pub async fn svg(&self, body: Vec<u8>, density: f32) -> Result<SvgPicture, NotShown> {
        match self.ask(Asked::Svg { density }, body).await? {
            (Answered::Svg { width, height }, png) => Ok(SvgPicture { width, height, png }),
            (Answered::Page | Answered::Pdf { .. } | Answered::Broken | Answered::Locked, _) => {
                Err(NotShown::Broken)
            }
        }
    }

    /// The page `page`, from 0, of a PDF that `Body::pdf_bytes` gives, as wide as `width` pixels
    /// if it can be.
    pub async fn pdf(&self, body: Vec<u8>, page: usize, width: u16) -> Result<PdfPage, NotShown> {
        match self.ask(Asked::Pdf { page, width }, body).await? {
            (Answered::Pdf { pages }, png) => Ok(PdfPage { pages, png }),
            (Answered::Locked, _) => Err(NotShown::Locked),
            (Answered::Page | Answered::Svg { .. } | Answered::Broken, _) => Err(NotShown::Broken),
        }
    }

    async fn ask(&self, asked: Asked, body: Vec<u8>) -> Result<(Answered, Vec<u8>), NotShown> {
        let mut command = Command::new(&self.program);
        command
            .arg(ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // It is ended when nobody waits for it any more, whatever it is doing.
            .kill_on_drop(true);
        // With no window of its own: `CREATE_NO_WINDOW`.
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let mut process = command.spawn().map_err(not_read)?;
        let (Some(mut input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(not_read("it has no input or no output"));
        };
        let first = serde_json::to_string(&asked).map_err(not_read)?;
        let write = async move {
            // One that ends before it has read it all says why by what it answers.
            let _ = input.write_all(format!("{first}\n").as_bytes()).await;
            let _ = input.write_all(&body).await;
            let _ = input.shutdown().await;
        };
        let mut answer = Vec::new();
        let mut output = output.take(MOST_ANSWERED);
        let read = output.read_to_end(&mut answer);
        let done = tokio::time::timeout(LONGEST, async { tokio::join!(write, read).1 }).await;
        match done {
            Err(_) => return Err(NotShown::TooLong),
            Ok(Err(error)) => return Err(not_read(error)),
            Ok(Ok(_)) => {}
        }
        let end = memchr::memchr(b'\n', &answer).ok_or(NotShown::Broken)?;
        let answered = serde_json::from_slice(&answer[..end]).map_err(not_read)?;
        Ok((answered, answer.split_off(end + 1)))
    }
}
