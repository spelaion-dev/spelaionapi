//! `spelaionapi`: the command line. It reads its arguments and writes what the core answers.
//!
//! `spelaionapi check` ends with 0 when the folder is well, 1 when it is not, and 2 when it could
//! not be looked at. `spelaionapi mcp` ends with 0 when its client goes away. `list` and `send` say
//! how they end in `saved`. Only what a command answers goes to the standard output: with `mcp` it
//! is the conversation, and with `send` the body that came.

mod output;
mod saved;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use saved::{ToSend, Where, Whose};
use spelaionapi_core::check::{Report, Severity, check_team_folder};

const USAGE: &str = "\
Usage: spelaionapi check [--strict] [<repository>]
       spelaionapi list [--repository <repository>]
       spelaionapi send [--repository <repository>] [--environment <environment>] <request>
       spelaionapi mcp
       spelaionapi --version

`check` looks at the team's folder (.spelaion/) of a repository, by default the one in the current
folder, as its CI would: it reads nothing of yours and sends nothing.

  --strict    a warning fails it too

`list` says your saved requests and your environments, or a repository's that you opened in the app.

`send` sends one saved request, once, and writes the body of what is answered. The rest that it says
goes to the error output. It never asks: what the app would ask about is not sent (docs/cli.md).

  --repository <repository>      one of its team's, and not of yours
  --environment <environment>    where it is sent; without it, in none
  --own-environment <environment>
                                 one of yours, for a request of a repository

`mcp` is an MCP server on standard input and output, which an agent's program starts. Agents can
use nothing until you say what, in api/agents.toml of your personal folder (docs/mcp.md).";

/// What is asked for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Help,
    Version,
    Check { strict: bool, root: PathBuf },
    List(Whose),
    Send(ToSend),
    Mcp,
}

fn main() -> ExitCode {
    match read(std::env::args_os().skip(1)) {
        Ok(Asked::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Asked::Version) => {
            println!("spelaionapi {}", spelaionapi_core::VERSION);
            ExitCode::SUCCESS
        }
        Ok(Asked::Check { strict, root }) => match check_team_folder(&root) {
            Ok(report) => {
                for finding in &report.findings {
                    println!("{finding}");
                }
                println!("{}", summary(&report));
                ExitCode::from(u8::from(report.fails(strict)))
            }
            Err(error) => {
                eprintln!("spelaionapi check: {error}");
                ExitCode::from(2)
            }
        },
        Ok(Asked::List(whose)) => saved::list(&whose),
        Ok(Asked::Send(asked)) => saved::send(&asked),
        Ok(Asked::Mcp) => mcp(),
        Err(problem) => {
            eprintln!("{problem}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn mcp() -> ExitCode {
    // Before anything else: it may start this program again.
    let system = spelaionapi_mcp::system();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("spelaionapi mcp: {error}");
            return ExitCode::FAILURE;
        }
    };
    let ended = runtime.block_on(spelaionapi_mcp::serve_stdio(system));
    // With its client gone there is nobody to wait for: what is on its way is dropped.
    runtime.shutdown_background();
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("spelaionapi mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

fn read(arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let arguments: Vec<OsString> = arguments.collect();
    let is_help = |one: &OsString| one == "--help" || one == "-h";
    let Some((command, rest)) = arguments.split_first() else {
        return Err("Say what to do".into());
    };
    let has_help = ["check", "list", "send", "mcp"]
        .iter()
        .any(|one| command == one);
    if is_help(command) || has_help && rest.iter().any(is_help) {
        return Ok(Asked::Help);
    }
    if (command == "--version" || command == "-V") && rest.is_empty() {
        return Ok(Asked::Version);
    }
    if command == "mcp" {
        return match rest.first() {
            None => Ok(Asked::Mcp),
            Some(one) => Err(format!("mcp takes nothing, and got {}", one.display())),
        };
    }
    if command == "list" || command == "send" {
        return read_saved(command == "send", rest);
    }
    if command != "check" {
        return Err(format!("{} is not a command", command.display()));
    }
    let mut strict = false;
    let mut root = None;
    for one in rest {
        if one == "--strict" {
            strict = true;
        } else if one.to_string_lossy().starts_with('-') {
            return Err(format!("{} is not an option of check", one.display()));
        } else if root.replace(PathBuf::from(one)).is_some() {
            return Err("check looks at one repository".into());
        }
    }
    let root = root.unwrap_or_else(|| ".".into());
    Ok(Asked::Check { strict, root })
}

/// What comes after `list` or `send`.
fn read_saved(is_send: bool, rest: &[OsString]) -> Result<Asked, String> {
    let command = if is_send { "send" } else { "list" };
    let (mut repository, mut environment, mut own, mut request) = (None, None, None, None);
    let mut rest = rest.iter();
    while let Some(one) = rest.next() {
        let option = one.to_string_lossy();
        let into = match &*option {
            "--repository" => &mut repository,
            "--environment" if is_send => &mut environment,
            "--own-environment" if is_send => &mut own,
            other if other.starts_with('-') => {
                return Err(format!("{other} is not an option of {command}"));
            }
            _ if !is_send => return Err(format!("list takes no request, and got {option}")),
            _ => {
                if request.replace(one).is_some() {
                    return Err("send sends one request".into());
                }
                continue;
            }
        };
        let value = rest.next().ok_or(format!("{option} needs a value"))?;
        if into.replace(value).is_some() {
            return Err(format!("{option} is there twice"));
        }
    }
    let whose = match repository {
        Some(repository) => Whose::Repository(repository.into()),
        None => Whose::Own,
    };
    if !is_send {
        return Ok(Asked::List(whose));
    }
    let text = |one: &OsString| {
        let text = one.to_str().map(str::to_owned);
        text.ok_or(format!("{} is not text", one.display()))
    };
    let environment = match (environment, own) {
        (Some(_), Some(_)) => return Err("It is sent in one environment".into()),
        (Some(beside), None) => Where::Beside(text(beside)?),
        (None, Some(_)) if whose == Whose::Own => {
            return Err("--own-environment is for a request of a --repository".into());
        }
        (None, Some(own)) => Where::Own(text(own)?),
        (None, None) => Where::None,
    };
    let request = text(request.ok_or("Say which request to send")?)?;
    Ok(Asked::Send(ToSend {
        whose,
        request,
        environment,
    }))
}

fn summary(report: &Report) -> String {
    let counted = |amount: usize, one: &str| {
        let end = if amount == 1 { "" } else { "s" };
        format!("{amount} {one}{end}")
    };
    format!(
        "{} and {} in {}: {}, {}",
        counted(report.requests, "request"),
        counted(report.environments, "environment"),
        report.folder.display(),
        counted(report.count(Severity::Error), "error"),
        counted(report.count(Severity::Warning), "warning"),
    )
}
