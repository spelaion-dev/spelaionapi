//! What a request says of the token that it goes with, with nothing left to replace.

use std::fmt;
use std::path::PathBuf;

use spelaion_files::Secret;
use url::Host;

use super::problem::TokenProblem;
use crate::collections::{Oauth2, RedirectUrl, own_parameter};
use crate::send::draft::{DraftProblem, OauthAddress};
use crate::send::error::{SendError, SendProblem};
use crate::send::lifecycle::Phase;
use crate::send::outgoing::Outgoing;
use crate::send::tls::TlsSettings;

/// What a token is asked for with. Two that are the same share one; it has the client's secret,
/// and its `Debug` shows nothing.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NeededToken {
    way: Way,
    /// The whole one of the server of tokens.
    address: String,
    giver: Who,
    pub(super) client_id: String,
    pub(super) client_secret: Option<Secret>,
    pub(super) scope: Option<String>,
    /// The team's folder whose request it is: what one team asks for, another does not use.
    team: Option<PathBuf>,
    /// How the server of tokens is verified.
    pub(super) tls: TlsSettings,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Way {
    ClientCredentials,
    AuthorizationCode {
        /// The whole one that the browser opens, without what each time adds to it.
        address: String,
        /// Whose page it is.
        by: Who,
        redirect: RedirectUrl,
    },
}

/// A server that has a part in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Who {
    /// `https://login.test`: as a person is told of it.
    pub to: String,
    pub host: Host<String>,
    pub port: u16,
}

impl Who {
    fn of(asked: &Outgoing) -> Self {
        let (host, port) = asked.sent_to();
        let to = asked.to();
        Self { to, host, port }
    }
}

impl fmt::Debug for NeededToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NeededToken").finish_non_exhaustive()
    }
}

/// `address`, once it is known to be one that can be asked.
fn server(field: OauthAddress, address: String) -> Result<Outgoing, DraftProblem> {
    if address.contains('#') {
        return Err(DraftProblem::OauthAddress { field });
    }
    let asked = Outgoing::new("POST", &address, &[], "")
        .map_err(|_| DraftProblem::OauthAddress { field })?;
    if asked.is_private() {
        Ok(asked)
    } else {
        let to = asked.to();
        Err(DraftProblem::OauthInClear { field, to })
    }
}

impl NeededToken {
    /// `replace` gives a value with its variables replaced, and `in_address` an address, where
    /// each variable stays in its own part.
    pub fn of(
        oauth: &Oauth2,
        team: Option<PathBuf>,
        replace: impl Fn(&str) -> Result<String, DraftProblem>,
        in_address: impl Fn(&str) -> Result<String, DraftProblem>,
    ) -> Result<Self, DraftProblem> {
        let way = match oauth {
            Oauth2::ClientCredentials { .. } => Way::ClientCredentials,
            Oauth2::AuthorizationCode {
                authorization_url,
                redirect_url,
                ..
            } => {
                let page = server(OauthAddress::Authorization, in_address(authorization_url)?)?;
                let address = page.address();
                if let Some(name) = own_parameter(&address) {
                    return Err(DraftProblem::OauthParameter { name });
                }
                let redirect = match redirect_url.as_deref().map(str::trim) {
                    None | Some("") => RedirectUrl::default(),
                    Some(url) => RedirectUrl::read(url).ok_or(DraftProblem::NotRedirect)?,
                };
                Way::AuthorizationCode {
                    address,
                    by: Who::of(&page),
                    redirect,
                }
            }
        };
        let token = server(OauthAddress::Token, in_address(oauth.token_url())?)?;
        let client_id = replace(oauth.client_id())?;
        if client_id.is_empty() {
            return Err(DraftProblem::NoClient);
        }
        let written = |text: Option<&str>| {
            let text = text.map(&replace).transpose()?;
            Ok::<_, DraftProblem>(text.filter(|text| !text.is_empty()))
        };
        Ok(Self {
            way,
            address: token.address(),
            giver: Who::of(&token),
            client_id,
            client_secret: written(oauth.client_secret())?.map(Secret::new),
            scope: written(oauth.scope())?,
            team,
            tls: TlsSettings::default(),
        })
    }

    /// How its server is verified, by whether it is reached by TLS and is the one of `outgoing`.
    pub fn verified<E>(
        &mut self,
        outgoing: &Outgoing,
        tls: impl FnOnce(bool, bool) -> Result<TlsSettings, E>,
    ) -> Result<(), E> {
        let is_secure = self.giver.to.starts_with("https:");
        self.tls = tls(is_secure, self.giver.to == outgoing.to())?;
        Ok(())
    }

    pub(super) fn way(&self) -> &Way {
        &self.way
    }

    /// The whole address that is asked.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// `https://login.test`: who is asked.
    pub fn to(&self) -> String {
        self.giver.to.clone()
    }

    /// Who gives it.
    pub fn giver(&self) -> &Who {
        &self.giver
    }

    /// Whose page the browser opens, for the person to say yes there.
    pub fn page(&self) -> Option<&Who> {
        match &self.way {
            Way::ClientCredentials => None,
            Way::AuthorizationCode { by, .. } => Some(by),
        }
    }

    /// The request is not sent: there is no token to send it with.
    pub(super) fn failed(&self, problem: TokenProblem) -> SendError {
        let to = self.to();
        SendError::new(Phase::Token, SendProblem::Token { to, problem })
    }
}
