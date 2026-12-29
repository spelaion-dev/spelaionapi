//! The person's proxy and which way a request went, as the page words them. The core decides
//! both; here it is given who knows the system's.

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use spelaionapi_core::proxy::{PersonsProxy, ProxyProblem, ProxySource};
use spelaionapi_core::send::Way;
use spelaionapi_core::{load_settings, personal_folder};
use spelaionapi_system_proxy::System;

use crate::error::{CmdResult, CommandError};

/// What the settings say now. When they do not load that is said too, since the defaults could
/// take a request out by another way than the person's.
pub(crate) fn persons() -> CmdResult<PersonsProxy> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let says = load_settings(&personal).ok();
    Ok(PersonsProxy::new(
        says.map(|says| says.proxy),
        Arc::new(System),
    ))
}

/// Who says that a proxy is gone through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProxySourceItem {
    /// The person's settings.
    Own,
    System,
    /// `HTTPS_PROXY` and the like.
    Variables,
}

/// Which way a request went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WayItem {
    Directly,
    Profile {
        name: String,
    },
    Proxy {
        /// `http://proxy.test:3128`
        address: String,
        from: ProxySourceItem,
    },
}

impl From<&Way> for WayItem {
    fn from(way: &Way) -> Self {
        match way {
            Way::Directly => Self::Directly,
            Way::Profile { name } => Self::Profile { name: name.clone() },
            Way::Proxy {
                kind,
                host,
                port,
                from,
            } => Self::Proxy {
                address: kind.address(host, *port),
                from: match from {
                    ProxySource::Own => ProxySourceItem::Own,
                    ProxySource::System => ProxySourceItem::System,
                    ProxySource::Variables => ProxySourceItem::Variables,
                },
            },
        }
    }
}

/// Why nothing goes by a proxy, nor without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProxyProblemItem {
    SettingsNotRead,
    NoHost,
    /// A script chooses it (PAC), and here nobody can run it.
    Automatic,
    NotRead {
        detail: String,
    },
    NotSpoken {
        scheme: String,
    },
    BadVariable {
        name: String,
    },
    AsksWho {
        proxy: String,
    },
    AsksOtherwise {
        proxy: String,
        /// As the proxy calls them. None, if it does not say.
        ways: Vec<String>,
    },
    NotLetIn {
        proxy: String,
        user: String,
    },
}

impl From<ProxyProblem> for ProxyProblemItem {
    fn from(problem: ProxyProblem) -> Self {
        match problem {
            ProxyProblem::SettingsNotRead => Self::SettingsNotRead,
            ProxyProblem::NoHost => Self::NoHost,
            ProxyProblem::Automatic => Self::Automatic,
            ProxyProblem::NotRead { detail } => Self::NotRead { detail },
            ProxyProblem::NotSpoken { scheme } => Self::NotSpoken { scheme },
            ProxyProblem::BadVariable { name } => Self::BadVariable { name },
            ProxyProblem::AsksWho { proxy } => Self::AsksWho { proxy },
            ProxyProblem::AsksOtherwise { proxy, ways } => Self::AsksOtherwise { proxy, ways },
            ProxyProblem::NotLetIn { proxy, user } => Self::NotLetIn { proxy, user },
        }
    }
}
