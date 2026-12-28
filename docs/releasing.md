# Releasing

A release is a set of installers for the desktop app in a GitHub release of
this repository: a `.dmg` for macOS (one universal build for Apple
silicon and Intel), an NSIS `-setup.exe` for Windows and a `.deb` for
Linux, with a `SHA256SUMS` file. `.github/workflows/release.yml` builds them
when a version tag is pushed. The workflow follows the release workflow of
Jakub's Buzzdome repository, without its update signing key (Splatno has no
auto-updater, see below).

## Publish a new version

1. Raise the version in the three places that declare it, to the same
   value: `version` in `apps/splatno-desktop/src-tauri/tauri.conf.json`,
   `version` in `apps/splatno-desktop/package.json` and `version` under
   `[workspace.package]` in `Cargo.toml`. A plain `cargo build` and
   `npm install` (in `apps/splatno-desktop`) carry it into `Cargo.lock` and
   `package-lock.json`. Merge to `main` and wait until every CI job has
   passed on that commit.
2. Tag that commit with the version, with what changed as the tag message
   (it becomes the release notes):

   ```sh
   git fetch origin main
   git tag -a v0.2.0 -m "Co je nového" -m "- Štítky faktur" origin/main
   git push origin v0.2.0
   ```

   Make the tag with git, not on GitHub's Releases page: the workflow makes
   the release itself.
3. The workflow refuses a tag that does not name the version the commit
   declares, a commit that is not on `main` or whose CI run for the push to
   `main` has not passed, and a version that is not higher than every
   published release. It then builds the three installers and adds them,
   with `SHA256SUMS`, to a **draft** release. These checks catch mistakes,
   not an attacker: a tag runs the `release.yml` of the commit it points
   at, so whoever can push a tag can also push a workflow without them.
4. Look at the draft (Releases > the draft), and publish it by hand. A run
   that failed can be run again from the Actions tab ("Re-run all jobs");
   it starts from a fresh draft.

To check a download: `shasum -a 256 -c SHA256SUMS --ignore-missing` on
macOS, `sha256sum -c SHA256SUMS --ignore-missing` on Linux. On Windows, in
PowerShell in the download folder, compare the printed hash with the file's
line in `SHA256SUMS` (upper and lower case do not matter):

```powershell
Get-FileHash -Algorithm SHA256 *-setup.exe
```

The `.dmg` needs macOS 13 or later (`minimumSystemVersion` in
`tauri.conf.json`; Tauri's default is 10.13): the frontend is built for Safari
16 (`vite.config.ts`), and macOS 13 is the first version that came with it.
macOS 11 and 12 got Safari 16 only as an update (Apple, [Safari 16
release notes](https://developer.apple.com/documentation/safari-release-notes/safari-16-release-notes)
and [16.1](https://developer.apple.com/documentation/safari-release-notes/safari-16_1-release-notes)).

## How the workflow keeps a compromised dependency out of reach

The threat is a dependency (a Rust crate, an npm package or a GitHub
Action) that turns malicious, as in the npm attacks of 2025. Two things can
go wrong: its code changes what gets built, or it steals a credential and
uses it elsewhere.

What runs the dependencies' code, and what it can reach:

- Only the job `build` compiles anything, and so only it runs code from
  dependencies (Cargo build scripts and proc macros, Vite and its plugins,
  the Tauri CLI). Its token can only read the repository (`contents:
  read`), it has no secret, and the checkout does not leave the token in
  `.git/config` (`persist-credentials: false`).
- The jobs that can write (`prepare` creates the draft, `publish` uploads
  the files) check out nothing, build nothing and use no action: only the
  runner's own `git`, `gh`, `jq` and `sha256sum`.
- The release build uses no cache. A cache can hold files that another run
  put there, and nothing checks them.
- Every action is pinned to a full commit SHA. The release workflow uses
  only GitHub's own `checkout`, `setup-node` and `upload-artifact`.
- Rust comes from the runner's `rustup` at a pinned version
  (`RUST_VERSION`), not from a third-party action.

What keeps a bad version from getting in at all:

- `Cargo.lock` and `package-lock.json` decide every version: `cargo
  --locked` and `npm ci` refuse to change them, and npm checks every
  package against its integrity hash in the lock file.
- npm runs no install scripts (`ignore-scripts=true` in
  `apps/splatno-desktop/.npmrc`, and `--ignore-scripts` in the workflows).
  The only locked package with one, `fsevents`, ships its binary prebuilt.
- New versions wait 7 days: Dependabot proposes a version only a week after
  it is published (`cooldown` in `.github/dependabot.yml`), and a local
  `npm install` resolves only versions at least 7 days old
  (`min-release-age` in `.npmrc`, npm 11.10 or later). Most hijacked
  releases are found and pulled within that time. Security updates are not
  held back.
- `cargo deny` (CI job `deny`) refuses crates with known advisories, from
  registries other than crates.io, or from git.
- The NSIS bundler that Tauri downloads for the Windows installer is
  checked against SHA-1 hashes built into the Tauri CLI. The Linux build
  makes a `.deb` only: an AppImage would make Tauri download `linuxdeploy`
  tools that it does not check.

What this does **not** do:

- A build leg that runs malicious code with the runner's privileges could,
  in principle, take the run's internal Actions token from the runner
  process and replace another leg's artifact. It still cannot write to the
  repository or the release. The job `publish` accepts exactly the three
  expected file names and nothing else.
- Code that a dependency's own author shipped in a version that is in the
  lock file is in the app. The defence there is the lock file, the 7-day
  wait, `cargo deny`, and reading the lock-file diff of a dependency pull
  request before merging it.

## Why there is no approval step or update signing

Buzzdome's installed apps update themselves, so its releases are signed
with a key that a GitHub environment guards behind a required reviewer.
Splatno has neither:

- It has no auto-updater, so there is no key whose theft would let anyone
  push an update to an installed app. An updater would also be another
  network call, and the project allows only ARES and the Fio API.
- The workflow was written while the repository was private, where GitHub
  Free and Pro give environments no required reviewers ([GitHub docs:
  Deployments and
  environments](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments)).
  The draft release is the approval step instead: nothing is published
  until you publish it.

- GitHub's artifact attestations (signed build provenance) were not
  available while the repository was private ([GitHub docs: Use artifact
  attestations](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)).
  The repository is public now, so adding them to the job `publish` with
  `actions/attest-build-provenance` is an open follow-up.

If Splatno ever gets an updater, add a separate signing job like
Buzzdome's `sign`: on its own runner, with the key in an environment, and
with no compilation and no action in it.

## Code signing

The installers are not code-signed. macOS: the app is ad-hoc signed
(`signingIdentity: "-"` in `tauri.release.conf.json`), so Gatekeeper blocks
its first start until System Settings > Privacy & Security > Open Anyway.
Windows: SmartScreen's "Windows protected your PC" > More info > Run anyway.
Signing with an Apple Developer ID or a Windows certificate would need its
secrets in a job of its own, as above ([Tauri docs:
macOS](https://v2.tauri.app/distribute/sign/macos/),
[Windows](https://v2.tauri.app/distribute/sign/windows/)).

## Build an installer locally

```sh
cd apps/splatno-desktop
npm ci
npm run tauri -- build --bundles deb --config src-tauri/tauri.release.conf.json -- --locked
```

Use `--bundles app,dmg` on macOS and `--bundles nsis` on Windows. The
files are in `target/release/bundle/` at the repository root.

## One-time setup (optional)

- **Who may push tags.** A ruleset for tags `v*` (Settings > Rules >
  Rulesets) can restrict who creates them ([GitHub docs: About
  rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets)). Claude sessions act as you, so the real check is
  step 4: a draft you did not expect is deleted, not published.
