//! Constants and the non-secret on-disk settings.
//!
//! # What lives where
//!
//! Only non-secret values land on disk (`config.json`): the OAuth **client id**
//! issued by dynamic client registration. A registered client id is a *public*
//! identifier of the app, not a credential — this is a public OAuth client (the
//! authorization server advertises `token_endpoint_auth_methods_supported:
//! ["none"]`), so there is no client secret to protect. The only secret is the
//! OAuth token bundle, which lives in the OS keychain under `piekstra.rhap` (see
//! [`crate::credential`]).
//!
//! # Profiles: one Robinhood sign-in each, named on every command
//!
//! Every command that uses the session takes the global `--profile <NAME>`
//! (cli-common DESIGN.md §2.5). There is no default profile, no environment
//! variable and no config value that picks one, and a lone profile is never
//! picked: without the flag a command exits 2 naming the profiles there are.
//! A profile is one OAuth sign-in (one Robinhood login): its token bundle
//! and the OAuth client id it was issued to.
//!
//! The sign-in kept before profiles existed stays where it always was, the
//! keychain item `piekstra.rhap` / `tokens`, with its client id at the top
//! level of this file; `rhap profiles adopt <NAME>` names it. A profile added
//! since keeps its token bundle in rhap's vault as `<profile>/tokens` and its
//! client id under `profiles.<profile>`.
//!
//! # The account is never global, defaulted, or ambient — by rule
//!
//! A profile picks the sign-in. **It does not pick the account.** One sign-in
//! reads every account linked to it, and any operation that acts against a
//! specific account requires the account to be named explicitly on that
//! invocation (`--account <ID>`, `required`) — there is **no** config key for
//! it, **no** env-var default, and **no** fallback of any kind.
//!
//! This is a deliberate safety rule, not an omission. An ambient/default account
//! is a wrong-account hazard under concurrent CLI use: two commands running at
//! once (or a stale exported env var, or a forgotten config default) could
//! silently act on the wrong account — read the wrong positions, or worse, place
//! or cancel an order there. Requiring the account per-operation makes every
//! account-scoped call self-describing and impossible to misdirect by ambient
//! state. It is also why the account number is never hardcoded here: it is
//! identifying, and it belongs on the command line, not in the source tree.

use pk_cli_config::profile::{ProfileName, Profiles};
use pk_cli_core::CliError;
use serde::{Deserialize, Serialize};

/// Binary name: keychain service (`piekstra.rhap`), config dir, env prefix.
pub const BIN: &str = "rhap";
/// Repo, for `info`.
pub const REPO: &str = "money-toolbelt/robinhood-agent-trading-cli";

/// The Robinhood Agentic Trading MCP endpoint (JSON-RPC 2.0 over Streamable
/// HTTP). This is the OAuth *protected resource* and the value passed as the
/// RFC 8707 `resource` indicator on the authorization and token requests.
pub const MCP_ENDPOINT: &str = "https://agent.robinhood.com/mcp/trading";

/// RFC 9728 protected-resource metadata URL (public, unauthenticated). The
/// origin's well-known path — discovery starts here and follows
/// `authorization_servers` to the RFC 8414 authorization-server metadata.
pub const PROTECTED_RESOURCE_METADATA: &str =
    "https://agent.robinhood.com/.well-known/oauth-protected-resource";

/// The scope the resource advertises (`scopes_supported: ["internal"]`).
pub const SCOPE: &str = "internal";

/// A human-readable client name sent at dynamic registration (RFC 7591).
pub const CLIENT_NAME: &str = "rhap (Robinhood Agentic Passthrough)";

/// Keychain account of the OAuth token bundle (access + refresh + expiry)
/// kept before profiles, in the service `piekstra.rhap`; also the name of a
/// profile's vault entry, `<profile>/tokens`.
pub const KEYCHAIN_TOKENS: &str = "tokens";

/// Config keys accepted by `config set`/`unset`.
///
/// Deliberately does **not** include `account`: the account is a required
/// per-operation flag, never a stored default (see the module docs).
pub const KNOWN_KEYS: &[&str] = &["client_id"];

/// On-disk, non-secret settings.
///
/// There is intentionally no `account` field — the account is never a stored
/// default (see the module docs).
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The public OAuth client id of the sign-in kept before profiles: the
    /// adopted profile's, until a login or `config set` for it moves it under
    /// the profile. Not a secret — see the module docs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// The profiles, one Robinhood sign-in each; every session command names
    /// one with `--profile`.
    #[serde(default, skip_serializing_if = "Profiles::is_empty")]
    pub profiles: Profiles,
}

/// What rhap keeps per profile in the config: the public OAuth client id
/// from dynamic client registration, reused by `auth login` and refresh.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

impl Config {
    /// `name`'s effective settings. The profile that adopted the sign-in
    /// from before profiles falls back to the top-level `client_id`.
    pub fn settings(&self, name: &ProfileName) -> Result<Settings, CliError> {
        let mut s: Settings = self.profiles.settings(name)?;
        if s.client_id.is_none() && self.profiles.legacy_credential(name).is_some() {
            s.client_id = self.client_id.clone();
        }
        Ok(s)
    }

    /// Store `name`'s settings under the profile. For the adopted profile the
    /// top-level `client_id` is dropped with it, so it cannot come back as a
    /// fallback after an unset.
    pub fn set_settings(&mut self, name: &ProfileName, s: &Settings) -> Result<(), CliError> {
        self.profiles.set_settings(name, s)?;
        if self.profiles.legacy_credential(name).is_some() {
            self.client_id = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_endpoint_is_the_resource_indicator() {
        // The MCP endpoint and the OAuth resource indicator are the same URL —
        // the discovery document says so (resource == the mcp/trading URL).
        assert_eq!(MCP_ENDPOINT, "https://agent.robinhood.com/mcp/trading");
        assert!(PROTECTED_RESOURCE_METADATA.ends_with("/.well-known/oauth-protected-resource"));
    }

    fn name(n: &str) -> ProfileName {
        ProfileName::parse(n).unwrap()
    }

    /// The adopted profile reads the top-level client id until its own is
    /// stored; any other profile never sees it.
    #[test]
    fn only_the_adopted_profile_falls_back_to_the_top_level_client_id() {
        let mut cfg = Config {
            client_id: Some("client-old".into()),
            ..Config::default()
        };
        cfg.profiles
            .adopt_legacy(name("work"), KEYCHAIN_TOKENS)
            .unwrap();
        cfg.profiles.add(name("home"));
        assert_eq!(
            cfg.settings(&name("work")).unwrap().client_id.as_deref(),
            Some("client-old")
        );
        assert_eq!(cfg.settings(&name("home")).unwrap().client_id, None);

        let new = Settings {
            client_id: Some("client-new".into()),
        };
        cfg.set_settings(&name("work"), &new).unwrap();
        assert_eq!(cfg.client_id, None, "moved under the profile");
        assert_eq!(cfg.settings(&name("work")).unwrap(), new);
        assert_eq!(
            cfg.profiles.legacy_credential(&name("work")),
            Some(KEYCHAIN_TOKENS),
            "the adopted item is still the profile's"
        );

        // An unset leaves nothing to fall back to.
        cfg.set_settings(&name("work"), &Settings::default())
            .unwrap();
        assert_eq!(cfg.settings(&name("work")).unwrap().client_id, None);
    }

    #[test]
    fn a_config_from_before_profiles_still_loads() {
        let cfg: Config = serde_json::from_str(r#"{"client_id":"client-old"}"#).unwrap();
        assert!(cfg.profiles.is_empty());
        assert_eq!(cfg.client_id.as_deref(), Some("client-old"));
    }

    #[test]
    fn account_is_not_a_config_key() {
        // The account must never be storable — an ambient default is the
        // wrong-account hazard this rule exists to prevent.
        assert!(!KNOWN_KEYS.contains(&"account"));
    }
}
