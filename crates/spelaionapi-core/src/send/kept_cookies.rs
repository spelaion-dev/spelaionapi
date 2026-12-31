//! The cookies that are kept after closing the app (ADR-018): one file for each environment whose
//! cookies the person chose to keep, encrypted with a key that is only in the system's keychain.
//! Only bytes and files are here: which cookies there are, `cookies.rs` says.

use std::collections::HashMap;
use std::fs::TryLockError;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, TryLockError as Busy,
};
use std::time::{Duration, Instant, SystemTime};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::rand;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};
use spelaion_files::Secret;
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::keychain::{Keychain, KeychainError, forget, remember};
use spelaion_files::keychain_names::KeychainScope;

/// How a file starts. One that is only this has no cookie: it says that they are kept.
const START: &[u8] = b"SpelaionAPI cookies 1\n";
/// None is kept for longer without being used. The clock of the computer says it, and nothing tells
/// one that is wrong: with one far ahead they are over, and what comes from later is of now. That
/// costs a login, and the other way around a session would be kept with no end. Only one that says
/// a day before the app was built is known to be wrong: nothing is dated again with it.
pub(super) const UNUSED: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most that is read of a file: twice what the most cookies of an environment take.
const LARGEST: u64 = 16 * 1024 * 1024;

/// Why the cookies of an environment are not kept, or the ones that were are not there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeptProblem {
    #[error("there is no folder to keep the cookies in")]
    NoPlace,
    /// Another program that is running has the files: two that wrote them would each lose the
    /// other's, or keep again what the person turned off.
    #[error("another window of SpelaionAPI has the cookies that are kept")]
    InUse,
    #[error("{0}")]
    Keychain(KeychainError),
    /// Its key is gone, or it is not the file that was written.
    #[error("the file of the cookies could not be opened with its key")]
    NotOpened,
    #[error("the file of the cookies could not be read: {0}")]
    NotRead(String),
    #[error("the file of the cookies could not be written: {0}")]
    NotWritten(String),
    #[error("the file of the cookies could not be deleted: {0}")]
    NotDeleted(String),
}

impl From<KeychainError> for KeptProblem {
    fn from(error: KeychainError) -> Self {
        Self::Keychain(error)
    }
}

type Key = [u8; 32];

/// The file that says whose all the others are, or why they are not of this program.
type Claim = Result<std::fs::File, KeptProblem>;

/// What is known of the file of an environment.
#[derive(Default)]
enum File {
    /// Nobody has looked.
    #[default]
    Unread,
    /// There is none: they are only in memory.
    Off,
    On {
        /// `None`: there is none yet, or it did not open what there was.
        key: Option<Key>,
        problem: Option<KeptProblem>,
    },
    /// It is there and could not be looked at. It may be all right: it is not written over.
    Closed(KeptProblem),
}

/// Whether the cookies of an environment are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    /// The person chose it.
    pub on: bool,
    pub problem: Option<KeptProblem>,
}

/// The files. All of it can wait for the disk or for the person, whom the keychain may ask: never
/// on an async runtime's thread.
pub(super) struct Files {
    folder: PathBuf,
    /// When the app was built.
    built: SystemTime,
    keychain: Arc<dyn Keychain>,
    /// Tried once, the first time that a file is needed. Locked until it is let go of, or the
    /// program ends however it ends. Whoever touches a file or a key reads this meanwhile, and
    /// takes the lock of the file before: the other way around two could wait for each other.
    claim: RwLock<Option<Claim>>,
    /// By the name of the file. Each has its own lock: one that waits stops no other.
    all: Mutex<HashMap<String, Arc<Mutex<File>>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Files {
    pub fn new(folder: PathBuf, keychain: Arc<dyn Keychain>, built: SystemTime) -> Self {
        Self {
            folder,
            built,
            keychain,
            claim: RwLock::default(),
            all: Mutex::default(),
        }
    }

    /// Whether a clock that says `now` is known to be behind.
    pub fn is_behind(&self, now: SystemTime) -> bool {
        now < self.built
    }

    /// Whether the files are of this program, and they are for as long as what it gives is held.
    /// With no claim none is read nor written.
    fn claimed(&self) -> Result<RwLockReadGuard<'_, Option<Claim>>, KeptProblem> {
        let read = || self.claim.read().unwrap_or_else(PoisonError::into_inner);
        if read().is_none() {
            let mut claim = self.claim.write().unwrap_or_else(PoisonError::into_inner);
            claim.get_or_insert_with(|| self.new_claim());
        }
        let claim = read();
        match &*claim {
            Some(Ok(_)) => Ok(claim),
            Some(Err(problem)) => Err(problem.clone()),
            // Never: it was tried above.
            None => Err(KeptProblem::InUse),
        }
    }

    fn new_claim(&self) -> Claim {
        let not_read = |error: io::Error| KeptProblem::NotRead(error.to_string());
        let file = self.folder.with_extension("lock");
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(not_read)?;
        }
        let claim = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)
            .map_err(not_read)?;
        match claim.try_lock() {
            Ok(()) => Ok(claim),
            Err(TryLockError::WouldBlock) => Err(KeptProblem::InUse),
            Err(TryLockError::Error(error)) => Err(not_read(error)),
        }
    }

    /// Leaves the files, as they are, to the next program: from here on this one has none. It waits
    /// for what is being written, but no longer than `most`: a keychain may be asking the person,
    /// for as long as they take. Whether it let go: if not, all goes on as it was.
    pub fn let_go(&self, most: Duration) -> bool {
        let start = Instant::now();
        loop {
            let mut claim = match self.claim.try_write() {
                Ok(claim) => claim,
                Err(Busy::Poisoned(claim)) => claim.into_inner(),
                Err(Busy::WouldBlock) if start.elapsed() < most => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(Busy::WouldBlock) => return false,
            };
            *claim = Some(Err(KeptProblem::InUse));
            return true;
        }
    }

    fn of(&self, environment: &str) -> Arc<Mutex<File>> {
        let mut all = locked(&self.all);
        all.entry(name_of(environment)).or_default().clone()
    }

    pub fn kept(&self, environment: &str) -> Kept {
        match &*locked(&self.of(environment)) {
            File::Unread | File::Off => Kept::default(),
            File::On { problem, .. } => Kept {
                on: true,
                problem: problem.clone(),
            },
            File::Closed(problem) => Kept {
                on: true,
                problem: Some(problem.clone()),
            },
        }
    }

    /// Reads the file of an environment, the first time that it is asked. `found` is given whether
    /// they are kept and what it has, before anybody else can write it.
    pub fn open(&self, environment: &str, found: impl FnOnce(bool, Option<Vec<u8>>)) {
        let file = self.of(environment);
        let mut file = locked(&file);
        if !matches!(*file, File::Unread) {
            return;
        }
        let (now, text) = self.read(environment);
        *file = now;
        found(!matches!(*file, File::Off), text);
    }

    fn is_there(&self, environment: &str) -> bool {
        let looked = std::fs::symlink_metadata(self.path(environment));
        !looked.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    }

    fn read(&self, environment: &str) -> (File, Option<Vec<u8>>) {
        let _claim = match self.claimed() {
            Ok(claim) => claim,
            Err(problem) => {
                let is_there = self.is_there(environment);
                let file = if is_there {
                    File::Closed(problem)
                } else {
                    File::Off
                };
                return (file, None);
            }
        };
        let written = match read_up_to(LARGEST, &self.path(environment)) {
            Ok(written) => written,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return (File::Off, None),
            Err(error) => {
                let problem = KeptProblem::NotRead(error.to_string());
                return (File::Closed(problem), None);
            }
        };
        if written == START {
            let (key, problem) = (None, None);
            return (File::On { key, problem }, None);
        }
        // This program did not write it.
        if written.len() as u64 > LARGEST {
            let (key, problem) = (None, Some(KeptProblem::NotOpened));
            return (File::On { key, problem }, None);
        }
        let key = match self.key(environment) {
            Ok(key) => key,
            // It may answer the next time.
            Err(error) => return (File::Closed(error.into()), None),
        };
        let text = key.and_then(|key| opened(&written, &key, environment));
        let problem = text.is_none().then_some(KeptProblem::NotOpened);
        (File::On { key, problem }, text)
    }

    fn key(&self, environment: &str) -> Result<Option<Key>, KeychainError> {
        if !self.keychain.available() {
            return Err(KeychainError::Unavailable);
        }
        let kept = self.keychain.get(&entry(environment))?;
        let key = kept.and_then(|key| STANDARD.decode(key.expose()).ok());
        Ok(key.and_then(|key| key.try_into().ok()))
    }

    /// Makes a file for the cookies of an environment, with what `text` gives. When it cannot be,
    /// all is as it was.
    pub fn turn_on(
        &self,
        environment: &str,
        text: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Result<(), KeptProblem> {
        let file = self.of(environment);
        let mut file = locked(&file);
        match &*file {
            File::Unread | File::Off => {}
            File::On { .. } => return Ok(()),
            File::Closed(problem) => return Err(problem.clone()),
        }
        let _claim = self.claimed()?;
        let key = self.new_key(environment)?;
        let written = match text() {
            None => self.write(environment, START),
            Some(text) => self.write_text(environment, &key, text),
        };
        if let Err(problem) = written {
            // What matters is told already.
            let _ = forget(self.keychain.as_ref(), &entry(environment), &[]);
            return Err(problem);
        }
        *file = File::On {
            key: Some(key),
            problem: None,
        };
        Ok(())
    }

    /// Deletes the key of an environment, and then its file: without it nobody opens what is left.
    /// While one of them cannot be deleted all is as it was, for it to be told again the next time:
    /// they are still kept, and what the file has too, so its key is put back.
    pub fn turn_off(&self, environment: &str) -> Result<(), KeptProblem> {
        let file = self.of(environment);
        let mut file = locked(&file);
        let was_on = matches!(*file, File::On { .. } | File::Closed(_));
        // There may be none, and never have been: its keychain is not asked for anything.
        if !was_on && !self.is_there(environment) {
            *file = File::Off;
            return Ok(());
        }
        let _claim = self.claimed()?;
        // `forget` takes having no keychain for having forgotten.
        if !self.keychain.available() {
            return Err(KeychainError::Unavailable.into());
        }
        // One that cannot be read is not put back, and is deleted all the same.
        let was = self.keychain.get(&entry(environment)).ok().flatten();
        forget(self.keychain.as_ref(), &entry(environment), &[])?;
        match std::fs::remove_file(self.path(environment)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                let problem = KeptProblem::NotDeleted(error.to_string());
                let is_back = was.is_some_and(|key| {
                    remember(self.keychain.as_ref(), &entry(environment), &key).is_ok()
                });
                match &mut *file {
                    // Nobody has looked at what it has: whoever opens it does.
                    File::Unread | File::Off | File::Closed(_) => {}
                    File::On { key, problem: own } => {
                        // With none, the next that is written has a new one.
                        if !is_back {
                            *key = None;
                        }
                        // What did not open is still not written over by nothing.
                        if *own != Some(KeptProblem::NotOpened) {
                            *own = Some(problem.clone());
                        }
                    }
                }
                return Err(problem);
            }
        }
        *file = File::Off;
        Ok(())
    }

    /// Writes what `text` gives, which is asked for once nobody else can write. Only where they are
    /// kept; what goes wrong is told by [`Files::kept`].
    pub fn save(&self, environment: &str, text: impl FnOnce() -> Option<Vec<u8>>) {
        let file = self.of(environment);
        let mut file = locked(&file);
        let File::On { key, problem } = &mut *file else {
            return;
        };
        // They were let go of: what there is now is of the next program.
        let Ok(_claim) = self.claimed() else {
            return;
        };
        let text = text();
        // What does not open is written over only by something new.
        if text.is_none() && *problem == Some(KeptProblem::NotOpened) {
            return;
        }
        let written = match (&key, text) {
            (_, None) => self.write(environment, START),
            (Some(key), Some(text)) => self.write_text(environment, key, text),
            (None, Some(text)) => self.new_key(environment).and_then(|new| {
                *key = Some(new);
                self.write_text(environment, &new, text)
            }),
        };
        *problem = written.err();
    }

    fn new_key(&self, environment: &str) -> Result<Key, KeptProblem> {
        let mut key = Key::default();
        rand::fill(&mut key).map_err(|error| KeptProblem::NotWritten(error.to_string()))?;
        let kept = Secret::new(STANDARD.encode(key));
        remember(self.keychain.as_ref(), &entry(environment), &kept)?;
        Ok(key)
    }

    fn write_text(&self, environment: &str, key: &Key, text: Vec<u8>) -> Result<(), KeptProblem> {
        let sealed = sealed(text, key, environment);
        let sealed = sealed.ok_or_else(|| KeptProblem::NotWritten("AES-256-GCM".into()))?;
        self.write(environment, &sealed)
    }

    fn write(&self, environment: &str, written: &[u8]) -> Result<(), KeptProblem> {
        std::fs::create_dir_all(&self.folder)
            .and_then(|()| {
                let path = self.path(environment);
                atomic::replace(&path, written, NewFileMode::OwnerOnly)
            })
            .map_err(|error| KeptProblem::NotWritten(error.to_string()))
    }

    /// Takes the cookies out of the files that nobody wrote for so long that all of them are over:
    /// no environment may ever be opened again. That they are kept stays said.
    pub fn forget_old(&self, now: SystemTime) {
        // With a clock that is behind, all would be from later. Who has them does it.
        if self.is_behind(now) || self.claimed().is_err() {
            return;
        }
        // One that cannot be looked at is over all the same when it is opened.
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        for file in files.flatten() {
            let path = file.path();
            let is_one = path.extension().is_some_and(|own| own == EXTENSION);
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            // Its environment may be in use by now, and write it meanwhile.
            let own = locked(&self.all)
                .entry(name.to_owned())
                .or_default()
                .clone();
            let _own = locked(&own);
            let Ok(_claim) = self.claimed() else {
                return;
            };
            // Not `file.metadata()`: on Windows it is of when the folder was listed.
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let Ok(written) = meta.modified() else {
                continue;
            };
            if !is_one || !meta.is_file() || meta.len() == START.len() as u64 {
                continue;
            }
            match now.duration_since(written) {
                Ok(since) if since > UNUSED => {
                    let _ = atomic::replace(&path, START, NewFileMode::OwnerOnly);
                }
                Ok(_) => {}
                // With a clock that was wrong it would never be over: its days count from now.
                Err(_) => {
                    let file = std::fs::File::options().write(true).open(&path);
                    let _ = file.and_then(|file| file.set_modified(now));
                }
            }
        }
    }

    fn path(&self, environment: &str) -> PathBuf {
        let name = format!("{}.{EXTENSION}", name_of(environment));
        self.folder.join(name)
    }
}

const EXTENSION: &str = "cookies";

/// What a file has, and of one with more than `most` bytes only one byte more.
fn read_up_to(most: u64, path: &Path) -> io::Result<Vec<u8>> {
    let mut read = Vec::new();
    std::fs::File::open(path)?
        .take(most + 1)
        .read_to_end(&mut read)?;
    Ok(read)
}

/// It does not say which environment it is of.
fn name_of(environment: &str) -> String {
    let digest = Sha256::digest(environment.as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

fn entry(environment: &str) -> String {
    KeychainScope::Person.entry(&format!("api/cookies/{}", name_of(environment)))
}

/// What is authenticated and not written: the file of one environment does not open in another's
/// place.
fn beside(environment: &str) -> Aad<Vec<u8>> {
    Aad::from([START, environment.as_bytes()].concat())
}

/// `text` as it is written: with another nonce each time.
fn sealed(mut text: Vec<u8>, key: &Key, environment: &str) -> Option<Vec<u8>> {
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
    let nonce = key.seal_in_place_append_tag(beside(environment), &mut text);
    Some([START, nonce.ok()?.as_ref(), &text].concat())
}

fn opened(written: &[u8], key: &Key, environment: &str) -> Option<Vec<u8>> {
    let (nonce, text) = written.strip_prefix(START)?.split_at_checked(NONCE_LEN)?;
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut text = text.to_vec();
    let opened = key.open_in_place(nonce, beside(environment), &mut text);
    Some(opened.ok()?.to_vec())
}
