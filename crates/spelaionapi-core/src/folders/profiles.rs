//! The network profiles of all the open folders, by their ids among all, and the environments that
//! go through each one.

use std::collections::BTreeMap;

use spelaion_files::secret_reading::SecretSources;
use spelaion_files::{FileOf, Secret};

use super::{All, Folders, Placed, TeamFolder};
use crate::collections::SaveError;
use crate::environments::{
    ChangeError, EnvironmentsFolder, OpenProfile, PasswordOf, ProfileSays, Profiles, UsedBy,
};
use crate::problem::FileProblem;

/// The environments that go through each profile, by the profile's id among all.
#[derive(Debug, Clone, Default)]
pub struct ProfileUsers(BTreeMap<String, Vec<UsedBy>>);

impl ProfileUsers {
    /// The ones that go through the profile `id`.
    pub fn of(&self, id: &str) -> &[UsedBy] {
        self.0.get(id).map_or(&[], Vec::as_slice)
    }
}

impl Folders {
    pub fn load_profiles(&self) -> All<Profiles> {
        let own = EnvironmentsFolder::personal(&self.personal).profiles();
        self.all(own, |team| {
            EnvironmentsFolder::team(&team.root, &self.personal).profiles()
        })
    }

    /// Who goes through each one. Not known when which folders are open is not, nor when what the
    /// person gives to a variable is not.
    pub fn profile_users(&self, sources: &SecretSources) -> Result<ProfileUsers, FileProblem> {
        let mut users = ProfileUsers::default();
        let own = EnvironmentsFolder::personal(&self.personal);
        let teams = self.teams()?;
        let teams = teams.iter().map(|team| {
            let theirs = EnvironmentsFolder::team(&team.root, &self.personal);
            (Some(team), theirs)
        });
        for (team, environments) in std::iter::once((None, own)).chain(teams) {
            for one in environments.going_through(sources)? {
                let id = match (one.of, team) {
                    (FileOf::Team, Some(team)) => team.id_of(&one.profile),
                    (FileOf::Team, None) | (FileOf::Person, _) => one.profile,
                };
                users.0.entry(id).or_default().push(UsedBy {
                    environment: one.environment,
                    team: team.map(TeamFolder::name),
                });
            }
        }
        Ok(users)
    }

    /// As `EnvironmentsFolder::open_profile`.
    pub fn open_profile(&self, id: &str) -> Result<OpenProfile, SaveError> {
        let (folder, placed) = self.environments_to_save(id)?;
        folder.open_profile(&placed.id)
    }

    /// Makes one in the team's folder `inside`; with `None`, one of the person's. Says its id.
    pub fn create_profile(
        &self,
        inside: Option<&str>,
        name: &str,
        says: &ProfileSays,
        typed: &BTreeMap<PasswordOf, Secret>,
        sources: &SecretSources,
    ) -> Result<String, ChangeError> {
        let (folder, placed) = self.environments_to_save(inside.unwrap_or_default())?;
        folder.create_profile(name, says, typed, sources.keychain.as_ref())?;
        Ok(placed.beside(name.to_owned()))
    }

    /// As `EnvironmentsFolder::save_profile`.
    pub fn save_profile(
        &self,
        id: &str,
        revision: &str,
        says: &ProfileSays,
        typed: &BTreeMap<PasswordOf, Secret>,
        sources: &SecretSources,
    ) -> Result<(), ChangeError> {
        let (folder, placed) = self.environments_to_save(id)?;
        folder.save_profile(&placed.id, revision, says, typed, sources.keychain.as_ref())
    }

    /// Deletes one that no environment goes through, with the passwords that are only its own.
    /// SpelaionDB and SpelaionSSH may have a connection that does: that is not known here.
    pub fn delete_profile(&self, id: &str, sources: &SecretSources) -> Result<(), ChangeError> {
        let (folder, Placed { id: name, .. }) = self.environments_to_save(id)?;
        let users = self
            .profile_users(sources)
            .map_err(SaveError::DoesNotLoad)?;
        match users.of(id) {
            [] => folder.delete_profile(&name, sources.keychain.as_ref()),
            users => Err(ChangeError::InUse {
                name,
                by: users.to_vec(),
            }),
        }
    }
}
