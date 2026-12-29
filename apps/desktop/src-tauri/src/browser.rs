//! Opens in the person's browser the page where they say yes to a request of theirs (OAuth 2.0):
//! the core asks for it inside a send that they made, and for nothing else. Kept apart so that a
//! change here needs a person (`.github/CODEOWNERS`).

use std::io;

use spelaionapi_core::send::Browser;

/// The browser that the person has chosen in their system.
pub struct SystemBrowser;

impl Browser for SystemBrowser {
    fn open(&self, address: &str) -> io::Result<()> {
        // Windows is given the address itself. In the others, whole and as one argument, it goes
        // to the program that opens things there.
        open::that_detached(checked(address)?.as_str())
    }
}

/// `address`, if it is a page: the system would run a file, or open any other program.
fn checked(address: &str) -> io::Result<tauri::Url> {
    let not_a_page = || io::Error::new(io::ErrorKind::InvalidInput, "it is not a web page");
    let read = tauri::Url::parse(address).map_err(|_| not_a_page())?;
    let is_page = matches!(read.scheme(), "http" | "https") && read.has_host();
    is_page.then_some(read).ok_or_else(not_a_page)
}

#[cfg(test)]
mod tests {
    use super::checked;

    #[test]
    fn only_a_page_is_opened() {
        for page in [
            "https://login.test/authorize?a=%25TEMP%25",
            "http://127.0.0.1:1/",
        ] {
            assert_eq!(checked(page).unwrap().as_str(), page);
        }
        for refused in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:",
            "smb://host/share",
            "http://",
            "calc.exe",
            "-a",
            "",
        ] {
            assert!(checked(refused).is_err(), "{refused}");
        }
    }
}
