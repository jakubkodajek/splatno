#!/usr/bin/env python3
"""Checks what .github/workflows/release.yml lets out.

It runs the shell steps of the jobs `prepare`, `sign` and `publish` as they
are in the workflow, so the tested text is the one that ships. Programs that
would reach GitHub, npm or the repository (`gh`, `git`, `npm`, `node`, `sudo`)
are fakes from this file; `minisign`, `jq` and `sha256sum` are real. The
signing key is made for one run. No network, nothing leaves the temporary
folder.

Not covered: the job `build`, the real `tauri signer sign` and GitHub itself.

Run from anywhere (Linux; needs minisign, jq and PyYAML):

    python3 scripts/test_release.py [-v] [Class.test]

RELEASE_WORKFLOW and RELEASE_CONFIG name other files to test than the
repository's.
"""

import base64
import contextlib
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
TAURI = "apps/splatno-desktop/src-tauri"
WORKFLOW = Path(os.environ.get("RELEASE_WORKFLOW", ROOT / ".github/workflows/release.yml"))
CONFIG = Path(os.environ.get("RELEASE_CONFIG", ROOT / TAURI / "tauri.release.conf.json"))
CONFIG_IN_REPO = f"{TAURI}/tauri.release.conf.json"

VERSION = json.loads((ROOT / TAURI / "tauri.conf.json").read_text("utf-8"))["version"]
TAG = f"v{VERSION}"
SHA = "a" * 40
# As GitHub spells the repository's name, which is what `github.repository`
# holds. The app compares addresses with the spelling in DOWNLOADS.
REPOSITORY = "jakubkodajek/Splatno"
DOWNLOADS = f"https://github.com/jakubkodajek/splatno/releases/download/{TAG}/"
ENDPOINT = "https://github.com/jakubkodajek/splatno/releases/latest/download/latest.json"
NOTES = 'První vydání.\n\n- "uvozovky" a $HOME & <b>\n'

DEB = f"Splatno_{VERSION}_amd64.deb"
EXE = f"Splatno_{VERSION}_x64-setup.exe"
DMG = f"Splatno_{VERSION}_universal.dmg"
APP = f"Splatno_{VERSION}_universal.app.tar.gz"
BUILT = {"installer-Linux": [DEB], "installer-Windows": [EXE], "installer-macOS": [DMG, APP]}
SIGNED = [DEB, EXE, APP]
RELEASED = {DEB, EXE, DMG, APP, *(f"{name}.sig" for name in SIGNED), "latest.json", "SHA256SUMS"}

PASSWORD = "throwaway password"

# `gh` for the calls the workflow makes. State is in $FAKE.
FAKE_GH = r'''
import base64, json, os, shutil, subprocess, sys
from pathlib import Path

fake = Path(os.environ["FAKE"])
args = sys.argv[1:]
with open(fake / "gh.log", "a", encoding="utf-8") as log:
    log.write(json.dumps(args) + "\n")

def option(*names):
    for name in names:
        if name in args:
            return args[args.index(name) + 1]
    return None

def answer(value):
    query = option("--jq", "-q")
    if query is None:
        print(json.dumps(value))
    else:
        done = subprocess.run(["jq", "-r", query], input=json.dumps(value), text=True)
        sys.exit(done.returncode)

def refuse(why):
    sys.exit(f"fake gh: {why}: {args}")

release = fake / "release"
notes = fake / "notes.md"
if args[0] == "api":
    path = next(arg for arg in args[1:] if arg.startswith(("repos/", "/repos/"))).lstrip("/")
    path = path.removeprefix(f"repos/{os.environ['FAKE_REPOSITORY']}/")
    if path.startswith("git/ref/tags/"):
        answer({"object": {"type": "tag", "sha": "b" * 40}})
    elif path.startswith("git/tags/"):
        moved = (fake / "tag-moved").exists()
        commit = "c" * 40 if moved else os.environ["GITHUB_SHA"]
        answer({"object": {"sha": commit}, "message": os.environ["FAKE_NOTES"]})
    elif path.startswith("contents/"):
        name, _, ref = path.removeprefix("contents/").partition("?ref=")
        ref = ref or option("-f")
        if ref not in (os.environ["GITHUB_SHA"], "ref=" + os.environ["GITHUB_SHA"]):
            refuse("not the tagged commit")
        data = (fake / "commit" / name).read_bytes()
        if any("raw" in arg for arg in args):
            sys.stdout.buffer.write(data)
        else:
            answer({"content": base64.encodebytes(data).decode()})
    elif path.startswith("compare/"):
        answer({"status": "identical"})
    elif "/runs" in path:
        answer({"workflow_runs": [{"conclusion": "success"}]})
    else:
        refuse("unknown address")
elif args[:2] == ["run", "download"]:
    wanted = option("--name", "-n")
    target = Path(option("--dir", "-D") or ".")
    for artifact in sorted((fake / "artifacts").iterdir()):
        if wanted in (None, artifact.name):
            into = target if wanted else target / artifact.name
            shutil.copytree(artifact, into, dirs_exist_ok=True)
            found = True
    if "found" not in globals():
        refuse("no such artifact")
elif args[:2] == ["release", "list"]:
    answer([])
elif args[:2] == ["release", "view"]:
    if not release.is_dir():
        refuse("release not found")
    draft = not (fake / "published").exists()
    answer({"isDraft": draft, "body": notes.read_text("utf-8"), "tagName": args[2]})
elif args[:2] == ["release", "create"]:
    if "--draft" not in args:
        refuse("published at once")
    release.mkdir()
    shutil.copyfile(option("--notes-file", "-F"), notes)
elif args[:2] == ["release", "upload"]:
    for arg in args[3:]:
        if not arg.startswith("-"):
            shutil.copy(arg, release)
else:
    refuse("unknown command")
'''

# `node .../tauri.js signer sign --app-version V FILE`, with real signatures.
FAKE_NODE = r'''
import base64, os, subprocess, sys
from pathlib import Path

args = sys.argv[1:]
if "signer" not in args or "sign" not in args:
    sys.exit(f"fake node: unknown command: {args}")
key = os.environ.get("TAURI_SIGNING_PRIVATE_KEY", "")
password = os.environ.get("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "")
if any(secret and secret in arg for arg in args for secret in (key, password)):
    sys.exit("fake node: a secret is in the arguments, where other processes see it")
if password != os.environ["FAKE_PASSWORD"]:
    sys.exit("fake node: wrong password")
version = args[args.index("--app-version") + 1] if "--app-version" in args else None
files = [Path(arg) for arg in args[args.index("sign") + 1:] if Path(arg).is_file()]
if len(files) != 1:
    sys.exit(f"fake node: expected one file: {args}")
file = files[0]
secret = Path(os.environ["FAKE"]) / "decoded.key"
secret.write_bytes(base64.b64decode(key))
comment = f"timestamp:1\tfile:{file.name}" + (f"\tversion:{version}" if version else "")
out = Path(os.environ["FAKE"]) / "one.minisig"
subprocess.run(["minisign", "-S", "-s", secret, "-m", file, "-x", out, "-t", comment],
               check=True, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
file.with_name(file.name + ".sig").write_text(base64.b64encode(out.read_bytes()).decode())
secret.unlink()
print(f"Signed {file.name}")
'''


def workflow():
    return yaml.safe_load(WORKFLOW.read_text("utf-8"))


class Key:
    """A minisign key pair, as `tauri signer generate` hands it out."""

    def __init__(self, folder: Path):
        folder.mkdir()
        self.path = folder / "key"
        public = folder / "key.pub"
        subprocess.run(
            ["minisign", "-G", "-W", "-f", "-p", public, "-s", self.path],
            check=True, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL,
        )
        self.public = base64.b64encode(public.read_bytes()).decode()
        self.secret = base64.b64encode(self.path.read_bytes()).decode()

    def sign(self, file: Path, comment: str) -> str:
        """The `.sig` text of `file` with this trusted comment."""
        out = self.path.with_name("out.minisig")
        subprocess.run(
            ["minisign", "-S", "-s", self.path, "-m", file, "-x", out, "-t", comment],
            check=True, stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL,
        )
        return base64.b64encode(out.read_bytes()).decode()


class Result:
    def __init__(self, ok: bool, log: str):
        self.ok = ok
        self.log = log


class Release:
    """One release in a temporary folder: GitHub's side and the job outputs."""

    def __init__(self, folder: Path):
        self.folder = folder
        self.fake = folder / "fake"
        self.bin = folder / "bin"
        self.jobs = workflow()["jobs"]
        self.outputs: dict[str, dict[str, str]] = {}
        self.key = Key(folder / "key")
        self.secrets = {
            "TAURI_SIGNING_PRIVATE_KEY": self.key.secret,
            "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": PASSWORD,
        }
        commit = self.fake / "commit"
        for name in ["Cargo.toml", f"{TAURI}/tauri.conf.json", "apps/splatno-desktop/package.json"]:
            (commit / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, commit / name)
        config = json.loads(CONFIG.read_text("utf-8"))
        # Everything but the key is the repository's.
        config.setdefault("plugins", {}).setdefault("updater", {})["pubkey"] = self.key.public
        self.set_config(config)
        for artifact, names in BUILT.items():
            (self.fake / "artifacts" / artifact).mkdir(parents=True)
            for name in names:
                self.artifact(artifact, name).write_bytes(f"built {name}\n".encode())
        self.bin.mkdir()
        self._program("gh", FAKE_GH)
        self._program("node", FAKE_NODE)
        for name in ["git", "npm", "sudo", "apt-get"]:
            self._program(name, "")

    def _program(self, name: str, code: str):
        path = self.bin / name
        path.write_text(f"#!{sys.executable}\n{code}", "utf-8")
        path.chmod(0o755)

    def artifact(self, artifact: str, name: str) -> Path:
        return self.fake / "artifacts" / artifact / name

    def built(self, name: str) -> Path:
        return next((self.fake / "artifacts").rglob(name))

    @property
    def config(self) -> dict:
        return json.loads((self.fake / "commit" / CONFIG_IN_REPO).read_text("utf-8"))

    def set_config(self, config: dict):
        path = self.fake / "commit" / CONFIG_IN_REPO
        path.write_text(json.dumps(config), "utf-8")

    def released(self) -> set[str]:
        folder = self.fake / "release"
        return {path.name for path in folder.iterdir()} if folder.is_dir() else set()

    def gh_calls(self) -> list[list[str]]:
        log = self.fake / "gh.log"
        return [json.loads(line) for line in log.read_text("utf-8").splitlines()] if log.exists() else []

    def expression(self, job: str, text: str) -> str:
        """The value of what stands inside `${{ }}`; unknown ones are an error."""
        known = {
            "github.token": "fake-token",
            "github.repository": REPOSITORY,
            "github.ref_name": TAG,
            "github.sha": SHA,
            "github.run_id": "1",
            "runner.temp": str(self.folder / "temp"),
        }
        if text in known:
            return known[text]
        kind, _, rest = text.partition(".")
        if kind == "secrets":
            return self.secrets.get(rest, "")  # GitHub's value for a missing one
        if match := re.fullmatch(r"needs\.([\w-]+)\.outputs\.([\w-]+)", text):
            other, output = match.groups()
            needs = self.jobs[job].get("needs", [])
            if other not in ([needs] if isinstance(needs, str) else needs):
                raise AssertionError(f"{job} uses {text} without needing {other}")
            return self.expand(other, self.jobs[other]["outputs"][output])
        if match := re.fullmatch(r"steps\.[\w-]+\.outputs\.([\w-]+)", text):
            return self.outputs.get(job, {}).get(match.group(1), "")
        raise AssertionError(f"{job}: teach this test the expression {text!r}")

    def expand(self, job: str, value) -> str:
        return re.sub(
            r"\$\{\{\s*(.*?)\s*\}\}",
            lambda match: self.expression(job, match.group(1)),
            str(value),
        )

    def run(self, job: str) -> Result:
        """Runs the shell steps of a job in order, up to the first failure."""
        spec = self.jobs.get(job)
        if spec is None:
            raise AssertionError(f"release.yml has no job {job!r}")
        work = self.folder / f"work-{job}"
        temp = self.folder / "temp"
        for folder in (work, temp):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir()
        # What `git fetch` and `checkout` would put there.
        shutil.copytree(self.fake / "commit", work, dirs_exist_ok=True)
        self.outputs[job] = {}
        log = ""
        for step in spec["steps"]:
            if "if" in step or "uses" in step:
                raise AssertionError(f"{job}: a step with `if` or `uses`: {step}")
            output = temp / "output"
            output.write_text("")
            env = {
                "PATH": f"{self.bin}{os.pathsep}{os.environ['PATH']}",
                "HOME": str(temp),
                "LANG": "C.UTF-8",
                "FAKE": str(self.fake),
                "FAKE_NOTES": NOTES,
                "FAKE_PASSWORD": PASSWORD,
                "FAKE_REPOSITORY": REPOSITORY,
                "GITHUB_OUTPUT": str(output),
                "GITHUB_REF_NAME": TAG,
                "GITHUB_REPOSITORY": REPOSITORY,
                "GITHUB_RUN_ID": "1",
                "GITHUB_SERVER_URL": "https://github.com",
                "GITHUB_SHA": SHA,
                "GITHUB_WORKSPACE": str(work),
                "RUNNER_TEMP": str(temp),
            }
            for level in (workflow(), spec, step):
                for name, value in level.get("env", {}).items():
                    env[name] = self.expand(job, value)
            script = temp / "step.sh"
            script.write_text(self.expand(job, step["run"]), "utf-8")
            folder = work / self.expand(job, step.get("working-directory", "."))
            folder.mkdir(parents=True, exist_ok=True)
            done = subprocess.run(
                ["bash", "--noprofile", "--norc", "-eo", "pipefail", script],
                cwd=folder, env=env, text=True, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False,
            )
            log += f"--- {job}: {step.get('name')}\n{done.stdout}"
            if done.returncode != 0:
                return Result(False, log)
            self.outputs[job].update(read_outputs(output.read_text("utf-8")))
        return Result(True, log)


def read_outputs(text: str) -> dict[str, str]:
    """`name=value` lines and `name<<END` blocks, as GitHub reads them."""
    outputs = {}
    lines = iter(text.splitlines())
    for line in lines:
        if block := re.fullmatch(r"([\w-]+)<<(.+)", line):
            value = []
            for inner in lines:
                if inner == block.group(2):
                    break
                value.append(inner)
            outputs[block.group(1)] = "\n".join(value)
        elif "=" in line:
            name, _, value = line.partition("=")
            outputs[name] = value
    return outputs


def signed_name(signature: str) -> str | None:
    """The file a signature's trusted comment names."""
    with contextlib.suppress(ValueError):
        found = re.search(r"\tfile:([^\t\n]+)", base64.b64decode(signature).decode("utf-8", "replace"))
        return found and found.group(1)
    return None


class ReleaseTest(unittest.TestCase):
    maxDiff = None

    @contextlib.contextmanager
    def release(self):
        with tempfile.TemporaryDirectory(prefix="splatno-release-") as folder:
            yield Release(Path(folder))

    def passes(self, release: Release, *jobs: str):
        """A refusal proves something only if the same input without the
        fault goes through, so every refusal test starts from here."""
        for job in jobs:
            result = release.run(job)
            self.assertTrue(result.ok, f"the job {job} must pass on good input:\n{result.log}")

    def refuses(self, release: Release, job: str):
        result = release.run(job)
        self.assertFalse(result.ok, f"{job} must refuse this:\n{result.log}")
        return result


class Prepare(ReleaseTest):
    """No draft without a usable update key in the tagged commit."""

    def refuses_config(self, change):
        with self.release() as release:
            self.passes(release, "prepare")
        with self.release() as release:
            config = release.config
            change(config)
            release.set_config(config)
            self.refuses(release, "prepare")
            created = [call for call in release.gh_calls() if call[:2] == ["release", "create"]]
            self.assertEqual(created, [], "refused only after the draft was made")

    def test_a_good_key_passes(self):
        with self.release() as release:
            self.passes(release, "prepare")
            self.assertEqual(release.outputs["prepare"].get("version"), VERSION)

    def refuses_key(self, value):
        self.refuses_config(lambda config: config["plugins"]["updater"].update(pubkey=value))

    def test_an_empty_key_is_refused(self):
        self.refuses_key("")

    def test_a_missing_key_is_refused(self):
        self.refuses_config(lambda config: config["plugins"]["updater"].pop("pubkey"))

    def test_a_missing_updater_section_is_refused(self):
        self.refuses_config(lambda config: config.pop("plugins"))

    def test_a_malformed_key_is_refused(self):
        line = "RW" + "A" * 54
        encode = lambda text: base64.b64encode(text.encode()).decode()
        for name, value in {
            "not base64": "not a key!",
            "the bare key line": line,
            "one line": encode(line + "\n"),
            "three lines": encode(f"untrusted comment: x\n{line}\n{line}\n"),
            "short": encode(f"untrusted comment: x\n{line[:-1]}\n"),
            "long": encode(f"untrusted comment: x\n{line}A\n"),
            "wrong algorithm": encode("untrusted comment: x\nXX" + "A" * 54 + "\n"),
        }.items():
            with self.subTest(name):
                self.refuses_key(value)

    def test_another_endpoint_is_refused(self):
        for endpoints in [
            [],
            [ENDPOINT.replace("https:", "http:")],
            [ENDPOINT.replace("jakubkodajek", "someone-else")],
            [ENDPOINT, "https://example.invalid/latest.json"],
        ]:
            with self.subTest(endpoints):
                self.refuses_config(
                    lambda config: config["plugins"]["updater"].update(endpoints=endpoints)
                )

    def test_a_config_without_signed_versions_is_refused(self):
        self.refuses_config(
            lambda config: config["plugins"]["updater"].update(requireSignedVersion=False)
        )
        self.refuses_config(lambda config: config["plugins"]["updater"].pop("requireSignedVersion"))


class Sign(ReleaseTest):
    def test_signs_the_three_update_files(self):
        with self.release() as release:
            self.passes(release, "prepare", "sign")
            signed = {signed_name(value) for value in release.outputs["sign"].values()}
            self.assertEqual(signed & set(SIGNED), set(SIGNED))

    def test_the_log_shows_no_secret(self):
        with self.release() as release:
            self.passes(release, "prepare")
            result = release.run("sign")
            self.assertTrue(result.ok, result.log)
            for secret in release.secrets.values():
                self.assertNotIn(secret, result.log)

    def test_a_missing_secret_is_refused(self):
        for name in ["TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"]:
            with self.subTest(name), self.release() as release:
                self.passes(release, "prepare", "sign")
                del release.secrets[name]
                result = self.refuses(release, "sign")
                self.assertIn("::error::", result.log)


class Files(ReleaseTest):
    """Both jobs that take the built files accept exactly the four."""

    def refuses_files(self, change):
        for job in ["sign", "publish"]:
            with self.subTest(job=job), self.release() as release:
                self.passes(release, "prepare", "sign")
                if job == "publish":
                    self.passes(release, "publish")
                    shutil.rmtree(release.fake / "release")
                    (release.fake / "release").mkdir()
                change(release)
                self.refuses(release, job)
                self.assertEqual(release.released(), set())

    def test_a_missing_file_is_refused(self):
        for artifact, names in BUILT.items():
            for name in names:
                with self.subTest(name):
                    self.refuses_files(lambda release: release.artifact(artifact, name).unlink())

    def test_an_extra_file_is_refused(self):
        for name in ["extra.exe", ".hidden", f"{DEB}.sig", "latest.json", "a b.deb"]:
            with self.subTest(name):
                self.refuses_files(
                    lambda release: release.artifact("installer-Linux", name).write_text("x")
                )

    def test_a_replaced_file_is_refused(self):
        """Still four files, but one has another name."""
        def rename(release):
            path = release.artifact("installer-Windows", EXE)
            path.rename(path.with_name("Splatno_9.9.9_x64-setup.exe"))
        self.refuses_files(rename)

    def test_the_same_name_twice_is_refused(self):
        self.refuses_files(
            lambda release: release.artifact("installer-Linux", EXE).write_text("another")
        )


class Publish(ReleaseTest):
    def test_the_draft_holds_the_nine_files(self):
        with self.release() as release:
            self.passes(release, "prepare", "sign", "publish")
            folder = release.fake / "release"
            self.assertEqual(release.released(), RELEASED)

            for name in BUILT["installer-macOS"] + [DEB, EXE]:
                self.assertEqual((folder / name).read_bytes(), release.built(name).read_bytes())
            signatures = {name: (folder / f"{name}.sig").read_text().strip() for name in SIGNED}
            for name, signature in signatures.items():
                self.assertEqual(signed_name(signature), name)

            sums = (folder / "SHA256SUMS").read_text().splitlines()
            named = {line.split(maxsplit=1)[1].lstrip("*") for line in sums}
            self.assertEqual(named, RELEASED - {"SHA256SUMS"})
            subprocess.run(
                ["sha256sum", "--check", "--strict", "--quiet", "SHA256SUMS"], cwd=folder, check=True
            )

            latest = json.loads((folder / "latest.json").read_text("utf-8"))
            self.assertEqual(latest["version"], VERSION)
            self.assertEqual(latest["notes"].strip(), NOTES.strip())
            published = datetime.datetime.fromisoformat(latest["pub_date"])
            self.assertIsNotNone(published.tzinfo, "RFC 3339 needs an offset")
            # The spelling of the address matters: the app compares it.
            self.assertEqual(latest["platforms"], {
                key: {"url": DOWNLOADS + name, "signature": signatures[name]}
                for key, name in {
                    "darwin-aarch64": APP,
                    "darwin-x86_64": APP,
                    "windows-x86_64": EXE,
                    "linux-x86_64-deb": DEB,
                }.items()
            })

    def refuses_after_approval(self, change):
        """`change(release)` is what happened while the run waited."""
        with self.release() as release:
            self.passes(release, "prepare", "sign", "publish")
            shutil.rmtree(release.fake / "release")
            (release.fake / "release").mkdir()
            change(release)
            result = self.refuses(release, "publish")
            self.assertIn("::error::", result.log)
            self.assertEqual(release.released(), set(), "files were added")

    def test_a_release_published_meanwhile_is_refused(self):
        """Its files would be live at once, without a look at the draft."""
        self.refuses_after_approval(lambda release: (release.fake / "published").touch())

    def test_a_deleted_draft_is_refused(self):
        self.refuses_after_approval(lambda release: (release.fake / "release").rmdir())

    def test_a_tag_moved_meanwhile_is_refused(self):
        self.refuses_after_approval(lambda release: (release.fake / "tag-moved").touch())

    def refuses_signature(self, name: str, forge):
        """`forge(release, file)` gives the text that replaces the signature."""
        with self.release() as release:
            self.passes(release, "prepare", "sign", "publish")
            shutil.rmtree(release.fake / "release")
            (release.fake / "release").mkdir()
            outputs = release.outputs["sign"]
            output = next(key for key, value in outputs.items() if signed_name(value) == name)
            outputs[output] = forge(release, release.built(name))
            self.refuses(release, "publish")
            self.assertEqual(release.released(), set(), "uploaded before every check")

    def each_file_refuses(self, forge):
        for name in SIGNED:
            with self.subTest(name):
                self.refuses_signature(name, forge)

    def test_a_missing_signature_is_refused(self):
        self.each_file_refuses(lambda release, file: "")

    def test_a_signature_by_another_key_is_refused(self):
        def forge(release, file):
            other = Key(release.folder / "other")
            return other.sign(file, f"timestamp:1\tfile:{file.name}\tversion:{VERSION}")
        self.each_file_refuses(forge)

    def test_a_file_changed_after_signing_is_refused(self):
        def forge(release, file):
            signature = release.key.sign(file, f"timestamp:1\tfile:{file.name}\tversion:{VERSION}")
            file.write_bytes(file.read_bytes() + b"x")
            return signature
        self.each_file_refuses(forge)

    def test_a_signature_for_another_version_is_refused(self):
        self.each_file_refuses(lambda release, file: release.key.sign(
            file, f"timestamp:1\tfile:{file.name}\tversion:0.0.1"))

    def test_only_the_whole_version_field_counts(self):
        dotless = VERSION.replace(".", "x")
        for comment in [
            f"timestamp:1\tfile:{EXE}",
            f"timestamp:1\tfile:{EXE}\tversion:{VERSION}.1",
            f"timestamp:1\tfile:{EXE}\tversion:1{VERSION}",
            f"timestamp:1\tfile:{EXE}\tversion:{VERSION}-old",
            f"timestamp:1\tfile:{EXE}\tversion:{dotless}",
            f"timestamp:1\tfile:{EXE}\tnot-version:{VERSION}",
            f"timestamp:1\tfile:{EXE} version:{VERSION}\tversion:0.0.1",
        ]:
            with self.subTest(comment):
                self.refuses_signature(EXE, lambda release, file: release.key.sign(file, comment))


class Make(unittest.TestCase):
    def test_other_systems_skip_this_test_and_say_so(self):
        """The steps need GNU tools and bash 4, so `make check` could never
        pass on a Mac."""
        with tempfile.TemporaryDirectory(prefix="splatno-make-") as folder:
            for name, code in {"uname": "echo Darwin", "python3": "exit 9"}.items():
                path = Path(folder, name)
                path.write_text(f"#!/bin/sh\n{code}\n", "utf-8")
                path.chmod(0o755)
            done = subprocess.run(
                ["make", "-C", ROOT, "release-test"], text=True, check=False,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                env={**os.environ, "PATH": f"{folder}{os.pathsep}{os.environ['PATH']}"},
            )
        self.assertEqual(done.returncode, 0, done.stdout)
        self.assertIn("skipped", done.stdout)


class Shape(unittest.TestCase):
    """Who holds what (AGENTS.md: release jobs that can write never build)."""

    def setUp(self):
        self.jobs = workflow()["jobs"]

    def job(self, name: str) -> dict:
        if name not in self.jobs:
            self.fail(f"release.yml has no job {name!r}")
        return self.jobs[name]

    def test_only_the_build_uses_actions(self):
        self.job("sign")
        for name, job in self.jobs.items():
            if name != "build":
                self.assertEqual([s for s in job["steps"] if "uses" in s], [], name)

    def test_signing_waits_for_approval_and_cannot_write(self):
        sign = self.job("sign")
        environment = sign.get("environment")
        name = environment.get("name") if isinstance(environment, dict) else environment
        self.assertEqual(name, "release")
        self.assertEqual(sign["permissions"], {"contents": "read", "actions": "read"})
        for step in sign["steps"]:
            if re.search(r"\bnpm (ci|install)\b", step["run"]):
                self.assertIn("--ignore-scripts", step["run"])

    def test_only_one_step_holds_the_secrets(self):
        sign = self.job("sign")
        holders = [step for step in sign["steps"] if "secrets." in json.dumps(step)]
        self.assertEqual(len(holders), 1)
        self.assertNotIn("secrets.", holders[0]["run"], "secrets go through env")
        whole = json.dumps(self.jobs)
        self.assertEqual(
            set(re.findall(r"secrets\.\w+", whole)),
            {"secrets.TAURI_SIGNING_PRIVATE_KEY", "secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD"},
        )
        self.assertEqual(whole.count("secrets."), json.dumps(holders[0]).count("secrets."))
        self.assertNotIn("secrets: inherit", WORKFLOW.read_text("utf-8"))

    def test_the_files_outlive_a_late_approval(self):
        """An approval may take 30 days."""
        uploads = [
            step["with"]["retention-days"] for step in self.job("build")["steps"]
            if "upload-artifact" in step.get("uses", "")
        ]
        self.assertTrue(uploads)
        self.assertTrue(all(days > 30 for days in uploads), uploads)


if __name__ == "__main__":
    for program in ["minisign", "jq", "sha256sum", "bash"]:
        if shutil.which(program) is None:
            sys.exit(f"test_release.py needs {program}")
    unittest.main()
