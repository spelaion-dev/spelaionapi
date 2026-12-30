//! GLib's answer for one server: the settings of the desktop that there is, with the exceptions.
//! GNOME's automatic file is run by a service of its own (`glib-pacrunner`).
//!
//! An AppImage carries the GLib of the machine that built it, which says "directly" of the
//! settings that it cannot read: those of any desktop but GNOME and, in a program that was not
//! started by the AppImage, GNOME's too. There the desktop's own service is asked instead
//! (`org.freedesktop.portal.ProxyResolver`), which is for the apps that carry their libraries and
//! answers with the system's GLib. When it does not, that is an error, never "directly".
//!
//! What the system's GLib does not read is still "directly", as in every app that asks it:
//! - The settings of Cinnamon, MATE and Pantheon with a libproxy that only knows GNOME's and KDE's
//!   (Ubuntu 24.04, Debian 13), and those of Budgie, Unity, UKUI and Deepin with any.
//! - A SOCKS proxy alone, in any desktop but GNOME.
//! - An automatic file that cannot be downloaded.
//!
//! And in an AppImage alone, in a desktop with no settings for it, SUSE's `/etc/sysconfig/proxy`.

use std::path::{Path, PathBuf};
use std::sync::Once;

use gio::glib;
use gio::glib::prelude::{StaticVariantType, ToVariant};
use gio::prelude::ProxyResolverExt;
use spelaionapi_core::proxy::{ProxyFor, SystemProxyError};

/// More than the 25 seconds that GLib gives to who runs an automatic file, and less than the 30
/// that a request has to connect, which are already counting: so that what comes is the reason.
const LIMIT_MS: i32 = 27_000;

/// The desktops where a person can set a proxy, by a part of what their sessions call themselves.
/// In any other there is nothing of the desktop's to ask for.
const WITH_A_PROXY: [&str; 9] = [
    // libproxy, which is who reads them for GLib, looks for these names.
    "GNOME", "KDE", "Cinnamon", "MATE", "Pantheon",
    // Their settings are GNOME's, but neither GLib nor libproxy looks at them there.
    "Budgie", "Unity", "UKUI", "DDE",
];

pub fn proxies(to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
    let desktop = std::env::var_os("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktop = desktop.to_string_lossy();
    if Glib::of_this_program().is_enough(&desktop) {
        return ask_glib(to).map_err(|error| not_read(error.message()));
    }
    heard(&desktop, ask_desktop(to))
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

/// Whose GLib a program has, which is what it can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glib {
    /// The system's, with all that the system has for it.
    System,
    /// An AppImage's, which was told where its modules are.
    AppImage,
    /// An AppImage's, which was not: something else started the program.
    AppImageAlone,
}

impl Glib {
    fn of_this_program() -> Self {
        let modules = std::env::var_os("GIO_MODULE_DIR").map(PathBuf::from);
        // One that cannot be found is taken for an AppImage's: the desktop knows as much.
        std::env::current_exe().map_or(Self::AppImageAlone, |program| {
            Self::of(&program, modules.as_deref())
        })
    }

    /// The one of `program`, which was told to look for modules in `modules`.
    fn of(program: &Path, modules: Option<&Path>) -> Self {
        let Some(folder) = app_image(program) else {
            return Self::System;
        };
        // Whatever another AppImage starts was told where that one has its own.
        let modules = modules.and_then(|modules| modules.canonicalize().ok());
        if modules.is_some_and(|modules| modules.starts_with(folder)) {
            Self::AppImage
        } else {
            Self::AppImageAlone
        }
    }

    /// Whether what it says in `desktop` is all that there is to know. A session may call itself
    /// by several names: `ubuntu:GNOME`.
    fn is_enough(self, desktop: &str) -> bool {
        let has_a_proxy = WITH_A_PROXY.iter().any(|name| desktop.contains(name));
        match self {
            Self::System => true,
            Self::AppImage => !has_a_proxy || desktop.contains("GNOME"),
            Self::AppImageAlone => !has_a_proxy,
        }
    }
}

/// The folder of the AppImage, open or taken apart, that `program` is in, by the `AppRun` that
/// each one has at its top. Not by `APPDIR`: whatever an AppImage starts has it, also a program of
/// the system, and one that was started by hand does not.
fn app_image(program: &Path) -> Option<&Path> {
    // <folder>/usr/bin/<program>
    let folder = program.ancestors().nth(3)?;
    folder.join("AppRun").exists().then_some(folder)
}

fn ask_glib(to: &ProxyFor) -> Result<Vec<String>, glib::Error> {
    let says = gio::ProxyResolver::default().lookup(&to.url(), gio::Cancellable::NONE)?;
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

    #[test]
    fn the_glib_of_an_app_image_is_enough_only_for_gnome() {
        for desktop in [
            "GNOME",
            "ubuntu:GNOME",
            "GNOME-Classic:GNOME",
            "Budgie:GNOME",
        ] {
            assert!(Glib::AppImage.is_enough(desktop), "{desktop}");
            assert!(!Glib::AppImageAlone.is_enough(desktop), "{desktop}");
        }
        // As their sessions call themselves.
        for desktop in [
            "KDE",
            "X-Cinnamon",
            "MATE",
            "Pantheon",
            "Budgie",
            "Unity:Unity7:ubuntu",
            "UKUI",
            "DDE",
        ] {
            assert!(!Glib::AppImage.is_enough(desktop), "{desktop}");
            assert!(!Glib::AppImageAlone.is_enough(desktop), "{desktop}");
            assert!(Glib::System.is_enough(desktop), "{desktop}");
        }
    }

    #[test]
    fn a_desktop_where_no_proxy_can_be_set_needs_nobody_to_answer() {
        for desktop in ["XFCE", "LXQt", "sway", "i3", "Hyprland", ""] {
            for glib in [Glib::System, Glib::AppImage, Glib::AppImageAlone] {
                assert!(glib.is_enough(desktop), "{glib:?} in {desktop:?}");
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
    fn a_program_has_the_glib_of_the_app_image_that_it_is_in() {
        let place = tempfile::tempdir().unwrap();
        let place = place.path().canonicalize().unwrap();
        let folder = place.join("ours");
        let program = folder.join("usr/bin/spelaionapi");
        let modules = folder.join("usr/lib/gio/modules");
        let of_another = place.join("another/usr/lib/gio/modules");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::create_dir_all(&of_another).unwrap();
        assert_eq!(Glib::of(&program, Some(&modules)), Glib::System);

        std::fs::write(folder.join("AppRun"), "").unwrap();
        assert_eq!(Glib::of(&program, Some(&modules)), Glib::AppImage);
        assert_eq!(Glib::of(&program, None), Glib::AppImageAlone);
        // Started by another AppImage, whose modules it was told of.
        assert_eq!(Glib::of(&program, Some(&of_another)), Glib::AppImageAlone);
        let around = folder.join("../another/usr/lib/gio/modules");
        assert_eq!(Glib::of(&program, Some(&around)), Glib::AppImageAlone);
        assert_eq!(
            Glib::of(&program, Some(&folder.join("none"))),
            Glib::AppImageAlone
        );

        // What an AppImage starts of the system has the system's.
        for program in ["/usr/bin/spelaionapi", "spelaionapi"] {
            assert_eq!(Glib::of(Path::new(program), Some(&modules)), Glib::System);
        }
    }
}
