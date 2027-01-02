# Fedora COPR channel

This is the maintainer guide for
[limachaves/avestruz](https://copr.fedorainfracloud.org/coprs/limachaves/avestruz/).
Local source-RPM preparation never uploads anything. GitHub release binaries
remain unchanged; an optional release job submits the source RPM to COPR once
[automatic publishing is explicitly enabled](#automatic-github-release-publishing).

The manual path is:

1. Prepare a source RPM (SRPM) locally from a chosen Git commit or release tag.
2. Upload it to COPR.
3. COPR compiles it with Fedora's toolchain, signs the binary RPMs, and hosts
   the repository and signing key. Users enable it once and get DNF updates.

No domain, server, or maintainer-managed RPM signing key is needed. COPR builds
are public: submit only source you intend to publish. COPR's legal/content
requirements still apply; do not bundle proprietary codecs.

## 1. Prepare the source RPM

From this repository:

```sh
# Use a reviewed release tag whose Cargo version matches the tag.
just build-srpm vX.Y.Z
# Equivalent without just:
# bash packaging/rpm/build-srpm.sh vX.Y.Z 1
```

`HEAD` is the default for local testing if no ref is supplied; prefer a reviewed
release tag for publishing. Only **committed sources at the selected ref** are
included, not working-tree changes. The RPM template comes from your current
checkout, allowing packaging fixes for an existing application release. The
source archive records the selected commit in `RPM-SOURCE-REVISION`.

The template names the package `cosmic-ext-applet-avestruz`, which is the
Cargo package's name. v0.1.9 and the tags before it are
`cosmic-applet-avestruz`: the helper refuses them, and they are packaged
from a checkout of their own.

The helper fetches dependencies pinned by `Cargo.lock`, vendors registry and
Git sources, and verifies resolution offline with an empty Cargo cache. It
needs `git`, `cargo`, `python3`, `tar`, `xz` and `rpmbuild` (`rpm-build`).

Output goes into `target/srpm/<full-commit>-<rpm-release>/`:

- `cosmic-ext-applet-avestruz-<version>-<release>.<dist>.src.rpm`

It contains the complete vendored source and no prebuilt binary. COPR
reevaluates `%{?dist}` for each target Fedora release.

The helper refuses to overwrite an existing output directory. For a
packaging-only update at the same Cargo version, increment the RPM release:

```sh
# 0.1.6-1 was the first COPR upload; choose a release newer than the latest one.
just build-srpm vX.Y.Z 2
```

For the next application version, use its tag and start at release `1` again.
Always increase version/release relative to what you published: DNF will not
upgrade users to a rebuild with the same version/release. This includes **source
snapshots at different commits with the same Cargo version**, not just packaging
fixes: the output-directory guard cannot know what is already on COPR. Only
stable `x.y.z` versions are supported; prerelease ordering needs a separate policy.

## 2. Validate, then submit

For a clean local Fedora build, use Mock (installation/group setup is described
in [Mock's documentation](https://rpm-software-management.github.io/mock/)):

```sh
# Replace this with the exact output directory printed by build-srpm.
SRPM_DIR=target/srpm/REPLACE_WITH_COMMIT-1
mock -r fedora-45-x86_64 --rebuild "$SRPM_DIR"/cosmic-ext-applet-avestruz-*.src.rpm
```

A successful SRPM creation alone does not establish binary-build or runtime
compatibility. The binary RPM carries the license/NOTICE files and crate
manifests supplied in the vendored sources, but collecting files is not a
license audit. Follow the project's dependency-license checks (`cargo deny`,
part of `just check`) and review any upstream notice omissions before public
distribution.

After a clean build and that review, explicitly submit the source package:

```sh
COPR_OWNER=limachaves
copr-cli build --nowait --enable-net off "$COPR_OWNER/avestruz" "$SRPM_DIR"/*.src.rpm
```

Alternatively, use COPR's web UI to upload the SRPM. Check the build in all
selected chroots before advertising the repository. Compilation needs a recent
Fedora Rust toolchain; Rust 2024's edition minimum alone is not a guarantee that
all pinned dependencies support an older compiler.

## 3. Test the user experience

Once COPR reports successful builds, use a clean Fedora machine/VM:

```sh
COPR_OWNER=limachaves
sudo dnf copr enable "$COPR_OWNER/avestruz"
sudo dnf install cosmic-ext-applet-avestruz
```

Validate before announcing the channel:

- Install it; verify the applet can be added through COSMIC panel settings.
- Sign in, read the feed, and open a `nostr:` link from a browser. The RPM
  registers a URI handler but never rewrites a user's preferred handler. If
  another app owns it, run
  `xdg-mime default io.github.glima.CosmicExtAppletAvestruz.open.desktop x-scheme-handler/nostr`
  **as the user, not root**.
- Play a video with the runtime GStreamer plugins. What most videos are encoded
  in may require [RPM Fusion](https://rpmfusion.org/Howto/Multimedia); COPR
  does not enable RPM Fusion, redistribute its codecs, or bypass codec
  licensing rules.
- Publish a higher version/release, then check `sudo dnf upgrade --refresh`.
- Test removal.

Only after that should the main installation documentation advertise the
COPR repository.

## Packaging regression checks

```sh
# Workflow test dependencies: sudo dnf install python3-pyyaml perl-Digest-SHA
python3 -B -m unittest discover -s packaging/rpm -p 'test_*.py'
shellcheck packaging/rpm/build-srpm.sh
# If installed:
actionlint .github/workflows/release.yml
```

These fast offline checks cover argument validation, release/tag gates, and
upload credential handling. The upload tests use a fake client and never contact
COPR. When `rpmspec` and `desktop-file-utils` are installed, they also check the
rendered spec and the desktop entries it installs. They complement, not replace,
the real SRPM/Mock/install tests above.

## Automatic GitHub release publishing

The release workflow prepares the source RPM once, from the exact release
commit. It appears in GitHub's release assets alongside the binary packages,
covered by `SHA256SUMS` and provenance attestations, even when COPR is disabled.
After the release and provenance jobs succeed, the optional `copr` job submits
that same file to `limachaves/avestruz` with networking disabled, using the
build targets configured in COPR.

It is part of the existing workflow, not a separate `release: published`
workflow: GitHub does not trigger another workflow for a release created by
`GITHUB_TOKEN`.

Publishing is off until both of these exist in the GitHub repository:

- the Actions **variable** `COPR_ENABLED`, set to `true`;
- the Actions **secret** `COPR_CONFIG`, holding the contents of a `copr-cli`
  configuration file from <https://copr.fedorainfracloud.org/api/>.

```sh
gh variable set COPR_ENABLED --body true --repo glima/avestruz
gh secret set COPR_CONFIG --repo glima/avestruz < ~/.config/copr
```

A COPR API token expires (180 days after it was made): when the job starts
failing to authenticate, make a new one at the page above and set the secret
again. The job only confirms that the build was submitted; COPR builds
asynchronously, so check the project page for the result. It does not retry: a
lost response may still have queued a build, so look at COPR before submitting
again by hand.
