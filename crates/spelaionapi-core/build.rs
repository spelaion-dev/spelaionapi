//! Tells the core when it was built: no clock that says an earlier date is right.

use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=SOURCE_DATE_EPOCH");
    // Who wants to build the same program twice says the date.
    let said = std::env::var("SOURCE_DATE_EPOCH").ok();
    let built = said.and_then(|said| said.parse().ok()).unwrap_or_else(|| {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        since.map_or(0, |since| since.as_secs())
    });
    println!("cargo::rustc-env=SPELAIONAPI_BUILT={built}");
}
