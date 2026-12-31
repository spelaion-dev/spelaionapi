//! What was read of Postman's, as files: a new collection each, and new environments. Nothing
//! that is there is changed, and all of it is written or none.

use std::collections::BTreeMap;

use spelaion_files::Secret;
use spelaion_files::keychain::Keychain;

use super::{Import, NewEnvironment, NewFolder, NewRequest, Worth};
use crate::collections::{CollectionsFolder, SaveError, TreeItem};
use crate::environments::{ChangeError, Environment, EnvironmentsFolder, SecretAt, Value};
use crate::send::Client;

/// Where the secrets of an import go. Never to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretsGo {
    ToTheKeychain,
    /// Nowhere: each is asked for when it is needed.
    Nowhere,
}

/// What an import made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    /// The ids of the collections.
    pub collections: Vec<String>,
    /// The ids of the environments.
    pub environments: Vec<String>,
}

impl Import {
    /// Writes all of it. With an error, there is nothing of it: neither files nor secrets.
    pub fn write(
        &self,
        requests: &CollectionsFolder,
        environments: &EnvironmentsFolder,
        secrets: SecretsGo,
        keychain: &dyn Keychain,
        client: &Client,
    ) -> Result<Written, ChangeError> {
        let mut written = Written::default();
        let done = self.write_all(
            requests,
            environments,
            secrets,
            keychain,
            client,
            &mut written,
        );
        if let Err(error) = done {
            for id in written.collections {
                let _ = requests.delete(&TreeItem::Folder(id));
            }
            for id in written.environments {
                let _ = environments.delete(&id, keychain);
            }
            return Err(error);
        }
        Ok(written)
    }

    fn write_all(
        &self,
        requests: &CollectionsFolder,
        environments: &EnvironmentsFolder,
        secrets: SecretsGo,
        keychain: &dyn Keychain,
        client: &Client,
        written: &mut Written,
    ) -> Result<(), ChangeError> {
        // First what can be refused: the system may have no keychain.
        for environment in &self.environments {
            let id = environments.create(&environment.name, client)?;
            written.environments.push(id.clone());
            // As it was made: its name may be only its file's.
            let made = environments.open(&id);
            let was = made
                .map_err(|_| SaveError::Changed {
                    file: id.clone().into(),
                })?
                .says;
            let (now, kept) = says(environment, &was, secrets);
            environments.save(&id, &was, &now, &kept, &[], keychain)?;
        }
        for collection in &self.collections {
            // Beside the ones that there were, which may have an order. What is in it is all new.
            let mut says = collection.says.clone();
            says.order = requests.order_of_new(None, says.order)?;
            let id = requests.create_folder_that(None, &collection.name, says)?;
            written.collections.push(id.clone());
            write_inside(requests, &id, collection)?;
        }
        Ok(())
    }
}

/// What the file of `environment` says, and the secrets that go to the keychain.
fn says(
    environment: &NewEnvironment,
    was: &Environment,
    secrets: SecretsGo,
) -> (Environment, BTreeMap<String, Secret>) {
    let mut now = was.clone();
    let mut kept = BTreeMap::new();
    let at = |place: &str| {
        Value::Secret(SecretAt {
            secret: place.to_owned(),
        })
    };
    for variable in &environment.variables {
        let value = match (&variable.worth, secrets) {
            // A `$` of theirs is one, and never the start of a variable of ours.
            (Worth::Text(text), _) => Value::Text(text.replace('$', "$$")),
            (Worth::Secret(secret), SecretsGo::ToTheKeychain) => {
                kept.insert(variable.name.clone(), secret.clone());
                at("keychain")
            }
            (Worth::Secret(_), SecretsGo::Nowhere) | (Worth::Asked, _) => at("prompt"),
        };
        now.variables.insert(variable.name.clone(), value);
    }
    (now, kept)
}

/// What is in `folder`, whose file is already there.
fn write_inside(
    requests: &CollectionsFolder,
    id: &str,
    folder: &NewFolder,
) -> Result<(), SaveError> {
    for NewRequest { name, says } in &folder.requests {
        requests.create_request_that(id, name, says, None)?;
    }
    for inside in &folder.folders {
        let says = inside.says.clone();
        let own = requests.create_folder_that(Some(id), &inside.name, says)?;
        write_inside(requests, &own, inside)?;
    }
    Ok(())
}
