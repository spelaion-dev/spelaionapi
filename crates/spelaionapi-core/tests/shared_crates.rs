//! The shared crates, used from here: what they give reads and joins as the products need.
use std::path::Path;

#[test]
fn a_shared_profile_and_the_transport_build_together() {
    let profile = spelaion_files::profiles::parse_profile(
        Path::new("jump.toml"),
        "schema_version = 1\n[[hops]]\nhost = \"h\"\nuser = \"u\"\npassword = { secret = \"env:X\" }\n",
    )
    .unwrap();
    assert!(profile.programs().is_empty());
    let read = spelaion_files::Secret::new("hunter2");
    let secret = spelaion_transport::Secret::new(read.expose());
    assert!(!format!("{read:?} {secret:?}").contains("hunter2"));
}
