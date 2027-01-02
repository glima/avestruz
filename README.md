# <img src="resources/icon-badge.svg" width="36" align="absmiddle" /> Avestruz

[![CI](https://github.com/glima/avestruz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/glima/avestruz/actions/workflows/ci.yml?query=branch%3Amain)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/glima/avestruz/badge)](https://scorecard.dev/viewer/?uri=github.com/glima/avestruz)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/17317/badge)](https://www.bestpractices.dev/projects/17317)
[![Codecov](https://codecov.io/gh/glima/avestruz/graph/badge.svg)](https://codecov.io/gh/glima/avestruz)
[![GitHub Release](https://img.shields.io/github/release/glima/avestruz.svg)](https://github.com/glima/avestruz/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/glima/avestruz/total?label=downloads)](https://github.com/glima/avestruz/releases)
![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)
[![Tip limachaves@strike.me with Lightning](https://img.shields.io/badge/tip-lightning-F7931A?logo=lightning&logoColor=white)](https://strike.me/@limachaves/)

<p align="center">
  <b><a href="https://glima.github.io/avestruz/">Website</a></b> ·
  <b><a href="https://glima.github.io/avestruz/doc/">Documentation</a></b> ·
  <b><a href="https://github.com/glima/avestruz/releases">Releases</a></b>
</p>

A [Nostr](https://github.com/nostr-protocol/nostr) client that lives in the
[COSMIC™](https://system76.com/cosmic) desktop panel: a panel button, and a
popup that holds the whole client, drawn by the GPU.

Inspired by [Vega](https://github.com/hoornet/vega),
[Jumble](https://github.com/CodyTseng/jumble),
[Amethyst](https://github.com/vitorpamplona/amethyst) and
[Maré Player](https://github.com/glima/mare-player).
It is pure Rust on libcosmic: no webview, no Tauri.

<p align="center">
  <img src="resources/screenshot_applet.png" alt="The Avestruz popup: the feed, with a video playing in a note and link previews under others" width="360" />
</p>

## Features

- **Panel applet** — a button in the panel opens a popup that holds the whole client, as tall as the screen has room; Escape or a click outside closes it, and drafts and your place are kept. A setting keeps it open over other windows until you dismiss it.
- **Signing in** — with an `nsec`, an `npub` (read-only) or a `bunker://` remote signer (NIP-46); secrets are stored only in the system keyring.
- **The feed** — the notes, reposts and highlights of the people you follow, newest first, as **Notes**, with **+ Replies**, or only their **Articles**; older ones load as you scroll, at once where they were read before.
- **From the keyboard** — every list is read and acted on with single keys (`j`/`k`, Enter, `r`, `R`, `l`, `z`, `b`, `a`, `c`, `s`, `n`, `p`…), every view pages with Page Down and Page Up, and Shift with an arrow to the side goes between **Notes**, **+ Replies** and **Articles**; `?` shows them all.
- **Global shortcut** — bind `cosmic-applet-avestruz --toggle` to a desktop shortcut to open and close the popup from anywhere. With the popup kept open, the shortcut first brings the keyboard back to it.
- **Nostr links** — a `nostr:` link opened anywhere on the desktop, in a browser or with `xdg-open`, opens in Avestruz: the person, note, article or listing it names.
- **Stable scroll position** — the timeline never moves on its own: new notes wait behind a button, the note you are reading stays put when others turn up around it, and the popup reopens where you left it.
- **Long notes** — cut after six hundred characters, with **Show more** and **Show less** where the note is.
- **Relays** — Avestruz uses the relays your own relay list names (NIP-65), and fetches other people's notes from the relays they publish to (the outbox model).
- **Threads** — a click on a note opens its conversation, each reply indented under the note it replies to. If your account names a trust provider (NIP-85), replies from people outside your network start folded to one line, to be clicked open, there and among your notifications.
- **Profiles** — picture, banner, name and the short name beside it (`@name`) or else their website, a verified NIP-05 name, website and Lightning address each after its sign, bio, how many people they follow and how many relays they list, the apps they recommend (NIP-89), and their notes. Beside their picture: their key as a QR code for another device to scan (`nostr:npub1…`, NIP-21), with the key to copy; **Zap**, for whoever gives a Lightning address; and Follow. The bio is read as a note is: people it names show by name, and a note, an article, a website or an app it gives the address of shows as its card. A click on the picture shows it enlarged; one on how many they follow lists them; one on how many relays shows which, and what each is for; one on a recommended app shows its card. A banner that moves (a GIF, an animated WebP or PNG) moves, as the picture does.
- **Following** — Follow and Unfollow, on a profile and among the people a search found; your contact list is never overwritten if it could not be loaded first.
- **Settings** — the size of notes' text, whether the popup stays open when you click elsewhere, whether your notes say they were written with Avestruz (a `client` tag, NIP-89; off by default), which dictionary spelling is checked against, how long other people's notes are kept, whether to check for a newer release (once per start, asking GitHub; on by default), how much is logged, and signing out; with the version that is running and a link to the source.
- **Your relays** — a page for the outbox, inbox, direct-message, search, indexer, trusted and blocked relays (NIP-65, NIP-51), with what each relay says of itself (NIP-11).
- **Local store** — every event fetched from relays is kept in one local database, which is what lists are read from first; other people's notes are deleted from it after a month, or after the time you set.
- **Built-in relay** — a relay inside Avestruz, over that same store, that nothing else can connect to; your drafts are saved through it, encrypted (NIP-37).
- **Search** — people, notes and articles, through the account's search relays (NIP-50); an address, a NIP-05 name or a relay typed there is opened.
- **Writing** — notes, replies and quotes, with a **Preview** of what is written, drafts that outlast a restart, and a **Cancel** that keeps nothing. Text pasted from a web page can go out as a highlight of that page (NIP-84), with what you write as your comment. Spelling is checked against the Hunspell dictionary the system has for its language, if it has one: misspelt words are marked, and Ctrl+. or a right click on one offers corrections. A colon and the start of an emoji's name (`:ta`) offers the emoji, and an at sign and the start of a person's (`@fi`) offers who to mention, those you follow first. An address pasted bare (`naddr1…`, `nevent1…`, `npub1…`) goes out as what it names.
- **Attaching** — pictures, videos and sounds, from the file chooser or the clipboard, sent to the account's media servers (Blossom). A picture goes with its blurhash, for whoever reads the note to show while it loads.
- **Metadata stripped** — location, date and camera details (EXIF, GPS, XMP) are removed from a picture before it is uploaded; and location, camera and title are wiped from an MP4 or QuickTime video (its date, and a location kept as a track of its own, are not).
- **Media servers** — a page for the account's Blossom server list (BUD-03); none is built in.
- **Replies, reposts, reactions and zaps** — counted under every note.
- **Who reacted** — right-click a count to see who reposted, reacted or zapped.
- **Reacting** — with a like or any emoji (NIP-25), the ones used most offered first.
- **Emoji** — drawn in colour.
- **Reposting and quoting** — from the two arrows under a note (NIP-18).
- **Reposts in the feed** — reposts by people you follow, each note shown once, at the time it was reposted, naming everyone you follow who reposted it; a repost is only trusted if the original author's signature checks out.
- **Highlights** — passages highlighted by people you follow (NIP-84), with their source; and your own, of what you paste from the web.
- **Classified listings** — things offered for sale or hire (NIP-99) by people you follow, and listings a note links to, shown as a card with what is asked and where; opened, the whole listing with its pictures and the comments under it. Nothing is bought here.
- **Magazines and ebooks** — a magazine, an issue of one and an ebook ([NIP-PS](https://github.com/nostr-protocol/nips/pull/2581), a draft that Ditto reads) published by people you follow, and those a note links to, shown as a card that says which it is, who wrote it and what its file is; opened, with its cover, what its event says, and a line that opens the PDF or EPUB in the browser.
- **Websites on Nostr** — a static site kept on Nostr (NIP-5A), or a snapshot of one, shows as a card: in the feed when someone you follow publishes it, and under a note that names it. Pressing the card, or Space on the marked note, opens the site in your browser, on the first of the hosts that serve such sites that has it.
- **Live streams** — a live stream a note names by its address (NIP-53) shows as a card: its picture, what it is called and about, and whether it is on, with how many are watching and how long ago it started, or yet to start, or over. Pressing the card of one that is on, or Space on the marked note, plays the stream where the card is, in the player videos have, with no seeking: there is nowhere else in a live stream to be. One that is over plays what was kept of it, if its event says where that is. Streams sent out as HLS playlists are played; one whose pictures and sound come as separate playlists that don't line up in time says it is not starting.
- **Apps** — an app a note names by the address in which it says what it is (NIP-89) shows where it was named, as a card laid out like a profile: its banner and picture, its name, who speaks for it, what it says it is, and its categories, the kinds of event it handles, the NIPs it implements and where it runs as rounded labels. A NIP's label opens that NIP; the label that counts what didn't fit shows the rest in place; the card itself opens the app's website.
- **Articles** — long-form writing (NIP-23) by people you follow, in the feed and in a list of its own, and articles a note links to, shown as a card with picture, title and summary; opened, the whole article with its comments under it.
- **Quoted notes** — shown as cards where the note that quotes them names them, two deep.
- **Written with** — a note that names its client (the `client` tag, NIP-89) says so after its author's name: "via …". Where the client also says where it describes itself, a click on that shows its name, picture, website and what it is.
- **Notifications** — replies, mentions, quotes, reactions, reposts and verified zaps, with how many are new and a dot on the panel button. Notes from people outside your network (see Threads) are folded there too, and don't count as new.
- **Bookmarks** — private ones only (NIP-51, encrypted to the account), and a page that lists them.
- **Copying a picture** — a right click on a picture in a note puts it on the clipboard.
- **Sharing** — the chain link under a note offers a web link to it that anyone can open in a browser, to copy or to open, and its Nostr address (`nostr:nevent1…`) to paste into a note of your own.
- **Seen on** — which relays a note was seen on, listed with a click on the count; a click on one of them browses the notes that relay has.
- **Zapping** — a Lightning invoice as a QR code, to scan or copy (NIP-57); Avestruz holds no money.
- **Being zapped** — a bolt of lightning across the whole screen, from the panel button, when a verified zap comes in (`cosmic-applet-avestruz --strike` to see one).
- **Authors** — names and pictures from profiles, and a disc with an initial for whoever has no picture. A picture that moves (a GIF, an animated WebP or PNG) moves wherever it shows, while it is in view. Pictures are kept on disk, with their frames if they move, so they are not fetched again at every start.
- **Note content** — links and hashtags picked out, a site named without `https://` (`example.com`) a link all the same, previewed as one is, and text again if no host goes by that name, people mentioned shown each as a pill with their picture and name, there and in the line that stands for a note among the notifications, in the composer and under a person a search found, and pictures as wide as the row, drawings (SVG) among them, each with what the note says it looks like (its blurhash) in its place while it loads; GIFs and other animated pictures move, long ones too: those are read from their file as they play. Pictures and videos stand where they were linked, between the text before them and the text after.
- **Custom emoji** — the emoji a note, a reaction or a profile brings with it (NIP-30) show as their pictures, in the line, moving if they move: in notes, names and bios. Read only.
- **Markdown** — bold, slanted, struck out, code, headings, quotes, lists, tables and labelled links, applied only where the text is unambiguously Markdown.
- **Link previews** — a card with the picture, the title and a few words of the page a note links to, under the line that links to it; of the last two, if it links to more. A page with no picture to be shared with shows the icon of its site.
- **Posts on X** — a link to one is a card with who wrote it and how it starts; pressed, it shows all of the post where it is: what it says, its pictures, its video and the post it quotes.
- **Stacker News** — a link to an item there is a card with the sats put into it, its territory, its title, who posted it, how many comments it has and what it links to; pressed, it shows all of the item where it is: the link it is about, which opens that page, what it says, its poll, and its first comments. Read only.
- **Videos** — played where they are, in the note's row, through GStreamer, with sound, seeking, ten seconds back and thirty on, and speed. One that comes without a picture of its own shows its first before it plays, or one a little way in if that is blank, taken when it comes into view and kept on disk; a spinner turns where the play button will be while a video's picture is on its way. One that was not played to its end plays on from where it was left the next time, after a restart too; that is kept for as long as notes are.
- **YouTube videos** — played in the same player, through yt-dlp.
- **Video events** — videos posted as a thing of their own (NIP-71) by people you follow, and those a note quotes, shown where a note would be: the title, what is said of it, and the video, which plays in its row; opened, with the comments under it.
- **Sound** — audio files linked in a note play in its row, with the same controls as a video, and go on from where they were left as a video does.
- **A picture of the popup** — Ctrl+Shift+S saves one to the pictures folder.

Each feature is described in detail, with its limits, which servers it
contacts and where its code lives, in the guide's
[features page](https://glima.github.io/avestruz/doc/cosmic_applet_avestruz/guide/features/)
(`guide::features`).

## Installing

| Your system | Install from | Updates |
|---|---|---|
| Fedora 44 or 45 | [COPR](#fedora-copr) | With your system updates |
| Debian, Ubuntu, Pop!_OS | The `.deb` of a [release](https://github.com/glima/avestruz/releases/latest) | Install each new release |
| Other RPM distributions | The `.rpm` of a release | Install each new release |
| Any other distribution | The tarball of a release | Install each new release |
| Anything, or to work on Avestruz | [Source](#building) | Pull and rebuild |

A release has a `.deb` and an `.rpm` for x86_64 and aarch64, and a
tarball of the same files for anything else, with their checksums
(`SHA256SUMS`). The packages name what the applet needs to run, and
recommend the GStreamer plugins most videos are decoded with and yt-dlp
for YouTube; what yt-dlp itself needs to read YouTube is said under
[Building](#building). Once installed, add **Avestruz** to the panel
from COSMIC Settings → Desktop → Panel → Applets.

### Fedora (COPR)

The [COPR repository](https://copr.fedorainfracloud.org/coprs/limachaves/avestruz/)
has packages for Fedora 44 and 45, x86_64 and aarch64, built from each
release's sources with Fedora's own toolchain. They are for DNF-managed
systems, not the immutable editions. If `dnf copr` is unavailable,
install `dnf5-plugins` first (`dnf-plugins-core` for DNF4).

```sh
sudo dnf copr enable limachaves/avestruz
sudo dnf install cosmic-applet-avestruz
```

Updates arrive with normal system updates (`sudo dnf upgrade`). What most
videos are encoded in is decoded by RPM Fusion's `gstreamer1-libav`, which
COPR can't name. For how the packages are made and published, see the
[maintainer guide](packaging/rpm/README.md).

## Building

Dependencies are those of any libcosmic application (a Rust toolchain,
`libxkbcommon`, Wayland development files), D-Bus's development files
(`libdbus-1-dev` on Debian and its kin, `dbus-devel` on Fedora, `dbus` on
Arch), GStreamer's development files
(`libgstreamer1.0-dev` and `libgstreamer-plugins-base1.0-dev` on Debian and
its kin, `gstreamer1-devel` and `gstreamer1-plugins-base-devel` on Fedora,
`gstreamer` and `gst-plugins-base` on Arch), plus a Secret Service provider
at run time (gnome-keyring, KWallet) for signing in with an `nsec` or a
bunker address, and the [Public Suffix List](https://publicsuffix.org/)
(`publicsuffix` on Debian and its kin, `publicsuffix-list` on Fedora and
Arch), which the tests read too: it tells a site named in a note without
`https://` from two words with a full stop between them, and without it
no such name is a link.

Videos play with whatever GStreamer plugins are installed. The good, bad
and libav sets (`gstreamer1.0-plugins-good`, `gstreamer1.0-plugins-bad`,
`gstreamer1.0-libav`, or what your distribution calls them) cover fetching
over `https` and the formats notes commonly link to; live streams are
read by the bad set's `hls` plugin. Without them the
applet runs all the same, and a video says why it can't be played.
The sound files notes link to are played by the same plugins.

YouTube videos take [yt-dlp](https://github.com/yt-dlp/yt-dlp) at run
time, on the `PATH` the panel runs with, and yt-dlp these days takes a
JavaScript runtime to read YouTube (its
[EJS page](https://github.com/yt-dlp/yt-dlp/wiki/EJS) says how). If
`yt-dlp --get-url 'https://www.youtube.com/watch?v=…'` prints an address
in a terminal, the video plays here. An applet does not have a shell's
`PATH`, so a runtime that a version manager puts on it has to be named by
its full path in yt-dlp's configuration. `just install` sees to that for
whoever installs, and `just yt-dlp-setup` does it alone: if your yt-dlp
configuration names no runtime, the first found of deno, node, bun and
quickjs is added to it by its full path (`--js-runtimes node:/…/node`),
and, unless your yt-dlp came with its solver scripts, so is
`--remote-components ejs:github`, which lets it fetch them from its own
releases. Nothing that is already there is changed, and what was added
is said. Installing into a `rootdir`, as a package does, leaves it out.
Keep yt-dlp current: one that worked last month may not this month, and
a distribution's package can be weeks behind
(`yt-dlp -U` updates one installed from its releases).

Emoji in colour take an emoji font whose colour glyphs are bitmaps. Where
the system's are gradients (`fc-list | grep -i emoji` names a file called
`COLRv1`), `just emoji-font-setup` fetches the bitmap build of Noto Color
Emoji from [its project](https://github.com/googlefonts/noto-emoji) (SIL
Open Font License) into `~/.local/share/cosmic-applet-avestruz/fonts/`.
Any font put there is read by Avestruz when it starts, before the
system's, and by nothing else: no other program draws anything
differently for it. Deleting the file undoes it.

```sh
just                # release build
just run            # run outside the panel: a small window holding the button
sudo just install   # binary, desktop entries, metainfo and icon under /usr; `nostr:` links and your yt-dlp set up for you; the applet on your panel swapped for the new one
just yt-dlp-setup   # only the yt-dlp part, as yourself
just restart        # only the swap: the panel starts the installed applet in place of the one it runs
just emoji-font-setup  # an emoji font that can be drawn in colour, where the system's can't
```

Once installed, add **Avestruz** to the panel from COSMIC Settings → Desktop →
Panel → Applets. Installing over an applet that is running swaps it where
it is: the one on the panel is told to end, and the panel starts the new
one in its place. The panel itself is not restarted, so what else is on it
goes on as it was.

```sh
just check          # formatting, clippy, complexity, unused dependencies, commit messages, the docs and their diagrams, licences, security advisories
just test           # unit tests
just coverage       # HTML and LCOV coverage reports, via cargo-llvm-cov
just coverage-summary  # coverage as a table in the terminal
just bloat-check    # where the binary's size goes, by crate and by function (cargo-bloat)
just stats          # lines of code, comments and blanks, by language (tokei)
just fuzz           # fuzz what reads untrusted input, a minute a target (nightly, cargo-fuzz)
just doc            # build the docs, private items included, diagrams drawn
just doc-open       # build the docs and open them in the browser
just mermaid-check  # parse the diagrams in the docs (needs Node.js, see below)
just complexity     # hold every function to a ceiling on its cyclomatic complexity (needs rust-code-analysis-cli, built from its repository)
just site           # assemble the website, with the docs under it (needs npm)
just handler        # publish what Avestruz says of itself: name, icon, website (NIP-89; needs nak and a signer)
just mirror-nostr   # push main and the tags to the repository's Nostr mirrors (NIP-34; needs nak and a signer)
```

What a change has to pass, and how its commit is written, is in
[CONTRIBUTING.md](./CONTRIBUTING.md).

### Documentation

How Avestruz is put together is written where the code is, as doc
comments, and built into pages by `just doc-open`. The way in is the
`guide` module, which has no code in it:

| Page | What it answers |
|---|---|
| `guide::features` | What it does, feature by feature, in full, and where the code of each is |
| `guide::architecture` | What the parts are, what each may know of the others, where each runs, where things are kept |
| `guide::flows` | What happens, step by step: signing in, filling the feed, publishing, bookmarking, searching, zapping |
| `guide::relays` | Which relays there are, which is asked or told what, and whose word is taken for a relay |
| `guide::protocol` | Which NIPs and kinds are spoken, and where in the code each is |
| `guide::decisions` | What was decided and why, the rules everything keeps to, and what is not there yet |
| `guide::testing` | How it is tested, what is not, and every test by name |

The documentation as it is on `main` is published at
<https://glima.github.io/avestruz/doc/>, and the guide at
<https://glima.github.io/avestruz/doc/cosmic_applet_avestruz/guide/>.

The diagrams are Mermaid, written in the doc comments as code blocks.
`just doc` has rustdoc put a small script in each page
(`docs/rustdoc-header.html`) that draws them in the browser, in the
page's theme; a click on one shows it large. Mermaid itself is loaded
from a CDN when a page with a diagram is opened, so the diagrams need a
network the first time; without one, and under plain `cargo doc`, each
shows as the text it was written as.

rustdoc builds a diagram that doesn't parse without a word. `just
mermaid-check` parses them all, with the same Mermaid release the pages
load, and is part of `just check` where Node.js and its packages are
there:

```sh
npm ci --prefix tools/mermaid-check
```

The list of tests in `guide::testing`, and the count of them, are
written by `build.rs` from the sources each time the crate is built.

### Viewing logs

As an applet, Avestruz logs to the journal through cosmic-panel:

```sh
journalctl --user -f | grep cosmic-applet-avestruz
```

How much it logs is chosen in its settings (the cog above the feed), kept
between runs, and changes at once. `RUST_LOG`, when set, has the say instead
(`RUST_LOG=debug just run`).

## Where things are kept

| What | Where |
| --- | --- |
| Settings (relays, which account is signed in, the size of notes' text, whether lists show replies, whether the popup stays open, whether notes name the client, how long notes are kept, whether a newer release is checked for, how much is logged) | COSMIC config, `io.github.cosmic-applet-avestruz` |
| The emoji reacted with, how often and when last | The same |
| An account's secret key, or the way to its remote signer | The system keyring, service `cosmic-applet-avestruz`, under the account's `npub` |
| The key a remote signer knows Avestruz by | The same, under `bunker-client:` and the signer's public key |
| Events received from relays | `~/.local/share/cosmic-applet-avestruz/events` (LMDB) |
| Which stretches of a list of notes the event store holds in full, so they are not fetched again | `covered.json`, inside the event store's directory |
| Who your trust provider had no card for when it was last asked (kept 30 days) | `unranked.json`, inside the event store's directory |
| How far in each video or sound was when it was left (kept as long as notes are; the addresses are kept as hashes) | `watched.json`, inside the event store's directory |
| Drafts | The event store, encrypted, as that relay took them |
| The draft of a new note, when that relay could not be given it | `~/.local/share/cosmic-applet-avestruz/draft.txt` |
| Fonts of the applet's own, if any were put there | `~/.local/share/cosmic-applet-avestruz/fonts/` |
| Avatars and custom emoji, as they are shown (fresh for 7 days, kept for 30, 64 MiB at the most; safe to delete) | `~/.cache/cosmic-applet-avestruz/avatars/` |
| When each account last looked at its notifications | COSMIC config, with the settings |
| Pictures of the popup, taken with Ctrl+Shift+S | The pictures folder, as `avestruz-<date>_<time>.png` |

## Project Structure

```
src/
├── nostr/          # Relay client and LMDB event store, the account and its key, feed, thread, contact list, bookmarks, notifications, the account's relay lists and what relays say of themselves, which relays other people are read from (outbox), search, media servers (Blossom), the relay it runs itself, drafts, what the store lets go of, composing, engagement (replies, reposts, reactions, zaps), which relays a note was seen on, share links, zaps, NIP-05 names, note content, Markdown and models
├── guide/          # Documentation only: architecture, flows, relays, protocol, decisions, testing
├── handlers/       # Message handlers: auth, feed, thread, profile, compose, engagement, notifications, bookmarks, relays, media (media servers, attaching), search, zap, keys (the keyboard on a list), images, previews, video, share, screenshot, navigation, settings, store, via (what a client says of itself)
├── views/          # UI views
│   ├── components/ # Reusable components: VirtualList (what the lists scroll in), the scroller and its place, note row, notification row, quoted note, link preview, video box, picture, table, the reaction menu, menus, the mark of the row the keyboard is at, avatar, badge, card, chip, QR code, media placeholder, status line, icons
│   └── *.rs        # Popup, login, feed, thread, profile, notifications, bookmarks, search, compose, zap, relays, media servers, settings, what the keys do
└── *.rs            # App model, the button in the panel (and the line between it and the window), state, messages, config, drafts, http, media (a file to attach: its kind, a picture without what it says beside the picture, and a video with that wiped), blurhash (what stands for a picture until it is there, read and written), images (fetching and keeping pictures), vector (drawings, read and drawn as pixels), playing (a long picture that moves, read from its file as it plays), spelling (which words the system's dictionary does not have, and what they may have been meant to be), previews (what linked pages say of themselves), video (playing the videos notes link to, and taking a picture of one that brings none), partial (a file on the web read a part at a time, with a most to what is fetched), youtube (which links are YouTube videos, and asking yt-dlp for one), x_post (which links are posts on X, and reading what X says of one), stacker_news (which links are items on Stacker News, and reading what it says of one), emoji (which there are, and which are used), fonts (the applet's own), requests (what views ask to be fetched), screen (how tall it is), links, logging, helpers, i18n
build.rs            # Writes the list of tests the docs show
i18n/               # What the interface says, by language (Fluent)
resources/          # The icon, the desktop entry, the metainfo, the screenshot
site/               # The website, and the scripts that make its scene
packaging/          # The Fedora source package COPR builds from, and how it is published
.github/            # What GitHub runs: the checks and tests on every push, code scanning, dependency updates, the website, and a release for every `vX.Y.Z` tag
fuzz/               # The fuzz targets, a crate of their own (cargo-fuzz)
docs/               # The script that draws the docs' diagrams
tools/              # Parsing the diagrams in the doc comments (mermaid-check), the ceiling on how tangled a function may be (complexity), and the scripts `just` runs (setting up yt-dlp and the emoji font, swapping the running applet)
```

## Key Dependencies

| Crate | Purpose |
|---|---|
| [libcosmic](https://github.com/pop-os/libcosmic) | COSMIC application framework |
| [nostr-sdk](https://github.com/rust-nostr/nostr) | Nostr protocol, relay pool, and the relay Avestruz runs itself |
| [tokio-tungstenite](https://crates.io/crates/tokio-tungstenite) | The WebSocket that relay is spoken to over, inside the process |
| [nostr-lmdb](https://github.com/rust-nostr/nostr) | Local event store |
| [nostr-connect](https://github.com/rust-nostr/nostr) | Signing, encrypting and decrypting through a remote signer (NIP-46) |
| [reqwest](https://crates.io/crates/reqwest) | Fetching avatars, images and the pages notes link to, asking Lightning addresses, sending files to media servers |
| [sha2](https://crates.io/crates/sha2), [base64](https://crates.io/crates/base64) | What a file is known by on a media server, and how the authorization to send it is put in a header |
| [html5gum](https://crates.io/crates/html5gum) | Reading the head of a linked page for its preview |
| [image](https://crates.io/crates/image) | Decoding pictures |
| [gstreamer](https://crates.io/crates/gstreamer), gstreamer-app, gstreamer-video | Playing the videos and the sound notes link to |
| [qrcode](https://crates.io/crates/qrcode) | The QR code of an invoice |
| [emojis](https://crates.io/crates/emojis) | Every emoji there is, by group and by name, to react with |
| [jiff](https://crates.io/crates/jiff) | The date in the name of a picture of the popup, and the time on log lines |
| [keyring](https://crates.io/crates/keyring) | System credential storage |

## License

[MIT](LICENSE)

