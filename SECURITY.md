# Security Policy

## Reporting a vulnerability

**Please do not report security problems in public issues.** Use GitHub's
private vulnerability reporting instead:

<https://github.com/glima/avestruz/security/advisories/new>

Only you and the maintainer can see the report. Please include:

- the version: the release you installed, or the commit you built;
- what an attacker can do, and what they need first (a note you are shown,
  a relay you connect to, another local process, a hostile network, …);
- steps or a proof of concept to reproduce it.

Never include your `nsec`, your bunker address or anything else from your
keyring. Redact them from any logs you attach.

### What happens next

Avestruz has a single maintainer, and these timelines reflect that:

- **Acknowledgement within 14 days** of your report.
- An assessment, and a fix or mitigation plan, as soon as the problem is
  understood. Fixes ship in a new release.
- **Coordinated disclosure:** the advisory is published when the fix is
  released, or after **90 days** if no fix is ready by then, unless we agree
  on another date. Reporters are credited in the advisory unless they prefer
  not to be.

### Supported versions

Only the **latest release** receives security fixes. The project is pre-1.0,
so fixes are not backported to older releases.

### Scope

In scope: anything in this repository, including how Avestruz stores and
uses your keys, how it reads what relays and other servers send it (notes,
profiles, relay lists, web pages, pictures), what it fetches and from
where, its local socket, its logs, and the release pipeline that builds
and signs the packages.

Please report elsewhere:

- a relay, a media server or another Nostr service, to whoever runs it;
- [rust-nostr](https://github.com/rust-nostr/nostr), the Nostr library,
  [libcosmic](https://github.com/pop-os/libcosmic), GStreamer or
  [yt-dlp](https://github.com/yt-dlp/yt-dlp), to those projects (but tell
  us too if Avestruz is affected, so we can ship the fix).

## Security model

Avestruz is a desktop client: it runs as your user and opens no network
ports. Nearly everything it handles was written by strangers: notes,
profiles, relay lists and the links in them. This section describes what
it protects and what it assumes.

### Your keys

- **Signing in** takes an `nsec` (your secret key), an `npub` (read-only),
  or a `bunker://` address (NIP-46), where a remote signer keeps the key
  and Avestruz never sees it.
- **Where secrets are kept.** Your `nsec` or bunker address, and the key
  each remote signer knows Avestruz by, are stored in your desktop's Secret
  Service keyring (service `cosmic-applet-avestruz`). They are never
  written to the config, the event store or the logs. The config names
  the account by its `npub` only.
- **An `nsec` is not held in memory between signatures.** It is read from
  the keyring to sign or decrypt, then dropped.
- **What Avestruz keeps private.** Your bookmarks and your unpublished
  drafts are encrypted to your own key (NIP-44) before they are stored or
  sent. Everything else you publish on Nostr is public and signed, by
  design of the protocol.
- **Signing out** deletes the account's secret from the keyring. The key a
  remote signer knows Avestruz by is kept, so the signer need not be told
  again; revoke it at the signer.

### Network surface

No inbound listeners: Avestruz opens no TCP or UDP port. The relay it runs
for itself has no port and no socket file; only Avestruz can reach it.

Outbound, Avestruz contacts only what your account or a note points to,
and **every server contacted sees your IP address**:

| What | When | How |
| --- | --- | --- |
| Your relays, and those the people you read publish to | While signed in | WebSocket. A relay named by someone else is used only over `wss://` and only on the public internet: not on your machine or network, and no onion service |
| Pictures in notes and profiles | When they come into view | `https://` only |
| Pages that notes link to, for their preview card | When the note comes into view | `https://` only; the page is read with a tokenizer, and nothing in it is run |
| Videos and sound | Only when you press play | `https://` only, through GStreamer |
| YouTube videos | Its title and picture when the note comes into view; the video when you press play | `https://`, the video through yt-dlp |
| NIP-05 domains | When you open a profile | `https://` only |
| Lightning addresses | When you zap | `https://` only; an invoice is shown only if it is for the amount you chose |
| What each relay says of itself (NIP-11) | On the relays page | HTTP(S), at the relay's own address |
| Your media servers (Blossom) | When you attach a file | `https://`; location, date and camera details are removed from pictures first |

Because pictures and link previews are fetched when a note is shown, the
author of a note can learn the IP address of someone who reads it, by
pointing it at a server they run.

### Local surface

- **A Unix socket**, `$XDG_RUNTIME_DIR/cosmic-ext-applet-avestruz.sock`, takes
  one command: open or close the popup. It is reachable by other processes
  running as your user.
- **Two processes.** The button in the panel starts the window as a child
  and they exchange two things over a pipe: "toggle", and whether there is
  something unread.
- **Files.** The event store
  (`$XDG_DATA_HOME/cosmic-applet-avestruz/events`) holds public events and
  your encrypted drafts. Settings live in COSMIC's config store. Sound
  being played, or a video you asked to have fetched whole, is kept in a
  temporary file under `~/.cache` until something else plays. None of
  these contains a key.
- **Logs** go to the systemd journal, through `cosmic-panel`. Keys and
  bunker addresses are not logged.

### Threat model

Designed to protect against:

- **remote attackers:** there is nothing to connect to;
- **forged events:** every event's signature is checked before it is
  used, and a repost is only shown if the note it carries is the one its
  author signed;
- **hostile notes, profiles and pages:** nothing in them is run; a link
  with a label shows the host it really goes to; parsing is fallible
  throughout, production code may not `unwrap`, `expect`, `panic!` or
  index out of bounds (enforced by clippy), and the parsers of notes, link
  previews, relay information, attached files and YouTube links are
  fuzzed;
- **being steered at your own network:** a relay address that someone
  else supplies is refused if it is on your machine or network;
- **credentials leaking** through files, logs or the repository.

Assumed trusted:

- **other processes running as your user.** They can read an unlocked
  keyring, use the socket, and read the event store. A desktop session
  offers no boundary between them.
- **your remote signer**, if you use one, and your **desktop's Secret
  Service**;
- **the decoders.** Pictures are decoded by the `image` crate, and videos
  and sound by the GStreamer plugins installed on your machine. A flaw in
  one of them is reachable by a file a note points to; video and sound
  only once you press play;
- **physical access** to the machine.

Relays are trusted to deliver events, not to tell the truth: what they
send is checked against its signature.

### If you think your key is compromised

A Nostr key cannot be changed: whoever has your `nsec` can sign as you.

1. Sign out in **Settings**, or remove the stored secret directly:
   `secret-tool clear service cosmic-applet-avestruz`.
2. If you signed in with a bunker, revoke Avestruz's client key at the
   signer. Your own key was never on this machine.
3. If you signed in with an `nsec`, treat that identity as lost and move
   to a new key.
4. Report how it happened, as described above.

## Supply chain and releases

- **Code.** Rust, with one `unsafe` block (setting an environment variable
  at startup). `just check` runs clippy with warnings as errors,
  `cargo-deny` licence checks and `cargo audit`. CodeQL and
  [OpenSSF Scorecard](https://scorecard.dev/viewer/?uri=github.com/glima/avestruz)
  run in CI.
- **Dependencies.** `Cargo.lock` is committed, and Dependabot proposes
  Cargo and GitHub Actions updates. Advisories that cannot be acted on
  here are listed, each with its reason, in `osv-scanner.toml`.
- **CI.** Workflows default to read-only tokens and grant write access per
  job. Actions are pinned by commit SHA. The one exception, the SLSA
  generator, is pinned by tag, because its verifier derives the builder
  identity from it.
- **Releases.** Every release ships a `SHA256SUMS` file and two provenance
  attestations covering every package: GitHub build provenance
  (`provenance.sigstore`) and SLSA level 3 provenance
  (`multiple.intoto.jsonl`), both signed keylessly with Sigstore. The
  Fedora COPR packages are built from the release's source RPM, which is
  one of the files those cover.

### Verifying a download

```sh
# Check the file against the published checksums
sha256sum --check --ignore-missing SHA256SUMS

# GitHub build provenance (needs the GitHub CLI)
gh attestation verify cosmic-ext-applet-avestruz-x86_64.tar.gz --repo glima/avestruz

# SLSA provenance (needs slsa-verifier)
slsa-verifier verify-artifact cosmic-ext-applet-avestruz-x86_64.tar.gz \
  --provenance-path multiple.intoto.jsonl \
  --source-uri github.com/glima/avestruz \
  --source-tag v0.1.1
```

Replace the file name and tag with the ones you downloaded.
