//! `spelaionapi check`: a team's folder (`.spelaion/`) looked at as its repository's CI and a
//! pre-commit hook see it (ADR-002). It reads the repository and nothing else: not the person's
//! folder, not a secret, not the keychain. So it runs anywhere, and tells the same to everybody.
//!
//! - Errors: what does not load, the verification of a server turned off, agent access or
//!   anything else of the person's in `api/`, a program that a file chooses, what has the shape
//!   of a secret, a file that a request or an environment names and is not there, a network
//!   profile that is not there, and two names that differ only in case.
//! - Warnings, which can fail it too: a value that looks like a credential by its name, a name
//!   that some system cannot have, and what was not looked at.
//!
//! What a finding says of a secret is where it is, and never what it is.

mod written_secrets;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use spelaion_files::FileOf;
use spelaion_files::profiles::{TUNNELS_DIR, find_profiles};
use spelaion_files::vars;

use crate::collections::{
    Body, Collections, CollectionsFolder, Content, Defaults, Folder, Request, ResolveError,
    is_link, is_reserved, variable_names, works_everywhere,
};
use crate::environments::{Environment, EnvironmentsFolder};
use crate::problem::FileProblem;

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
        write!(f, "{}", self.file.display())?;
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
}

/// Looks at the team's folder of the repository in `root`, or at `root` when it is one.
pub fn check_team_folder(root: &Path) -> Result<Report, CheckError> {
    let inside = root.join(TEAM_FOLDER);
    let folder = if inside.is_dir() {
        inside
    } else if root.is_dir() && root.file_name().is_some_and(|name| name == TEAM_FOLDER) {
        root.to_path_buf()
    } else {
        let root = root.to_path_buf();
        return Err(CheckError::NoTeamFolder { root });
    };
    let mut check = Check {
        folder,
        findings: Vec::new(),
    };
    let requests = check.requests();
    let environments = check.environments();
    check.files();
    let Check {
        folder,
        mut findings,
    } = check;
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
            }
            Defaults::Broken(problem) => self.does_not_load(problem),
        }
        for entry in &folder.requests {
            match &entry.content {
                Ok(request) => {
                    self.may_have_credentials(&entry.file, written_secrets::in_request(request));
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
        let mut requests = folder.requests.len();
        for one in &folder.folders {
            requests += self.folder_and_below(of, all, one);
        }
        requests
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
            if variable_names(&file).is_empty()
                && let Some(problem) = of.body_file_problem(folder, &file)
            {
                self.say(Severity::Error, at, format!("its body, {file}: {problem}"));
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
                    self.tunnel(&entry.file, says, &profiles);
                }
                Err(problem) => self.does_not_load(problem),
            }
        }
        all.environments.len()
    }

    /// The names of the network profiles, the ones that do not load too.
    fn profiles(&mut self) -> BTreeSet<String> {
        let tunnels = self.folder.join(TUNNELS_DIR);
        if is_link(&tunnels) {
            self.say(
                Severity::Error,
                &tunnels,
                "it is a link, and is not followed",
            );
            return BTreeSet::new();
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
        names
    }

    fn tunnel(&mut self, file: &Path, says: &Environment, profiles: &BTreeSet<String>) {
        let Some(tunnel) = says.tunnel.as_deref() else {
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
        let own = self.folder.join("api");
        if std::fs::symlink_metadata(&own).is_ok() {
            let message = "what an agent can do, and whom to trust, is each person's: \
                a team's folder has no `api`";
            self.say(Severity::Error, &own, message);
        }
        let ours = ["apis", "environments"].map(|name| self.folder.join(name));
        let mut folders = vec![self.folder.clone()];
        while let Some(folder) = folders.pop() {
            let is_ours = ours.iter().any(|own| folder.starts_with(own));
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
                if is_ours {
                    self.name(&path, &name, &mut names);
                }
                match entry.file_type() {
                    // What is there may be outside the repository.
                    Ok(kind) if kind.is_symlink() => {
                        let message = "it is a link: what is there was not looked at";
                        self.say(Severity::Warning, &path, message);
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
                        self.findings
                            .extend(written_secrets::in_file(&path, is_ours));
                    }
                    Err(error) => self.does_not_load(&FileProblem::unreadable(&path, &error)),
                }
            }
        }
    }

    /// Whether every system can have it, and beside the others.
    fn name(&mut self, path: &Path, name: &str, others: &mut BTreeMap<String, String>) {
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
