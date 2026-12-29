//! What the system that runs this says. It only reads: the settings are changed by the scripts of
//! `testing/system-proxy`, and only on a runner of CI.

use spelaionapi_core::proxy::{ProxyFor, SystemProxy};
use spelaionapi_system_proxy::System;

/// Whatever this machine has, there is an answer or a reason, and it does not hang.
#[test]
fn the_system_answers() {
    let to = ProxyFor::read("https://api.test/").unwrap();
    match System.proxies(&to) {
        Ok(proxies) => assert!(proxies.iter().all(|one| one.contains("://")), "{proxies:?}"),
        Err(error) => assert!(!error.to_string().is_empty()),
    }
}

/// `PROXIES` has a line for each server: its address and what the system has to say of it, or
/// `error` when it has to say none.
#[test]
#[ignore = "it needs the settings of testing/system-proxy"]
fn the_system_says_what_it_was_set_to() {
    let all = std::env::var("PROXIES").expect("PROXIES says what to look for");
    let mut looked = 0;
    for line in all.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (address, expected) = line.split_once(' ').expect("an address and a proxy");
        let says = System.proxies(&ProxyFor::read(address).expect("an address"));
        println!("{address} {says:?}");
        let first = match &says {
            Ok(proxies) => proxies.first().map_or("direct://", String::as_str),
            Err(_) => "error",
        };
        assert_eq!(
            first.trim_end_matches('/'),
            expected.trim_end_matches('/'),
            "{address}"
        );
        looked += 1;
    }
    assert!(looked > 0, "PROXIES is empty");
}
