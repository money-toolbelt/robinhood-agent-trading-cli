//! Command implementations, one module per group, plus the shared [`Ctx`] that
//! carries resolved settings and mints an authenticated MCP client.

pub mod args;
pub mod ark;
pub mod auth;
pub mod call;
pub mod data;
pub mod extras;
pub mod misc;
pub mod options;
pub mod order;
pub mod reads;
pub mod regime;
pub mod scans;
pub mod score;
pub mod tools;
pub mod watchlists;

use pk_cli_core::{CliError, CommonArgs};

use crate::config::MCP_ENDPOINT;
use crate::credential::now_unix;
use crate::mcp::McpClient;
use crate::profiles::{Profile, Stores};
use crate::token_refresh::{current_tokens, ProfileTokens};
use crate::{discovery, oauth};

/// Everything a networked command needs: the global flags, the profile
/// `--profile` named, and where its secrets are.
///
/// Deliberately carries **no** account: the profile picks the sign-in, never
/// the account. Account-scoped commands take a required `--account` straight
/// from their own clap args (see `config.rs`).
pub struct Ctx<'a> {
    pub common: &'a CommonArgs,
    pub profile: &'a Profile,
    pub stores: &'a Stores,
}

impl<'a> Ctx<'a> {
    /// Build an authenticated MCP client, refreshing the access token first if
    /// it is at or past expiry.
    ///
    /// A refresh needs the token endpoint (discovered) and the profile's
    /// registered client id (config). If either the token or the client id is
    /// missing, the error names `rhap --profile <NAME> auth login`.
    pub fn client(&self) -> Result<McpClient, CliError> {
        mint_client(self.profile, self.stores, self.common.verbose)
    }
}

/// An authenticated MCP client for `profile`, shared by the commands and
/// `rhap mcp`'s tools.
pub fn mint_client(
    profile: &Profile,
    stores: &Stores,
    verbose: bool,
) -> Result<McpClient, CliError> {
    let login = profile.command("auth login");
    let mut store = ProfileTokens {
        stores,
        slot: &profile.slot,
    };
    let lock = profile.lock()?;
    let tokens = current_tokens(&mut store, &login, &lock, now_unix, |stale| {
        let client_id = profile.settings.client_id.as_deref().ok_or_else(|| {
            CliError::Auth(format!(
                "the access token is expired and no OAuth client id is stored to refresh it — \
                 run `{login}`"
            ))
        })?;
        let endpoints = discovery::discover(&oauth::discovery_client()?)?;
        let http = oauth::credential_client()?;
        let fresh = oauth::refresh_tokens(
            &http,
            &endpoints.token_endpoint,
            client_id,
            &stale.refresh_token,
            discovery::resource_indicator(),
            now_unix(),
        )?;
        if verbose {
            eprintln!("access token refreshed");
        }
        Ok(fresh)
    })?;

    McpClient::new(MCP_ENDPOINT, &tokens.access_token, verbose)
}
