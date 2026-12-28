# ADR-0004: In-app updates from signed GitHub releases

- **Status:** Accepted (Jakub asked for updates on 2026-12-28)
- **Date:** 2026-12-28
- **Deciders:** Jakub

## Context
Jakub wants the first public release to ship installers and the installed app
to be able to install newer versions. He also wants releases secured as in his
Buzzdome repository, so a compromised dependency cannot attack him. Until now
the only network calls allowed were ARES and the Fio API, and
`docs/releasing.md` explained why there was no updater.

An updater can replace the program that holds the invoices. Whoever controls it
controls the app, so the signing key matters more than the download server.

Constraints: Linux, Windows and macOS; MSRV 1.92; licences in `deny.toml`;
`unsafe_code = "forbid"`; the window may call only the app's own commands;
`Actor::Mcp` must not reach the updater.

## Options considered
1. **Official Tauri updater plugin (2.14.1), called from Rust only** - checks a
   minisign signature before installing and can require that the signature names
   the version; knows each platform's installer. Adds about 20 crates.
2. **Notice with a download link only** - almost no code and no key, but Jakub
   installs by hand and nothing checks the download's signature.
3. **Our own updater** - full control, but security-critical code for three
   platforms that one person would have to maintain.
4. **Operating system stores or package repositories** - need paid accounts or
   a server.

## Decision
We choose **option 1**, and option 2 on Linux.

- The app asks `releases/latest/download/latest.json` of this repository once
  per start (can be turned off) and on a button. It never installs by itself.
- `requireSignedVersion` is on, so an old release cannot be offered as new. The
  app also accepts download addresses of this repository only.
- Before installing it backs up if a backup folder is set, and it waits until
  no database work runs. The window is covered from the press to the end,
  because the restart would drop what was typed meanwhile.
- The plugin is used from Rust. The window gets five commands of our own, no
  plugin permission, and the CSP stays as it is.
- The public key is in `tauri.release.conf.json` only. While it is empty, the
  workflow refuses to release.
- The private key is in the GitHub environment `release`, behind Jakub's
  approval. Only the job `sign` can read it; that job compiles nothing, runs no
  action and has no write token (it runs one dependency, the Tauri CLI that
  signs). Build jobs have no secret.
- A release stays a draft until Jakub publishes it.
- Linux gets a link: when the system's password prompt is cancelled, the plugin
  asks for the sudo password itself, and `dpkg -i` does not install new
  dependencies.

## Consequences
- Positive: fixes reach installed apps with one click; the workflow's own
  token, or another one that may neither approve deployments nor administer
  the repository, cannot by itself produce an update that the macOS and
  Windows apps accept.
- Negative / risks: a third network call, to GitHub, which sees the IP address.
  A stolen token **with** those rights (Jakub's own `gh` login, a session
  acting as him) can approve the signing or change the environment's
  rules, so it can produce such an update. Signing on Jakub's own computer, or
  a second GitHub account as the only administrator and reviewer, would be
  ways to prevent that; neither is set up. On Linux the app does not check the `.deb`,
  the user has to (`docs/releasing.md`). A write token can hold updates back
  by marking an older release as the latest.
  A lost key means a manual reinstall. The signature proves where a file came
  from, not that its dependencies are harmless. The first real update can be
  tried only with the release after 0.2.0.
- Follow-ups: try 0.2.0 to 0.2.1 on macOS and Windows; reconsider installing on
  Linux; artifact attestations stay out, because they need an action and an
  OIDC token and add little to a signature that Jakub approves.

## Sources
- Plugin source, 2.14.1 (`config.rs`, `updater.rs`, `lib.rs`, `CHANGELOG.md`):
  https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/updater
- Tauri CLI and bundler 2.12.4 (`bundle.rs`, `installer.nsi`, `utils.nsh`):
  https://github.com/tauri-apps/tauri/tree/tauri-cli-v2.12.4/crates
- Buzzdome's release workflow and its documentation:
  https://github.com/jakubkodajek/Buzzdome/blob/main/docs/releasing.md
- GitHub environments and required reviewers:
  https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments
- A missing environment is created without protection rules:
  https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments
- GitHub's API for the environment's rules and for approving a waiting run:
  https://docs.github.com/en/rest/deployments/environments,
  https://docs.github.com/en/rest/actions/workflow-runs#review-pending-deployments-for-a-workflow-run
