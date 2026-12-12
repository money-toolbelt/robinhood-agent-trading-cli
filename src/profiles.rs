//! Profiles: one Robinhood sign-in each (cli-common DESIGN.md §2.5).
//!
//! A command that uses the session names its profile with `--profile <NAME>`;
//! [`Profile::require`] checks it against the config before anything reads
//! the keychain. A profile's token bundle lives where
//! `pk_cli_auth::profile::Slot` says:
//!
//! - the profile that adopted the sign-in kept before profiles (`rhap profiles
//!   adopt <NAME>`) keeps reading the keychain item it always used, service
//!   `piekstra.rhap`, account `tokens`, so its Always Allow grant carries over;
//! - a profile added since keeps it in rhap's vault (`~/.config/rhap/vault/`)
//!   as `<profile>/tokens`, under the vault's one keychain key, so a second
//!   sign-in adds no keychain item.
//!
//! [`Host`] is the `profiles` command's view of that: `rename` moves vault
//! entries and leaves an adopted item where it is; `remove` deletes either.

use std::path::PathBuf;

use pk_cli_auth::profile::Slot;
use pk_cli_auth::refresh_lock::RefreshLock;
use pk_cli_auth::vault::{keychain_for, KeyStore, ProfileMove, Vault};
use pk_cli_config::profile::command::ProfileHost;
use pk_cli_config::profile::{ProfileArg, ProfileName, Profiles};
use pk_cli_config::ConfigStore;
use pk_cli_core::CliError;
use pk_cli_secrets::QuietRead;

use crate::config::{Config, Settings, BIN, KEYCHAIN_TOKENS};

/// Where rhap's secrets are: the keychain service `piekstra.rhap` (the
/// adopted sign-in, the `mcp --http` token, the vault's key) and the vault.
pub struct Stores {
    pub keychain: Box<dyn KeyStore>,
    pub vault: Vault,
}

impl Stores {
    /// rhap's own. Opening them reads nothing.
    pub fn for_binary() -> Result<Self, CliError> {
        Ok(Self {
            keychain: Box::new(keychain_for(BIN)),
            vault: Vault::for_binary(BIN)?,
        })
    }
}

/// The profile a command acts as: its name, where its token bundle is, and
/// its settings.
#[derive(Debug, Clone)]
pub struct Profile {
    pub name: ProfileName,
    pub slot: Slot,
    pub settings: Settings,
}

impl Profile {
    /// The profile `--profile` names. Exit 2 listing the configured profiles
    /// when it is missing or unknown; reads the config only, never the
    /// keychain.
    pub fn require(arg: &ProfileArg, cfg: &Config) -> Result<Self, CliError> {
        let name = arg.require(&cfg.profiles, BIN)?;
        Self::of(cfg, name)
    }

    /// `name`, which the caller has checked is configured.
    pub fn of(cfg: &Config, name: ProfileName) -> Result<Self, CliError> {
        Ok(Self {
            slot: Slot::of(&cfg.profiles, &name, KEYCHAIN_TOKENS),
            settings: cfg.settings(&name)?,
            name,
        })
    }

    /// Whether this is the sign-in kept from before profiles.
    pub fn adopted(&self) -> bool {
        matches!(self.slot, Slot::Keychain(_))
    }

    /// The lock this profile's renewals and sign-ins take. The adopted profile
    /// keeps `~/.config/rhap/token-refresh.lock`, the file every rhap before
    /// profiles took; another profile has `token-refresh.<profile>.lock` beside
    /// it, so two sign-ins never wait on each other.
    pub fn lock(&self) -> Result<RefreshLock, CliError> {
        let shared = RefreshLock::for_binary(BIN)?;
        if self.adopted() {
            return Ok(shared);
        }
        Ok(RefreshLock::at(lock_path(shared.path(), &self.name)))
    }

    /// `rhap --profile <name> <rest>`, for messages that name a command.
    pub fn command(&self, rest: &str) -> String {
        format!("{BIN} --profile {} {rest}", self.name)
    }
}

fn lock_path(shared: &std::path::Path, name: &ProfileName) -> PathBuf {
    shared.with_file_name(format!("token-refresh.{name}.lock"))
}

/// The `profiles` command's view of rhap.
pub struct Host<'a> {
    pub config: &'a ConfigStore,
    /// The keychain service `piekstra.rhap`, where the sign-in from before
    /// profiles is kept.
    pub keychain: &'a dyn KeyStore,
    pub vault: &'a Vault,
    pub quiet: bool,
}

impl Host<'_> {
    /// Files the vault could not decrypt are left as they are; say so.
    fn note(&self, moved: &ProfileMove) {
        if moved.unreadable > 0 && !self.quiet {
            eprintln!(
                "{} file(s) in rhap's vault do not decrypt and were left as they are; \
                 they belong to no profile rhap can name",
                moved.unreadable
            );
        }
    }
}

impl ProfileHost for Host<'_> {
    fn bin(&self) -> &str {
        BIN
    }

    fn load(&self) -> Result<Profiles, CliError> {
        Ok(self.config.load::<Config>()?.profiles)
    }

    fn save(&self, profiles: &Profiles) -> Result<(), CliError> {
        let mut cfg: Config = self.config.load()?;
        cfg.profiles = profiles.clone();
        self.config.save(&cfg)
    }

    fn rename_data(&self, from: &ProfileName, to: &ProfileName) -> Result<(), CliError> {
        let cfg: Config = self.config.load()?;
        if cfg.profiles.legacy_credential(from).is_some() {
            // The adopted item stays where it is: the profile points at it,
            // and renaming a keychain item would ask for a new Always Allow.
            return Ok(());
        }
        let moved = self.vault.rename_profile(from.as_str(), to.as_str())?;
        self.note(&moved);
        Ok(())
    }

    fn remove_data(&self, name: &ProfileName, legacy: Option<&str>) -> Result<(), CliError> {
        match legacy {
            Some(account) => {
                self.keychain.delete(account)?;
                // The top-level client id was that sign-in's; no profile reads
                // it once the sign-in is gone.
                let mut cfg: Config = self.config.load()?;
                if cfg.client_id.take().is_some() {
                    self.config.save(&cfg)?;
                }
            }
            None => {
                let moved = self.vault.remove_profile(name.as_str())?;
                self.note(&moved);
            }
        }
        Ok(())
    }

    fn legacy_credential(&self) -> Result<Option<String>, CliError> {
        // Before profiles the token bundle was the keychain item
        // `piekstra.rhap` / `tokens`. Look without raising a dialog: an item
        // macOS would ask about is there all the same. Only a store that
        // cannot answer quietly is read, and the owner runs `adopt` at the
        // keyboard.
        let present = match self.keychain.get_quiet(KEYCHAIN_TOKENS)? {
            QuietRead::Found(_) | QuietRead::NeedsPerson => true,
            QuietRead::Absent | QuietRead::AbsentLocked => false,
            // `Unsupported`, and any answer added later: read, which may ask.
            _ => self.keychain.get(KEYCHAIN_TOKENS)?.is_some(),
        };
        Ok(present.then(|| KEYCHAIN_TOKENS.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pk_cli_auth::vault::MemoryKeys;
    use pk_cli_config::profile::command::{run, ProfilesCommand};
    use pk_cli_core::CommonArgs;
    use pk_cli_secrets::Secret;

    fn name(n: &str) -> ProfileName {
        ProfileName::parse(n).unwrap()
    }

    struct World {
        _dir: tempfile::TempDir,
        config: ConfigStore,
        keychain: MemoryKeys,
        vault: Vault,
    }

    impl World {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let config = ConfigStore::new(BIN).with_override(Some(dir.path().join("config.json")));
            let vault = Vault::new(MemoryKeys::new(), dir.path().join("vault"));
            Self {
                config,
                keychain: MemoryKeys::new(),
                vault,
                _dir: dir,
            }
        }

        fn host(&self) -> Host<'_> {
            Host {
                config: &self.config,
                keychain: &self.keychain,
                vault: &self.vault,
                quiet: true,
            }
        }

        fn run(&self, cmd: ProfilesCommand) -> Result<(), CliError> {
            let common = CommonArgs {
                json: true,
                ..CommonArgs::default()
            };
            run(&cmd, &self.host(), &common)
        }

        fn cfg(&self) -> Config {
            self.config.load().unwrap()
        }

        /// The sign-in from before profiles: the keychain item and the
        /// top-level client id.
        fn with_legacy_sign_in(self) -> Self {
            self.keychain
                .set(KEYCHAIN_TOKENS, &Secret::new("legacy-bundle"))
                .unwrap();
            self.config
                .save(&Config {
                    client_id: Some("client-legacy".into()),
                    ..Config::default()
                })
                .unwrap();
            self
        }
    }

    #[test]
    fn adopt_names_the_keychain_item_without_moving_it() {
        let w = World::new().with_legacy_sign_in();
        w.run(ProfilesCommand::Adopt {
            name: "work".into(),
        })
        .unwrap();
        let cfg = w.cfg();
        assert_eq!(
            cfg.profiles.legacy_credential(&name("work")),
            Some(KEYCHAIN_TOKENS)
        );
        let p = Profile::of(&cfg, name("work")).unwrap();
        assert_eq!(p.slot, Slot::Keychain(KEYCHAIN_TOKENS.into()));
        assert_eq!(p.settings.client_id.as_deref(), Some("client-legacy"));
        assert!(p.adopted());
        assert_eq!(
            w.keychain.get(KEYCHAIN_TOKENS).unwrap().unwrap().expose(),
            "legacy-bundle"
        );
        // Adopting again under the same name changes nothing; under another
        // it is refused, since one sign-in has one profile.
        w.run(ProfilesCommand::Adopt {
            name: "work".into(),
        })
        .unwrap();
        assert!(w
            .run(ProfilesCommand::Adopt {
                name: "home".into()
            })
            .is_err());
    }

    #[test]
    fn adopt_reads_quietly_and_finds_nothing_to_adopt_on_a_fresh_machine() {
        let w = World::new();
        let err = w
            .run(ProfilesCommand::Adopt {
                name: "work".into(),
            })
            .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("no sign-in"), "{err}");
        assert!(w.cfg().profiles.is_empty());
    }

    #[test]
    fn a_new_profile_keeps_its_tokens_in_the_vault() {
        let w = World::new().with_legacy_sign_in();
        w.run(ProfilesCommand::Add {
            name: "home".into(),
        })
        .unwrap();
        let cfg = w.cfg();
        let p = Profile::of(&cfg, name("home")).unwrap();
        assert_eq!(p.slot, Slot::Vault("home/tokens".into()));
        assert_eq!(
            p.settings.client_id, None,
            "the legacy client id is not its"
        );
        assert!(!p.adopted());
        let lock = p.lock().unwrap();
        assert!(lock.path().ends_with("token-refresh.home.lock"));
    }

    #[test]
    fn list_add_rename_and_remove_move_the_vault_entries() {
        let w = World::new();
        w.run(ProfilesCommand::Add {
            name: "home".into(),
        })
        .unwrap();
        w.vault
            .put("home/tokens", &Secret::new("home-bundle"))
            .unwrap();
        w.run(ProfilesCommand::List).unwrap();

        w.run(ProfilesCommand::Rename {
            from: "home".into(),
            to: "family".into(),
        })
        .unwrap();
        assert_eq!(
            w.cfg()
                .profiles
                .names()
                .map(|n| n.to_string())
                .collect::<Vec<_>>(),
            ["family"]
        );
        assert!(w.vault.get("home/tokens").unwrap().is_none());
        assert_eq!(
            w.vault.get("family/tokens").unwrap().unwrap().expose(),
            "home-bundle"
        );

        w.run(ProfilesCommand::Remove {
            name: "family".into(),
            force: true,
        })
        .unwrap();
        assert!(w.cfg().profiles.is_empty());
        assert!(w.vault.get("family/tokens").unwrap().is_none());
    }

    #[test]
    fn an_adopted_profile_keeps_its_item_on_rename_and_loses_it_on_remove() {
        let w = World::new().with_legacy_sign_in();
        w.run(ProfilesCommand::Adopt {
            name: "work".into(),
        })
        .unwrap();
        w.run(ProfilesCommand::Rename {
            from: "work".into(),
            to: "job".into(),
        })
        .unwrap();
        let cfg = w.cfg();
        assert_eq!(
            cfg.profiles.legacy_credential(&name("job")),
            Some(KEYCHAIN_TOKENS)
        );
        assert!(w.keychain.get(KEYCHAIN_TOKENS).unwrap().is_some());
        assert_eq!(
            cfg.settings(&name("job")).unwrap().client_id.as_deref(),
            Some("client-legacy")
        );

        w.run(ProfilesCommand::Remove {
            name: "job".into(),
            force: true,
        })
        .unwrap();
        assert!(w.keychain.get(KEYCHAIN_TOKENS).unwrap().is_none());
        let cfg = w.cfg();
        assert!(cfg.profiles.is_empty());
        assert_eq!(cfg.client_id, None, "the legacy client id goes with it");
    }

    #[test]
    fn remove_without_force_cannot_ask_and_changes_nothing() {
        let w = World::new();
        w.run(ProfilesCommand::Add {
            name: "home".into(),
        })
        .unwrap();
        let err = w
            .run(ProfilesCommand::Remove {
                name: "home".into(),
                force: false,
            })
            .unwrap_err();
        assert_eq!(err.exit_code(), 6);
        assert!(w.cfg().profiles.contains(&name("home")));
    }

    #[test]
    fn require_names_the_profiles_and_reads_no_keychain() {
        let w = World::new();
        w.run(ProfilesCommand::Add {
            name: "home".into(),
        })
        .unwrap();
        let cfg = w.cfg();
        let err = Profile::require(&ProfileArg::default(), &cfg).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("home"), "{err}");
        let unknown = ProfileArg {
            profile: Some("work".into()),
        };
        assert_eq!(Profile::require(&unknown, &cfg).unwrap_err().exit_code(), 2);
        assert_eq!(w.keychain.reads(), 0);
    }
}
