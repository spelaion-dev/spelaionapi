//! GLib's answer for one server: GNOME's settings, or the ones of the desktop that there is, with
//! the exceptions. The automatic file is run by a service of its own (`glib-pacrunner`).

use gio::prelude::ProxyResolverExt;
use spelaionapi_core::proxy::{ProxyFor, SystemProxyError};

pub fn proxies(to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
    let says = gio::ProxyResolver::default().lookup(&to.url(), gio::Cancellable::NONE);
    let proxies = says.map_err(|error| SystemProxyError::NotRead(error.message().to_owned()))?;
    Ok(proxies.into_iter().map(Into::into).collect())
}
