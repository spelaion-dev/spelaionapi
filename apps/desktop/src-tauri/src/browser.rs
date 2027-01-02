//! Opens a page in the person's browser, when they press its address. Kept apart so that a change
//! here needs a person (`.github/CODEOWNERS`).

use std::io;

use spelaionapi_core::documentation::web_address;

/// Only a page, as the core reads its address: the system would run a file, or open any other
/// program.
pub(crate) fn open(address: &str) -> io::Result<()> {
    let page = web_address(address)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it is not a web page"))?;
    // Windows is given the address itself. In the others, whole and as one argument, it goes to the
    // program that opens things there.
    open::that_detached(page)
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_not_a_page_is_not_opened() {
        for refused in [
            "file:///C:/Windows/System32/calc.exe",
            "C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:",
            "smb://host/share",
            "calc.exe",
            "-a",
            "",
        ] {
            let refused = super::open(refused).unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
        }
    }
}
