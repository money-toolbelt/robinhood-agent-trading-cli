# Changelog

All notable changes to `rhap` are documented here. Newest first. The project follows
[SemVer](https://semver.org/); until 1.0, minors carry the breaking-change signal.

## 0.5.0 — unreleased

**Breaking: callers must pass `--profile <NAME>`.** Every command that uses a
Robinhood sign-in now needs the global `--profile <NAME>`: `auth login|status|
logout|set-credential`, every command that calls Robinhood's MCP server (`tools
list`, `accounts`, `positions`, `orders`, `quotes`, `order`, `option`,
`portfolio`, `pnl`, `margin`, `equity`, `index`, `market`, `news`, `sec`,
`search`, `watchlists`, `scans`, `alerts`, `crypto`, `ark score`, `call`, with
or without `--dry-run`), `config set|unset`, and every `rhap mcp` tool call
(`rhap mcp --profile <NAME>`). There is no default profile, no environment
variable, no config value that picks one, and a lone profile is never picked.
Without the flag a command exits 2 before any keychain read or request, listing
the profiles and how to pass one. `--help`, `--version`, `info`, `completions`,
`profiles …`, `metrics list`, `tools show`, `config path|show` and `mcp`'s tool
listing need none. `--account` is unchanged: still required per operation.

- **Adopt the existing sign-in** after installing, once: `rhap profiles adopt
  <NAME>`. It finds the keychain item `piekstra.rhap` / `tokens` with a quiet
  read (no dialog), names it, and leaves it where it is, so its Always Allow
  grant carries over. Then `rhap --profile <NAME> auth status` to check.
- `rhap profiles list|add|rename|remove|adopt` (cli-common's `ProfilesCommand`).
  A profile added since keeps its tokens in rhap's vault as `<profile>/tokens`
  (one keychain key for every profile) and its OAuth client id under
  `profiles.<profile>` in `config.json`. The adopted profile reads the top-level
  `client_id` until a login or `config set` moves it under the profile.
- Token renewal locks per profile: the adopted profile keeps
  `token-refresh.lock`; another profile has `token-refresh.<profile>.lock`.
- `auth logout --forget` removes that profile's client id and the `mcp --http`
  connector token. It no longer clears the whole config.
- `rhap mcp` acts for one profile. Started without `--profile`, or for one that
  is not configured, it still lists its tools, and each call is a usage error
  naming the profiles and `rhap mcp --profile <NAME>`. The Claude Desktop
  extension asks for the profile and runs `mcp --profile ${user_config.profile}`.
- Messages that name a command now name the profile, e.g. `rhap --profile work
  auth login`.
- cli-common v0.49.0, up from v0.28.0. Its `pk-cli-*` crates are AGPL-3.0-only
  from v0.39.0; `deny.toml` allows that license for those crates by name.
  serde_json 1.0.157 (RUSTSEC-2026-0649, -0650, -0659), serde 1.0.230 and
  pin-project-lite 0.2.19 (yanked) and rustix 1.1.6 (RUSTSEC-2026-0486) in the
  lockfile, so `cargo deny check` and `cargo audit` pass.

## 0.4.0 — 2026-11-03

- `rhap mcp`: five read-only tools for Claude: `rhap_accounts`, `rhap_portfolio`,
  `rhap_positions`, `rhap_orders` and `rhap_quotes`. **No tool can place, change or cancel an
  order, exercise an option, move money or change a watchlist**, and tests hold every definition
  and every request to that. They run over stdio for Claude Code and Claude Desktop, and with
  `--http` on 127.0.0.1 behind a bearer token for Claude on the web and mobile through your own
  Cloudflare Worker and tunnel.
- `auth logout --forget` also removes the connector token of `mcp --http`.
- A request carrying a credential follows a redirect only on the same host, over https. A refresh
  token used to follow a 307 to any host.
- Releases attach `rhap-<version>.mcpb`, a Claude Desktop extension, and a Windows x86_64 tarball,
  and publish only once every asset is there.
- cli-common v0.28.0, up from v0.20.0.
