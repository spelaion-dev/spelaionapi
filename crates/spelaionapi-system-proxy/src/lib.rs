//! The proxy that the system says for each server, as its browsers go by it: `System` is what the
//! app gives the core. It only reads, and it is asked each time, since the network can change.
//!
//! An automatic file (PAC) is a program of the company's. It is only ever run by the system, in
//! its own service: here there is no interpreter for one. Windows and Linux do. macOS only does
//! through an interface that takes `unsafe` code, which this repository forbids, so there it is
//! `SystemProxyError::Automatic`, which the core never takes for "none".

#[cfg(any(target_os = "macos", test))]
mod apple;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

#[cfg(not(any(windows, target_os = "macos")))]
pub use system::attend;

use spelaionapi_core::proxy::{ProxyFor, SystemProxy, SystemProxyError};

/// This machine's system.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl SystemProxy for System {
    fn proxies(&self, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        system::proxies(to)
    }
}

/// To go by no proxy, as the systems that say it with a word do.
#[cfg(any(windows, target_os = "macos", test))]
const DIRECTLY: &str = "direct://";
