# Releasing

A release is a set of installers for the desktop app in a GitHub release of
this repository: a `.dmg` for macOS (one universal build for Apple
silicon and Intel), an NSIS `-setup.exe` for Windows and a `.deb` for
Linux, with what installed apps need to update themselves.
`.github/workflows/release.yml` builds and signs them when a version tag is
pushed. The workflow follows the release workflow of Jakub's Buzzdome
repository. Before the first release do the [one-time
setup](#one-time-setup); until then the workflow refuses to release.

A release has exactly nine files (V is the version):

| File | For |
| --- | --- |
| `Splatno_V_universal.dmg` | installing on a Mac |
| `Splatno_V_x64-setup.exe` | installing and updating on Windows |
| `Splatno_V_amd64.deb` | installing on Linux |
| `Splatno_V_universal.app.tar.gz` | updating on a Mac |
| three `.sig` files | the signatures of the `.exe`, the `.deb` and the `.app.tar.gz` |
| `latest.json` | tells installed apps what the newest version is |
| `SHA256SUMS` | finding a damaged download |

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
   published release, and an update key that is missing or malformed. It
   then starts a **draft** release and builds the files. These checks catch
   mistakes, not an attacker: a tag runs the `release.yml` of the commit it
   points at, so whoever can push a tag can also push a workflow without
   them.
4. When the builds are done (about an hour), the run waits for your approval.
   Look for it in the Actions tab; GitHub's documentation promises no mail for
   this. **Approve only if the commit of the very run you have open is the
   one you tagged.** The tag's name is not enough: someone acting as you could
   move the tag to a commit with a changed workflow, and that run looks the
   same. Do not look the run up in a list either: a changed workflow in
   another file can also be called "Release". Take the number from the address
   of the page where you are about to approve
   (`.../actions/runs/<number>`), and in the clone where you made the tag,
   without fetching tags first:

   ```sh
   RUN=1234567890   # the number from the address
   gh run view "$RUN" --repo jakubkodajek/splatno --json headSha,headBranch,status,url
   git rev-parse 'v0.2.0^{commit}'
   ```

   `headSha` must be exactly the commit the last command prints. If it is
   not, or if you did not push the tag, reject the run. Otherwise, on that same
   page: Review deployments > `release` > Approve and deploy ([GitHub docs:
   Reviewing
   deployments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/review-deployments)).
   The approval gives the job `sign` the update key. It can wait 30
   days; a waiting run holds up the next release, so reject one you do not
   want.
5. The workflow signs the files, checks the signatures as an installed app
   would, and fills the draft. Look at it (Releases > the draft): nine files,
   the right version and notes. Then publish it with **Set as the latest
   release** ticked. Only publishing makes installed apps see it; they never
   see a draft or a pre-release. Do not publish it earlier: the workflow adds
   nothing to a release that is not a draft any more, or whose tag has moved.

A run that failed can be run again from the Actions tab ("Re-run all
jobs"); it starts from a fresh draft.

The app shows the notes from the tag message. Editing the draft's text on
GitHub does not change them, because they are in `latest.json` already.

If a migration in the release breaks an older Splatno that still runs (an AI
app keeps its `mcp` process), say in the notes that AI apps must be closed
before the update.

To find a damaged download: `shasum -a 256 -c SHA256SUMS --ignore-missing` on
macOS, `sha256sum -c SHA256SUMS --ignore-missing` on Linux. On Windows, in
PowerShell in the download folder, compare the printed hash with the file's
line in `SHA256SUMS` (upper and lower case do not matter):

```powershell
Get-FileHash -Algorithm SHA256 *-setup.exe
```

The sums do not show who made a file: they come from the same place, so
whoever replaced one could replace the other. The signature does. macOS and
Windows apps check it before every update; **on Linux nothing checks it for
you**, so do it before installing a `.deb`. Take the public key from the copy
you kept at the [setup](#one-time-setup), **not from this repository or the
release page**: whoever can replace the `.deb` may be able to change `main` too.
On the Linux computer save that one line once as `~/.tauri/splatno.key.pub`.
Then, with the `.deb` and its `.deb.sig` downloaded into `~/Downloads` (needs
`minisign`):

```sh
V=0.2.0
F=~/Downloads/Splatno_${V}_amd64.deb
base64 -d ~/.tauri/splatno.key.pub > /tmp/splatno.pub
base64 -d "$F.sig" > /tmp/splatno.minisig
minisign -V -p /tmp/splatno.pub -m "$F" -x /tmp/splatno.minisig
```

It must print `Signature and comment signature verified`, and the trusted
comment must name this file and this version (`file:Splatno_0.2.0_amd64.deb`,
`version:0.2.0`). The version matters: an old signed file is still signed. The
`.dmg` has no signature; the `.exe` can be checked the same way.

What this check leaves open: it is only as good as your copy of the public
key, so someone who can change files on that computer can fool it. And it
says that the file was signed with the key, not that it is harmless: a token
that can approve the signing ([below](#what-protects-the-updates-from-a-stolen-token))
gets a file through it.

The `.dmg` needs macOS 13 or later (`minimumSystemVersion` in
`tauri.conf.json`; Tauri's default is 10.13): the frontend is built for Safari
16 (`vite.config.ts`), and macOS 13 is the first version that came with it.
macOS 11 and 12 got Safari 16 only as an update (Apple, [Safari 16
release notes](https://developer.apple.com/documentation/safari-release-notes/safari-16-release-notes)
and [16.1](https://developer.apple.com/documentation/safari-release-notes/safari-16_1-release-notes)).

## How installed apps update

The updater is the official Tauri plugin, called from Rust only
([ADR-0004](adr/0004-in-app-updates.md), `src-tauri/src/updates.rs`).

- Once per start, and on the button in Nastavení > Aktualizace, the app asks
  GitHub for `releases/latest/download/latest.json` of this repository. The
  check at start can be turned off there. GitHub sees the IP address; no data
  of the user are sent.
- Nothing is downloaded or installed until the user presses "Stáhnout a
  nainstalovat".
- The app installs only a file that comes from this repository's releases
  over HTTPS, is newer, is signed with the key whose public half is built
  into the app, and whose signature names the offered version. The last point
  stops an old release from being offered as new. `latest.json` itself is
  not signed.
- A download that takes longer than 30 minutes, or is silent for a minute,
  ends with an error and can be tried again. Closing the window during the
  download ends Splatno and installs nothing: the file is only in memory.
- After the download it backs up, if a backup folder is set. If that fails it
  stops and asks. Then it waits until no command works with the database,
  installs and starts again. From the press to the end the window shows only
  the progress, because the restart would drop anything typed meanwhile.
- When the database cannot be opened no backup can be made, so the button says
  "Stáhnout a nainstalovat bez zálohy".
- Data are outside the installed program on every system, and an update runs
  no uninstaller.
- **Linux** gets a notice and a link to the release page, no installation:
  when the system's password prompt is cancelled, the plugin asks for the
  sudo password itself, and `dpkg -i` does not install new dependencies. The
  `.deb` is signed and listed all the same.
- A development build, and one made without a key, has no updater.

A running `splatno-desktop mcp` (started by an AI app) keeps the old version
on macOS and Linux until the AI app restarts. On Windows the installer ends
it, and the AI app has to be restarted. The app says so before the button.

The macOS app is only ad-hoc signed, so after an update the keychain may ask
again whether Splatno may read the Fio token (unverified; the app does not
announce it). This, and an update on a real Mac
or Windows computer, can be tried only with the release after the first
one: make a small second release soon after it, and try it before relying on
updates.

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
  On macOS it signs with a key made on the spot and thrown away, because
  the bundler makes the `.app.tar.gz` only together with a signature.
- The jobs that can write (`prepare` creates the draft, `publish` uploads
  the files) check out nothing, build nothing and use no action: only the
  runner's own tools (`gh`, `jq`, `sha256sum`) and, in `publish`, `minisign`
  from Ubuntu's archive.
- The job `sign` alone can read the update key, and only after your
  approval. It compiles nothing, uses no action and cannot write to the
  repository; one step sees the key. It does run one dependency, the Tauri
  CLI from `package-lock.json`, which makes the signatures.
- `publish` takes the signatures as text and checks them against the public
  key in the tagged commit before it uploads anything.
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
  repository or the release. The jobs `sign` and `publish` accept exactly
  the four expected file names and nothing else.
- The signature says where a file came from, not that it is harmless: what
  a malicious build leg made gets signed too.
- Code that a dependency's own author shipped in a version that is in the
  lock file is in the app. The defence there is the lock file, the 7-day
  wait, `cargo deny`, and reading the lock-file diff of a dependency pull
  request before merging it.

`scripts/test_release.py` (CI job `agent-config`, `make release-test`) runs the
shell steps of `prepare`, `sign` and `publish` with a fake GitHub and real
signatures, and checks what they refuse. The job `build` and GitHub itself are
not covered.

## What protects the updates from a stolen token

- **The workflow's own token, and any token that may neither approve
  deployments nor administer the repository,** cannot get at the key by
  itself: not read it, not approve the signing, not change the rules of the
  environment. Files it puts into a release have no valid signature, so
  installed apps on macOS and Windows refuse them.
- **A token that acts as you with those rights is not stopped.** That is your
  own `gh auth login`, a classic token with the scope `repo`, a fine-grained
  one with Deployments or Administration (write), or an AI session that works
  under your login. Through GitHub's API it can approve a waiting run or
  remove the environment's rules, and so get its own code signed. Unticking
  the administrators' bypass does not prevent this, because an administrator
  may edit the rules themselves ([GitHub docs: REST API for deployment
  environments](https://docs.github.com/en/rest/deployments/environments),
  [review pending
  deployments](https://docs.github.com/en/rest/actions/workflow-runs#review-pending-deployments-for-a-workflow-run)).
  Nothing in `release.yml` can stop it either. What helps is not handing such
  a token out (step 8 of the setup) and two-factor sign-in on the account.
- **Your `gh` login stays on the Mac.** `gh` keeps it in the system's credential
  store, and every program that runs under your macOS account can use it by
  calling `gh`, a local AI session included. So while you are logged in, such a
  session is a token of the second kind, whatever token you gave it. Log `gh` out
  when you do not need it (step 8).
- **The first installation, and every one by hand,** trusts what the release
  page offers. So does every `.deb`, unless you check its signature as above.
- **A freeze:** whoever can write to releases can mark an older one as the
  latest or delete the newest. Installed apps then say they are up to date.
  They never go back to an older version.

What the tokens can do follows from GitHub's documentation (which permission
each request needs is in the REST API pages above), and what `gh` keeps from
`gh auth login --help`; none of it was tried against GitHub.

## The update key

The private key and its password exist in two places: the GitHub environment
`release`, and your password manager with an offline copy. Nowhere else; the
file the key was made in is deleted at the end of the setup.

- **Lost:** no installed app can be updated again. Make a new key, put its
  public half into `tauri.release.conf.json`, release, and install that
  version by hand on every computer.
- **Leaked:** whoever has it and can also publish a release of this
  repository can push an update to the apps. Delete the two secrets, check
  the published releases, then do the same as for a lost key.

Considered and left out: GitHub's artifact attestations (signed build
provenance, [GitHub
docs](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)).
They need an action and an OIDC token in a pipeline whose privileged jobs use
no action, and say little beyond a signature that you approve.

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

The app built this way has no updater while `pubkey` in
`tauri.release.conf.json` is empty.

## One-time setup

Do this once, before the first tag. The private key and its password never go
into a chat, a file of the repository or a log.

1. Make the key, on your own computer in `apps/splatno-desktop`:

   ```sh
   npm ci
   npm run tauri -- signer generate -w ~/.tauri/splatno.key
   ```

   Enter a new password when asked, one your password manager generated with
   20 characters or more. Do not leave out `-w` (the key
   would be printed), and do not pass the password with `-p` (it would stay in
   the shell history). From now until the end of step 5 build nothing on this
   computer and start no AI session on it: the file could be copied.
2. Keep the content of `~/.tauri/splatno.key` **and** the password in the
   password manager, plus one offline copy (a USB stick in a drawer, say).
   Keep the one line of `~/.tauri/splatno.key.pub` there too: it is not
   secret, and checking a `.deb` needs a copy from outside GitHub.

   The clipboard is a weak spot. A clipboard manager, or a clipboard history of
   macOS itself, may keep what you copy, and Handoff (Universal Clipboard) may
   offer it on your other Apple devices. Turn these off until the end of step
   5, and afterwards look into the history and delete the key and the password.
   (General knowledge about macOS, not verified here.) If your password manager
   can attach a file, attach the key file and leave the clipboard out.

   ```sh
   pbcopy < ~/.tauri/splatno.key
   ```

   Paste and save it in the password manager, then empty the clipboard at once:

   ```sh
   pbcopy < /dev/null
   ```

3. On GitHub: Settings > Environments > New environment, name `release`.
   - Required reviewers: yourself. "Prevent self-review" stays off. Click
     **Save protection rules**.
   - Untick "Allow administrators to bypass configured protection rules".
     Click **Save protection rules** again.
   - Deployment branches and tags: Selected, add a **tag** rule `v*`.

   Without the clicks on Save nothing is protected. Load the page again and
   look that all three are still set, or ask GitHub:

   ```sh
   gh api repos/jakubkodajek/splatno/environments/release --jq '[.protection_rules[].type]'
   ```

   The answer must contain `required_reviewers` and `branch_policy`; it does
   not show the administrators' bypass.

   Do this before the next step and before the first tag: GitHub makes a
   missing environment by itself, without any protection ([GitHub docs: Managing
   environments for
   deployment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments),
   which also describes the clicks above).
4. Put the key into that environment, not into the repository's secrets:

   ```sh
   gh secret set TAURI_SIGNING_PRIVATE_KEY --env release --repo jakubkodajek/splatno < ~/.tauri/splatno.key
   gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release --repo jakubkodajek/splatno
   ```

   The second command asks for the value. Paste it from the password manager,
   do not type it from memory: then the first signing also proves that the
   stored password is right. (If it fails, start again with a new key; no
   installed app depends on this one yet.) The web form (Environments >
   `release` > Add environment secret) works too, but the key then goes through
   the clipboard.
5. Delete the key file, once both copies are checked. Empty the clipboard
   first, or the check could find the key from step 2 there and prove nothing:

   ```sh
   pbcopy < /dev/null
   ```

   Now copy the key out of the password manager, then:

   ```sh
   K=~/.tauri/splatno.key
   [ -s "$K" ] && [ "$(pbpaste)" = "$(cat "$K")" ] && echo "password manager: same"
   [ -s "$K" ] && cmp "$K" /Volumes/USB/splatno.key && echo "offline copy: same"
   ```

   If you attached the file instead, save the attachment under another name,
   compare it with `cmp` like the offline copy, and delete it. Only if both say
   "same" (put the real path of the offline copy in):

   ```sh
   rm ~/.tauri/splatno.key
   pbcopy < /dev/null
   ```

   A backup of this computer (Time Machine) made meanwhile may still hold the
   file. The password protects it there. The public half,
   `~/.tauri/splatno.key.pub`, stays.
6. Print the public half with `cat ~/.tauri/splatno.key.pub`. This one line
   is safe to share. Put it into `pubkey` in
   `apps/splatno-desktop/src-tauri/tauri.release.conf.json` with a normal
   pull request, and look that the merged line is the one you printed.
7. Restrict who can make version tags: Settings > Rules > Rulesets > New tag
   ruleset, target `v*`, with Restrict creations, Restrict updates and
   Restrict deletions, bypass: Repository admin. Set **Enforcement status** to
   **Active**: a new ruleset is "Disabled" and does nothing until you do
   ([GitHub docs: Creating rulesets for a
   repository](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository)).
   This does not stop your own tokens, because you are an administrator.
8. Give AI sessions and tools a token of their own, never your `gh` login: a
   fine-grained personal access token for this repository only, **without**
   the permissions Administration (changes the environment's rules),
   Deployments (approves a waiting run), Environments and Secrets (replace the
   key) and Workflows. Contents and Pull requests are enough for normal work.

   The token alone is not enough on this Mac: the login you used in steps 3
   and 4 is still there, and a local AI session can use it. So log out:

   ```sh
   gh auth logout
   ```

   This removes the login from the computer but does not revoke it on GitHub
   (`gh auth logout --help` says how to do that too). Git may keep a login of
   its own for `github.com` in the Keychain; `gh auth logout` is not known to
   remove that one. For `gh run view` when publishing log in again, or give `gh`
   the restricted token in `GH_TOKEN` (not tried), and approve in the browser.
   A session that works under your own login, or may use a browser where you
   are signed in to GitHub, can do all you can, so do not run one while a
   release waits for approval.
9. Make published releases unchangeable: Settings > General > section
   "Releases" > **Enable release immutability** ([GitHub docs: Preventing
   changes to your
   releases](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/establish-provenance-and-integrity/prevent-release-changes)).
   Check that the setting is there for this repository; it was not tried.
   According to the docs it locks the files and the tag of releases published
   from then on, not their notes nor which one is the latest, and it expects
   what this workflow does: fill a draft, then publish. After publishing
   v0.2.0, its page should say "Immutable".
