//! `spelaionapi`: the command line. Its commands arrive with their items; today it says its
//! version.

use std::process::ExitCode;

const USAGE: &str = "Usage: spelaionapi --version";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match arguments.as_slice() {
        [only] if only == "--version" || only == "-V" => {
            println!("spelaionapi {}", spelaionapi_core::VERSION);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
