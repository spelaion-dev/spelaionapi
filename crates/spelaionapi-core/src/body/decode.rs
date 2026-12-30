//! A body on its way to where it is kept, taken out of the encodings it came in.

use std::io::{self, BufRead, BufReader, Read};

use brotli_decompressor::Decompressor;
use bytes::Bytes;
use flate2::read::MultiGzDecoder;
use ruzstd::decoding::errors::{FrameDecoderError, FrameHeaderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use tokio::sync::mpsc::Receiver;
use tokio::sync::oneshot::Sender;
use tokio::sync::watch;

use super::{Body, Events, Writer};

/// How much is decoded at a time.
const PIECE: usize = 64 * 1024;

/// What a storage says of what was uploaded in pieces. It comes with no pieces.
pub(crate) const AWS_CHUNKED: &str = "aws-chunked";

/// What a frame of zstd can make the decoder keep. It is the most that one may ask for on the web
/// (RFC 9659), and an answer can have a frame inside another.
pub(crate) const MOST_WINDOW: u64 = 8 * 1024 * 1024;

/// A `Content-Encoding` that is taken off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Coding {
    Brotli,
    Gzip,
    Zstd,
}

impl Coding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Brotli => "br",
            Self::Gzip => "gzip",
            Self::Zstd => "zstd",
        }
    }

    /// The ones of a `Content-Encoding`, in the order they were put on. Without what some servers
    /// write there and is none: what a text is written in, and how a file was uploaded. `None` if
    /// there is one that is not known, or too many: the body is then kept as it came. Each one takes
    /// memory before anything is decoded, and a header has room for a hundred thousand.
    pub fn all_of(header: &str) -> Option<Vec<Self>> {
        const MOST: usize = 5;
        let all: Option<Vec<Self>> = header
            .split(',')
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !["", "identity", "utf-8", "utf8", AWS_CHUNKED].contains(&&**name))
            .map(|name| match &*name {
                "br" => Some(Self::Brotli),
                "gzip" | "x-gzip" => Some(Self::Gzip),
                "zstd" => Some(Self::Zstd),
                _ => None,
            })
            .take(MOST + 1)
            .collect();
        all.filter(|all| all.len() <= MOST)
    }
}

#[derive(Debug)]
pub(crate) enum StoreError {
    /// It is not what its `Content-Encoding` says.
    NotDecoded(io::Error),
    /// It takes more memory than it can: [`MOST_WINDOW`].
    NeedsMemory,
    /// There was nowhere to keep it.
    NotKept(io::Error),
    /// Once it is decoded it has more bytes than it can.
    TooLong,
}

/// Keeps the body that arrives by `pieces`, decoded, and answers by `reply`. It blocks until
/// they end, or until nobody waits for the answer: a few bytes can decode to a very long body.
/// One of more than `most` bytes, once it is decoded, is not kept.
pub(crate) fn store(
    pieces: Receiver<Bytes>,
    codings: &[Coding],
    most: Option<u64>,
    reply: Sender<Result<Body, StoreError>>,
) {
    let mut writer = Writer::new();
    let read = read_all(
        pieces,
        codings,
        most,
        || reply.is_closed(),
        |piece| writer.write(piece),
    );
    if let Some(stored) = read {
        // Nobody waits any more: what was kept goes away here.
        let _ = reply.send(stored.map(|()| writer.finish()));
    }
}

/// The same for a body that is read while it comes: `events` has each piece as soon as it is
/// here, and `came` is told.
pub(crate) fn store_events(
    pieces: Receiver<Bytes>,
    codings: &[Coding],
    most: Option<u64>,
    events: &Events,
    came: &watch::Sender<()>,
    reply: Sender<Result<(), StoreError>>,
) {
    let read = read_all(
        pieces,
        codings,
        most,
        || reply.is_closed(),
        |piece| {
            events.write(piece)?;
            came.send_replace(());
            Ok(())
        },
    );
    if let Some(stored) = read {
        let _ = reply.send(stored);
    }
}

/// Gives each decoded piece to `keep`, to the end. `None`: nobody waits any more.
fn read_all(
    pieces: Receiver<Bytes>,
    codings: &[Coding],
    most: Option<u64>,
    is_left: impl Fn() -> bool,
    mut keep: impl FnMut(&[u8]) -> io::Result<()>,
) -> Option<Result<(), StoreError>> {
    let mut arriving = Arriving {
        pieces,
        now: Bytes::new(),
    };
    // Nothing at all is a body with nothing in any encoding: what a HEAD gets.
    if arriving.fill_buf().is_ok_and(<[u8]>::is_empty) {
        return Some(Ok(()));
    }
    let mut source: Box<dyn Read> = Box::new(arriving);
    for coding in codings.iter().rev() {
        source = match coding {
            Coding::Brotli => Box::new(Decompressor::new(source, PIECE)),
            Coding::Gzip => Box::new(MultiGzDecoder::new(source)),
            Coding::Zstd => Box::new(Zstd::new(source)),
        };
    }
    let mut piece = vec![0; PIECE];
    let mut left = most;
    while !is_left() {
        match source.read(&mut piece) {
            Ok(0) => return Some(Ok(())),
            Ok(read) => {
                if let Some(left) = &mut left {
                    let Some(now) = left.checked_sub(read as u64) else {
                        return Some(Err(StoreError::TooLong));
                    };
                    *left = now;
                }
                if let Err(error) = keep(&piece[..read]) {
                    return Some(Err(StoreError::NotKept(error)));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                return Some(Err(StoreError::NeedsMemory));
            }
            Err(error) => return Some(Err(StoreError::NotDecoded(error))),
        }
    }
    None
}

/// The pieces of a body as they arrive, one after another.
struct Arriving {
    pieces: Receiver<Bytes>,
    now: Bytes,
}

impl BufRead for Arriving {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        while self.now.is_empty() {
            match self.pieces.blocking_recv() {
                Some(piece) => self.now = piece,
                None => break,
            }
        }
        Ok(&self.now)
    }

    fn consume(&mut self, amount: usize) {
        self.now = self.now.split_off(amount);
    }
}

impl Read for Arriving {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.fill_buf()?.read(buffer)?;
        self.consume(read);
        Ok(read)
    }
}

/// Every frame of a zstd body: the decoder reads one.
struct Zstd<R: Read> {
    source: BufReader<R>,
    decoder: FrameDecoder,
    in_frame: bool,
}

impl<R: Read> Zstd<R> {
    fn new(source: R) -> Self {
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(MOST_WINDOW);
        Self {
            source: BufReader::new(source),
            decoder,
            in_frame: false,
        }
    }

    /// Starts the next frame. `false`: there are no more.
    fn next_frame(&mut self) -> io::Result<bool> {
        while !self.source.fill_buf()?.is_empty() {
            match self.decoder.init(&mut self.source) {
                Ok(()) => return Ok(true),
                // A frame for somebody else, which says how long it is.
                Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                    length,
                    ..
                })) => {
                    let mut skipped = (&mut self.source).take(length.into());
                    if io::copy(&mut skipped, &mut io::sink())? < length.into() {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                }
                Err(
                    error @ (FrameDecoderError::WindowSizeTooBig { .. }
                    | FrameDecoderError::FrameHeaderError(FrameHeaderError::WindowTooBig {
                        ..
                    })),
                ) => return Err(io::Error::new(io::ErrorKind::OutOfMemory, error)),
                Err(error) => return Err(io::Error::other(error)),
            }
        }
        Ok(false)
    }
}

impl<R: Read> Read for Zstd<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.in_frame {
                while self.decoder.can_collect() == 0 && !self.decoder.is_finished() {
                    self.decoder
                        .decode_blocks(&mut self.source, BlockDecodingStrategy::UptoBlocks(1))
                        .map_err(io::Error::other)?;
                }
                if self.decoder.can_collect() > 0 {
                    return self.decoder.read(buffer);
                }
                self.in_frame = false;
            }
            if !self.next_frame()? {
                return Ok(0);
            }
            self.in_frame = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    use super::*;

    fn gzip(content: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(content).unwrap();
        encoder.finish().unwrap()
    }

    /// It says how much it needs before it has anything, and the memory is taken then.
    #[test]
    fn a_frame_that_asks_for_too_much_memory_is_not_decoded() {
        // Its number, a header with a window of 2^(10 + n), and an empty last block.
        let frame = |n: u8| vec![0x28, 0xb5, 0x2f, 0xfd, 0, n << 3, 1, 0, 0];
        // The same with no window, which is then as long as it says that all of it is.
        let whole = [
            &[0x28, 0xb5, 0x2f, 0xfd, 0xe0][..],
            &u64::MAX.to_le_bytes(),
            &[1, 0, 0],
        ];
        let zstd = &[Coding::Zstd][..];
        assert_eq!(stored(&frame(13), zstd, 5).unwrap(), b"");
        for (body, codings) in [
            (frame(14), zstd),
            (frame(17), zstd),
            (frame(31), zstd),
            (whole.concat(), zstd),
            // After another one, and inside something else.
            ([frame(13), frame(14)].concat(), zstd),
            (gzip(&frame(14)), &[Coding::Zstd, Coding::Gzip]),
            (super::tests::zstd(&frame(14)), &[Coding::Zstd; 2]),
        ] {
            let error = stored(&body, codings, 5).unwrap_err();
            assert!(matches!(error, StoreError::NeedsMemory), "{error:?}");
        }
    }

    fn zstd(content: &[u8]) -> Vec<u8> {
        compress_to_vec(content, CompressionLevel::Fastest)
    }

    /// `hello hello hello\n` a hundred times, by Node's brotli: there is no encoder here.
    const BROTLI: &[u8] = &[
        0x1b, 0x07, 0x07, 0xf8, 0x8d, 0x94, 0x6e, 0xde, 0x44, 0x55, 0x86, 0xd6, 0x0a, 0x20, 0x6c,
        0x6f, 0x0a, 0x1e, 0xc7, 0xea, 0x80, 0x10, 0x58, 0xad, 0xb0, 0x12,
    ];

    fn stored(content: &[u8], codings: &[Coding], piece: usize) -> Result<Vec<u8>, StoreError> {
        let count = content.len() / piece + 1;
        let (send, pieces) = tokio::sync::mpsc::channel(count);
        for piece in content.chunks(piece) {
            send.try_send(Bytes::copy_from_slice(piece)).unwrap();
        }
        drop(send);
        let (reply, mut stored) = tokio::sync::oneshot::channel();
        store(pieces, codings, None, reply);
        let body = stored.try_recv().unwrap()?;
        Ok(body.bytes(0, usize::MAX).unwrap())
    }

    #[test]
    fn a_header_says_what_was_put_on_and_in_which_order() {
        use Coding::{Brotli, Gzip, Zstd};
        for (header, expected) in [
            ("", Some(vec![])),
            ("identity", Some(vec![])),
            ("UTF-8", Some(vec![])),
            ("aws-chunked, gzip", Some(vec![Gzip])),
            ("utf-16", None),
            ("GZIP", Some(vec![Gzip])),
            ("x-gzip, br,,zstd", Some(vec![Gzip, Brotli, Zstd])),
            ("deflate", None),
            ("gzip, aes128gcm", None),
            ("gzip,gzip,gzip,gzip,gzip", Some(vec![Gzip; 5])),
            ("gzip,gzip,gzip,gzip,gzip,gzip", None),
            (&"br,".repeat(100_000), None),
        ] {
            assert_eq!(Coding::all_of(header), expected, "{header}");
        }
    }

    #[test]
    fn each_encoding_is_taken_off_however_it_arrives() {
        let content: Vec<u8> = (0..60_000u32).flat_map(u32::to_le_bytes).collect();
        let twice = [gzip(&content), gzip(b"more")].concat();
        let frames = [
            zstd(&content),
            // A frame to skip: its number, how long it is, and what it says.
            [
                &0x184D_2A50u32.to_le_bytes()[..],
                &3u32.to_le_bytes(),
                b"abc",
            ]
            .concat(),
            zstd(b"more"),
        ]
        .concat();
        let more = [&content[..], b"more"].concat();
        let hello = b"hello hello hello\n".repeat(100);
        for piece in [1, 1000, usize::MAX / 2] {
            for (body, codings, expected) in [
                (&content, &[][..], &content),
                (&gzip(&content), &[Coding::Gzip], &content),
                (&twice, &[Coding::Gzip], &more),
                (&zstd(&content), &[Coding::Zstd], &content),
                (&frames, &[Coding::Zstd], &more),
                (&BROTLI.to_vec(), &[Coding::Brotli], &hello),
                (
                    &zstd(&gzip(&content)),
                    &[Coding::Gzip, Coding::Zstd],
                    &content,
                ),
                (&Vec::new(), &[Coding::Gzip, Coding::Brotli], &Vec::new()),
            ] {
                let kept = stored(body, codings, piece).unwrap();
                assert!(kept == *expected, "{codings:?} in pieces of {piece}");
            }
        }
    }

    #[test]
    fn what_is_cut_or_is_something_else_is_an_error() {
        let content = b"hello hello hello\n".repeat(100);
        for coding in [Coding::Gzip, Coding::Zstd, Coding::Brotli] {
            let whole = match coding {
                Coding::Gzip => gzip(&content),
                Coding::Zstd => zstd(&content),
                Coding::Brotli => BROTLI.to_vec(),
            };
            for body in [&whole[..whole.len() / 2], b"not that at all"] {
                assert!(
                    matches!(stored(body, &[coding], 5), Err(StoreError::NotDecoded(_))),
                    "{coding:?}"
                );
            }
        }
    }
    #[test]
    fn it_ends_when_nobody_waits_even_with_more_to_decode() {
        let (send, pieces) = tokio::sync::mpsc::channel(1);
        send.try_send(gzip(&vec![0; 1 << 20]).into()).unwrap();
        let (reply, stored) = tokio::sync::oneshot::channel();
        drop(stored);
        let (say, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            store(pieces, &[Coding::Gzip], None, reply);
            say.send(()).unwrap();
        });
        // `send` is still open: read to its end, it would wait for ever.
        assert!(
            ended
                .recv_timeout(std::time::Duration::from_secs(10))
                .is_ok()
        );
        drop(send);
    }
}
