"""Exercise the release workflow's real shell snippets without uploading anything.

Requires PyYAML and shasum, also installed by the source-RPM job.
"""

import base64
import fnmatch
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[2]
# BaseLoader preserves GitHub's `on` key and scalar expressions as strings.
WORKFLOW = yaml.load((ROOT / ".github/workflows/release.yml").read_text(), Loader=yaml.BaseLoader)
COPR = WORKFLOW["jobs"]["copr"]
SRPM = WORKFLOW["jobs"]["srpm"]
RELEASE = WORKFLOW["jobs"]["release"]
PACKAGE = "cosmic-ext-applet-avestruz"
PROJECT = "limachaves/avestruz"


def snippet(name, job=COPR):
    return next(step["run"] for step in job["steps"] if step.get("name") == name)


def uses(job, action):
    return next(step for step in job["steps"] if step.get("uses", "").startswith(f"{action}@"))


def executable(path, text):
    path.write_text(text)
    path.chmod(0o755)


def run(script, root, **env):
    return subprocess.run(
        ["bash", "-e", "-u", "-o", "pipefail", "-c", script],
        cwd=root,
        env={**os.environ, **env},
        capture_output=True,
        text=True,
        check=False,
    )


class CoprWorkflowTests(unittest.TestCase):
    def test_publication_is_opt_in_and_waits_for_the_release(self):
        self.assertEqual(COPR["needs"], ["release", "provenance"])
        self.assertIn("github.repository == 'glima/avestruz'", COPR["if"])
        self.assertIn("startsWith(github.ref, 'refs/tags/v')", COPR["if"])
        self.assertIn("vars.COPR_ENABLED == 'true'", COPR["if"])
        self.assertEqual(COPR["env"]["COPR_PROJECT"], PROJECT)
        self.assertEqual(COPR["permissions"], {"contents": "read"})
        self.assertEqual(COPR["concurrency"]["cancel-in-progress"], "false")
        checkout = uses(SRPM, "actions/checkout")
        self.assertEqual(checkout["with"]["ref"], "${{ github.sha }}")
        self.assertEqual(checkout["with"]["persist-credentials"], "false")

    def test_both_jobs_run_in_one_pinned_fedora(self):
        image = SRPM["container"]["image"]
        self.assertRegex(image, r"^registry\.fedoraproject\.org/fedora@sha256:[0-9a-f]{64}$")
        self.assertEqual(COPR["container"]["image"], image)

    def test_credential_is_only_exposed_to_the_steps_that_need_it(self):
        self.assertNotIn("COPR_CONFIG", WORKFLOW.get("env", {}))
        self.assertNotIn("COPR_CONFIG", COPR.get("env", {}))
        secret_steps = [step["name"] for step in COPR["steps"] if "COPR_CONFIG" in step.get("env", {})]
        self.assertEqual(secret_steps, ["Check publishing credential", "Submit the source RPM to COPR"])
        for name, job in WORKFLOW["jobs"].items():
            if name == "copr":
                continue
            self.assertNotIn("COPR_CONFIG", job.get("env", {}))
            for step in job.get("steps", []):
                self.assertNotIn("COPR_CONFIG", step.get("env", {}))
                self.assertNotIn("COPR_CONFIG", step.get("run", ""))
        self.assertEqual(uses(SRPM, "actions/upload-artifact")["with"]["path"], "source-rpms/*.src.rpm")

    def test_release_and_copr_share_one_source_artifact(self):
        # The SRPM release asset must be built even when COPR publishing is disabled.
        self.assertNotIn("if", SRPM)
        self.assertEqual(RELEASE["needs"], ["build", "srpm"])
        source_upload = uses(SRPM, "actions/upload-artifact")
        download = uses(RELEASE, "actions/download-artifact")
        self.assertTrue(fnmatch.fnmatch(source_upload["with"]["name"], download["with"]["pattern"]))
        self.assertEqual(download["with"]["merge-multiple"], "true")
        self.assertEqual(source_upload["with"]["overwrite"], "true")
        binary_upload = uses(WORKFLOW["jobs"]["build"], "actions/upload-artifact")
        self.assertTrue(binary_upload["with"]["name"].startswith("packages-"))
        copr_download = uses(COPR, "actions/download-artifact")
        self.assertEqual(copr_download["with"]["name"], source_upload["with"]["name"])
        self.assertEqual(copr_download["with"]["path"], "source-rpms")
        self.assertFalse(any("build-srpm.sh" in step.get("run", "") for step in COPR["steps"]))

    def test_the_source_rpm_is_a_flat_release_asset_with_checksum_and_provenance(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            original = root / "target/srpm/commit-1" / f"{PACKAGE}-0.1.7-1.fc45.src.rpm"
            original.parent.mkdir(parents=True)
            original.write_bytes(b"fixture, not an RPM")
            result = run(snippet("Stage the source RPM", SRPM), root)
            self.assertEqual(result.returncode, 0, result.stderr)

            pattern = uses(SRPM, "actions/upload-artifact")["with"]["path"]
            staged = list(root.glob(pattern))
            self.assertEqual([source.name for source in staged], [original.name])
            # upload-artifact preserves directories below the first wildcard.
            # A wildcard here would hide the SRPM from the release's top-level globs.
            upload_root = root / Path(pattern).parent
            self.assertNotIn("*", str(upload_root))
            release = root / "release"
            release.mkdir()
            source = staged[0]
            self.assertEqual(source.read_bytes(), original.read_bytes())
            self.assertEqual(source.relative_to(upload_root).parts, (source.name,))
            shutil.copyfile(source, release / source.name)
            for name in ("binary.rpm", "package.deb", "bundle.tar.gz"):
                (release / name).write_bytes(b"binary release fixture")

            result = run(snippet("Generate checksums", RELEASE), root, GITHUB_OUTPUT=str(root / "outputs"))
            self.assertEqual(result.returncode, 0, result.stderr)
            sums = (release / "SHA256SUMS").read_bytes()
            checksums = {name: digest for digest, name in (line.split() for line in sums.decode().splitlines())}
            self.assertEqual(checksums[source.name], hashlib.sha256(source.read_bytes()).hexdigest())
            # This output is passed to the SLSA generator, not just an unsigned file.
            encoded = (root / "outputs").read_text().removeprefix("hashes=").strip()
            self.assertEqual(base64.b64decode(encoded), sums)
            for step_name, field in (("Create GitHub release", "files"), ("Attest build provenance", "subject-path")):
                patterns = next(step["with"][field] for step in RELEASE["steps"]
                                if step.get("name") == step_name).splitlines()
                self.assertTrue(any(fnmatch.fnmatch(f"release/{source.name}", glob) for glob in patterns))

    def test_missing_credential_fails_before_upload(self):
        result = run(snippet("Check publishing credential"), ROOT, COPR_CONFIG="")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Actions secret is missing", result.stdout)

    def test_tag_and_commit_checks_before_preparing_sources(self):
        for ref, tag_commit, git_exit, succeeds in (
            ("refs/heads/main", "event-commit", 0, False),
            ("refs/tags/v0.1.7-rc.1", "event-commit", 0, False),
            ("refs/tags/v0.1.7", "moved-tag", 0, False),
            ("refs/tags/v0.1.7", "event-commit", 0, True),
            # Two failed substitutions must not compare equal as empty strings.
            ("refs/tags/v0.1.7", "event-commit", 128, False),
        ):
            with self.subTest(ref=ref, tag_commit=tag_commit, git_exit=git_exit), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / "bin").mkdir()
                executable(root / "bin/git", '#!/bin/sh\n[ "$GIT_EXIT" = 0 ] || exit "$GIT_EXIT"\n'
                           'case "$*" in *HEAD) echo event-commit;; *) echo "$TAG_COMMIT";; esac\n')
                (root / "packaging/rpm").mkdir(parents=True)
                (root / "packaging/rpm/build-srpm.sh").write_text('printf "%s\\n" "$@" > prepared-args\n')
                result = run(
                    snippet("Prepare the source RPM from the release tag", SRPM), root,
                    PATH=f"{root / 'bin'}:{os.environ['PATH']}",
                    GITHUB_REF=ref, TAG_COMMIT=tag_commit, GIT_EXIT=str(git_exit),
                )
                self.assertEqual(result.returncode == 0, succeeds, result.stderr)
                self.assertEqual((root / "prepared-args").exists(), succeeds)
                if succeeds:
                    self.assertEqual((root / "prepared-args").read_text().splitlines(), [ref, "1"])

    def test_checkout_trust_precedes_git_operations(self):
        steps = SRPM["steps"]
        position = {step.get("name"): at for at, step in enumerate(steps)}
        checkout = steps.index(uses(SRPM, "actions/checkout"))
        trust = position["Trust the runner-owned checkout"]
        self.assertLess(checkout, trust)
        self.assertLess(trust, position["Check packaging"])
        self.assertLess(position["Check packaging"], position["Prepare the source RPM from the release tag"])
        self.assertEqual(steps[trust]["run"].strip(), 'git config --global --add safe.directory "$GITHUB_WORKSPACE"')

    def test_upload_uses_private_temporary_config_and_cleans_it_on_success_or_failure(self):
        for exit_code in (0, 1):
            with self.subTest(exit_code=exit_code), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / "bin").mkdir()
                (root / "runner-temp").mkdir()
                srpms = root / "source-rpms"
                srpms.mkdir(parents=True)
                (srpms / f"{PACKAGE}-0.1.7-1.fc45.src.rpm").write_text("test fixture, not an RPM\n")
                # This replaces copr-cli on PATH. It records only non-secret
                # facts, and cannot contact COPR or read the real user config.
                executable(root / "bin/copr-cli", '''#!/usr/bin/env python3
import json, os, pathlib, stat, sys
config = pathlib.Path(sys.argv[2])
assert config.read_text() == "test-only-credential\\n"
assert "COPR_CONFIG" not in os.environ
pathlib.Path("invocation.json").write_text(json.dumps({
    "args": sys.argv[3:],
    "mode": stat.S_IMODE(config.stat().st_mode),
    "config": str(config),
}))
sys.exit(int(os.environ["MOCK_EXIT"]))
''')
                result = run(
                    snippet("Submit the source RPM to COPR"), root,
                    PATH=f"{root / 'bin'}:{os.environ['PATH']}",
                    RUNNER_TEMP=str(root / "runner-temp"),
                    COPR_CONFIG="test-only-credential",
                    COPR_PROJECT=PROJECT,
                    GITHUB_REF_NAME="v0.1.7",
                    GITHUB_STEP_SUMMARY=str(root / "summary.md"),
                    MOCK_EXIT=str(exit_code),
                )
                self.assertEqual(result.returncode, exit_code, result.stderr)
                call = json.loads((root / "invocation.json").read_text())
                self.assertEqual(call["mode"], 0o600)
                self.assertEqual(Path(call["config"]).parent, root / "runner-temp")
                self.assertFalse(Path(call["config"]).exists())
                self.assertEqual(call["args"], ["build", "--nowait", "--enable-net", "off", PROJECT,
                                                f"source-rpms/{PACKAGE}-0.1.7-1.fc45.src.rpm"])
                self.assertNotIn("test-only-credential", result.stdout + result.stderr)
                self.assertEqual((root / "summary.md").exists(), exit_code == 0)
                if exit_code == 0:
                    self.assertIn("not build success", (root / "summary.md").read_text())


if __name__ == "__main__":
    unittest.main()
