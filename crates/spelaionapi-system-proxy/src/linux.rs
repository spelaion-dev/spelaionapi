//! What the settings of the desktop say for one server, with the exceptions. Never "directly" when
//! they are there and cannot be read.
//!
//! Most desktops keep them where GNOME does, and only GNOME is known for it: the GLib of a system
//! may read those of Cinnamon, MATE and Pantheon, or not, and never those of Budgie, Unity, UKUI and
//! Deepin. So for all of them it is GNOME's own reader, which GLib brings, that is asked, by its
//! name. An automatic file is run by a service of its own (`glib-pacrunner`).
//!
//! KDE has its own, and what the system's GLib says of them is what every app is told. An AppImage
//! carries the GLib of the machine that built it, which does not know them and says "directly".
//! There the desktop's own service is asked (`org.freedesktop.portal.ProxyResolver`), which is for
//! the apps that carry their libraries and answers with the system's GLib. It is asked too by a
//! program of an AppImage that was started by itself, which does not find GNOME's reader. When it
//! does not answer, that is an error.
//!
//! Out of the desktop's settings there may be SUSE's `/etc/sysconfig/proxy`, which the system's GLib
//! reads, and so that service, but not an AppImage's: there the service is asked when that file says
//! that there is a proxy.
//!
//! What is still "directly", as in every app that asks GLib:
//! - With an empty `XDG_CURRENT_DESKTOP`, the settings of any desktop: which one it is is not known.
//!   The MCP server looks for it before (`session.rs`).
//! - The settings of a session that keeps them in a place of its own (`XDG_CONFIG_HOME`,
//!   `DCONF_PROFILE`), for a program that was not given it.
//! - KDE's where the system's GLib does not read them (Ubuntu 22.04), and in it a SOCKS proxy alone.
//! - GNOME's with an address that cannot be read, as a host with a port in it: GLib complains and goes
//!   on without it. What it complains of has the password, and is not written (`attend`).
//! - An automatic file that cannot be downloaded, or that nobody runs: in Ubuntu 22.04 it takes
//!   `libproxy1-plugin-webkit`, which may not be there.
//! - Budgie's, Unity's, UKUI's and Deepin's, and those of Cinnamon, MATE and Pantheon with a GLib that
//!   does not read them, for a program of an AppImage that was started by itself.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::Once;

use gio::glib;
use gio::glib::prelude::{Cast, ObjectExt, StaticVariantType, ToVariant};
use gio::prelude::{ProxyResolverExt, SettingsExt};
use spelaionapi_core::proxy::{ProxyFor, SystemProxyError};

/// More than the 25 seconds that GLib gives to who runs an automatic file, and less than the 30
/// that a request has to connect, which are already counting: so that what comes is the reason.
const LIMIT_MS: i32 = 27_000;

/// The desktops that keep the proxy in GNOME's settings, by a part of what their sessions call
/// themselves. A session may have several names: `ubuntu:GNOME`.
const LIKE_GNOME: [&str; 9] = [
    "GNOME", "Cinnamon", "MATE", "Pantheon", "Budgie", "Unity", "UKUI",
    // The older Deepin and the newer one.
    "Deepin", "DDE",
];

/// Where SUSE's settings say it for the whole machine.
const OF_SUSE: &str = "/etc/sysconfig/proxy";

pub fn proxies(to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
    let desktop = std::env::var_os("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktop = desktop.to_string_lossy();
    // One that cannot be found is taken for an AppImage's: the desktop knows as much.
    let is_carried = std::env::current_exe().map_or(true, |program| is_of_an_app_image(&program));
    match place(&desktop, is_carried, Gnomes::now) {
        Place::Gnomes(reader) => ask_glib(&reader, to),
        Place::Desktop => heard(&desktop, ask_desktop(to)),
        Place::Somebody => ask_somebody(&desktop, &gio::ProxyResolver::default(), to),
        Place::Machine if is_carried && says_one(Path::new(OF_SUSE)) => {
            heard("the desktop", ask_desktop(to))
        }
        Place::Machine => ask_glib(&gio::ProxyResolver::default(), to),
    }
}

/// Has GLib know when the settings change, for as long as the program is open. It is told, and only
/// learns of it when somebody attends: a window does, and this is for a program that has none.
///
/// What GLib complains of is not written: of a proxy that is badly set it writes the whole address,
/// with its password, and what such a program writes may be kept by who started it.
pub fn attend() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        glib::log_set_writer_func(|level, said| {
            // With one of these the program ends.
            if level == glib::LogLevel::Error {
                glib::log_writer_default(level, said)
            } else {
                glib::LogWriterOutput::Handled
            }
        });
        let attends = || glib::MainLoop::new(None, false).run();
        // Without it the settings are the ones that there were when the first request was sent.
        let _ = std::thread::Builder::new()
            .name("glib".into())
            .spawn(attends);
    });
}

/// Who knows the proxy.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// GNOME's settings, through their reader.
    Gnomes(gio::ProxyResolver),
    /// The desktop's own service, and nobody else.
    Desktop,
    /// Whatever GLib finds, which has to be somebody: the settings say that there is one.
    Somebody,
    /// Whatever GLib finds: KDE's settings, or what the machine has out of any desktop.
    Machine,
}

/// The one for `desktop`, in a program that carries a GLib of its own or has the system's.
fn place(desktop: &str, is_carried: bool, gnomes: impl FnOnce() -> Gnomes) -> Place {
    if LIKE_GNOME.iter().any(|name| desktop.contains(name)) {
        match gnomes() {
            Gnomes::Say(reader) => Place::Gnomes(reader),
            Gnomes::SayNone => Place::Machine,
            Gnomes::NobodyKnows | Gnomes::NotRead if is_carried => Place::Desktop,
            Gnomes::NobodyKnows => Place::Somebody,
            Gnomes::NotRead => Place::Machine,
        }
    } else if is_carried && desktop.contains("KDE") {
        Place::Desktop
    } else {
        Place::Machine
    }
}

/// GNOME's settings of the proxy.
#[derive(Debug)]
enum Gnomes {
    /// They say to go by one, and this knows which.
    Say(gio::ProxyResolver),
    /// They say to go by one, and this program's GLib lacks who knows which.
    NobodyKnows,
    SayNone,
    /// This program's GLib lacks what they are read with.
    NotRead,
}

impl Gnomes {
    /// As they are now, with a reader of its own.
    fn now() -> Self {
        const SCHEMA: &str = "org.gnome.system.proxy";
        // GLib ends the program that asks for a schema that is not there.
        let has_schema = gio::SettingsSchemaSource::default()
            .is_some_and(|all| all.lookup(SCHEMA, true).is_some());
        // A desktop keeps them in dconf. With nobody to read it, GLib has others of its own, in memory
        // or in a file, that nobody wrote: they say that there is no proxy.
        let is_the_desktops = match gio::SettingsBackend::default().type_().name() {
            "DConfSettingsBackend" => true,
            // Who starts programs may say that the file is where they are kept.
            "GKeyfileSettingsBackend" => {
                std::env::var_os("GSETTINGS_BACKEND").is_some_and(|said| said == "keyfile")
            }
            _ => false,
        };
        if !has_schema || !is_the_desktops {
            return Self::NotRead;
        }
        if gio::Settings::new(SCHEMA).string("mode") == "none" {
            return Self::SayNone;
        }
        reader("gnome").map_or(Self::NobodyKnows, Self::Say)
    }
}

/// The one that GLib calls `name`, made for who asks.
fn reader(name: &str) -> Option<gio::ProxyResolver> {
    let all = gio::IOExtensionPoint::lookup("gio-proxy-resolver")?;
    let reader = all.extension_by_name(name)?;
    glib::Object::with_type(reader.type_()).downcast().ok()
}

/// Whether SUSE's file says that there is one, as who reads it for GLib understands it (`libproxy`):
/// `PROXY_ENABLED="yes"`. It is there with "no" in every one of its machines.
fn says_one(file: &Path) -> bool {
    let text = match std::fs::read(file) {
        Ok(text) => text,
        // One that cannot be read may say it.
        Err(error) => return error.kind() != ErrorKind::NotFound,
    };
    let text = String::from_utf8_lossy(&text);
    let mut said = text
        .lines()
        .filter_map(|line| line.strip_prefix("PROXY_ENABLED="));
    said.next_back().is_some_and(|said| {
        let said = said.replace(['"', '\'', ' '], "").to_ascii_lowercase();
        said.starts_with("yes")
    })
}

/// What `desktop` said. It says "directly" with a word, so nothing at all is not that.
fn heard(
    desktop: &str,
    says: Result<Vec<String>, glib::Error>,
) -> Result<Vec<String>, SystemProxyError> {
    match says {
        Ok(proxies) if proxies.is_empty() => Err(not_read(&format!("{desktop} says nothing"))),
        Ok(proxies) => Ok(proxies),
        Err(error) => {
            let why = format!("{desktop} does not answer: {}", error.message());
            Err(not_read(&why))
        }
    }
}

fn not_read(why: &str) -> SystemProxyError {
    SystemProxyError::NotRead(why.to_owned())
}

/// Whether `program` is in an AppImage, open or taken apart, by the `AppRun` that each one has at its
/// top. Not by `APPDIR`: whatever an AppImage starts has it, also a program of the system, and one
/// that was started by hand does not.
fn is_of_an_app_image(program: &Path) -> bool {
    // <folder>/usr/bin/<program>
    let folder = program.ancestors().nth(3);
    folder.is_some_and(|folder| folder.join("AppRun").exists())
}

/// Of settings that say to go by a proxy. Who GLib has when it has nobody (`dummy`) says "directly" of
/// every server.
fn ask_somebody(
    desktop: &str,
    who: &gio::ProxyResolver,
    to: &ProxyFor,
) -> Result<Vec<String>, SystemProxyError> {
    if reader("dummy").is_some_and(|nobody| nobody.type_() == who.type_()) {
        let why = format!("{desktop} says that there is one, and GLib has nobody to say which");
        return Err(not_read(&why));
    }
    ask_glib(who, to)
}

fn ask_glib(who: &gio::ProxyResolver, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
    let says = who.lookup(&to.url(), gio::Cancellable::NONE);
    let says = says.map_err(|error| not_read(error.message()))?;
    Ok(says.into_iter().map(Into::into).collect())
}

fn ask_desktop(to: &ProxyFor) -> Result<Vec<String>, glib::Error> {
    let says = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?.call_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.ProxyResolver",
        "Lookup",
        Some(&(to.url(),).to_variant()),
        Some(&<(Vec<String>,)>::static_variant_type()),
        gio::DBusCallFlags::NONE,
        LIMIT_MS,
        gio::Cancellable::NONE,
    )?;
    // GLib has seen that it is of that type.
    Ok(says.get::<(Vec<String>,)>().unwrap_or_default().0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the sessions of the desktops with GNOME's settings call themselves.
    const LIKE_IT: [&str; 12] = [
        "GNOME",
        "ubuntu:GNOME",
        "GNOME-Classic:GNOME",
        "X-Cinnamon",
        "MATE",
        "Pantheon",
        "Budgie",
        "Budgie:GNOME",
        "Unity:Unity7:ubuntu",
        "UKUI",
        "Deepin",
        "DDE",
    ];

    #[test]
    fn gnomes_settings_are_read_in_each_desktop_that_keeps_them_there() {
        let reader = gio::ProxyResolver::default();
        for desktop in LIKE_IT {
            for is_carried in [true, false] {
                let says = place(desktop, is_carried, || Gnomes::Say(reader.clone()));
                assert_eq!(says, Place::Gnomes(reader.clone()), "{desktop}");
                let says = place(desktop, is_carried, || Gnomes::SayNone);
                assert_eq!(says, Place::Machine, "{desktop}");
            }
            // The one that GLib brings may not be there, and in an AppImage that is no answer.
            assert_eq!(place(desktop, true, || Gnomes::NotRead), Place::Desktop);
            assert_eq!(place(desktop, false, || Gnomes::NotRead), Place::Machine);
            assert_eq!(place(desktop, true, || Gnomes::NobodyKnows), Place::Desktop);
            let says = place(desktop, false, || Gnomes::NobodyKnows);
            assert_eq!(says, Place::Somebody);
        }
    }

    #[test]
    fn settings_that_say_a_proxy_are_never_directly_for_lack_of_who_reads_them() {
        // It has GLib look for them.
        let _ = gio::ProxyResolver::default();
        let nobody = reader("dummy").unwrap();
        let to = ProxyFor::read("https://api.test/").unwrap();
        assert_eq!(ask_glib(&nobody, &to), Ok(vec!["direct://".to_owned()]));
        let says = ask_somebody("GNOME", &nobody, &to);
        assert!(matches!(says, Err(SystemProxyError::NotRead(_))));
        let somebody = gio::SimpleProxyResolver::new(Some("http://a.test:1"), ["only.test"]);
        let says = ask_somebody("GNOME", &somebody, &to);
        assert_eq!(says, Ok(vec!["http://a.test:1".to_owned()]));
    }

    #[test]
    fn suses_file_counts_when_it_says_that_there_is_one() {
        let place = tempfile::tempdir().unwrap();
        let file = place.path().join("proxy");
        assert!(!says_one(&file));
        for (text, says) in [
            ("", false),
            (
                "PROXY_ENABLED=\"no\"\nHTTP_PROXY=\"http://a.test:1\"\n",
                false,
            ),
            (
                "# PROXY_ENABLED=\"yes\"\nHTTP_PROXY=\"http://a.test:1\"\n",
                false,
            ),
            ("HTTP_PROXY=\"\"\nPROXY_ENABLED=\"yes\"\n", true),
            ("PROXY_ENABLED=yes\r\n", true),
            ("PROXY_ENABLED=\"Yes\"", true),
            ("PROXY_ENABLED=\"yes\"\nPROXY_ENABLED=\"no\"\n", false),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(says_one(&file), says, "{text}");
        }
        // A folder cannot be read as one.
        assert!(says_one(place.path()));
    }

    #[test]
    fn gnomes_settings_are_not_looked_at_in_another_desktop() {
        let never = || panic!("they are of another desktop");
        assert_eq!(place("KDE", true, never), Place::Desktop);
        assert_eq!(place("KDE", false, never), Place::Machine);
        for desktop in ["XFCE", "LXQt", "sway", "i3", "Hyprland", "COSMIC", ""] {
            for is_carried in [true, false] {
                let says = place(desktop, is_carried, never);
                assert_eq!(says, Place::Machine, "{desktop}");
            }
        }
    }

    #[test]
    fn a_desktop_that_does_not_say_it_is_never_directly() {
        let proxies = vec!["direct://".to_owned()];
        assert_eq!(heard("KDE", Ok(proxies.clone())), Ok(proxies));
        assert!(heard("KDE", Ok(Vec::new())).is_err());
        let nobody = glib::Error::new(gio::IOErrorEnum::NotFound, "no service");
        let says = heard("KDE", Err(nobody)).unwrap_err();
        assert_eq!(says, not_read("KDE does not answer: no service"));
    }

    #[test]
    fn a_program_is_of_the_app_image_that_it_is_in() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("ours");
        std::fs::create_dir_all(folder.join("usr/bin")).unwrap();
        let program = folder.join("usr/bin/spelaionapi");
        assert!(!is_of_an_app_image(&program));
        std::fs::write(folder.join("AppRun"), "").unwrap();
        assert!(is_of_an_app_image(&program));
        // What an AppImage starts of the system is the system's.
        for program in ["/usr/bin/spelaionapi", "spelaionapi"] {
            assert!(!is_of_an_app_image(Path::new(program)));
        }
    }
}
