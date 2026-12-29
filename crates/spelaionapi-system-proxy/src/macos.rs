//! What macOS has set for the network in use, which `apple` reads.

use core_foundation::base::TCFType;
use core_foundation::propertylist::{create_data, kCFPropertyListBinaryFormat_v1_0};
use spelaionapi_core::proxy::{ProxyFor, SystemProxyError};
use system_configuration::dynamic_store::{SCDynamicStore, SCDynamicStoreBuilder};

use super::apple::Settings;

/// Where the settings of the network in use are.
const KEY: &str = "State:/Network/Global/Proxies";

pub fn proxies(to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
    settings()?.proxies(to)
}

fn settings() -> Result<Settings, SystemProxyError> {
    let not_read = |detail: String| SystemProxyError::NotRead(detail);
    let store = SCDynamicStoreBuilder::new("SpelaionAPI").build();
    let store = store.ok_or_else(|| not_read("macOS does not say its settings".to_owned()))?;
    let Some(says) = store.get_proxies() else {
        // It is the same answer for a failure and for a network with nothing set.
        return if is_unset(&store) {
            Ok(Settings::default())
        } else {
            Err(not_read("macOS does not say its proxies".to_owned()))
        };
    };
    let says = create_data(says.as_CFTypeRef(), kCFPropertyListBinaryFormat_v1_0);
    let says = says.map_err(|error| not_read(error.to_string()))?;
    Settings::read(says.bytes()).map_err(not_read)
}

fn is_unset(store: &SCDynamicStore) -> bool {
    store.get_keys(KEY).is_some_and(|keys| keys.is_empty())
}
