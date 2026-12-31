//! Postman's collections (v2.1) and environments, as ours (API-31). What is read is shown before
//! anything is written, with all that has no place here. A script is never run, a file that one
//! names is not looked for, and a secret goes to the keychain or is asked for, never to a file.
//!
//! - `reading`: which files they are, and what is in each.
//! - `requests`: a collection's folders and requests.
//! - `address`: an address, as a request writes it.
//! - `starts`: the addresses that have several parts of their path in one variable.
//! - `variables`: their names here, and what they are worth in each environment.
//! - `together`: what is a secret of what several collections have in common.
//! - `secret_places`: the secrets that are written in what is read, each as a variable.
//! - `work`: how much of all that a file can ask for.
//! - `writing`: all of it as files, or none.

mod address;
mod reading;
mod requests;
mod secret_places;
mod starts;
#[cfg(test)]
mod tests;
mod together;
mod variables;
mod work;
mod writing;

use spelaion_files::Secret;

use crate::collections::{FolderDefaults, Request};
use crate::problem::FileProblem;

pub(crate) use reading::{
    Kind, LARGEST, agree, imported, is_true, kind_in, list, name_of, put_together, read_file,
    read_more, text_of,
};
pub use reading::{NotPostman, NotRead, read_postman, read_postman_files};
pub(crate) use requests::{Reader, go_after_one_address, texts_of};
pub(crate) use secret_places::{
    Sensitive, TakenOut, description, for_people, sensitive_in, sensitive_of,
};
pub(crate) use together::Shared;
pub(crate) use variables::{Names, as_variable, is_one as is_name};
pub(crate) use work::{A_ROW, AGAIN, Work};
pub use writing::{SecretsGo, Written};

/// What some files of Postman's have, still in no file of ours. It has their secrets: it has no
/// `Debug`.
#[derive(Clone)]
pub struct Import {
    pub(crate) collections: Vec<NewFolder>,
    pub(crate) environments: Vec<NewEnvironment>,
    /// What is not here as it was there.
    pub left_out: Vec<LeftOut>,
    /// The variables that the requests use and that no environment has.
    pub no_value: Vec<String>,
}

/// A collection, or a folder of one.
#[derive(Clone)]
pub(crate) struct NewFolder {
    pub name: String,
    pub says: FolderDefaults,
    pub folders: Vec<NewFolder>,
    pub requests: Vec<NewRequest>,
}

#[derive(Clone)]
pub(crate) struct NewRequest {
    pub name: String,
    pub says: Request,
}

#[derive(Clone)]
pub(crate) struct NewEnvironment {
    pub name: String,
    pub variables: Vec<NewVariable>,
}

#[derive(Clone)]
pub(crate) struct NewVariable {
    pub name: String,
    pub worth: Worth,
}

/// What a variable is worth. No `Debug`: it may be a secret.
#[derive(Clone)]
pub(crate) enum Worth {
    Text(String),
    Secret(Secret),
    /// A secret that the file does not have.
    Asked,
}

/// How much there is of a collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionCount {
    pub name: String,
    pub folders: usize,
    pub requests: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentCount {
    pub name: String,
    pub variables: usize,
    /// The names of the ones that are secret.
    pub secrets: Vec<String>,
}

impl Import {
    pub fn collections(&self) -> Vec<CollectionCount> {
        let count = |collection: &NewFolder| {
            let mut counted = CollectionCount {
                name: collection.name.clone(),
                folders: 0,
                requests: 0,
            };
            let mut folders = vec![collection];
            while let Some(folder) = folders.pop() {
                counted.folders += folder.folders.len();
                counted.requests += folder.requests.len();
                folders.extend(&folder.folders);
            }
            counted
        };
        self.collections.iter().map(count).collect()
    }

    /// Whether there is a secret to keep: one that is asked for has nowhere to go.
    pub fn has_secrets_to_keep(&self) -> bool {
        let mut all = self.environments.iter().flat_map(|one| &one.variables);
        all.any(|variable| match variable.worth {
            Worth::Secret(_) => true,
            Worth::Text(_) | Worth::Asked => false,
        })
    }

    pub fn environments(&self) -> Vec<EnvironmentCount> {
        let is_secret = |variable: &&NewVariable| match variable.worth {
            Worth::Text(_) => false,
            Worth::Secret(_) | Worth::Asked => true,
        };
        let count = |environment: &NewEnvironment| EnvironmentCount {
            name: environment.name.clone(),
            variables: environment.variables.len(),
            secrets: environment
                .variables
                .iter()
                .filter(is_secret)
                .map(|variable| variable.name.clone())
                .collect(),
        };
        self.environments.iter().map(count).collect()
    }
}

/// Something that is not here as it was in Postman, or in what it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The names of what it is in, from the collection in.
    pub place: Vec<String>,
    pub what: What,
}

/// What it is. A name has no secret in it, and a value is never here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// It is never run.
    Script,
    /// So many answers that were kept with a request.
    Examples(usize),
    /// A way to say who sends it that is not here, by Postman's name. Nothing says it now.
    Auth(String),
    /// Another one says who sends the request, and that one is sent.
    SecondCredential(String),
    /// Of a method that Postman sends with none.
    BodyNotSent,
    /// Turned off.
    BodyOff,
    /// Of a kind that is not here, by Postman's name.
    BodyKind(String),
    /// It has to be chosen again: a collection of somebody else's could name any.
    File(String),
    /// A header, a parameter or a field whose name cannot be sent as it is.
    Row(String),
    /// A variable that was turned off.
    VariableOff(String),
    /// A variable of a folder or of a request alone: here all are of an environment.
    FolderVariable(String),
    /// One of those, which is one of each environment now, with a name that no other has.
    FolderVariableMoved {
        from: String,
        to: String,
    },
    /// Two variables, or a name that cannot be one here.
    Renamed {
        from: String,
        to: String,
    },
    /// `{{$guid}}`: nothing works it out. It is a variable now, which has no value.
    Dynamic {
        from: String,
        to: String,
    },
    /// A variable of the path of an address that is more than one part of it. Here it is one.
    PathVariable(String),
    /// A variable whose value has another one that has none.
    Nested(String),
    /// The address of a server, in this variable, had a user and a password in it.
    UserOfServer(String),
    /// The address of a server, in this variable, has a secret in its query, which is in the file:
    /// a server that is a secret is sent nothing.
    SecretOfServer(String),
    /// A secret that the system's keychain has no room for: it is asked for.
    TooLong(String),
    /// A `{{` that starts no variable, in a text that has some.
    Braces,
    /// What is after the `#` of an address, which is never sent.
    Fragment,
    /// How it is sent, by Postman's name.
    Setting(String),
    /// Whoever answers was taken for the server.
    VerificationOff,
    Certificate,
    Proxy,
    /// A whole request, which could not be one here.
    Refused(FileProblem),
    /// A whole request of a kind that is not here, by the name that its program gives it.
    RequestKind(String),
    /// So many checks of what is answered.
    Checks(usize),
    /// A variable that was taken out of an answer.
    TakenFromAnswer(String),
    /// A part that has no place here, by the name that its program gives it.
    Part(String),
    /// A file, a folder or a request that could not be read, by its name.
    NotRead(String),
    /// Something of a file or of an address that an OpenAPI names, and that was not read.
    Elsewhere(String),
    /// A reference that leads to nothing.
    NotThere(String),
    /// Another type, example or shape of a body: only the first is here.
    OtherBody(String),
    /// An example that would be too long: it stops where it can.
    BodyCut,
    /// Another tag of an operation, which is in the folder of the first.
    OtherTag(String),
    /// Another way to say who sends: only one is here.
    OtherAuth(String),
    /// A token that a service gives, by the name of what asks for it: it has to be written.
    TokenAsked(String),
    /// A variable of the address of a server, which has the value that it had by default.
    ServerVariable(String),
    /// The address of a server that does not say which one it is.
    NoHost(String),
    /// A header that a browser writes by itself, of itself or of its page.
    BrowserHeader(String),
    /// What has a `{{`, by its name: that starts a variable here, and there it was a text.
    LiteralBraces(String),
    /// A command that is not cURL's, by the name of its program.
    OtherCommand(String),
    /// A command that no shell would read, by its line in the file.
    NotUnderstood(Option<usize>),
    /// Another address of a command: only the first is here.
    OtherAddress,
    /// What a shell would have run or worked out. It is in the request as it is written.
    NotRun(String),
}
