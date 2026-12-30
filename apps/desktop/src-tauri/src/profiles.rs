//! The network profiles of the person and of the teams' folders that are open, made, edited and
//! deleted. The core writes their files, which SpelaionDB and SpelaionSSH read too, and keeps their
//! passwords. An id says of which folder one is (`spelaionapi_core::folders`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaion_files::Secret;
use spelaion_files::profiles::{
    AuthMethod, PasswordRef, ProfileFile, ProfileHop, ProfileProxy, ProfileProxyKind,
};
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::environments::{
    OpenProfile, PasswordOf, ProfileEntry, ProfileSays, Profiles, UsedBy, from_home,
};
use spelaionapi_core::folders::{ProfileUsers, TeamFolder};
use spelaionapi_desktop_macros::command;
use tauri::WebviewWindow;

use crate::answers::blocking;
use crate::environments::TunnelProblemItem;
use crate::error::CmdResult;
use crate::folders::folders;
use crate::problems::FileProblemItem;
use crate::requests::chosen_file;

/// An environment that goes through a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UsedByItem {
    pub environment: String,
    /// The name of its team's folder; `null` for one of the person's.
    pub team: Option<String>,
}

impl From<&UsedBy> for UsedByItem {
    fn from(used: &UsedBy) -> Self {
        Self {
            environment: used.environment.clone(),
            team: used.team.clone(),
        }
    }
}

/// A profile in the list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileItem {
    pub id: String,
    /// Its path under `tunnels/`, with no extension.
    pub name: String,
    /// Where its proxy is.
    pub proxy: Option<String>,
    /// The servers that it goes through, in order.
    pub hops: Vec<String>,
    /// Its file does not load: it is not edited, nor deleted.
    pub problem: Option<FileProblemItem>,
    /// Why nothing is sent through it here, when its file alone says so.
    pub not_used: Option<TunnelProblemItem>,
    pub used_by: Vec<UsedByItem>,
}

/// The profiles of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesFolderItem {
    /// The id and the name of the team's folder; `null` for the person's own.
    pub team: Option<ProfilesTeamItem>,
    /// By name.
    pub profiles: Vec<NetworkProfileItem>,
    /// What is of none of them.
    pub problems: Vec<FileProblemItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesTeamItem {
    pub id: String,
    pub name: String,
}

fn address(host: &str, port: Option<u16>) -> String {
    port.map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

fn folder_item(
    team: Option<&TeamFolder>,
    all: &Profiles,
    users: &ProfileUsers,
) -> ProfilesFolderItem {
    let item = |one: &ProfileEntry| {
        let id = team.map_or_else(|| one.name.clone(), |team| team.id_of(&one.name));
        let says = one.content.as_ref().map(ProfileSays::from);
        let (proxy, hops) = match &says {
            Ok(says) => (says.proxy.as_ref(), says.hops.as_slice()),
            Err(_) => (None, &[][..]),
        };
        NetworkProfileItem {
            name: one.name.clone(),
            proxy: proxy.map(|proxy| address(&proxy.host, Some(proxy.port))),
            hops: hops
                .iter()
                .map(|hop| address(&hop.host, hop.port))
                .collect(),
            not_used: one.not_used.clone().map(Into::into),
            problem: says.err().map(FileProblemItem::from),
            used_by: users.of(&id).iter().map(Into::into).collect(),
            id,
        }
    };
    ProfilesFolderItem {
        team: team.map(|team| ProfilesTeamItem {
            id: team.id(),
            name: team.name(),
        }),
        profiles: all.profiles.iter().map(item).collect(),
        problems: all.problems.iter().map(FileProblemItem::from).collect(),
    }
}

/// The person's own profiles, and then those of each team's folder.
#[command]
pub async fn list_network_profiles() -> CmdResult<Vec<ProfilesFolderItem>> {
    blocking(|| {
        let folders = folders()?;
        let all = folders.load_profiles();
        let (users, unknown) = match folders.profile_users(&SecretSources::system()) {
            Ok(users) => (users, None),
            Err(problem) => (ProfileUsers::default(), Some(problem)),
        };
        let mut own = folder_item(None, &all.own, &users);
        // The same file can be what does not let either be known.
        let problems = all.problem.iter().chain(&unknown).map(Into::into);
        for problem in problems {
            if !own.problems.contains(&problem) {
                own.problems.push(problem);
            }
        }
        let teams = all.teams.iter();
        let teams = teams.map(|(team, theirs)| folder_item(Some(team), theirs, &users));
        Ok(std::iter::once(own).chain(teams).collect())
    })
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProxyKindItem {
    Socks5,
    Socks4,
    Http,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethodItem {
    Agent,
    Key,
    Password,
    KeyboardInteractive,
}

/// It has no `Debug`, nor has a hop: the text of a password may be one that the person wrote by
/// mistake where its reference goes.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxyItem {
    pub kind: ProxyKindItem,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    /// Where it is, never the password.
    pub password: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileHopItem {
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub auth: Vec<AuthMethodItem>,
    pub identity_file: Option<String>,
    /// Where it is, never the password.
    pub password: Option<String>,
    pub command: Option<String>,
}

/// What the window changes of a profile.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSaysItem {
    pub connect_timeout: Option<u32>,
    pub keepalive_interval: Option<u32>,
    pub keepalive_count: Option<u32>,
    pub proxy: Option<ProxyItem>,
    pub hops: Vec<ProfileHopItem>,
}

fn reference(password: Option<PasswordRef>) -> Option<String> {
    password.map(|password| password.secret)
}

impl From<ProfileSays> for ProfileSaysItem {
    fn from(says: ProfileSays) -> Self {
        let method = |method: AuthMethod| match method {
            AuthMethod::Agent => AuthMethodItem::Agent,
            AuthMethod::Key => AuthMethodItem::Key,
            AuthMethod::Password => AuthMethodItem::Password,
            AuthMethod::KeyboardInteractive => AuthMethodItem::KeyboardInteractive,
        };
        let hop = |hop: ProfileHop| ProfileHopItem {
            host: hop.host,
            port: hop.port,
            user: hop.user,
            auth: hop.auth.into_iter().map(method).collect(),
            identity_file: hop.identity_file,
            password: reference(hop.password),
            command: hop.command,
        };
        Self {
            connect_timeout: says.connect_timeout,
            keepalive_interval: says.keepalive_interval,
            keepalive_count: says.keepalive_count,
            proxy: says.proxy.map(|proxy| ProxyItem {
                kind: match proxy.kind {
                    ProfileProxyKind::Socks5 => ProxyKindItem::Socks5,
                    ProfileProxyKind::Socks4 => ProxyKindItem::Socks4,
                    ProfileProxyKind::Http => ProxyKindItem::Http,
                },
                host: proxy.host,
                port: proxy.port,
                user: proxy.user,
                password: reference(proxy.password),
            }),
            hops: says.hops.into_iter().map(hop).collect(),
        }
    }
}

impl From<ProfileSaysItem> for ProfileSays {
    fn from(says: ProfileSaysItem) -> Self {
        let method = |method: AuthMethodItem| match method {
            AuthMethodItem::Agent => AuthMethod::Agent,
            AuthMethodItem::Key => AuthMethod::Key,
            AuthMethodItem::Password => AuthMethod::Password,
            AuthMethodItem::KeyboardInteractive => AuthMethod::KeyboardInteractive,
        };
        let hop = |hop: ProfileHopItem| ProfileHop {
            host: hop.host,
            port: hop.port,
            user: hop.user,
            auth: hop.auth.into_iter().map(method).collect(),
            identity_file: hop.identity_file,
            password: hop.password.map(PasswordRef::new),
            command: hop.command,
        };
        Self {
            connect_timeout: says.connect_timeout,
            keepalive_interval: says.keepalive_interval,
            keepalive_count: says.keepalive_count,
            proxy: says.proxy.map(|proxy| ProfileProxy {
                kind: match proxy.kind {
                    ProxyKindItem::Socks5 => ProfileProxyKind::Socks5,
                    ProxyKindItem::Socks4 => ProfileProxyKind::Socks4,
                    ProxyKindItem::Http => ProfileProxyKind::Http,
                },
                host: proxy.host,
                port: proxy.port,
                user: proxy.user,
                password: proxy.password.map(PasswordRef::new),
            }),
            hops: says.hops.into_iter().map(hop).collect(),
        }
    }
}

/// What of a profile is only read here: it stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OtherWaysItem {
    /// The program that runs before it opens.
    pub before: Option<String>,
    pub ssm: bool,
    pub kubernetes: bool,
}

impl From<&ProfileFile> for OtherWaysItem {
    fn from(says: &ProfileFile) -> Self {
        let way = says.way_as_written();
        Self {
            before: says.before.as_ref().map(|before| before.program.clone()),
            ssm: way.ssm.is_some(),
            kubernetes: way.kubernetes.is_some(),
        }
    }
}

/// A profile, to be edited.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenProfileItem {
    pub says: ProfileSaysItem,
    pub other: OtherWaysItem,
    /// Which text it was read from: it is saved over that one, and over no other.
    pub revision: String,
}

#[command]
pub async fn open_network_profile(id: String) -> CmdResult<OpenProfileItem> {
    blocking(move || {
        let OpenProfile { says, revision } = folders()?.open_profile(&id)?;
        Ok(OpenProfileItem {
            other: (&says).into(),
            says: ProfileSays::from(&says).into(),
            revision,
        })
    })
    .await
}

/// A password that the person typed. It has no `Debug`.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewPasswordItem {
    /// The place of its hop, from 0; `null` for the proxy's.
    pub hop: Option<u32>,
    pub secret: String,
}

fn typed(all: Vec<NewPasswordItem>) -> BTreeMap<PasswordOf, Secret> {
    let one = |NewPasswordItem { hop, secret }| {
        let of = hop.map_or(PasswordOf::Proxy, |hop| PasswordOf::Hop(hop as usize));
        (of, Secret::new(secret))
    };
    all.into_iter().map(one).collect()
}

/// Makes one in the team's folder `inside`, or with `null` one of the person's, and answers with
/// its id. The passwords that are typed go to the keychain.
#[command]
pub async fn create_network_profile(
    inside: Option<String>,
    name: String,
    says: ProfileSaysItem,
    passwords: Vec<NewPasswordItem>,
) -> CmdResult<String> {
    blocking(move || {
        let (says, typed) = (says.into(), typed(passwords));
        let sources = SecretSources::system();
        Ok(folders()?.create_profile(inside.as_deref(), &name, &says, &typed, &sources)?)
    })
    .await
}

/// Makes the profile `id` say `says`, if its file is still the one of `revision`.
#[command]
pub async fn save_network_profile(
    id: String,
    revision: String,
    says: ProfileSaysItem,
    passwords: Vec<NewPasswordItem>,
) -> CmdResult<()> {
    blocking(move || {
        let (says, typed) = (says.into(), typed(passwords));
        let sources = SecretSources::system();
        Ok(folders()?.save_profile(&id, &revision, &says, &typed, &sources)?)
    })
    .await
}

/// Deletes one that no environment goes through, and the passwords that are only its own.
#[command]
pub async fn delete_network_profile(id: String) -> CmdResult<()> {
    blocking(move || Ok(folders()?.delete_profile(&id, &SecretSources::system())?)).await
}

/// Asks the person for the file of a private key, in the system's own dialog, and says where it is
/// as it goes in a profile. `null` when they closed the dialog. Nothing of it is read.
#[command]
pub async fn choose_key_file(window: WebviewWindow) -> CmdResult<Option<String>> {
    Ok(chosen_file(window).await?.map(|path| from_home(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaion_files::profiles::parse_profile;

    /// What crosses to the page and comes back is what the file said.
    #[test]
    fn a_profile_goes_to_the_page_and_back_whole() {
        let text = "schema_version = 1\nkeepalive_interval = 0\n[before]\nprogram = \"vpn\"\n\
            [proxy]\ntype = \"http\"\nhost = \"p\"\nport = 3128\nuser = \"u\"\n\
            password = { secret = \"keychain\" }\n\
            [[hops]]\nhost = \"a\"\nport = 2222\nuser = \"ana\"\n\
            auth = [\"key\", \"keyboard-interactive\", \"password\", \"agent\"]\n\
            identity_file = \"~/.ssh/id\"\npassword = { secret = \"env:A\" }\n\
            [[hops]]\nhost = \"b\"\nuser = \"ana\"\n";
        let file = parse_profile("p.toml".as_ref(), text).unwrap();
        let says = ProfileSays::from(&file);
        let item = ProfileSaysItem::from(says.clone());
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains("\"keyboardInteractive\""), "{json}");
        let back: ProfileSaysItem = serde_json::from_str(&json).unwrap();
        assert_eq!(ProfileSays::from(back), says);
        let other = OtherWaysItem::from(&file);
        assert_eq!(other.before.as_deref(), Some("vpn"));
        assert!(!other.ssm && !other.kubernetes);
    }
}
