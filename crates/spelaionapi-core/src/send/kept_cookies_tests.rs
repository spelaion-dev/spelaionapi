//! What is kept of the cookies after closing the app, and what someone would try with its files.

use std::path::Path;
use std::sync::mpsc;

use spelaion_files::Secret;
use spelaion_files::keychain::KeychainError;

use super::*;

const PROD: &str = "/home/ana/.config/spelaion/prod";
const TEST: &str = "/home/ana/.config/spelaion/test";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
struct Memory {
    entries: Mutex<HashMap<String, String>>,
    is_gone: Mutex<bool>,
    /// It deletes nothing, and says so.
    is_stuck: Mutex<bool>,
}

impl Keychain for Memory {
    fn available(&self) -> bool {
        !*self.is_gone.lock().unwrap()
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.entries.lock().unwrap().get(entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let secret = secret.expose().to_owned();
        self.entries.lock().unwrap().insert(entry.into(), secret);
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        if *self.is_stuck.lock().unwrap() {
            return Err(stuck());
        }
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn stuck() -> KeychainError {
    KeychainError::Failed {
        entry: "api/cookies".into(),
        message: "it is busy".into(),
    }
}

/// A computer, where the app is opened and closed.
struct Computer {
    dir: tempfile::TempDir,
    keychain: Arc<Memory>,
}

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000)
}

fn to(address: &str) -> Outgoing {
    Outgoing::new("GET", address, &[], "").unwrap()
}

fn own(environment: &str) -> Option<String> {
    Some(environment.to_owned())
}

impl Computer {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keychain: Arc::default(),
        }
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("cookies")
    }

    fn app(&self) -> Cookies {
        self.app_of(now() - 365 * DAY)
    }

    fn app_of(&self, built: SystemTime) -> Cookies {
        Cookies::kept_in(self.folder(), self.keychain.clone(), built)
    }

    fn files(&self) -> Vec<PathBuf> {
        let all = std::fs::read_dir(self.folder()).into_iter().flatten();
        all.map(|file| file.unwrap().path()).collect()
    }

    fn keys(&self) -> usize {
        self.keychain.entries.lock().unwrap().len()
    }

    /// Opens the app, keeps one of `environment`, and closes it. Where it was written.
    fn with_one(&self, environment: &str, cookie: &str) -> PathBuf {
        let before = self.files();
        let app = self.app();
        app.keep(environment.into(), now()).unwrap();
        set(&app, environment, cookie, now());
        let mut new = self.files();
        new.retain(|file| !before.contains(file));
        new.pop().unwrap()
    }
}

/// As a send does with an answer.
fn set(app: &Cookies, environment: &str, cookie: &str, at: SystemTime) {
    let (environment, asked) = (own(environment), to("https://api.test/"));
    app.open(&environment, at);
    let all = [cookie.as_bytes()].into_iter();
    if app.take(&environment, &asked, all, at) {
        app.save(&environment, at);
    }
}

/// As a send does before it goes.
fn sent(app: &Cookies, environment: &str, at: SystemTime) -> Option<String> {
    let (environment, asked) = (own(environment), to("https://api.test/"));
    app.open(&environment, at);
    let header = app.header_for(&environment, &asked, at);
    if app.use_for(&environment, &asked, at) {
        app.save(&environment, at);
    }
    header
}

fn has(file: &Path, text: &str) -> bool {
    let bytes = std::fs::read(file).unwrap();
    bytes.windows(text.len()).any(|own| own == text.as_bytes())
}

#[test]
fn a_session_goes_on_after_closing_the_app_and_its_file_says_nothing() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=hunter2; Path=/; Secure");
    for text in ["hunter2", "sid", "api.test", "prod", "ana"] {
        assert!(!has(&file, text), "{text}");
        let name = file.file_name().unwrap().to_string_lossy();
        assert!(!name.contains(text), "{name}");
    }
    let keys = computer.keychain.entries.lock().unwrap().clone();
    for (entry, key) in &keys {
        assert!(!entry.contains("prod"), "{entry}");
        assert!(!has(&file, key));
    }

    let again = computer.app();
    assert_eq!(sent(&again, PROD, now()).as_deref(), Some("sid=hunter2"));
    assert_eq!(sent(&again, TEST, now()), None);
    let shown = &again.shown(&own(PROD), now())[0];
    assert_eq!(
        (shown.secure, shown.and_below, shown.expires),
        (true, false, None)
    );
}

#[test]
fn nothing_is_kept_until_it_is_chosen_and_only_there() {
    let computer = Computer::new();
    let app = computer.app();
    set(&app, PROD, "sid=1", now());
    set(&app, TEST, "sid=2", now());
    assert_eq!(app.kept(&own(PROD)), Kept::default());
    assert_eq!((computer.files().len(), computer.keys()), (0, 0));

    // The ones that there are go too.
    app.keep(PROD.into(), now()).unwrap();
    assert_eq!((computer.files().len(), computer.keys()), (1, 1));
    assert!(app.kept(&own(PROD)).on);
    drop(app);
    let again = computer.app();
    assert_eq!(sent(&again, PROD, now()).as_deref(), Some("sid=1"));
    assert_eq!(sent(&again, TEST, now()), None);
    // Who is not the app does not see them.
    let other = Cookies::default();
    assert_eq!(sent(&other, PROD, now()), None);
}

#[test]
fn a_file_that_is_not_its_own_does_not_open_and_is_told() {
    let not_opened = Kept {
        on: true,
        problem: Some(KeptProblem::NotOpened),
    };
    // The one of another environment, one with a byte that changed, and one that was cut.
    for change in 0..3 {
        let computer = Computer::new();
        let prod = computer.with_one(PROD, "sid=of-prod");
        let test = computer.with_one(TEST, "sid=of-test");
        let mut bytes = std::fs::read(&prod).unwrap();
        match change {
            0 => {}
            1 => {
                bytes = std::fs::read(&test).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
            }
            _ => {
                bytes = std::fs::read(&test).unwrap();
                bytes.truncate(30);
            }
        }
        std::fs::write(&test, &bytes).unwrap();
        let app = computer.app();
        assert_eq!(sent(&app, TEST, now()), None, "{change}");
        assert_eq!(app.kept(&own(TEST)), not_opened, "{change}");
        assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=of-prod"));
        // It is written over only by something new.
        app.clear(&own(TEST));
        app.save(&own(TEST), now());
        assert_eq!(std::fs::read(&test).unwrap(), bytes, "{change}");
        set(&app, TEST, "sid=new", now());
        assert_eq!(app.kept(&own(TEST)).problem, None);
        drop(app);
        let again = computer.app();
        assert_eq!(sent(&again, TEST, now()).as_deref(), Some("sid=new"));
    }
}

/// Even with the key of the other: what the file is of is in what is authenticated.
#[test]
fn nor_with_the_key_that_it_was_written_with() {
    let computer = Computer::new();
    let prod = computer.with_one(PROD, "sid=of-prod");
    let of_prod = computer.keychain.entries.lock().unwrap().clone();
    let test = computer.with_one(TEST, "sid=of-test");
    let key = of_prod.values().next().unwrap();
    for entry in computer.keychain.entries.lock().unwrap().values_mut() {
        entry.clone_from(key);
    }
    std::fs::copy(&prod, &test).unwrap();
    let app = computer.app();
    assert_eq!(sent(&app, TEST, now()), None);
    assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=of-prod"));
}

#[test]
fn with_no_keychain_nothing_is_kept_and_what_there_was_is_left_as_it_is() {
    let computer = Computer::new();
    let none = KeptProblem::Keychain(KeychainError::Unavailable);
    let file = computer.with_one(PROD, "sid=1");
    let bytes = std::fs::read(&file).unwrap();
    *computer.keychain.is_gone.lock().unwrap() = true;
    let app = computer.app();
    assert_eq!(app.keep(TEST.into(), now()), Err(none.clone()));
    assert!(!app.kept(&own(TEST)).on);
    set(&app, TEST, "sid=2", now());
    assert_eq!(computer.files().len(), 1);

    assert_eq!(sent(&app, PROD, now()), None);
    assert_eq!(app.kept(&own(PROD)).problem, Some(none));
    set(&app, PROD, "sid=3", now());
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    *computer.keychain.is_gone.lock().unwrap() = false;
    drop(app);
    let again = computer.app();
    assert_eq!(sent(&again, PROD, now()).as_deref(), Some("sid=1"));
}

#[test]
fn one_that_nobody_uses_for_thirty_days_is_over() {
    let computer = Computer::new();
    computer.with_one(PROD, "sid=1");
    // Each use counts from there, though it is written once a day.
    let mut at = now();
    for days in [1, 20, 29] {
        at += days * DAY;
        assert_eq!(sent(&computer.app(), PROD, at).as_deref(), Some("sid=1"));
    }
    assert_eq!(sent(&computer.app(), PROD, at + 30 * DAY), None);

    // Nor after its own end.
    set(&computer.app(), PROD, "short=1; Max-Age=60", at);
    let app = computer.app();
    assert_eq!(
        sent(&app, PROD, at + Duration::from_secs(61)).as_deref(),
        Some("sid=1")
    );
}

#[test]
fn a_send_writes_the_file_once_a_day_at_most() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let app = computer.app();
    let was = std::fs::read(&file).unwrap();
    sent(&app, PROD, now() + DAY / 2);
    assert_eq!(std::fs::read(&file).unwrap(), was);
    sent(&app, PROD, now() + DAY);
    let first = std::fs::read(&file).unwrap();
    assert_ne!(first, was);
    // The same text is never written twice in the same way.
    app.save(&own(PROD), now() + DAY);
    assert_ne!(std::fs::read(&file).unwrap(), first);
}

#[test]
fn turning_it_off_deletes_the_file_and_its_key() {
    let computer = Computer::new();
    computer.with_one(PROD, "sid=1");
    computer.with_one(TEST, "sid=2");
    let app = computer.app();
    assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=1"));
    app.keep_no_more(PROD).unwrap();
    // Also of one that nobody opened.
    app.keep_no_more(TEST).unwrap();
    assert_eq!((computer.files().len(), computer.keys()), (0, 0));
    // They go on until it closes, and what comes later is not kept.
    assert_eq!(sent(&app, PROD, now() + DAY).as_deref(), Some("sid=1"));
    set(&app, PROD, "sid=3", now());
    assert_eq!(computer.files().len(), 0);
    drop(app);
    assert_eq!(sent(&computer.app(), PROD, now()), None);
}

#[test]
fn deleting_them_all_leaves_the_choice() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let app = computer.app();
    app.open(&own(PROD), now());
    app.clear(&own(PROD));
    app.save(&own(PROD), now());
    assert_eq!(std::fs::read(&file).unwrap(), b"SpelaionAPI cookies 1\n");
    drop(app);
    let again = computer.app();
    assert_eq!(sent(&again, PROD, now()), None);
    assert_eq!(
        again.kept(&own(PROD)),
        Kept {
            on: true,
            problem: None
        }
    );
    set(&again, PROD, "sid=2", now());
    drop(again);
    assert_eq!(sent(&computer.app(), PROD, now()).as_deref(), Some("sid=2"));
}

#[test]
fn the_file_of_an_environment_that_is_not_opened_again_loses_them() {
    let computer = Computer::new();
    let old = computer.with_one(PROD, "sid=1");
    let new = computer.with_one(TEST, "sid=2");
    let file = std::fs::File::options().write(true).open(&old).unwrap();
    file.set_modified(now()).unwrap();
    let file = std::fs::File::options().write(true).open(&new).unwrap();
    file.set_modified(now() + 5 * DAY).unwrap();
    let was = std::fs::read(&new).unwrap();
    computer.app().forget_old(now() + 31 * DAY);
    assert_eq!(std::fs::read(&old).unwrap(), b"SpelaionAPI cookies 1\n");
    assert_eq!(std::fs::read(&new).unwrap(), was);
}

/// Two that wrote them would each lose the other's, or keep again what was turned off.
#[test]
fn another_window_neither_uses_nor_writes_what_one_has() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let first = computer.app();
    assert_eq!(sent(&first, PROD, now()).as_deref(), Some("sid=1"));
    let was = std::fs::read(&file).unwrap();

    let second = computer.app();
    let in_use = Kept {
        on: true,
        problem: Some(KeptProblem::InUse),
    };
    assert_eq!(sent(&second, PROD, now()), None);
    assert_eq!(second.kept(&own(PROD)), in_use);
    set(&second, PROD, "sid=2", now());
    second.save(&own(PROD), now());
    second.forget_old(SystemTime::now() + 365 * DAY);
    assert_eq!(second.keep(PROD.into(), now()), Err(KeptProblem::InUse));
    assert_eq!(second.keep(TEST.into(), now()), Err(KeptProblem::InUse));
    assert_eq!(second.keep_no_more(PROD), Err(KeptProblem::InUse));
    // There is nothing of this one to delete.
    second.keep_no_more(TEST).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), was);
    assert_eq!((computer.files().len(), computer.keys()), (1, 1));

    // What the first turns off stays off, whatever the second has.
    first.keep_no_more(PROD).unwrap();
    set(&second, PROD, "sid=3", now());
    second.save(&own(PROD), now());
    assert_eq!((computer.files().len(), computer.keys()), (0, 0));
    drop((first, second));
    let again = computer.app();
    assert_eq!(sent(&again, PROD, now()), None);
    assert_eq!(again.kept(&own(PROD)), Kept::default());
    again.keep(PROD.into(), now()).unwrap();
}

#[test]
fn while_its_key_is_there_it_is_not_said_to_be_off() {
    for is_gone in [true, false] {
        let computer = Computer::new();
        computer.with_one(PROD, "sid=1");
        let keychain = &computer.keychain;
        // One that had opened it, and one that had not.
        for is_opened in [true, false] {
            let app = computer.app();
            if is_opened {
                assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=1"));
            }
            let (switch, why) = if is_gone {
                (&keychain.is_gone, KeychainError::Unavailable)
            } else {
                (&keychain.is_stuck, stuck())
            };
            *switch.lock().unwrap() = true;
            for _ in 0..2 {
                let told = app.keep_no_more(PROD);
                assert_eq!(told, Err(KeptProblem::Keychain(why.clone())));
                assert_eq!((computer.files().len(), computer.keys()), (1, 1));
            }
            *switch.lock().unwrap() = false;
            assert!(!is_opened || app.kept(&own(PROD)).on);
        }
        let app = computer.app();
        app.keep_no_more(PROD).unwrap();
        assert_eq!((computer.files().len(), computer.keys()), (0, 0));
    }
}

#[test]
fn a_file_that_cannot_be_deleted_is_told_each_time() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let app = computer.app();
    assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=1"));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    for _ in 0..2 {
        let told = app.keep_no_more(PROD);
        assert!(matches!(told, Err(KeptProblem::NotDeleted(_))), "{told:?}");
        // It opens what the file has, which is still kept.
        assert_eq!(computer.keys(), 1);
    }
    std::fs::remove_dir(&file).unwrap();
    app.keep_no_more(PROD).unwrap();
    assert_eq!(app.kept(&own(PROD)), Kept::default());
    set(&app, PROD, "sid=2", now());
    assert_eq!((computer.files().len(), computer.keys()), (0, 0));
}

/// The app says that they are kept, and they are.
#[test]
fn while_its_file_cannot_be_deleted_they_are_still_kept() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let app = computer.app();
    assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=1"));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    app.keep_no_more(PROD).unwrap_err();
    let kept = app.kept(&own(PROD));
    assert!(kept.on && matches!(kept.problem, Some(KeptProblem::NotDeleted(_))));

    // It was busy, and is not any more.
    std::fs::remove_dir(&file).unwrap();
    set(&app, PROD, "sid=2", now());
    let kept = app.kept(&own(PROD));
    assert!(kept.on && kept.problem.is_none(), "{kept:?}");
    drop(app);
    assert_eq!(sent(&computer.app(), PROD, now()).as_deref(), Some("sid=2"));
}

/// Whether it was opened before or not, and with nothing more to write before the app closes.
#[test]
fn what_a_file_that_cannot_be_deleted_has_is_not_lost() {
    for is_opened in [true, false] {
        let computer = Computer::new();
        let file = computer.with_one(PROD, "sid=1");
        let aside = computer.dir.path().join("aside");
        let app = computer.app();
        if is_opened {
            assert_eq!(sent(&app, PROD, now()).as_deref(), Some("sid=1"));
        }
        std::fs::rename(&file, &aside).unwrap();
        std::fs::create_dir(&file).unwrap();
        app.keep_no_more(PROD).unwrap_err();
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&aside, &file).unwrap();
        let again = computer.dir.path().join("again");
        std::fs::copy(&file, &again).unwrap();

        // The ones that come later are kept too.
        set(&app, PROD, "later=2", now());
        assert!(app.kept(&own(PROD)).on, "{is_opened}");
        drop(app);
        let both = sent(&computer.app(), PROD, now());
        assert_eq!(both.as_deref(), Some("sid=1; later=2"), "{is_opened}");

        // As if it had been closed before.
        std::fs::copy(&again, &file).unwrap();
        let left = sent(&computer.app(), PROD, now());
        assert_eq!(left.as_deref(), Some("sid=1"), "{is_opened}");
    }
}

/// When the app starts again to update, the new one may look before the old one ends.
#[test]
fn once_they_are_let_go_of_another_has_them_and_the_first_writes_none() {
    let computer = Computer::new();
    let file = computer.with_one(PROD, "sid=1");
    let first = computer.app();
    assert_eq!(sent(&first, PROD, now()).as_deref(), Some("sid=1"));
    assert!(first.let_go(DAY));
    let second = computer.app();
    assert_eq!(sent(&second, PROD, now()).as_deref(), Some("sid=1"));
    assert_eq!(second.kept(&own(PROD)).problem, None);

    let was = (
        std::fs::read(&file).unwrap(),
        computer.keychain.entries.lock().unwrap().clone(),
    );
    set(&first, PROD, "sid=2", now());
    first.save(&own(PROD), now());
    first.forget_old(SystemTime::now() + 365 * DAY);
    assert_eq!(first.keep(TEST.into(), now()), Err(KeptProblem::InUse));
    assert_eq!(first.keep_no_more(PROD), Err(KeptProblem::InUse));
    let now_there = (
        std::fs::read(&file).unwrap(),
        computer.keychain.entries.lock().unwrap().clone(),
    );
    assert!(was == now_there);
    assert_eq!(computer.files().len(), 1);

    // Also one that had never looked at them.
    drop((first, second));
    let third = computer.app();
    assert!(third.let_go(DAY));
    assert_eq!(sent(&third, PROD, now()), None);
    assert_eq!(sent(&computer.app(), PROD, now()).as_deref(), Some("sid=1"));
}

/// A keychain that asks the person, who has not answered yet.
struct Asking {
    asked: mpsc::Sender<()>,
    /// The other end goes when they answer.
    answer: Mutex<mpsc::Receiver<()>>,
}

impl Keychain for Asking {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        self.asked.send(()).unwrap();
        let _ = self.answer.lock().unwrap().recv();
        Err(stuck())
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        Err(stuck())
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Err(stuck())
    }
}

/// The app would not start again, nor could its window be closed.
#[test]
fn a_keychain_that_never_answers_does_not_stop_it_from_letting_go() {
    let computer = Computer::new();
    computer.with_one(PROD, "sid=1");
    let (asked, is_asked) = mpsc::channel();
    let (person, answer) = mpsc::channel();
    let answer = Mutex::new(answer);
    let keychain = Arc::new(Asking { asked, answer });
    let app = Cookies::kept_in(computer.folder(), keychain, now() - DAY);
    std::thread::scope(|threads| {
        let app = &app;
        threads.spawn(|| app.open(&own(PROD), now()));
        is_asked.recv().unwrap();
        let (tell, told) = mpsc::channel();
        threads.spawn(move || tell.send(app.let_go(Duration::from_millis(50))));
        let told = told.recv_timeout(Duration::from_secs(20));
        drop(person);
        assert_eq!(told, Ok(false));
    });
    // With nobody to wait for, it does.
    assert!(app.let_go(DAY));
}

#[test]
fn one_that_is_too_large_is_not_read_whole_nor_opened() {
    let computer = Computer::new();
    let path = computer.with_one(PROD, "sid=1");
    // Right in all but its size: with its key, and with spaces after the cookie.
    let files = Files::new(computer.folder(), computer.keychain.clone(), now());
    let mut text = None;
    files.open(PROD, |_, found| text = found);
    let mut text = text.unwrap();
    text.resize(16 * 1024 * 1024, b' ');
    files.save(PROD, || Some(text));
    assert_eq!(files.kept(PROD).problem, None);
    drop(files);
    assert!(std::fs::metadata(&path).unwrap().len() > 16 * 1024 * 1024);
    let app = computer.app();
    assert_eq!(sent(&app, PROD, now()), None);
    let not_opened = Kept {
        on: true,
        problem: Some(KeptProblem::NotOpened),
    };
    assert_eq!(app.kept(&own(PROD)), not_opened);
    // The next one that a server sets takes its place.
    set(&app, PROD, "sid=2", now());
    drop(app);
    assert!(std::fs::metadata(&path).unwrap().len() < 1024);
    assert_eq!(sent(&computer.app(), PROD, now()).as_deref(), Some("sid=2"));
}

/// The most that there can be, with all that makes it longer when it is written.
#[test]
fn the_most_cookies_that_there_can_be_are_read_again() {
    let computer = Computer::new();
    let app = computer.app();
    app.keep(PROD.into(), now()).unwrap();
    let environment = own(PROD);
    let value = "\"".repeat(4000);
    let path = format!("/{}", "\"".repeat(1000));
    for host in 0..10 {
        let asked = to(&format!("https://{host}.api{host}.test/"));
        let all: Vec<String> = (0..100)
            .map(|name| format!("n{name}={value}; Path={path}"))
            .collect();
        let all = all.iter().map(|one| one.as_bytes());
        assert!(app.take(&environment, &asked, all, now()));
    }
    app.save(&environment, now());
    drop(app);
    let app = computer.app();
    app.open(&environment, now());
    assert_eq!(app.shown(&environment, now()).len(), 1000);
    assert_eq!(app.kept(&environment).problem, None);
}

/// With one of 170,000 letters, a hundred cookies made a file that did not open again.
#[test]
fn a_path_that_is_too_long_is_not_kept() {
    let app = Computer::new().app();
    let long = "x".repeat(1024);
    let set = |address: &str, cookie: &str| {
        let all = [cookie.as_bytes()].into_iter();
        app.take(&None, &to(address), all, now());
    };
    // As a browser does, it is of where it was asked for.
    set("https://api.test/a/b", &format!("one=1; Path=/{long}"));
    // The address has no shorter one to give.
    set(&format!("https://api.test/{long}/b"), "two=2");
    set(&format!("https://api.test/{long}/b"), "three=3; Path=/");
    let all = app.shown(&None, now());
    let all: Vec<_> = all.iter().map(|one| (&*one.name, &*one.path)).collect();
    assert_eq!(all, [("three", "/"), ("one", "/a")]);
}

/// The battery of the clock is worn out, and the app is opened before anybody puts it right.
#[test]
fn a_clock_from_before_the_app_was_built_changes_nothing_that_is_kept() {
    let computer = Computer::new();
    let path = computer.with_one(PROD, "sid=1");
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(now()).unwrap();
    drop(file);
    let was = std::fs::read(&path).unwrap();
    for days in [31, 400, 3000] {
        let (app, at) = (computer.app_of(now() - 30 * DAY), now() - days * DAY);
        app.forget_old(at);
        app.open(&own(PROD), at);
        assert_eq!(app.shown(&own(PROD), at).len(), 1, "{days}");
        drop(app);
        assert_eq!(std::fs::read(&path).unwrap(), was, "{days}");
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(written, now(), "{days}");
    }
    let app = computer.app();
    app.forget_old(now() + DAY);
    assert_eq!(sent(&app, PROD, now() + DAY).as_deref(), Some("sid=1"));
}

#[test]
fn what_was_kept_with_a_clock_far_ahead_is_over_all_the_same() {
    let years = 5 * 365 * DAY;
    // The app is opened now and then, and nothing is sent.
    let computer = Computer::new();
    let app = computer.app();
    app.keep(PROD.into(), now()).unwrap();
    set(&app, PROD, "sid=1", now() + years);
    drop(app);
    for (days, left) in [(0, 1), (29, 1), (31, 0)] {
        let (app, at) = (computer.app(), now() + days * DAY);
        app.open(&own(PROD), at);
        assert_eq!(app.shown(&own(PROD), at).len(), left, "{days}");
    }

    // Nor is its file left there when its environment is not opened again.
    let computer = Computer::new();
    let path = computer.with_one(PROD, "sid=1");
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(now() + years).unwrap();
    drop(file);
    let was = std::fs::read(&path).unwrap();
    for (days, is_left) in [(0, true), (29, true), (31, false)] {
        computer.app().forget_old(now() + days * DAY);
        assert_eq!(std::fs::read(&path).unwrap() == was, is_left, "{days}");
    }
}
