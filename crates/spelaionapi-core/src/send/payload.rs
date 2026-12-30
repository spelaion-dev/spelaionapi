//! A request's body, ready to be sent: text and opened files, one after another. A file is never
//! read whole: it can be larger than the memory there is.

use std::collections::VecDeque;
use std::fs::File;
use std::future::poll_fn;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, ready};
use std::time::Instant;

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncRead, ReadBuf};

use super::error::SendProblem;
use super::signing::BodyHash;

/// hyper asks for a piece only when it has room for it. In one piece a body of any size would
/// count as sent at once, and its time as the server's.
const PIECE: usize = 64 * 1024;

/// What a body has, in order. Its clones share the opened files, so only one is sent at a time.
#[derive(Clone, Default)]
pub struct Payload {
    stretches: Vec<Stretch>,
}

/// A piece of a body, to be shown. It may have a secret: it has no `Debug`.
pub(crate) enum BodyShown {
    Text(String),
    /// `None`: how much it has was not looked at.
    File {
        path: PathBuf,
        len: Option<u64>,
    },
}

#[derive(Clone)]
enum Stretch {
    Bytes(Bytes),
    File(Arc<OpenedFile>),
    /// Of what is only seen: it cannot be sent.
    Seen(SeenFile),
}

/// A file that was not opened.
#[derive(Clone)]
pub(super) struct SeenFile {
    pub path: PathBuf,
    /// `None`: it was not looked at.
    pub len: Option<u64>,
}

/// A file as it was when it was opened: as much of it is sent as it had then.
pub(super) struct OpenedFile {
    path: PathBuf,
    file: File,
    len: u64,
}

impl OpenedFile {
    pub fn new(path: PathBuf, file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self { path, file, len })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// All of it: for what is small, and is not sent as it is.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        use std::io::{Read as _, Seek as _};
        let mut file = &self.file;
        file.rewind()?;
        let mut whole = Vec::new();
        file.take(self.len).read_to_end(&mut whole)?;
        Ok(whole)
    }
}

impl Stretch {
    fn len(&self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.len() as u64,
            Self::File(file) => file.len,
            Self::Seen(file) => file.len.unwrap_or_default(),
        }
    }
}

impl Payload {
    pub(super) fn push(&mut self, bytes: impl Into<Bytes>) {
        self.stretches.push(Stretch::Bytes(bytes.into()));
    }

    pub(super) fn push_file(&mut self, file: OpenedFile) {
        self.stretches.push(Stretch::File(Arc::new(file)));
    }

    pub(super) fn push_seen(&mut self, file: SeenFile) {
        self.stretches.push(Stretch::Seen(file));
    }

    pub(super) fn append(&mut self, mut other: Self) {
        self.stretches.append(&mut other.stretches);
    }

    /// Whether how much it has is known: always, of what is sent.
    pub(crate) fn has_known_len(&self) -> bool {
        let is_known = |stretch: &Stretch| match stretch {
            Stretch::Bytes(_) | Stretch::File(_) => true,
            Stretch::Seen(file) => file.len.is_some(),
        };
        self.stretches.iter().all(is_known)
    }

    pub(crate) fn len(&self) -> u64 {
        self.stretches.iter().map(Stretch::len).sum()
    }

    /// What it has that is no file. Nothing is said of where each file was.
    pub(super) fn written(&self) -> Vec<u8> {
        let mut written = Vec::new();
        for stretch in &self.stretches {
            match stretch {
                Stretch::Bytes(bytes) => written.extend_from_slice(bytes),
                Stretch::File(_) => {}
                Stretch::Seen(_) => {}
            }
        }
        written
    }

    /// What it is signed by. It is read in pieces, as it is sent.
    pub(super) async fn hash(&self) -> Result<BodyHash, SendProblem> {
        let (mut upload, _) = Upload::new(self.clone(), None);
        let mut hash = Sha256::new();
        while let Some(piece) = poll_fn(|cx| upload.poll_piece(cx)).await {
            hash.update(&piece?);
            // A long one leaves its place to whoever cancels it.
            tokio::task::yield_now().await;
        }
        Ok(hash.finalize().into())
    }

    /// What it has, in order, with no file read.
    pub(crate) fn shown(&self) -> Vec<BodyShown> {
        let one = |stretch: &Stretch| match stretch {
            Stretch::Bytes(bytes) => BodyShown::Text(String::from_utf8_lossy(bytes).into_owned()),
            Stretch::File(file) => BodyShown::File {
                path: file.path.clone(),
                len: Some(file.len),
            },
            Stretch::Seen(file) => BodyShown::File {
                path: file.path.clone(),
                len: file.len,
            },
        };
        self.stretches.iter().map(one).collect()
    }

    /// All of it.
    #[cfg(test)]
    pub(super) fn read(&self) -> Vec<u8> {
        use std::io::{Read as _, Seek as _};
        let mut whole = Vec::new();
        for stretch in &self.stretches {
            match stretch {
                Stretch::Bytes(bytes) => whole.extend_from_slice(bytes),
                Stretch::File(opened) => {
                    let mut file = opened.file.try_clone().unwrap();
                    file.rewind().unwrap();
                    file.take(opened.len).read_to_end(&mut whole).unwrap();
                }
                Stretch::Seen(_) => panic!("it was not opened"),
            }
        }
        whole
    }
}

macro_rules! from {
    ($($bytes:ty),+) => {
        $(impl From<$bytes> for Payload {
            fn from(bytes: $bytes) -> Self {
                let stretches = vec![Stretch::Bytes(bytes.into())];
                Self { stretches }
            }
        })+
    };
}

from!(Bytes, Vec<u8>, String, &'static str);

/// A body on its way, in pieces.
pub(super) struct Upload {
    next: VecDeque<Stretch>,
    reading: Option<Reading>,
    /// Bytes not handed over yet.
    left: u64,
    signed: Option<Signed>,
    told: Arc<Told>,
}

/// What a body was signed as, and what has gone of it.
struct Signed {
    as_was: BodyHash,
    so_far: Sha256,
}

impl Signed {
    /// Whether what has gone is the whole of what was signed.
    fn is_all(&self) -> bool {
        BodyHash::from(self.so_far.clone().finalize()) == self.as_was
    }
}

struct Reading {
    opened: Arc<OpenedFile>,
    file: tokio::fs::File,
    left: u64,
    piece: Vec<u8>,
}

#[derive(Default)]
struct Told {
    ended: OnceLock<Instant>,
    failed: OnceLock<SendProblem>,
}

/// What became of a body: hyper has it until the send ends, and says less.
#[derive(Clone)]
pub(super) struct Sent(Arc<Told>);

impl Sent {
    /// When the last piece was handed over, once it was.
    pub fn at(&self) -> Option<Instant> {
        self.0.ended.get().copied()
    }

    /// Why the rest of it could not be read.
    pub fn problem(&self) -> Option<SendProblem> {
        self.0.failed.get().cloned()
    }
}

/// The rest of a file could not be read. It ends the send: what was written is not a whole body.
#[derive(Debug, Clone, thiserror::Error)]
#[error(transparent)]
pub(super) struct NotRead(SendProblem);

impl Upload {
    /// `signed` is the hash that it was signed by, if it was: anything else does not go whole.
    pub fn new(payload: Payload, signed: Option<BodyHash>) -> (Self, Sent) {
        let told = Arc::new(Told::default());
        let left = payload.len();
        // hyper asks an empty body for nothing: it has been sent already.
        if left == 0 {
            let _ = told.ended.set(Instant::now());
        }
        let upload = Self {
            next: payload.stretches.into(),
            reading: None,
            left,
            signed: signed.map(|as_was| Signed {
                as_was,
                so_far: Sha256::new(),
            }),
            told: told.clone(),
        };
        (upload, Sent(told))
    }

    fn poll_piece(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Bytes, SendProblem>>> {
        loop {
            if let Some(reading) = &mut self.reading {
                if reading.left > 0 {
                    return reading.poll_piece(cx).map(Some);
                }
                self.reading = None;
            }
            match self.next.front_mut() {
                None => return Poll::Ready(None),
                Some(Stretch::Bytes(bytes)) if !bytes.is_empty() => {
                    let piece = bytes.split_to(PIECE.min(bytes.len()));
                    return Poll::Ready(Some(Ok(piece)));
                }
                Some(Stretch::Bytes(_)) => {}
                Some(Stretch::File(opened)) => match Reading::new(opened.clone()) {
                    Ok(reading) => self.reading = Some(reading),
                    Err(error) => {
                        let problem = opened.unread(&error);
                        return Poll::Ready(Some(Err(problem)));
                    }
                },
                Some(Stretch::Seen(file)) => {
                    let problem = SendProblem::FileUnread {
                        file: file.path.clone(),
                        detail: "it was not opened to be sent".to_owned(),
                    };
                    return Poll::Ready(Some(Err(problem)));
                }
            }
            self.next.pop_front();
        }
    }
}

impl OpenedFile {
    fn unread(&self, error: &io::Error) -> SendProblem {
        SendProblem::FileUnread {
            file: self.path.clone(),
            detail: error.to_string(),
        }
    }
}

impl Reading {
    /// From its start: a request that a connection gave back is sent by another one.
    fn new(opened: Arc<OpenedFile>) -> io::Result<Self> {
        use std::io::Seek as _;
        let mut file = opened.file.try_clone()?;
        file.rewind()?;
        Ok(Self {
            file: tokio::fs::File::from_std(file),
            left: opened.len,
            piece: Vec::new(),
            opened,
        })
    }

    fn poll_piece(&mut self, cx: &mut Context<'_>) -> Poll<Result<Bytes, SendProblem>> {
        let most = usize::try_from(self.left).map_or(PIECE, |left| left.min(PIECE));
        self.piece.resize(most, 0);
        let mut into = ReadBuf::new(&mut self.piece);
        let read = ready!(Pin::new(&mut self.file).poll_read(cx, &mut into));
        let len = into.filled().len();
        Poll::Ready(match read {
            Err(error) => Err(self.opened.unread(&error)),
            Ok(()) if len == 0 => Err(SendProblem::FileCut {
                file: self.opened.path.clone(),
            }),
            Ok(()) => {
                self.left -= len as u64;
                let mut piece = std::mem::take(&mut self.piece);
                piece.truncate(len);
                Ok(piece.into())
            }
        })
    }
}

impl Body for Upload {
    type Data = Bytes;
    type Error = NotRead;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, NotRead>>> {
        let mut piece = match ready!(self.poll_piece(cx)) {
            None => return Poll::Ready(None),
            Some(piece) => piece,
        };
        let left = piece
            .as_ref()
            .map_or(self.left, |piece| self.left - piece.len() as u64);
        if let (Ok(some), Some(signed)) = (&piece, &mut self.signed) {
            signed.so_far.update(some);
            // The server is left without the last piece: it never takes it for a whole one.
            if left == 0 && !signed.is_all() {
                piece = Err(SendProblem::BodyChanged);
            }
        }
        let piece = match piece {
            Ok(piece) => piece,
            Err(problem) => {
                let _ = self.told.failed.set(problem.clone());
                return Poll::Ready(Some(Err(NotRead(problem))));
            }
        };
        self.left = left;
        if self.left == 0 {
            let _ = self.told.ended.set(Instant::now());
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek as _, SeekFrom, Write as _};

    use super::*;

    fn opened(text: &[u8]) -> (tempfile::NamedTempFile, Payload) {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(text).unwrap();
        file.flush().unwrap();
        let mut payload = Payload::from("before");
        let path = file.path().to_path_buf();
        let opened = OpenedFile::new(path.clone(), File::open(path).unwrap()).unwrap();
        payload.push_file(opened);
        payload.push("");
        payload.push("after");
        (file, payload)
    }

    async fn next(upload: &mut Upload) -> Option<Result<Bytes, SendProblem>> {
        let frame = poll_fn(|cx| Pin::new(&mut *upload).poll_frame(cx)).await?;
        Some(match frame {
            Ok(frame) => Ok(frame.into_data().unwrap()),
            Err(NotRead(problem)) => Err(problem),
        })
    }

    #[tokio::test]
    async fn a_body_goes_whole_in_pieces_and_says_how_long_it_is() {
        let text = b"0123456789".repeat(20_000);
        let (_file, payload) = opened(&text);
        // Twice, as when a connection gives a request back. A signed one goes as any other.
        for signed in [None, Some(payload.hash().await.unwrap())] {
            let (mut upload, sent) = Upload::new(payload.clone(), signed);
            let mut whole = Vec::new();
            assert_eq!(upload.size_hint().exact(), Some(200_011));
            while let Some(piece) = next(&mut upload).await {
                assert!(sent.at().is_none() || upload.is_end_stream());
                let piece = piece.unwrap();
                assert!(!piece.is_empty() && piece.len() <= PIECE);
                whole.extend_from_slice(&piece);
                let left = 200_011 - whole.len() as u64;
                assert_eq!(upload.size_hint().exact(), Some(left));
            }
            assert!(sent.at().is_some() && sent.problem().is_none());
            assert_eq!(whole, [b"before", &text[..], b"after"].concat());
        }
    }

    #[tokio::test]
    async fn an_empty_body_has_been_sent_already() {
        let mut empty = Payload::default();
        empty.push("");
        for payload in [Payload::default(), empty] {
            assert_eq!(payload.hash().await, Ok(Sha256::digest("").into()));
            let (mut upload, sent) = Upload::new(payload, None);
            assert!(sent.at().is_some() && upload.is_end_stream());
            assert!(next(&mut upload).await.is_none());
        }
    }

    #[tokio::test]
    async fn a_file_that_grows_sends_what_it_had_and_one_that_is_cut_ends_the_send() {
        let text = vec![b'x'; 3 * PIECE];
        let (mut file, payload) = opened(&text);
        file.write_all(&text).unwrap();
        let (mut upload, _) = Upload::new(payload.clone(), None);
        let mut len = 0;
        while let Some(piece) = next(&mut upload).await {
            len += piece.unwrap().len();
        }
        assert_eq!(len, "before".len() + text.len() + "after".len());

        file.as_file().set_len(PIECE as u64).unwrap();
        let cut = SendProblem::FileCut {
            file: file.path().to_path_buf(),
        };
        assert_eq!(payload.hash().await, Err(cut));
        let (mut upload, sent) = Upload::new(payload, None);
        let problem = loop {
            match next(&mut upload).await.unwrap() {
                Ok(piece) => assert_ne!(piece, "after", "as if nothing was missing"),
                Err(problem) => break problem,
            }
        };
        let file = file.path().to_path_buf();
        assert_eq!(problem, SendProblem::FileCut { file });
        assert_eq!(sent.problem(), Some(problem));
        assert!(sent.at().is_none());
    }

    /// What was read to sign it is what is sent: a file that is written meanwhile does not go
    /// whole, though it has as much as it had.
    #[tokio::test]
    async fn a_file_that_changes_once_it_is_signed_ends_the_send() {
        let text = vec![b'x'; 3 * PIECE];
        let (mut file, payload) = opened(&text);
        let hash = payload.hash().await.unwrap();
        let whole = [b"before", &text[..], b"after"].concat();
        assert_eq!(hash, BodyHash::from(Sha256::digest(&whole)));

        file.seek(SeekFrom::Start(PIECE as u64)).unwrap();
        file.write_all(b"y").unwrap();
        file.flush().unwrap();
        let (mut upload, sent) = Upload::new(payload, Some(hash));
        let mut len = 0;
        let problem = loop {
            match next(&mut upload).await.unwrap() {
                Ok(piece) => len += piece.len(),
                Err(problem) => break problem,
            }
        };
        assert_eq!(problem, SendProblem::BodyChanged);
        assert_eq!(sent.problem(), Some(problem));
        assert!(sent.at().is_none());
        assert_eq!(len, whole.len() - "after".len());
    }
}
