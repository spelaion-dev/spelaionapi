//! `spelaionapi list` and `spelaionapi send`: the saved requests of the person, or of a team's
//! folder that they opened in the app. The core decides what may be sent, as it does for the app.
//!
//! Nothing is asked here (ADR-011): what would be a question in the app is not sent, and it is said
//! what is missing. No option says yes to it.
//!
//! `list` ends with 0, with 1 when a file does not load, and with 2 when it could not look. `send`
//! ends with 0 when the server answered, whatever it said; with 1 when it was tried and there is no
//! answer, or not all of it; and with 2 when it was not tried, since something is missing or has to
//! be asked.

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;

use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::Folder;
use spelaionapi_core::environments::{
    OpenEnvironment, Ready, RequestOf, SavedRequest, Step, Unsent, Why,
};
use spelaionapi_core::folders::{Folders, TeamFolder};
use spelaionapi_core::history::{History, Trace};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Answer, Arrival, Client, Cut, Draft, NotFollowed, RouteQuestion, SendState,
};
use spelaionapi_core::trust::TrustedFolders;
use spelaionapi_core::{FileProblem, load_settings, personal_folder};
use spelaionapi_system_proxy::System;

use crate::output::{body, is_written, line, say};

/// What a repository keeps its team's files in.
const TEAM_DIR: &str = ".spelaion";

/// Whose requests are meant.
#[derive(Debug, PartialEq, Eq)]
pub enum Whose {
    Own,
    /// The team's of a repository, by where it is.
    Repository(PathBuf),
}

/// The environment that a request is sent in.
#[derive(Debug, PartialEq, Eq)]
pub enum Where {
    None,
    /// One of the same folder as the request.
    Beside(String),
    /// One of the person's, for a request of a team.
    Own(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ToSend {
    pub whose: Whose,
    pub request: String,
    pub environment: Where,
}

/// Why it could not be done, in the person's terms.
type Refused = String;

/// The person's folder, and all the ones that they opened.
struct Place {
    personal: PathBuf,
    folders: Folders,
}

impl Place {
    fn new() -> Result<Self, Refused> {
        let personal = personal_folder().ok_or("this user has no folder for its files")?;
        let folders = Folders::new(&personal);
        Ok(Self { personal, folders })
    }

    /// The team's folder that is meant, if it is one's.
    fn team(&self, whose: &Whose) -> Result<Option<TeamFolder>, Refused> {
        let Whose::Repository(repository) = whose else {
            return Ok(None);
        };
        let folder = match repository.file_name() {
            Some(name) if name == TEAM_DIR => repository.clone(),
            Some(_) | None => repository.join(TEAM_DIR),
        };
        let root = FolderRoot::of(&folder)
            .map_err(|error| format!("{} cannot be read: {error}", folder.display()))?;
        let teams = self
            .folders
            .teams()
            .map_err(|problem| problem.to_string())?;
        let mut open = teams.into_iter();
        let team = open.find(|team| team.path() == Path::new(root.as_str()));
        let team = team.ok_or_else(|| {
            format!(
                "{} is not open in SpelaionAPI. Open it there, and review it, first",
                folder.display()
            )
        })?;
        match team.problem() {
            Some(problem) => Err(problem.to_string()),
            None => Ok(Some(team)),
        }
    }
}

/// The id that `id` has among all of what is open. Only what is in the folder that was said: `/` is
/// how the id of another one starts.
fn id_among_all(team: Option<&TeamFolder>, id: &str) -> Option<String> {
    match team {
        Some(team) => Some(team.id_of(id)),
        None => (!id.starts_with('/')).then(|| id.to_owned()),
    }
}

pub fn list(whose: &Whose) -> ExitCode {
    match listed(whose) {
        Ok((problems, written)) => {
            for problem in &problems {
                say("list", problem);
            }
            if !is_written(&written) {
                say("list", "it could not be written");
                return ExitCode::from(2);
            }
            ExitCode::from(u8::from(!problems.is_empty()))
        }
        Err(why) => {
            say("list", why);
            ExitCode::from(2)
        }
    }
}

fn listed(whose: &Whose) -> Result<(Vec<FileProblem>, io::Result<()>), Refused> {
    let place = Place::new()?;
    let team = place.team(whose)?;
    let requests = place.folders.load_requests();
    let environments = place.folders.load_environments();
    let (requests, environments) = match &team {
        None => (requests.own, environments.own),
        Some(team) => {
            let is_it = |one: &TeamFolder| one == team;
            let requests = requests.teams.into_iter().find(|(one, _)| is_it(one));
            let environments = environments.teams.into_iter().find(|(one, _)| is_it(one));
            let both = requests.zip(environments);
            let ((_, requests), (_, environments)) =
                both.ok_or("the repository was closed meanwhile")?;
            (requests, environments)
        }
    };
    let mut problems = [requests.problems, environments.problems].concat();
    let mut lines: Vec<[String; 4]> = Vec::new();
    for folder in &requests.collections {
        add(folder, &mut lines, &mut problems);
    }
    for one in &environments.environments {
        match &one.content {
            Ok(_) => {
                let (id, name) = (one.id.clone(), one.name().to_owned());
                lines.push(["environment".into(), String::new(), id, name]);
            }
            Err(problem) => problems.push(problem.clone()),
        }
    }
    let written = lines
        .iter()
        .try_for_each(|fields| line(&fields.each_ref().map(String::as_str)));
    Ok((problems, written))
}

fn add(folder: &Folder, lines: &mut Vec<[String; 4]>, problems: &mut Vec<FileProblem>) {
    for request in &folder.requests {
        match &request.content {
            Ok(says) => lines.push([
                "request".into(),
                says.method.clone(),
                request.id.clone(),
                request.name().to_owned(),
            ]),
            Err(problem) => problems.push(problem.clone()),
        }
    }
    for folder in &folder.folders {
        add(folder, lines, problems);
    }
}

pub fn send(asked: &ToSend) -> ExitCode {
    let not_sent = |why: Refused| {
        say("send", format_args!("nothing was sent: {why}"));
        ExitCode::from(2)
    };
    // Its secrets are read and its files are opened here, before anything is sent.
    let (ready, personal) = match ready(asked) {
        Ok(ready) => ready,
        Err(why) => return not_sent(why),
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return not_sent(error.to_string()),
    };
    let sent = runtime.block_on(sent(ready));
    keep(&personal, &sent);
    let code = told(&sent);
    // It has ended: nothing of it is waited for.
    runtime.shutdown_background();
    code
}

/// What is sent, once it passed all that the app's sends do.
fn ready(asked: &ToSend) -> Result<(Ready, PathBuf), Refused> {
    let place = Place::new()?;
    let folders = &place.folders;
    let team = place.team(&asked.whose)?;
    let no_request = || format!("there is no request `{}`", asked.request);
    let id = id_among_all(team.as_ref(), &asked.request).ok_or_else(no_request)?;
    // Among the ones that there are, and never by a path.
    let all = folders.load_requests();
    let entry = all.request(&id).ok_or_else(no_request)?;
    let says = entry.content.clone().map_err(|error| error.to_string())?;
    let (inside, _) = id.rsplit_once('/').ok_or_else(no_request)?;
    let given = folders
        .given_in(inside)
        .map_err(|error| error.to_string())?;
    let settings = load_settings(&place.personal).ok();
    let unsent = Unsent {
        draft: Draft::of(&says),
        given: Some(given),
        environment: environment(folders, team.as_ref(), &asked.environment)?,
        request: RequestOf::Saved(Box::new(SavedRequest {
            id: entry.id.clone(),
            says,
        })),
        // If the settings do not load, nothing goes by a way that is not known.
        proxy: PersonsProxy::new(settings.map(|says| says.proxy), Arc::new(System)),
        trusted: Some(TrustedFolders::new(&place.personal)),
    };
    let step = unsent.prepare(&SecretSources::system());
    match step.map_err(|error| in_the_app(&error))? {
        Step::Ready(ready) => Ok((*ready, place.personal)),
        Step::AskSecrets(asked) => {
            let names: Vec<String> = asked
                .asked()
                .iter()
                .map(|one| format!("`{}`", one.name))
                .collect();
            Err(format!(
                "it needs {}, which the keychain does not have. Send it once in the app, and keep \
                 it there",
                names.join(", ")
            ))
        }
        // Dropping the question sends nothing. Only the app has who says yes.
        Step::Ask(question) => Err(format!(
            "the environment `{}` asks before {}: {} to {}. Send it in the app",
            question.environment().id,
            match question.why() {
                Why::EverySend => "every request",
                Why::Changes | Why::AnotherMethod | Why::Mutation => "what may change something",
            },
            question.method(),
            question.to(),
        )),
    }
}

/// Why it is not sent, and what to do about what only the app shows.
fn in_the_app(error: &spelaionapi_core::environments::NotSent) -> Refused {
    use spelaionapi_core::environments::NotSent;
    if let NotSent::NotTrusted(_) = error {
        return format!("{error}. Review it in the app");
    }
    error.to_string()
}

fn environment(
    folders: &Folders,
    team: Option<&TeamFolder>,
    asked: &Where,
) -> Result<Option<OpenEnvironment>, Refused> {
    let (team, name) = match asked {
        Where::None => return Ok(None),
        Where::Beside(name) => (team, name),
        Where::Own(name) => (None, name),
    };
    let there_is_none = || format!("there is no environment `{name}`");
    let id = id_among_all(team, name).ok_or_else(there_is_none)?;
    let all = folders.load_environments();
    let of_it = match team {
        None => Some(&all.own),
        Some(team) => {
            let mut teams = all.teams.iter();
            teams.find(|(one, _)| one == team).map(|(_, has)| has)
        }
    };
    let is_there = of_it.is_some_and(|has| has.environments.iter().any(|one| one.id == *name));
    if !is_there {
        return Err(there_is_none());
    }
    let opened = folders.open_environment(&id);
    opened.map(Some).map_err(|error| error.to_string())
}

/// How a send ended.
struct Sent {
    state: SendState,
    trace: Trace,
    unverified: bool,
    /// What its way to the server asked, which stopped it before anything of it went.
    asked: Option<Refused>,
}

/// Sends it, once. Ctrl+C stops it, and what had come is kept.
async fn sent(ready: Ready) -> Sent {
    // With no cookies: the app's are the app's (ADR-018).
    let (mut sending, trace) = ready.send(&Client::new());
    let unverified = sending.is_unverified();
    let mut states = sending.states();
    let mut stop = pin!(tokio::signal::ctrl_c());
    let (mut can_be_stopped, mut asked) = (true, None);
    let state = loop {
        let state = states.borrow_and_update().clone();
        if state.is_final() {
            break state;
        }
        if let SendState::Asking(question) = &state
            && asked.is_none()
        {
            asked = Some(what_it_asks(&question.question));
            sending.cancel();
        }
        tokio::select! {
            changed = states.changed() => if changed.is_err() {
                break state;
            },
            stopped = &mut stop, if can_be_stopped => {
                can_be_stopped = false;
                if stopped.is_ok() {
                    sending.cancel();
                }
            }
        }
    };
    Sent {
        state,
        trace,
        unverified,
        asked,
    }
}

fn what_it_asks(question: &RouteQuestion) -> Refused {
    match question {
        RouteQuestion::UnknownHost { host, port, .. } => {
            format!("nobody accepted the key of the SSH server {host}:{port}. Send it in the app")
        }
        RouteQuestion::Passphrase { .. }
        | RouteQuestion::Password { .. }
        | RouteQuestion::ProxyPassword { .. }
        | RouteQuestion::Challenge { .. } => {
            "the way to its server asks for a secret. Send it in the app".into()
        }
    }
}

/// In the history, as the app's: without its secrets.
fn keep(personal: &Path, sent: &Sent) {
    // If the settings do not load, what they say of the answers is not known.
    let responses = load_settings(personal).is_ok_and(|says| says.history.keep_responses);
    let kept = History::open(personal)
        .and_then(|history| history.keep(&sent.trace, &sent.state, responses));
    if let Err(error) = kept {
        say("send", format_args!("it is not in the history: {error}"));
    }
}

fn told(sent: &Sent) -> ExitCode {
    if sent.unverified {
        say("send", "its environment does not verify who the server is");
    }
    if let SendState::Done(answer) = &sent.state {
        return told_answer(answer);
    }
    if let Some(why) = &sent.asked {
        say("send", format_args!("nothing was sent: {why}"));
        return ExitCode::from(2);
    }
    if let SendState::Failed(failure) = &sent.state {
        // It says itself whether the server may have it, but not that it surely has.
        let arrived = match failure.error.arrival {
            Arrival::Yes => ". The server received the request",
            Arrival::No | Arrival::Maybe => "",
        };
        say("send", format_args!("{}{arrived}", failure.error));
    } else {
        say("send", "it was stopped. The server may have received it");
    }
    ExitCode::FAILURE
}

fn told_answer(answer: &Answer) -> ExitCode {
    let took = answer.timings.total_after(&answer.hops).as_millis();
    let (status, reason) = (answer.head.status, &answer.head.reason);
    say("send", format_args!("{status} {reason}, in {took} ms"));
    if let Some(why) = answer.not_followed {
        let why = why_not_followed(why);
        say("send", format_args!("where it points was not asked: {why}"));
    }
    let written = body(&answer.body);
    if !is_written(&written) {
        say("send", "its body could not be written");
        return ExitCode::FAILURE;
    }
    let cut: &dyn Display = match &answer.cut {
        None => return ExitCode::SUCCESS,
        Some(Cut::Stopped) => &"it was stopped",
        Some(Cut::Failed(error)) => error,
    };
    say("send", format_args!("the body is not whole: {cut}"));
    ExitCode::FAILURE
}

fn why_not_followed(why: NotFollowed) -> &'static str {
    match why {
        NotFollowed::NotAddress => "it is no address",
        NotFollowed::TooMany => "there were too many before",
        NotFollowed::BodyElsewhere => "the body would go to another server",
        NotFollowed::BodyUnfinished => "the body had not all been sent",
        NotFollowed::SecretElsewhere => "a secret would go to another server",
        NotFollowed::Asks => "the environment asks before it",
        NotFollowed::NotInHosts => "its server is not in the environment's `hosts`",
    }
}
