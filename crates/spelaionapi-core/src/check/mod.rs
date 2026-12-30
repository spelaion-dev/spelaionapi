//! `spelaionapi check`: a team's folder (`.spelaion/`) looked at as its repository's CI and a
//! pre-commit hook see it (ADR-002). It reads the repository and nothing else: not the person's
//! folder, not a secret, not the keychain. So it runs anywhere, and tells the same to everybody.
//!
//! - Errors: what does not load, the verification of a server turned off, agent access or
//!   anything else of the person's in `api/`, a program that a file chooses, what has the shape
//!   of a secret, a file that a request, an example or an environment names and is not there, a
//!   network profile that is not there, an example that is too large, and two names that differ
//!   only in case.
//! - Warnings, which can fail it too: a value that looks like a credential by its name, a name
//!   that some system cannot have, an example of no request, and what was not looked at.
//!
//! What a finding says of a secret is where it is, and never what it is.

mod written_secrets;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use spelaion_files::FileOf;
use spelaion_files::profiles::{TUNNELS_DIR, find_profiles};
use spelaion_files::types::CONNECTION_TYPES_FILE;
use spelaion_files::vars;

use crate::collections::{
    Body, Collections, CollectionsFolder, Content, Defaults, Folder, Request, ResolveError,
    body_of, is_link, is_reserved, variable_names, works_everywhere,
};
use crate::environments::{Environment, EnvironmentsFolder};
use crate::made_up::MadeUp;
use crate::problem::FileProblem;
use crate::send::{Draft, DraftProblem};
use written_secrets::Ours;

const TEAM_FOLDER: &str = ".spelaion";

/// How much a finding weighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The folder is not to be shared as it is.
    Error,
    /// Somebody has to look at it.
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warning => "warning",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub file: PathBuf,
    /// 1-based, when known.
    pub line: Option<usize>,
    /// 1-based, in characters, when known.
    pub column: Option<usize>,
    pub message: String,
}

impl fmt::Display for Finding {
    /// `<file>:<line>:<column>: <severity>: <message>`, as compilers write it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The name of a file can be anything too.
        f.write_str(&written_secrets::shown(&self.file.display().to_string()))?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        write!(f, ": {}: {}", self.severity, self.message)
    }
}

/// What was looked at, and what was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The `.spelaion/`.
    pub folder: PathBuf,
    pub requests: usize,
    pub environments: usize,
    /// By their file and their place in it.
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn count(&self, severity: Severity) -> usize {
        let of = |one: &&Finding| one.severity == severity;
        self.findings.iter().filter(of).count()
    }

    /// Whether the folder is not good enough: with an error, or when `strict` with a warning.
    pub fn fails(&self, strict: bool) -> bool {
        self.count(Severity::Error) > 0 || (strict && self.count(Severity::Warning) > 0)
    }
}

/// Why nothing was looked at.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("there is no `.spelaion` folder in {}", root.display())]
    NoTeamFolder { root: PathBuf },
    /// A pull can bring it so: what is there is not of the repository.
    #[error("{} is a link: what is there was not looked at", folder.display())]
    Link { folder: PathBuf },
}

/// Looks at the team's folder of the repository in `root`, or at `root` when it is one.
pub fn check_team_folder(root: &Path) -> Result<Report, CheckError> {
    let inside = root.join(TEAM_FOLDER);
    // Without a `/` at its end, which would follow the link.
    let itself = root.with_file_name(TEAM_FOLDER);
    let is_itself = root.file_name().is_some_and(|name| name == TEAM_FOLDER);
    let folder = if is_link(&inside) {
        return Err(CheckError::Link { folder: inside });
    } else if inside.is_dir() {
        inside
    } else if is_itself && is_link(&itself) {
        return Err(CheckError::Link { folder: itself });
    } else if is_itself && itself.is_dir() {
        itself
    } else {
        let root = root.to_path_buf();
        return Err(CheckError::NoTeamFolder { root });
    };
    // Whoever asks chooses the way to it, and links that are on it are theirs. The rest of the core
    // takes a team's folder by where it really is, where one is a pull's.
    let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
    let mut check = Check {
        folder: real,
        findings: Vec::new(),
    };
    let requests = check.requests();
    let environments = check.environments();
    check.files();
    let Check {
        folder: real,
        mut findings,
    } = check;
    for finding in &mut findings {
        // As they asked for it.
        if finding.file == real {
            finding.file.clone_from(&folder);
        } else if let Ok(inside) = finding.file.strip_prefix(&real) {
            finding.file = folder.join(inside);
        }
        finding.message = written_secrets::shown(&finding.message);
    }
    findings.sort_by(|a, b| {
        (&a.file, a.line, a.column, a.severity, &a.message)
            .cmp(&(&b.file, b.line, b.column, b.severity, &b.message))
    });
    findings.dedup();
    Ok(Report {
        folder,
        requests,
        environments,
        findings,
    })
}

struct Check {
    /// Where the `.spelaion/` really is.
    folder: PathBuf,
    findings: Vec<Finding>,
}

impl Check {
    fn say(&mut self, severity: Severity, file: &Path, message: impl Into<String>) {
        self.findings.push(Finding {
            severity,
            file: file.to_path_buf(),
            line: None,
            column: None,
            message: message.into(),
        });
    }

    fn does_not_load(&mut self, problem: &FileProblem) {
        self.findings.push(Finding {
            severity: Severity::Error,
            file: problem.file.clone(),
            line: problem.line,
            column: problem.column,
            message: problem.reason.to_string(),
        });
    }

    /// Every request with what its folders give it. Says how many there are.
    fn requests(&mut self) -> usize {
        let folder = CollectionsFolder::new(&self.folder, FileOf::Team);
        let all = folder.load();
        for problem in &all.problems {
            self.does_not_load(problem);
        }
        let mut requests = 0;
        for collection in &all.collections {
            requests += self.folder_and_below(&folder, &all, collection);
        }
        requests
    }

    fn folder_and_below(
        &mut self,
        of: &CollectionsFolder,
        all: &Collections,
        folder: &Folder,
    ) -> usize {
        match &folder.defaults {
            Defaults::None => {}
            Defaults::Loaded { file, says } => {
                self.may_have_credentials(file, written_secrets::in_folder(says));
                self.made_up(file, Draft::of_folder(says));
            }
            Defaults::Broken(problem) => self.does_not_load(problem),
        }
        for entry in &folder.requests {
            match &entry.content {
                Ok(request) => {
                    self.may_have_credentials(&entry.file, written_secrets::in_request(request));
                    self.made_up(&entry.file, Draft::of(request));
                    self.body_files(of, &folder.id, &entry.file, request);
                }
                Err(problem) => self.does_not_load(problem),
            }
            // One that does not load, or is under a folder that does not, was said already.
            if entry.content.is_ok()
                && let Err(problem) = all.resolve(&entry.id)
            {
                match problem {
                    ResolveError::Request(_) | ResolveError::Folder(_) => {}
                    ResolveError::NoRequest { .. }
                    | ResolveError::NoFolder { .. }
                    | ResolveError::NoBaseUrl { .. }
                    | ResolveError::TwoCredentials { .. } => {
                        self.say(Severity::Error, &entry.file, problem.to_string());
                    }
                }
            }
        }
        self.examples(of, folder);
        let mut requests = folder.requests.len();
        for one in &folder.folders {
            requests += self.folder_and_below(of, all, one);
        }
        requests
    }

    /// What `draft`, which is in `file`, makes up when it is sent and cannot be: nobody could
    /// send it.
    fn made_up(&mut self, file: &Path, mut draft: Draft) {
        draft.made_up(&mut MadeUp::now(), true);
        // What else is wrong with it was said already, or is known when it is sent.
        let Ok(uses) = draft.uses(None) else { return };
        if let Some(problem @ (DraftProblem::NotMadeUp { .. } | DraftProblem::MadeUpHere { .. })) =
            uses.wrong
        {
            self.say(Severity::Error, file, problem.to_string());
        }
    }

    /// The answers that are kept beside the requests of `folder`, whichever they are of.
    fn examples(&mut self, of: &CollectionsFolder, folder: &Folder) {
        let found = of.examples_of_folder(&folder.id);
        for problem in &found.problems {
            self.does_not_load(problem);
        }
        for file in &found.of_none {
            let message = "an example is in a folder with the name of its request: here nobody \
                finds it";
            self.say(Severity::Warning, file, message);
        }
        for (own, at, examples) in &found.of_requests {
            let id = format!("{}/{own}", folder.id);
            if !folder.requests.iter().any(|entry| entry.id == id) {
                let message = format!("there is no request `{own}` that these are examples of");
                self.say(Severity::Warning, at, message);
            }
            for problem in &examples.problems {
                self.does_not_load(problem);
            }
            for entry in &examples.examples {
                match &entry.content {
                    Ok(says) => {
                        let names = written_secrets::in_example(says);
                        for name in names {
                            let message = format!(
                                "`{name}` looks like a credential, and whoever reads this file \
                                 has it: write ••• in its place"
                            );
                            self.say(Severity::Warning, &entry.file, message);
                        }
                        // Its size too, with the file of its body.
                        if let Err(problem) = body_of(&entry.file, says) {
                            self.does_not_load(&problem);
                        }
                    }
                    Err(problem) => self.does_not_load(problem),
                }
            }
        }
    }

    fn may_have_credentials(&mut self, file: &Path, names: Vec<String>) {
        for name in names {
            let message = format!(
                "`{name}` looks like a credential, and whoever reads this file has it: \
                 write a variable, and its secret in an environment"
            );
            self.say(Severity::Warning, file, message);
        }
    }

    /// Whether the files of its body are there, but for one that a variable names.
    fn body_files(&mut self, of: &CollectionsFolder, folder: &str, at: &Path, request: &Request) {
        let one = |content: &Content| match content {
            Content::File { file } => vec![file.clone()],
            Content::Text { .. } => Vec::new(),
        };
        let is_text = matches!(
            &request.body,
            Some(Body::Json(_) | Body::Xml(_) | Body::Text(_))
        );
        let named = match &request.body {
            Some(Body::Json(content) | Body::Xml(content) | Body::Text(content)) => one(content),
            Some(Body::Multipart { parts }) => {
                let sent = parts.iter().filter(|part| part.enabled);
                sent.filter_map(|part| part.file.clone()).collect()
            }
            Some(Body::File { file }) => vec![file.clone()],
            Some(Body::Form { .. }) | None => Vec::new(),
        };
        for file in named {
            if !variable_names(&file).is_empty() {
                continue;
            }
            let (path, opened) = match of.body_file(folder, &file) {
                Ok(found) => found,
                Err(problem) => {
                    self.say(Severity::Error, at, format!("its body, {file}: {problem}"));
                    continue;
                }
            };
            match written_secrets::in_body_file(opened) {
                Ok(Some(names)) => self.may_have_credentials(&path, names),
                Ok(None) if is_text => {
                    let message = "it is not UTF-8: whether it has a secret was not looked at";
                    self.say(Severity::Warning, &path, message);
                }
                // A picture, or another file.
                Ok(None) => {}
                Err(error) => self.does_not_load(&FileProblem::unreadable(&path, &error)),
            }
        }
    }

    /// Every environment, and what it names of the folder. Says how many there are.
    fn environments(&mut self) -> usize {
        let (all, wrong) = EnvironmentsFolder::check_team(&self.folder);
        for problem in &all.problems {
            self.does_not_load(problem);
        }
        for (file, message) in wrong {
            self.say(Severity::Error, &file, message);
        }
        let profiles = self.profiles();
        for entry in &all.environments {
            match &entry.content {
                Ok(says) => {
                    self.may_have_credentials(&entry.file, written_secrets::in_environment(says));
                    self.tunnel(&entry.file, says, profiles.as_ref());
                }
                Err(problem) => self.does_not_load(problem),
            }
        }
        all.environments.len()
    }

    /// The names of the network profiles, the ones that do not load too. `None`: one is a link,
    /// which `files` says, and none is read.
    fn profiles(&mut self) -> Option<BTreeSet<String>> {
        let tunnels = self.folder.join(TUNNELS_DIR);
        if has_link(&tunnels) {
            return None;
        }
        let (found, problems) = find_profiles(&tunnels);
        for problem in problems {
            self.does_not_load(&problem.into());
        }
        let mut names = BTreeSet::new();
        for profile in found {
            match profile.state {
                Ok(says) => {
                    for field in says.programs() {
                        let message = format!(
                            "`{field}` chooses a program that every person would run: \
                             a team's file cannot"
                        );
                        self.say(Severity::Error, &profile.file, message);
                    }
                }
                Err(problem) => self.does_not_load(&problem.into()),
            }
            names.insert(profile.name);
        }
        Some(names)
    }

    fn tunnel(&mut self, file: &Path, says: &Environment, profiles: Option<&BTreeSet<String>>) {
        let (Some(tunnel), Some(profiles)) = (says.tunnel.as_deref(), profiles) else {
            return;
        };
        // What a variable is worth is each person's.
        let is_known = vars::variables(tunnel).is_ok_and(|found| found.is_empty());
        let name = tunnel.replace("$$", "$");
        if is_known && !profiles.contains(name.trim()) {
            let message = format!("`tunnel`: there is no {TUNNELS_DIR}/{}.toml", name.trim());
            self.say(Severity::Error, file, message);
        }
    }

    /// Every file of the folder, whoever's it is, by its name and by what is written in it.
    fn files(&mut self) {
        let mut folders = vec![self.folder.clone()];
        while let Some(folder) = folders.pop() {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) => {
                    self.does_not_load(&FileProblem::unreadable(&folder, &error));
                    continue;
                }
            };
            let mut names: BTreeMap<String, String> = BTreeMap::new();
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(std::fs::DirEntry::file_name);
            for entry in entries {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                // As the systems that do not tell case apart find them.
                let inside = path.strip_prefix(&self.folder).unwrap_or(&path);
                let top = inside.iter().next().unwrap_or_default();
                let top = top.to_string_lossy().to_lowercase();
                let ours = match top.as_str() {
                    "apis" => Some(Ours::Requests),
                    "environments" => Some(Ours::Environments),
                    _ => None,
                };
                if folder == self.folder {
                    self.at_the_top(&path, &name);
                } else if ours.is_some() {
                    self.name(&path, &name, &mut names);
                }
                match entry.file_type() {
                    // What is there may be outside the repository.
                    Ok(kind) if kind.is_symlink() => {
                        let message = "it is a link: what is there was not looked at";
                        let severity = if top == TUNNELS_DIR {
                            Severity::Error
                        } else {
                            Severity::Warning
                        };
                        self.say(severity, &path, message);
                    }
                    Ok(kind) if kind.is_dir() => folders.push(path),
                    Ok(_) => {
                        // One that is where a request would be did not load.
                        let is_said = self.findings.iter().any(|one| one.file == path);
                        if is_reserved(&name) && !is_said {
                            let message = "what an agent can do, and with which programs, is \
                                each person's: a team's folder has no file of this name";
                            self.say(Severity::Error, &path, message);
                        }
                        self.findings.extend(written_secrets::in_file(&path, ours));
                    }
                    Err(error) => self.does_not_load(&FileProblem::unreadable(&path, &error)),
                }
            }
        }
    }

    /// What is in the folder itself, by its name.
    fn at_the_top(&mut self, path: &Path, name: &str) {
        if name.eq_ignore_ascii_case("api") {
            let message = "what an agent can do, and whom to trust, is each person's: \
                a team's folder has no `api`";
            self.say(Severity::Error, path, message);
        }
        for own in ["apis", "environments", TUNNELS_DIR, CONNECTION_TYPES_FILE] {
            if name != own && name.eq_ignore_ascii_case(own) {
                let message = format!(
                    "it is `{own}` for Windows and macOS, and nothing for Linux: write it so"
                );
                self.say(Severity::Error, path, message);
            }
        }
    }

    /// Whether every system can have it, and beside the others.
    fn name(&mut self, path: &Path, name: &str, others: &mut BTreeMap<String, String>) {
        if written_secrets::is_in_name(name) {
            let message = "its name has the shape of a secret: whoever has the repository has it";
            self.say(Severity::Error, path, message);
        }
        if !works_everywhere(name) {
            let message = "Windows, macOS or Linux cannot have this name";
            self.say(Severity::Warning, path, message);
        }
        if let Some(other) = others.insert(name.to_lowercase(), name.to_owned()) {
            let message = format!(
                "it differs from `{other}` only in case: Windows and macOS have one of them"
            );
            self.say(Severity::Error, path, message);
        }
    }
}

/// Whether `folder` is a link, or has one, however deep.
fn has_link(folder: &Path) -> bool {
    if is_link(folder) {
        return true;
    }
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.into_iter().any(|entry| match entry.file_type() {
        Ok(kind) => kind.is_symlink() || (kind.is_dir() && has_link(&entry.path())),
        // Not told: it is not read.
        Err(_) => true,
    })
}
