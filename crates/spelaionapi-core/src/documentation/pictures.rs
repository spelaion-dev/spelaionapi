//! The pictures of a documentation (ADR-015). One of the repository is a file of the collection, by
//! the rule of a body's file and whoever's the folder is. One of a server is asked for only when
//! the person says so, once, and with nothing that is theirs.

use std::fs::File;
use std::io::{self, Read};
use std::time::Duration;

use spelaion_files::secret_reading::SecretSources;

use super::addresses::web_address;
use crate::body::{MOST_BYTES, NotShown, Picture, picture_in};
use crate::collections::BodyFileProblem;
use crate::folders::Folders;
use crate::proxy::PersonsProxy;
use crate::send::{Client, Limits, Outgoing, SendError, SendState, Terms};

/// How long one of a server may take.
const LONGEST: Duration = Duration::from_secs(30);

/// Why a picture is not shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoPicture {
    #[error("its file: {0}")]
    File(BodyFileProblem),
    #[error("{0}")]
    NotShown(NotShown),
    #[error("it is not the address of a server")]
    NotWeb,
    /// Also an answer that points somewhere else: nobody was shown that address.
    #[error("the server answered {status}")]
    Status { status: u16 },
    #[error("{0}")]
    NotSent(Box<SendError>),
    #[error("it took too long")]
    TooLong,
}

/// The picture that the documentation of `folder`, or of a request in it, names `file`.
pub fn of_the_repository(
    folders: &Folders,
    folder: &str,
    file: &str,
) -> Result<(Picture, Vec<u8>), NoPicture> {
    let opened = folders.open_picture(folder, file);
    read(opened.map_err(NoPicture::File)?)
}

fn read(file: File) -> Result<(Picture, Vec<u8>), NoPicture> {
    let mut bytes = Vec::new();
    // One more than what is shown, to know that there is more.
    let read = file.take(MOST_BYTES + 1).read_to_end(&mut bytes);
    read.map_err(|error: io::Error| {
        NoPicture::NotShown(NotShown::NotRead {
            detail: error.to_string(),
        })
    })?;
    drawn(bytes)
}

/// Asks the server of `address` for it, by the way that the person's requests go. It goes with no
/// cookie and no credential, and nowhere else than where it says.
pub async fn of_a_server(
    address: &str,
    proxy: PersonsProxy,
    sources: &SecretSources,
) -> Result<(Picture, Vec<u8>), NoPicture> {
    let address = web_address(address).ok_or(NoPicture::NotWeb)?;
    let accept = ("Accept".to_owned(), "image/*".to_owned());
    let outgoing = Outgoing::new("GET", &address, &[accept], "").map_err(|_| NoPicture::NotWeb)?;
    let terms = Terms {
        proxy: Some(proxy.with(sources)),
        limits: Limits {
            connect: LONGEST,
            whole: Some(LONGEST),
        },
        ..Terms::default()
    };
    // One of its own: it has no cookies, and nothing of it is kept.
    let mut sending = Client::keeping_at_most(MOST_BYTES).send(outgoing, terms);
    // Its own limit stops while it asks something, and here there is nobody to answer.
    let ended = tokio::time::timeout(LONGEST * 2, sending.ended()).await;
    match ended.map_err(|_| NoPicture::TooLong)? {
        SendState::Done(answer) => match answer.head.status {
            200 => {
                let (picture, bytes) = answer.body.picture().map_err(NoPicture::NotShown)?;
                known(picture).map(|picture| (picture, bytes))
            }
            status => Err(NoPicture::Status { status }),
        },
        SendState::Failed(failure) => Err(NoPicture::NotSent(Box::new(failure.error.clone()))),
        SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. }
        | SendState::Cancelled => Err(NoPicture::TooLong),
    }
}

fn drawn(bytes: Vec<u8>) -> Result<(Picture, Vec<u8>), NoPicture> {
    let picture = picture_in(&bytes).map_err(NoPicture::NotShown)?;
    known(picture).map(|picture| (picture, bytes))
}

/// The ones that a documentation has.
fn known(picture: Picture) -> Result<Picture, NoPicture> {
    match picture {
        Picture::Png | Picture::Jpeg | Picture::Gif | Picture::Webp => Ok(picture),
        Picture::Ico => Err(NoPicture::NotShown(NotShown::NotPicture)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// The start of a PNG, which says that it has this many pixels on each side.
    fn png(side: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend(side.to_be_bytes());
        png.extend(side.to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    #[test]
    fn a_picture_of_the_repository_is_one_of_the_collection() {
        let personal = tempfile::tempdir().unwrap();
        let apis = personal.path().join("apis");
        fs::create_dir_all(apis.join("shop/orders")).unwrap();
        fs::create_dir_all(apis.join("other")).unwrap();
        fs::write(apis.join("shop/a b.png"), png(1)).unwrap();
        fs::write(apis.join("other/a.png"), png(1)).unwrap();
        fs::write(personal.path().join("own.png"), png(1)).unwrap();
        fs::write(apis.join("shop/huge.png"), png(60_000)).unwrap();
        fs::write(apis.join("shop/a.svg"), "<svg/>").unwrap();
        let ico = b"\x00\x00\x01\x00\x01\x00\x01\x01\x00\x00\x01\x00\x20\x00\x04\x00\x00\x00\x16\x00\x00\x00aaaa";
        fs::write(apis.join("shop/a.ico"), ico).unwrap();
        let heavy = fs::File::create(apis.join("shop/heavy.png")).unwrap();
        heavy.set_len(MOST_BYTES + 1).unwrap();
        let folders = Folders::new(personal.path());
        let of = |folder, file: &str| of_the_repository(&folders, folder, file);

        assert_eq!(of("shop", "a b.png"), Ok((Picture::Png, png(1))));
        assert_eq!(of("shop/orders", "../a b.png"), Ok((Picture::Png, png(1))));
        // The person's own too: an import writes the text of somebody else there.
        let whole = personal.path().join("own.png").display().to_string();
        for file in [
            "../other/a.png",
            "../../own.png",
            "orders/../../other/a.png",
            &whole,
            r"\\server\share\a.png",
            "a b.png:stream",
        ] {
            let outside = Err(NoPicture::File(BodyFileProblem::Outside));
            assert_eq!(of("shop", file), outside, "{file}");
        }
        // A device on Windows, and a file that is not there on the others.
        assert!(matches!(of("shop", "nul"), Err(NoPicture::File(_))));
        let not_there = Err(NoPicture::File(BodyFileProblem::NotThere));
        assert_eq!(of("shop", "b.png"), not_there);
        assert!(of("", "shop/a b.png").is_err());
        assert!(of("/closed/shop", "a b.png").is_err());
        for (file, why) in [
            ("huge.png", NotShown::TooLarge),
            ("a.svg", NotShown::NotPicture),
            ("a.ico", NotShown::NotPicture),
        ] {
            assert_eq!(of("shop", file), Err(NoPicture::NotShown(why)), "{file}");
        }
        assert!(of("shop", "heavy.png").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_takes_it_nowhere_else() {
        let personal = tempfile::tempdir().unwrap();
        let apis = personal.path().join("apis");
        fs::create_dir_all(apis.join("shop")).unwrap();
        let own = personal.path().join("own.png");
        fs::write(&own, png(1)).unwrap();
        std::os::unix::fs::symlink(&own, apis.join("shop/a.png")).unwrap();
        let folders = Folders::new(personal.path());
        let outside = Err(NoPicture::File(BodyFileProblem::Outside));
        assert_eq!(of_the_repository(&folders, "shop", "a.png"), outside);
    }

    /// A server that gives `answer` to everybody, and what it was asked.
    async fn server(answer: Vec<u8>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let noted = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut said = Vec::new();
                while !said.ends_with(b"\r\n\r\n") {
                    let mut some = [0; 1024];
                    match stream.read(&mut some).await {
                        Ok(read) if read > 0 => said.extend(&some[..read]),
                        Ok(_) | Err(_) => break,
                    }
                }
                let said = String::from_utf8_lossy(&said).into_owned();
                noted.lock().unwrap().push(said);
                let _ = stream.write_all(&answer).await;
            }
        });
        (address, asked)
    }

    fn with(status: &str, body: &[u8]) -> Vec<u8> {
        let len = body.len();
        let head = format!("HTTP/1.1 {status}\r\ncontent-length: {len}\r\nconnection: close\r\n");
        [head.as_bytes(), b"set-cookie: a=b\r\n\r\n", body].concat()
    }

    async fn of(address: &str) -> Result<(Picture, Vec<u8>), NoPicture> {
        of_a_server(address, PersonsProxy::directly(), &SecretSources::system()).await
    }

    #[tokio::test]
    async fn a_picture_of_a_server_is_asked_for_once_with_nothing_of_the_person() {
        let (address, asked) = server(with("200 OK", &png(1))).await;
        for times in 1..=2 {
            assert_eq!(
                of(&format!("{address}/a")).await,
                Ok((Picture::Png, png(1)))
            );
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), times);
            let said = asked[times - 1].to_lowercase();
            assert!(said.starts_with("get /a http/1.1\r\n"), "{said}");
            for not_said in ["cookie", "authorization", "referer"] {
                assert!(!said.contains(not_said), "{said}");
            }
        }
    }

    #[tokio::test]
    async fn nothing_but_a_picture_is_shown_and_it_goes_nowhere_else() {
        let (far, asked) = server(with("200 OK", &png(1))).await;
        let points =
            format!("HTTP/1.1 302 Found\r\nlocation: {far}/a\r\ncontent-length: 0\r\n\r\n");
        let (address, _) = server(points.into_bytes()).await;
        assert_eq!(of(&address).await, Err(NoPicture::Status { status: 302 }));
        assert!(asked.lock().unwrap().is_empty());

        let (address, _) = server(with("200 OK", b"<svg/>")).await;
        let not_picture = Err(NoPicture::NotShown(NotShown::NotPicture));
        assert_eq!(of(&address).await, not_picture);
        for address in ["file:///a.png", "a.png", "http://u:p@127.0.0.1/"] {
            assert_eq!(of(address).await, Err(NoPicture::NotWeb), "{address}");
        }
    }
}
