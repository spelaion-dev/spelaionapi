//! What went and came by the network in a send, to be read and copied: how each connection was
//! opened, and what was really said by it. What may be secret is not in it, only where it was:
//! `redacted` takes it out, and gives each one apart when somebody asks for that one.

mod redacted;

use std::fmt;

use crate::send::Way;

/// What was said in a send that has ended, as far as it got.
#[derive(PartialEq, Eq)]
pub struct Conversation {
    /// The request that was asked for, and each one that followed an answer.
    pub exchanges: Vec<Exchange>,
    /// What was taken out, each by its number.
    secrets: Vec<String>,
}

/// It has the secrets that were taken out.
impl fmt::Debug for Conversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Conversation")
            .field("exchanges", &self.exchanges)
            .finish_non_exhaustive()
    }
}

impl Conversation {
    /// One of the secrets that were taken out, by its number. It is asked for one at a time.
    pub fn secret(&self, id: u32) -> Option<&str> {
        let at = usize::try_from(id).ok()?;
        self.secrets.get(at).map(String::as_str)
    }
}

/// A text without its secrets.
pub type Text = Vec<Piece>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Said(String),
    /// Something that may be secret.
    Hidden {
        /// Its number, for `Conversation::secret`.
        id: u32,
        /// What it is called, as `Authorization`. Empty when nothing says it.
        name: String,
    },
    /// What a file has, which is not here: only its length.
    File {
        bytes: u64,
    },
}

/// A request and its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    /// `https://api.test:8443`.
    pub to: Text,
    pub opened: Opened,
    pub sent: Head,
    /// `None`: it had none, or nothing of the request went.
    pub body: Option<SentBody>,
    pub came: Head,
}

/// How the connection was opened, as far as it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// It was open from another send. The rest is from when it was opened.
    pub was_open: bool,
    /// What it went by, which looks the name up at its end. `None`: it went directly.
    pub way: Option<Way>,
    /// The name that was looked up, and what it gave. `None`: it is written in numbers.
    pub name: Option<Text>,
    pub addresses: Vec<Text>,
    /// The address that answered.
    pub connected: Option<Text>,
    /// `None`: it is in clear, or it did not get to it.
    pub tls: Option<Tls>,
    /// The server's own first. Also when it was not believed.
    pub certificates: Vec<Certificate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tls {
    /// `TLS 1.3`.
    pub version: String,
    /// `TLS_AES_256_GCM_SHA384`.
    pub cipher: String,
    /// `h2`. `None`: the server did not choose any.
    pub protocol: Option<String>,
    /// Whether the server was verified.
    pub is_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// `None`: it could not be read.
    pub says: Option<CertificateSays>,
    /// Its SHA-256, as everybody writes it: `AB:CD:…`.
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateSays {
    /// `O=Shop, CN=api.test`.
    pub subject: Text,
    pub issuer: Text,
    /// The names and addresses that it is for.
    pub names: Vec<Text>,
    /// In seconds since 1970.
    pub from: i64,
    pub until: i64,
}

/// The first line of a request or of an answer, and its headers. By HTTP/2 the first line is
/// headers too, as `:path`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    pub lines: Vec<Text>,
    /// Whether there was more.
    pub is_cut: bool,
}

/// The body of a request, as it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentBody {
    /// `None`: it is not text.
    pub text: Option<Text>,
    /// Whether `text` is only its start.
    pub is_cut: bool,
    /// All of it, in bytes.
    pub len: u64,
    /// Whether all of it went.
    pub is_whole: bool,
}
