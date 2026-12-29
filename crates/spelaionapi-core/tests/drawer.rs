//! What a server sent is drawn by another process: this same test, called again, as the app
//! calls itself.

use std::env::{args, current_exe};
use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use spelaionapi_core::body::NotShown;
use spelaionapi_core::drawer::{ARGUMENT, Drawer, serve};

fn main() -> ExitCode {
    if args().nth(1).as_deref() == Some(ARGUMENT) {
        return serve();
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let drawer = Drawer::new(current_exe().unwrap());
        // Each one waits for its own processes.
        tokio::join!(
            a_page_comes_back_clean(&drawer),
            the_pages_of_a_pdf_are_pictures(&drawer),
            what_is_not_a_pdf_says_so(&drawer),
            an_svg_is_a_picture_of_what_it_brings(&drawer),
            what_never_ends_is_ended(&drawer),
            a_program_that_is_not_there_says_so(),
        );
        a_picture_larger_than_the_memory_does_not_reach_the_app(&drawer).await;
        a_few_lines_that_draw_millions_are_ended(&drawer).await;
    });
    println!("drawer: ok");
    ExitCode::SUCCESS
}

/// A PDF with these objects, from the number 1, and what follows the last one of them.
fn pdf(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        places.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", at + 1).bytes());
        pdf.extend(object);
        pdf.extend(b"\nendobj\n");
    }
    let table = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for place in places {
        pdf.extend(format!("{place:010} 00000 n \n").bytes());
    }
    let size = objects.len() + 1;
    let end = format!("trailer\n<</Size {size}/Root 1 0 R{trailer}>>\nstartxref\n{table}\n%%EOF");
    pdf.extend(end.bytes());
    pdf
}

fn stream(more: &str, bytes: &[u8]) -> Vec<u8> {
    let mut stream = format!("<</Length {}{more}>>\nstream\n", bytes.len()).into_bytes();
    stream.extend(bytes);
    stream.extend(b"\nendstream");
    stream
}

/// Two pages: a red one of 200 × 100 points with a word, and an empty one of 200 × 10.
fn two_pages() -> Vec<Vec<u8>> {
    let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Resources<</Font<</F \
                <</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>";
    vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        b"<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_vec(),
        format!("{page}/Contents 5 0 R>>").into_bytes(),
        format!("{page}>>")
            .replace("200 100", "200 10")
            .into_bytes(),
        stream(
            "",
            b"1 0 0 rg 0 0 200 100 re f 0 g BT /F 24 Tf 20 40 Td (Hola) Tj ET",
        ),
    ]
}

/// The size that a PNG says it has.
fn size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let number = |from: usize| u32::from_be_bytes(png[from..from + 4].try_into().unwrap());
    (number(16), number(20))
}

async fn a_page_comes_back_clean(drawer: &Drawer) {
    let page = b"<h1>Caf\xc3\xa9</h1><script>x</script><link rel=preconnect href=//a.example>";
    let page = drawer.page(page.to_vec()).await.unwrap();
    assert!(page.starts_with("<!doctype html><meta http-equiv=\"Content-Security-Policy\""));
    assert!(page.ends_with("<h1>Café</h1>"), "{page}");
}

async fn the_pages_of_a_pdf_are_pictures(drawer: &Drawer) {
    let pdf = pdf(&two_pages(), "");
    let first = drawer.pdf(pdf.clone(), 0, 600).await.unwrap();
    let second = drawer.pdf(pdf.clone(), 1, 300).await.unwrap();
    assert_eq!((first.pages, size(&first.png)), (2, (600, 300)));
    assert_eq!((second.pages, size(&second.png)), (2, (300, 15)));
    let wide = drawer.pdf(pdf.clone(), 1, u16::MAX).await.unwrap();
    assert_eq!(size(&wide.png), (4096, 204));
    let past = drawer.pdf(pdf, 2, 600).await;
    assert_eq!(past.unwrap_err(), NotShown::Broken);
}

async fn what_is_not_a_pdf_says_so(drawer: &Drawer) {
    for broken in [&b"%PDF-1.7"[..], b"%PDF-1.7\n1 0 obj\n<<", b""] {
        let problem = drawer.pdf(broken.to_vec(), 0, 600).await.unwrap_err();
        assert_eq!(problem, NotShown::Broken);
    }
    let word = "00".repeat(32);
    let trailer = format!(
        "/ID[<00><00>]/Encrypt<</Filter/Standard/V 2/R 3/Length 128/P -4/O<{word}>/U<{word}>>>"
    );
    let locked = drawer.pdf(pdf(&two_pages(), &trailer), 0, 600).await;
    assert_eq!(locked.unwrap_err(), NotShown::Locked);
}

async fn an_svg_is_a_picture_of_what_it_brings(drawer: &Drawer) {
    let svg = |inside: &str| {
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>{inside}</svg>")
            .into_bytes()
    };
    let red = drawer
        .svg(svg("<rect width='40' height='20' fill='red'/>"), 2.0)
        .await
        .unwrap();
    assert_eq!((red.width, red.height), (40.0, 20.0));
    assert_eq!(size(&red.png), (80, 40));
    let empty = drawer.svg(svg(""), 1.0).await.unwrap();
    assert_ne!(empty.png, red.png);

    // One that it brings inside is seen; one of this disk is not, however it is named.
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("red.png");
    std::fs::write(&file, &red.png).unwrap();
    let file = file.to_str().unwrap().replace('\\', "/");
    let picture = |href: &str| svg(&format!("<image width='40' height='20' href='{href}'/>"));
    let inside = format!("data:image/png;base64,{}", STANDARD.encode(&red.png));
    assert_ne!(
        drawer.svg(picture(&inside), 1.0).await.unwrap().png,
        empty.png
    );
    let nested = STANDARD.encode(picture(&file));
    for href in [
        file.clone(),
        format!("file:///{file}"),
        format!("data:image/svg+xml;base64,{nested}"),
    ] {
        let drawn = drawer.svg(picture(&href), 1.0).await.unwrap();
        assert_eq!(drawn.png, empty.png, "{href}");
    }
    let hostile = "<script>x()</script><style>@import 'http://far.example/a';</style>";
    assert_eq!(drawer.svg(svg(hostile), 1.0).await.unwrap().png, empty.png);

    let huge = b"<svg xmlns='http://www.w3.org/2000/svg' width='90000' height='9000'/>";
    let huge = drawer.svg(huge.to_vec(), 3.0).await.unwrap();
    let (wide, high) = size(&huge.png);
    assert!(wide * high <= 16_100_000, "{wide} x {high}");
    assert_eq!((huge.width, huge.height), (90_000.0, 9_000.0));
    for broken in [&b"<svg>"[..], b"not one", b"", b"\x1f\x8b\x08"] {
        let problem = drawer.svg(broken.to_vec(), 1.0).await.unwrap_err();
        assert_eq!(problem, NotShown::Broken);
    }
}

/// An SVG where each thing is drawn with ten of the next one, nine times.
fn bomb(kind: &str, property: &str, by_style: bool) -> String {
    let mut styles = String::new();
    let mut levels = String::new();
    for at in 0..9 {
        let next = format!("url(#p{})", at + 1);
        let uses = if by_style {
            styles += &format!(".c{at} {{ {property}: {next} }}");
            format!("class='c{at}'")
        } else {
            format!("{property}='{next}'")
        };
        let one = format!("<rect width='9' height='9' {uses}/>");
        levels += &format!("<{kind} id='p{at}'>{}</{kind}>", one.repeat(10));
    }
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='90'><style>{styles}</style>\
         {levels}<{kind} id='p9'><rect width='9' height='9'/></{kind}>\
         <rect width='90' height='90' {property}='url(#p0)'/></svg>"
    )
}

async fn a_few_lines_that_draw_millions_are_ended(drawer: &Drawer) {
    let level = |at: usize| {
        let one = format!("<use href='#g{}'/>", at + 1);
        format!("<g id='g{at}'>{}</g>", one.repeat(10))
    };
    let levels: String = (0..9).map(level).collect();
    let uses = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='90'>{levels}<rect id='g9' width='9' height='9'/></svg>"
    );
    let nested = STANDARD.encode(bomb("mask", "mask", true));
    let nested = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='90'>\
         <image width='90' height='90' href='data:image/svg+xml;base64,{nested}'/></svg>"
    );
    let entities: String = (0..9)
        .map(|at| format!("<!ENTITY e{} '{}'>", at + 1, format!("&e{at};").repeat(10)))
        .collect();
    let entities = format!(
        "<!DOCTYPE svg [<!ENTITY e0 '<g/>'>{entities}]>\
         <svg xmlns='http://www.w3.org/2000/svg' width='90' height='90'>&e9;</svg>"
    );
    let started = Instant::now();
    let drawing: Vec<_> = [
        ("uses", uses),
        ("masks", bomb("mask", "mask", false)),
        ("masks by style", bomb("mask", "mask", true)),
        ("clips by style", bomb("clipPath", "clip-path", true)),
        ("one inside another", nested),
        ("entities", entities),
    ]
    .into_iter()
    .map(|(what, svg)| {
        let drawer = drawer.clone();
        let drawing = async move { drawer.svg(svg.into_bytes(), 1.0).await };
        (what, tokio::spawn(drawing))
    })
    .collect();
    for (what, drawn) in drawing {
        let drawn = drawn.await.unwrap();
        println!("{what}: {:?}", drawn.map(|svg| svg.png.len()));
    }
    // Whether they are drawn or not, nobody waits for them longer than for anything else.
    assert!(started.elapsed() < Duration::from_secs(20));
}

async fn what_never_ends_is_ended(drawer: &Drawer) {
    let started = Instant::now();
    let deep = b"<div>".repeat(200_000);
    assert_eq!(drawer.page(deep).await.unwrap_err(), NotShown::TooLong);
    assert!(started.elapsed() < Duration::from_secs(20));
}

async fn a_picture_larger_than_the_memory_does_not_reach_the_app(drawer: &Drawer) {
    let mut zeros = ZlibEncoder::new(Vec::new(), Compression::fast());
    for _ in 0..100 {
        zeros.write_all(&vec![0; 1024 * 1024]).unwrap();
    }
    let zeros = zeros.finish().unwrap();
    let mut objects = two_pages();
    objects[2] = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 5 0 R\
                   /Resources<</XObject<</I 6 0 R>>>>>>"
        .to_vec();
    objects[4] = stream("", b"q 200 0 0 100 0 0 cm /I Do Q");
    let more = "/Type/XObject/Subtype/Image/Width 60000/Height 60000/BitsPerComponent 8\
                /ColorSpace/DeviceRGB/Filter/FlateDecode";
    objects.push(stream(more, &zeros));
    // Whether it is drawn, fails or takes too long, it is another process that does.
    let started = Instant::now();
    let drawn = drawer.pdf(pdf(&objects, ""), 0, 600).await;
    println!(
        "a picture of 10 GB: {:?} in {:?}",
        drawn.map(|page| page.png.len()),
        started.elapsed()
    );
    assert!(drawer.pdf(pdf(&two_pages(), ""), 0, 600).await.is_ok());
}

async fn a_program_that_is_not_there_says_so() {
    let drawer = Drawer::new("no-such-program-of-ours".into());
    let problem = drawer.page(Vec::new()).await.unwrap_err();
    assert!(matches!(problem, NotShown::NotRead { .. }), "{problem:?}");
}
