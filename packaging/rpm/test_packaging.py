"""Fast, offline regression tests: python3 packaging/rpm/test_packaging.py."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import unittest


PACKAGING = Path(__file__).resolve().parent
ROOT = PACKAGING.parents[1]
APPID = "io.github.cosmic-applet-avestruz"


class CommandLineTests(unittest.TestCase):
    def run_helper(self, *args):
        return subprocess.run(
            ["bash", str(PACKAGING / "build-srpm.sh"), *args],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_help_does_not_build_or_upload(self):
        result = self.run_helper("--help")
        self.assertEqual(result.returncode, 0)
        self.assertIn("committed sources", result.stderr)

    def test_rejects_non_positive_or_rpm_macro_release_values(self):
        for release in ("0", "-1", "1.1", "%{lua:print(1)}", "1; echo bad"):
            with self.subTest(release=release):
                result = self.run_helper("HEAD", release)
                self.assertEqual(result.returncode, 2)
                self.assertIn("positive integer", result.stderr)

    def test_rejects_extra_arguments(self):
        self.assertEqual(self.run_helper("HEAD", "1", "unexpected").returncode, 2)


def rendered_spec():
    text = (PACKAGING / "cosmic-applet-avestruz.spec.in").read_text()
    for key, value in {"VERSION": "0.1.6", "RELEASE": "1", "CHANGELOG_DATE": "Wed Dec 09 2026"}.items():
        text = text.replace(f"@{key}@", value)
    return text


class SpecMatchesTheOtherPackagesTests(unittest.TestCase):
    """The COPR package installs what the GitHub release's .rpm installs."""

    def setUp(self):
        self.cargo = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
        self.rpm = self.cargo["metadata"]["generate-rpm"]
        self.spec = rendered_spec()

    def test_nothing_is_left_to_fill_in(self):
        self.assertNotIn("@", self.spec.replace("%{?dist}", ""))

    def test_name_license_and_address_are_the_crates(self):
        self.assertIn(f"Name:           {self.rpm['name']}", self.spec)
        self.assertIn(f"License:        {self.cargo['license']}", self.spec)
        self.assertIn(f"URL:            {self.cargo['repository']}", self.spec)
        self.assertIn(f"%global appid {APPID}", self.spec)

    def test_every_file_of_the_release_rpm_is_installed_and_listed(self):
        macros = {"%{_bindir}": "/usr/bin", "%{_datadir}": "/usr/share", "%{appid}": APPID, "%{name}": self.rpm["name"]}

        def expand(line):
            for macro, value in macros.items():
                line = line.replace(macro, value)
            return line

        install = self.spec[self.spec.index("%install"):self.spec.index("%check")]
        files = self.spec[self.spec.index("%files"):self.spec.index("%changelog")]
        installed = {expand(line).split("%{buildroot}")[1] for line in install.splitlines() if "%{buildroot}" in line}
        listed = {expand(line) for line in files.splitlines() if line.startswith("%{_")}
        self.assertEqual(installed, listed)
        for asset in self.rpm["assets"]:
            if asset.get("doc"):
                # The license goes where %license puts it.
                self.assertIn("%license LICENSE", files)
                continue
            dest = asset["dest"]
            path = dest + Path(asset["source"]).name if dest.endswith("/") else dest
            self.assertIn(path, installed, asset)
            self.assertIn(f"{asset['source']} %{{buildroot}}{path}", expand(install))

    def test_what_it_needs_at_run_time_is_named(self):
        for plugin in ("gstreamer1-plugins-base", "gstreamer1-plugins-good"):
            self.assertIn(plugin, self.rpm["requires"])
            self.assertIn(f"Requires:       {plugin}%{{?_isa}}", self.spec)
        for package in self.rpm["recommends"]:
            self.assertRegex(self.spec, rf"Recommends:     {package}(%\{{\?_isa\}})?\n")
        self.assertIn("Requires:       cosmic-panel", self.spec)
        # The list a site's name is told by is data, for any machine.
        self.assertIn("publicsuffix-list", self.rpm["requires"])
        self.assertIn("Requires:       publicsuffix-list\n", self.spec)
        # Nothing from outside Fedora is needed to install it.
        self.assertNotIn("libav", "".join(line for line in self.spec.splitlines() if not line.startswith("#")))

    def test_it_builds_offline_from_the_lock_file(self):
        build = self.spec[self.spec.index("%build"):self.spec.index("%install")]
        self.assertIn("cargo build --release --frozen", build)
        self.assertIn('export CARGO_HOME="$PWD/.cargo-home"', build)
        script = (PACKAGING / "build-srpm.sh").read_text()
        self.assertIn("cargo fetch --locked", script)
        self.assertIn("cargo vendor --frozen --versioned-dirs vendor", script)
        # Every native library a crate links is asked of pkg-config.
        for library in ("dbus-1", "xkbcommon", "wayland-client", "gstreamer-1.0", "gstreamer-app-1.0", "gstreamer-video-1.0"):
            self.assertIn(f"BuildRequires:  pkgconfig({library})", self.spec)


@unittest.skipUnless(shutil.which("rpmspec") and shutil.which("desktop-file-validate"),
                     "RPM and desktop-file-utils are needed for spec tests")
class SpecTests(unittest.TestCase):
    def test_the_spec_parses_and_the_desktop_entries_it_installs_are_valid(self):
        with tempfile.TemporaryDirectory() as tmp:
            spec = Path(tmp) / "package.spec"
            spec.write_text(rendered_spec())
            parsed = subprocess.check_output(["rpmspec", "--parse", str(spec)], text=True)
            self.assertIn("Name:           cosmic-applet-avestruz", parsed)
            self.assertIn("Version:        0.1.6", parsed)
            self.assertIn("%license LICENSE bundled-licenses", parsed)
            self.assertIn("ExclusiveArch:  x86_64 aarch64", parsed)
        for entry in ("app.desktop", "app-open.desktop"):
            result = subprocess.run(["desktop-file-validate", str(ROOT / "resources" / entry)],
                                    capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn(f"desktop-file-validate %{{buildroot}}%{{_datadir}}/applications/%{{appid}}"
                          f"{'.open' if 'open' in entry else ''}.desktop", rendered_spec())


if __name__ == "__main__":
    unittest.main()
