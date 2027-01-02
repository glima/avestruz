// SPDX-License-Identifier: MIT

//! What Avestruz does, feature by feature, as whoever uses it sees it,
//! and where the code of each is. Documentation only.
//!
//! The README names each of these in a line. Here is the rest of it: what
//! each does as whoever uses it sees it, and how far it goes. Under each
//! is where its code is, whose own documentation says how it is done and
//! why. How the pieces go together is in [`crate::guide::architecture`]
//! and [`crate::guide::flows`]; what is not there, and what is not meant
//! to be, is in [`crate::guide::decisions`].
//!
//! 1. [Panel applet](#panel-applet)
//! 2. [Signing in](#signing-in)
//! 3. [The feed](#the-feed)
//! 4. [From the keyboard](#from-the-keyboard)
//! 5. [Global shortcut](#global-shortcut)
//! 6. [Stable scroll position](#stable-scroll-position)
//! 7. [Long notes](#long-notes)
//! 8. [Relays](#relays)
//! 9. [Threads](#threads)
//! 10. [Profiles](#profiles)
//! 11. [Following](#following)
//! 12. [Settings](#settings)
//! 13. [Your relays](#your-relays)
//! 14. [Local store](#local-store)
//! 15. [Built-in relay](#built-in-relay)
//! 16. [Search](#search)
//! 17. [Writing](#writing)
//! 18. [Attaching](#attaching)
//! 19. [Metadata stripped](#metadata-stripped)
//! 20. [Media servers](#media-servers)
//! 21. [Replies, reposts, reactions and zaps](#replies-reposts-reactions-and-zaps)
//! 22. [Who reacted](#who-reacted)
//! 23. [Reacting](#reacting)
//! 24. [Emoji](#emoji)
//! 25. [Reposting and quoting](#reposting-and-quoting)
//! 26. [Reposts in the feed](#reposts-in-the-feed)
//! 27. [Highlights](#highlights)
//! 28. [Quoted notes](#quoted-notes)
//! 29. [Notifications](#notifications)
//! 30. [Bookmarks](#bookmarks)
//! 31. [Browsing bookmarks](#browsing-bookmarks)
//! 32. [Copying a picture](#copying-a-picture)
//! 33. [Share links](#share-links)
//! 34. [Seen on](#seen-on)
//! 35. [Zapping](#zapping)
//! 36. [Authors](#authors)
//! 37. [Note content](#note-content)
//! 38. [Markdown](#markdown)
//! 39. [Link previews](#link-previews)
//! 40. [Videos](#videos)
//! 41. [YouTube videos](#youtube-videos)
//! 42. [What is asked of whom](#what-is-asked-of-whom)
//!
//! # Panel applet
//!
//! a button in the panel opens the popup. A view with a
//! long list in it, as the feed is, makes the popup as tall as the screen
//! it opens on has room: all of it, but the panel and a gap at either
//! end. A view with little in it makes it as tall as that. How much room
//! the screen has is asked of the compositor when the client starts and
//! each time the popup opens, so a display plugged in or out is taken up
//! the next time. Escape closes the popup, as a click outside it
//! does, and nothing in it is lost for that; with a menu open, it puts the
//! menu away first.
//!
//! Where the desktop blurs what is behind a window, the compositor is
//! told to blur behind the popup and not behind the four bits of its
//! surface outside its round corners, where what was blurred showed as a
//! smudge ([`handle_surface_sized`](crate::state::AppModel::handle_surface_sized)).
//!
//! **Keep the window open**, in the settings, has the popup stay where it
//! is when something else is clicked: over the other windows, as before,
//! and without the keyboard until it is clicked again, so that the keys
//! go to whatever is being worked in. It then closes only when told to:
//! by Escape while it has the keyboard, by its button in the panel, or by
//! the key that opens it. That key, pressed while the popup is open
//! without the keyboard, gives it the keyboard back and leaves it open;
//! pressed again, it closes it
//! ([`handle_shortcut_pressed`](crate::state::AppModel::handle_shortcut_pressed)).
//! While it has the keyboard, a popup that is kept open has an outline,
//! as the window that has the keyboard has: it is no window, and the
//! desktop draws it none. It is in the colour of the desktop's own: the
//! one chosen for the window hint, or the accent if none was. The outline
//! is over what the popup shows and takes no room.
//! It is off unless turned on.
//!
//! Where: [`crate::handlers::navigation`], [`crate::button`], [`crate::screen`].
//!
//! # Signing in
//!
//! with an `nsec` (full access), an `npub` (read-only) or a
//! `bunker://` address (full access through a remote signer, NIP-46, where
//! the key stays). What is secret is kept in the system keyring (Secret
//! Service) and nowhere else: the `nsec`, or the bunker's address, and the
//! key each remote signer knows Avestruz by. That key stays the same for a
//! signer, signing out included, so a signer that only answers clients it
//! was told about is told once: when it turns a sign-in down, Avestruz shows
//! the key to authorize there (for `nak bunker`, `--authorized-keys`).
//!
//! Where: [`crate::nostr::account`], [`crate::handlers::auth`].
//!
//! # The feed
//!
//! what the people the account follows (its contact list)
//! post, newest first: their notes, what they repost and the passages
//! they highlight (see **Reposts in the feed** and **Highlights**), in a
//! scroller that only ever builds the notes on screen. What was seen
//! before shows at once from the local event store; scrolling towards the
//! end fetches older notes. At the top, **Notes** shows the notes that
//! start a conversation, with the reposts and the highlights;
//! **+ Replies** shows those with the replies among them; and
//! **Articles** shows the articles alone (see **Articles**). The choice
//! is kept, and holds for the notes on a profile too. Comments (kind
//! 1111, NIP-22), which answer what is not a text note, count as replies.
//! Articles are few among many notes, so they are asked for by
//! themselves, as a list of their own: the first time they are chosen,
//! or left, each list is a new one, from the event store first. The list
//! that showed is kept aside, and comes back at once and as it was left
//! when its choice is made again: its notes, what waited, and for the
//! feed how far it was read. The relays are then asked what is new, which
//! waits to be asked for as ever.
//!
//! Where: [`crate::nostr::feed`], [`crate::handlers::feed`], [`crate::views::components::virtual_list`].
//!
//! # From the keyboard
//!
//! in the feed, in a thread, among the notes of a
//! profile, the bookmarks, the notes a search found, and what the account
//! is told of:
//!
//! | Key | What it does |
//! |---|---|
//! | `j` | The next note: marked, and put at the top of what is in view |
//! | `k` | The one before |
//! | Home | The very top, and its first note |
//! | Page Down, Page Up | A page down what is on show, and up: most of what is in view, in any view that scrolls, the settings and the like too |
//! | Enter | Open the marked note: its thread; a folded answer in a thread, in full |
//! | `y` | Offer the ways to share the marked note: the arrows up and down choose one, Enter takes it, Esc puts them away |
//! | Space | Play the marked note's video, or hold it. It is for the first thing the note links to, pictures apart: a live stream that is on is played as a video is; if that is not a video, it is opened in the browser, a website kept on Nostr as a click on its card opens it |
//! | → and ← | Show more of the marked note, a step at each press: all of it, if it is a long one, and then all that each card under it has to show, top to bottom (an app, a post on X, an item on Stacker News; those of a note it quotes too). And less again, back through the same, the last first |
//! | Shift+→ and Shift+← | Above the feed or a profile's notes: the choice beside the one made, of **Notes**, **+ Replies** and **Articles**, as a click on it. They go round: after the last is the first |
//! | `h` or Backspace | Back, as the arrow at the top left does: out of a thread, a profile, the settings |
//! | Backspace | Out of the composer too: at once with nothing written, and with something written only after asking whether to keep it as a draft (Enter), discard it (Backspace again) or go on writing (Escape). In the text it rubs out as it does anywhere, and leaves once there is nothing left to rub out and it has been let go |
//! | `c` | Write a new note |
//! | `r` | Reply to the marked note |
//! | `R` | Repost or quote the marked note: its menu opens, the arrows up and down choose which, and Enter does it |
//! | `l` | React to the marked note: what to react with opens, with the like marked; the arrows to the side choose, and Enter does it. The last choice is every emoji there is: type to find one, and Enter takes the first found |
//! | `z` | Zap the marked note |
//! | `b` | Bookmark the marked note, or take its bookmark off |
//! | `B` | Show the bookmarks |
//! | `s` | Search: a page to search on, with the keyboard where the search is typed |
//! | `n` | Show the notifications |
//! | `p` | Show your own profile |
//! | `a` | Show the profile of the marked note's author, as a click on their picture does: of a reposted note, who wrote it; of a reaction, a repost or a zap in the notifications, who did it |
//! | `.` | Show the notes that wait, as the button over the list does |
//! | `?` | Show what the keys do |
//! | Ctrl+P | In the composer: what is being written as it will show, and back to writing it |
//! | Alt+B, Alt+F | In the composer: back a word, forward a word |
//! | Alt+Backspace, Ctrl+Backspace, Ctrl+W | In the composer: rub out the word before the cursor |
//! | Alt+D, Ctrl+Delete | In the composer: rub out the word after the cursor |
//! | Ctrl+U, Ctrl+K | In the composer: rub out up to the start of the line, or up to its end |
//! | Ctrl+E | In the composer: to the end of the line |
//! | `:` | In the composer, with two letters or more of an emoji's short code after it: offers the emoji; the arrows up and down mark one, Enter or Tab takes it, Esc puts them away |
//! | `@` | In the composer, with the start of a name after it: offers who it may be, those you follow first; the same keys take one |
//! | Ctrl+. | In the composer, with the cursor in a word marked as misspelt or at its end: offers what it may have been meant to be; the same keys take one |
//! | Ctrl+Shift+S | Save a picture of the popup, as it shows, to your pictures folder (`avestruz-<date>_<time>.png`) |
//!
//! The note the keyboard is at has a short bar beside it, in the accent
//! colour, in the margin: it touches nothing of the note. It is there
//! from the first, before any key is pressed: on the note at the top of
//! what is in view, and in a thread on the note it was opened for. A
//! list keeps its mark: back from a thread, the note it was opened from
//! is marked still, and `j` goes on from there. Scrolling by hand leaves
//! the mark where it was; once it is out of view, Enter, `y` and Space
//! are for the note at the top of what is in view, and opening the popup
//! again puts the mark there. On a
//! profile, who they are is the first place, above their first note.
//! The keys are the text's where something is being typed. What the
//! keys do, and what a right click does, is listed in a view of its own,
//! which `?` opens, as **Keyboard and mouse** in the menu above the feed
//! does; and said where the
//! pointer rests on what a key does: the way back, a note's actions,
//! and the button for new notes.
//!
//! Where: [`crate::handlers::keys`].
//!
//! # Global shortcut
//!
//! `cosmic-ext-applet-avestruz --toggle` opens the
//! popup, or closes it, as a press of the panel button does, but for a
//! popup that is kept open and is behind what is being typed in, which it
//! brings the keyboard back to: it says so
//! to the client that is running, at a socket in the session's runtime
//! directory, and leaves. Bound to a key in COSMIC's Settings, under
//! Keyboard, Shortcuts, Custom shortcuts, that key opens Avestruz from
//! anywhere. In `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom`
//! the same shortcut is:
//!
//! ```ron
//! (modifiers: [], key: "F12", description: Some("Avestruz")): Spawn("cosmic-ext-applet-avestruz --toggle"),
//! ```
//!
//! A key bound this way is the desktop's, and no other application is
//! given it.
//!
//! Where: [`crate::button`], [`crate::app`].
//!
//! # Nostr links
//!
//! A `nostr:` link (NIP-21) that is opened anywhere on the desktop, in a
//! browser or with `xdg-open`, opens in Avestruz: the popup opens, if it
//! is not open, on the person, the note, the article or the classified
//! listing the link names, and a website kept on Nostr is looked for
//! and opened in the browser as from its card. It is installed as what
//! opens such links, with a desktop entry of its own, apart from the
//! applet's, which the panel runs: `cosmic-ext-applet-avestruz --open` and
//! the link, which says it to the client that is running, at the socket
//! the global shortcut is said at, and leaves. `just install` makes it
//! what opens them for whoever installs; a package does not, and where
//! another program has them since, the desktop is told otherwise, as
//! the user and not as root, with
//! `xdg-mime default io.github.glima.CosmicExtAppletAvestruz.open.desktop x-scheme-handler/nostr`.
//!
//! Only what has an address is opened so: what a link says is not
//! searched for, no relay is connected to for it, and a secret key is
//! nothing to open. With nobody signed in the popup opens on signing in,
//! and the link is not kept for after.
//!
//! Where: [`crate::button`],
//! [`handle_open_address`](crate::app::AppModel::handle_open_address),
//! [`addressed`](crate::nostr::search::addressed).
//!
//! # Stable scroll position
//!
//! what the feed shows, and how far it is scrolled, are
//! the reader's: closing the popup and opening it again changes neither.
//! The feed is looked at for new notes every minute while the popup is open,
//! every five while it is closed, and when it opens. What turned up waits
//! behind a **Show n new notes** button over the list, and nothing moves
//! until that, or Refresh, is pressed: the new notes then show, from the top.
//!
//! Where: [`crate::nostr::feed`], [`crate::views::components::scroll_position`].
//!
//! # Long notes
//!
//! a note longer than six hundred characters is cut
//! there and marked with an ellipsis. **Show more**, under what is shown
//! of it, shows the rest where the note is: the row grows down from its
//! place, and nothing above it moves. **Show less**, under all of it, cuts
//! it again; if the top of the note was scrolled out of view by then, the
//! list is scrolled back to it, so that what is left to see is the note.
//! From the keyboard, the arrow to the right shows the rest of the marked
//! note and the one to the left cuts it again.
//! The notes quoted, the pictures and the videos named past where it is
//! cut are under the text until then, and stand where they were named
//! once all of it is shown. Which
//! notes show in full is each list's own, and kept while the list is. A
//! note quoted in another stays cut: its own thread has the rest.
//!
//! Where: [`crate::nostr::content`], [`crate::state::Expanded`].
//!
//! # Relays
//!
//! the account's own relays are those its relay list
//! (NIP-65, kind 10002) says it writes to, eight of them at most. They are
//! asked about everything, and what the account writes goes to them. The
//! relays the config names are where an account is until then: where its
//! lists are looked for, and what it reads and writes with while it has no
//! relay list, or none of whose relays connects. Once one of its own is
//! connected they stand down, neither asked nor written to, and are hung
//! up on; except those on this machine or this network, which no relay
//! list would name and which stay in use. Other people are read where they
//! write as well (the outbox model): the relay lists of the people followed
//! are asked for, kept in the event store and asked for again after an
//! hour, and the relays they name are asked for those people's notes beside
//! the account's own. Not all of them: each person from two relays, the
//! account's own counting, and the relays that have the most people first,
//! twenty at most for one question. The same goes for a profile and the
//! notes on it, for a quoted note whose address says who wrote it or which
//! relay has it, and for
//! a thread, which is asked of the relays of whoever wrote the note opened
//! and of the first few people it names, where they write and where they
//! read. A relay somebody else names, in a relay list or in the address
//! of a note, is connected to only if it is
//! encrypted (`wss`) and on the open internet: not one on this machine or
//! this network, and no onion service. It gets two seconds to connect and
//! six to answer; one that doesn't is left alone for ten
//! minutes, so that nothing waits for it twice, and one that says no for
//! as long as the applet runs. Such a connection is closed
//! after two minutes with nothing asked, and the relay forgotten after
//! fifteen.
//!
//! Where: [`crate::guide::relays`], [`crate::nostr::outbox`].
//!
//! # Threads
//!
//! a click on a note opens its conversation: the note in full,
//! the notes it answers above it and the answers to it below, each set in
//! under the one it answers. A click on another note of the thread, or on a
//! reference to a note in what someone wrote, opens that note's thread over
//! it; Back returns to where one was, in the thread or the feed. A comment
//! opens the comments around it, under what they are about when that is an
//! event: shown as its text, whatever kind of thing it is.
//!
//! An account that names a provider of trust scores (NIP-85) has a
//! network: itself, those it follows, and whoever the provider ranks
//! high enough. An answer from outside it shows **folded**: one line
//! with who wrote it, "Outside your network", and how many answers are
//! under it, and nothing of what it says; a click, or Enter with
//! the keyboard at it, shows it in full. The note the thread was opened
//! for is never folded, nor what it answers, nor anything whoever
//! started the thread wrote, nor an answer that somebody in the network
//! answered. Without such a provider nothing is folded. The settings say
//! which provider there is.
//!
//! An answer by somebody the provider was never asked about shows when
//! it has answered, folded or in full: not before, to be folded a
//! moment later. Whoever it had no card for is remembered from one run
//! to the next, for a month, and their answers are folded from the
//! start.
//!
//! Where: [`crate::nostr::thread`], [`crate::nostr::trust`],
//! [`crate::handlers::thread`],
//! [`folded_reply`](mod@crate::views::components::folded_reply).
//!
//! # Profiles
//!
//! a note's author, by their picture or name, and the
//! account's own picture above the feed, open a profile: the picture across
//! its top, which moves if it is one that does (a GIF, an animated WebP
//! or PNG), who they are, what they say of themselves, and under that
//! their notes. A note there opens its
//! thread, and Back returns to the profile where it was left.
//!
//! Their own picture stands over the foot of the picture across the
//! top, half on it and half under it, with a ring of the page's ground
//! around it; where a profile has no picture across the top, it stands
//! at the start of a line. At the other side, under the picture across
//! the top, is what can be done about them: a button that shows their
//! key as a code, **Zap** if they give a Lightning address and the
//! profile is not the account's own (see [Zapping](#zapping)), and
//! **Follow** or **Unfollow**. Then their name, and under it the short
//! name they go by beside it, as `@name`, where their profile gives one
//! that is not the name shown over again; or else their website. Under
//! those is a line of where they are to be had, each after a sign of
//! what it is: the name at a domain they give as theirs (NIP-05), which
//! shows only once that domain has said it is, as it is asked when the
//! profile opens; their website, which a press opens in the browser;
//! and their Lightning address. Where the popup is narrow the line goes
//! on to the next, and what is long shows by its two ends.
//!
//! Their key as a code is a QR code of a link to them (`nostr:npub1…`,
//! NIP-21), for a client on another device to scan, laid over the
//! profile as their picture enlarged is, with the key written whole
//! under it and a button that copies it. A click beside it, or Escape,
//! puts it away.
//!
//! What they say of themselves is read as what a note says is (see
//! **Note content**): whoever it names by an `npub` or an `nprofile`
//! shows by name and leads to their profile, links lead where they
//! say, Markdown is honoured, and a note, an article, a website or an
//! app it gives the address of shows as its card, looked for in the
//! store and on the relays as a note's are. The cards come when they
//! are found: under a reader who is among the notes by then, the note
//! being read stays where it is. A page it links to gets no preview
//! under it; a profile has a line of its own for a website.
//!
//! A click on their picture shows it enlarged: whole, and not the round
//! middle of it, as large as it came and no larger than the popup has
//! room for, over the profile, which is dimmed under it. It takes no
//! room in the page, so nothing there moves, and the page is where it
//! was when a click anywhere, or Escape, puts the picture away. A click
//! with the right button copies it, as it does a picture in a note.
//! Whatever leads off the profile puts it away too.
//!
//! Under what they say of themselves is a line that says how many
//! people they follow (their contact list, kind 3) and how many relays
//! they list (NIP-65). The line is there from the first, with what is
//! not known yet left open, so nothing moves when it is; what the store
//! has shows at once, and the relays are asked when the profile opens,
//! the account's own and those the person writes to. On the account's
//! own profile the first is who it follows now. A press on how many
//! they follow lists them on a page: each with their picture, their
//! name and the start of what they say of themselves, in rows as tall
//! as each other whatever is known of them, of which only those in view
//! are built; a press on one opens their profile, and those the account
//! may follow have Follow beside them. A press on how many relays shows
//! which they are under the line, each with whether it is written to,
//! read, or both, and a press on one of those shows what that relay
//! has.
//!
//! The apps somebody recommends (NIP-89, kind 31989, one event for each
//! kind of event they recommend any for) are listed under that, as
//! **Recommends**: each once, the one recommended last first, as a small
//! rounded label with the app's picture and its name. Only apps that
//! were found are listed, and nothing where there are none. A press on
//! one shows [the card of that app](#apps) under them, as a note that
//! names it shows it, and a press on it again puts the card away. What
//! the store has of them shows at once; the relays are asked when the
//! profile opens, and what they have replaces it. If the list comes to
//! be there while the notes under it are being read, the note at the
//! top of what is in view is kept where it is.
//!
//! Where: [`crate::handlers::profile`], [`crate::views::profile`],
//! [`crate::nostr::nip05`], [`crate::nostr::app`].
//!
//! # Following
//!
//! with full access, a profile has Follow or Unfollow. The
//! account's contact list is asked of the relays again, changed by that one
//! person and nothing else, and sent out; the feed starts over with who is
//! followed then. If no relay has a list of the account's, a first one is
//! only written after saying so: it would replace a list kept elsewhere.
//! And not at all while one of the relays doesn't answer: it may be the one
//! that has the list.
//!
//! Who the account follows is asked when it signs in, and the applet
//! runs for days: a contact list changed from another client meanwhile
//! is learnt of when **Refresh** is pressed, and when the account's own
//! profile is opened, which asks the relays for its lists as any
//! profile does. The feed then starts over with who is followed, as
//! when that is changed from here, and the profile says how many they
//! are now. Not at any other time: a feed does not start over under
//! its reader.
//!
//! Where: [`crate::nostr::contacts`].
//!
//! # Settings
//!
//! behind the cog above the feed, which opens a menu with
//! the bookmarks, the relays, the media servers, what the keys do, and
//! the settings: who is signed in, signing out, how large notes are set,
//! whether the popup stays open when something else is clicked,
//! whether what is published names the client, who works out the
//! account's network (which is read from the account, and not set here),
//! for how long other people's notes are kept on this machine (a week, a
//! month, three months, a year, or for good), whether to check for a
//! newer release, and how much is written to
//! the journal. Over them is the logo, with the version that is running,
//! which is what a report of something wrong is to say; under them, a
//! link to where the source is, which opens in the browser.
//!
//! **Check for updates** has Avestruz ask GitHub, once each time it
//! starts, whether a release newer than the one running is out. If one
//! is, a line over whatever the popup shows says so, with a link to what
//! is new in it, until it is dismissed. It is on unless it is turned
//! off; a check that fails says nothing.
//!
//! Where: [`crate::handlers::settings`], [`crate::config`],
//! [`crate::update_check`].
//!
//! # Your relays
//!
//! **Relays**, in the same menu, shows the relays the
//! account says are its own, in seven sets. The **outbox** relays it
//! writes to and the **inbox** relays it reads are its relay list (NIP-65,
//! kind 10002). The others are each a list of `relay` tags (NIP-51), those
//! said to anyone and those the list keeps to itself, encrypted (NIP-44):
//! the relays **direct messages** go to (NIP-17, kind 10050), the
//! **search** relays (kind 10007), the **indexer** relays (kind 10086),
//! the **trusted** relays (kind 10089) and the **blocked** relays (kind
//! 10006). The list of private relays (kind 10013) is not among them, and
//! is neither read nor written: what is written here and not published is
//! kept on this machine. A relay is added by its address, with or without
//! `wss://`, moved up or down with the arrows beside it, and taken out with the bin;
//! nothing is written until **Save**, and what was changed is still there
//! if the popup closes first. Under a relay this is connected to it says
//! whether it is now, how much came from it and went to it since the
//! applet started, how many connections worked, and how long it takes to
//! answer. Four of the sets ask something of a relay that not every
//! relay does. A search relay has to search (NIP-50). A relay direct
//! messages are sent to should give them only to whom they are for, which
//! takes knowing who is asking (NIP-17, by NIP-42). The inbox relays and
//! the relays direct messages are sent to are where other people write to
//! reach the account, so they have to take what anyone writes. And the
//! outbox relays are where other people read the account's notes, so
//! they have to let anyone read. While the page shows, the relays of
//! those sets are asked what they say of themselves (NIP-11), and what
//! one says that gets in the way is said under its name: that it names
//! the NIPs it supports and not the one needed; for a relay others write
//! to, that it takes notes only from some or has to be paid; and, for an
//! inbox or an outbox relay, that whoever connects has to say who they
//! are first. One that doesn't answer is not said anything of, and
//! neither is a relay on this machine or network, which is not asked.
//! Save asks the relays for each list again and writes it with its relays
//! replaced and everything else in it as it was: a relay stays where it
//! was, public or private, and a new one goes where the list keeps its
//! relays, or, in a first list, where lists of its kind do. A changed
//! relay list goes to the relays the account wrote to before as well as to
//! those it writes to now. Nothing can be changed until the relays have
//! said what the lists are, a first list is only written after saying so,
//! and a list whose private part can't be read is never written over. With
//! read-only access the relays show, and can't be changed.
//! Four of the sets are gone by: the outbox relays are the account's own
//! (see **Relays**), the search relays are the ones searched, the indexer
//! relays are asked for the profiles and relay lists the account's own
//! relays don't have, and a blocked relay is never connected to because a
//! relay list, a note's address or a bookmark names it. The other two
//! are kept for the clients that go by them. What a list keeps to itself
//! takes the key to read, so it is read when it is needed: the blocked and
//! indexer relays when the popup opens, the search relays when a search
//! page does, the rest on this page.
//!
//! Where: [`crate::nostr::relay_lists`], [`crate::nostr::relay_info`], [`crate::handlers::relays`].
//!
//! # Local store
//!
//! Avestruz has one event store, a database file on this machine, and
//! every event it keeps is in it. What the relays answer with is
//! kept there, and a feed, a thread or a profile is read from it first,
//! which is why each shows at once the second time. The relay Avestruz
//! runs itself (see **Built-in relay**, next) is a way into this same
//! store, not another one. Once a day the store lets go of what is older than the
//! settings say, a month unless they say otherwise, going by the date
//! each event was written: other people's notes, comments, highlights,
//! reposts, reactions and zap receipts, which are asked of the relays
//! again when they are looked at. What the account wrote stays, and so do the notes
//! it bookmarked, and everything there is one of for each person, whose
//! date says nothing of whether it still holds: profiles, follow lists,
//! relay lists. The first time is when the bookmarks have been read, which
//! is when the popup first opens; while they can't be read, nothing goes.
//! The store's file doesn't get smaller for it: the room is used for
//! what comes next.
//!
//! Where: [`crate::nostr::sweep`], [`crate::handlers::store`].
//!
//! # Built-in relay
//!
//! Avestruz runs a relay itself, over its local store (see **Local
//! store**, above), for what is the account's alone. The store is where
//! events are; the relay is one way in and out of it, by the protocol any
//! relay speaks. Other people's notes do not go through it: they are
//! saved to the store as they arrive and read from it directly. It listens nowhere: on no port, and on
//! no socket file. A connection to it is a pipe made inside Avestruz, so
//! there is nothing for another program to open, and Avestruz is the only
//! client it has. It takes the events of the account signed in and no
//! others. That is the relay; the event store under it is a file, which
//! whatever can read the user's files can read, and what is written and
//! not published is encrypted in it. What it keeps there today is drafts
//! (NIP-37, kind 31234): when the composer is left, what was written is
//! encrypted to the account itself (NIP-44), signed, and sent to this
//! relay and to no other; a draft that was published or cleared is kept
//! as one that is done with.
//! Drafts are read back when the popup first opens, which takes the key.
//! If the relay can't be given the draft of a new note (the signer said
//! no), that draft goes to a file instead, as it did before.
//!
//! Where: [`crate::nostr::private_relay`], [`crate::nostr::kept_drafts`].
//!
//! # Search
//!
//! the magnifier above the feed opens a page to search on,
//! for people by what their profile says and for notes and articles by
//! what they say (NIP-50). The relays asked are the account's search relays and no
//! others: there are none built in, and with none set the page says where
//! to set them. People and notes are searched for at once, and the page
//! shows one or the other, best match first as the relays ranked them,
//! the answers of several relays taken a rank at a time; among the people,
//! those the account follows come first and are marked, since a name is
//! anyone's to take. An article is among the notes, as its card. A person
//! opens their profile, a note its thread, and
//! Back returns to what was found, and each person has Follow or Unfollow
//! beside them. An `npub`, `nprofile`, `note` or `nevent` typed there is
//! opened rather than searched for, and no search relay is told; so is
//! the `naddr` of an article, which is looked for where its address says. A name at a
//! domain (`ana@example.com`, NIP-05) is asked of its domain, and the
//! profile of whoever the domain says it is opens. The address of a relay
//! said in full (`wss://…`) shows the notes that relay got last, under
//! what it says of itself (NIP-11): its name, a line about it, and whether
//! it searches. The notes before those are asked of the relay as the end
//! of the list comes near, a page at a time, until it has no more, which
//! the list says. An `nsec` or a `bunker://` address is cleared and sent
//! nowhere. Nothing of a search is kept: there are no recent searches,
//! the words are not written to the journal at any level, and what was
//! typed and found is gone when the page is left. What is found is kept
//! in the event store, as every event received is.
//!
//! Where: [`crate::nostr::search`], [`crate::handlers::search`].
//!
//! # Writing
//!
//! with full access, a new note from the feed, a reply from
//! a thread and a quote from under any note, in a composer of their own;
//! Ctrl+Enter publishes. **Preview**, above the text, or Ctrl+P, shows
//! what is written as it will show once it is out: Markdown, pictures,
//! videos, the page it links to, the people it names and the notes it
//! quotes, under your name and picture; **Write**, or Ctrl+P again, goes
//! back to the text. It can be published from either. **Cancel**, beside
//! **Publish**, leaves the composer and keeps nothing: no draft is left,
//! and files on their way to be attached are called off. A note is
//! signed with the key from the keyring, which is read for each signature
//! and not held, or by the remote signer, and counts as published once a
//! relay has taken it; until then the text stays in the composer. Notes,
//! replies, comments, reposts and reactions go to the account's own relays and,
//! for the people they name, to the relays those people read, as their
//! relay lists say (NIP-65): all of them. Hashtags
//! and people mentioned are tagged, and a reply names its conversation as
//! NIP-10 says; an answer to a comment, or to what comments are about, goes
//! out as a comment (NIP-22). With **Say it was written with Avestruz**
//! turned on in the settings, notes, replies and comments carry a `client`
//! tag with the client's name (NIP-89), which other clients show as "via
//! Avestruz"; reposts and reactions never do, and it is off unless turned
//! on. After the name the tag has the address of the event in which
//! Avestruz says what it is, its name, icon and website (kind 31990),
//! for a client that would show those, and the kinds of event it shows
//! as something to read (profiles, notes, reposts, comments, highlights,
//! articles, classified listings and websites kept on Nostr), for one
//! that tells its user what an app is for. It says besides what sort of
//! app it is and where it runs, as topics; which NIPs it implements,
//! which are those [the table of them](crate::guide::protocol) says it
//! does something with, but for three it only touches; and where its
//! source is announced on Nostr (NIP-34). And it says where it can be
//! opened on something, and with what: on Linux, with a `nostr:` link
//! (see [Nostr links](#nostr-links));
//! `just handler` publishes that event from `resources/handler.json`
//! ([`client_tag`](crate::nostr::compose::client_tag)). A note that
//! carries such a tag, whoever wrote it and with whatever,
//! shows the name in a small rounded label after its author's, as the
//! labels of an app's card are: "via" and the name,
//! on one line, cut where the two don't fit, and made fit to show first,
//! since it is a stranger's to write
//! ([`client_of`](crate::nostr::models::client_of)). Where the tag also
//! has the address of the client's handler event, the name shows in the
//! accent, as a link does, and a press on it shows what the client says
//! of itself there in a card under it, over the list: its picture, its
//! name, its website and the line about it, read as a profile is. The
//! store is read and the relays are asked at once: the account's own,
//! those whoever signed the event writes to, and the one the tag names,
//! if it names one; the newest counts, and what was found is the
//! store's from then on ([`crate::handlers::via`]). After that, in a
//! label of its own like it, a note for which work was done says how much
//! (NIP-13): "PoW" and a number of bits, which is how many of the first
//! bits of its id its `nonce` tag says were to be nothing, if they are.
//! It is what the note says was aimed at, and not what its id came by:
//! half of all ids start with such a bit by chance, so one that says
//! nothing of work shows none, and one that aimed at more than it has
//! shows none either ([`work_of`](crate::nostr::models::work_of)). What is written
//! and not published is kept:
//! leaving the composer, or the popup, loses nothing, and a draft, of a
//! new note, a reply or a quote, is still there after a restart: see **Its
//! own relay**.
//!
//! The keys that move and rub out where a command line is typed do so
//! in the text as well, which the editor has no keys of its own for: by
//! the word with Alt, and to an end of the line with Ctrl (see the
//! [keys](#from-the-keyboard)). Ctrl+A selects everything, as it does in any
//! text. The fields of one line, where an address or what to search for
//! is typed, are the toolkit's, and have its keys: Ctrl+Backspace and
//! Ctrl+Delete rub out a word there, and the rest are not theirs.
//!
//! An emoji is written by its short code, too: a colon and two letters
//! or more of it (`:ta`) offers the emoji that may be meant in a list
//! under the text, those whose code starts so first and of those the
//! ones reacted with most; the arrows up and down mark one, Enter, Tab
//! or a click takes it, and Esc puts the list away. A short code typed
//! whole between two colons (`:tada:`) is its emoji at once. The short
//! codes are GitHub's. A colon in a time, in an address or after a
//! letter starts none ([`crate::handlers::completing`]).
//!
//! Somebody is named the same way: an at sign and the start of their
//! name (`@fi`) offers who it may be in a list under the text, with their
//! picture, and after their name what tells two of the same name apart:
//! the name they give at a domain, for those you follow, and for anyone
//! else their key cut short, since nobody has checked that name. Those you
//! follow come first, then anyone else whose name is known here, as
//! those in the conversation are; what is known of those you follow is
//! read when the composer opens. The same keys take one. The one taken
//! stands in the text as `@name`, which is what you read while you write;
//! what goes out names them by their key (`nostr:npub1…`, NIP-27), which
//! every client shows as their name, and tags them, so that it is sent
//! where they read. Preview shows it as it will be. Only a name taken
//! from the list is somebody: `@name` typed out by hand is the text it
//! is, since a name is nobody's alone; and an at sign after a letter, as
//! in an address, starts nothing ([`crate::nostr::mentions`]).
//!
//! The spelling of what is written is checked, against the Hunspell
//! dictionary the system has for the language it is set to (`LC_ALL`,
//! `LC_MESSAGES` or `LANG`, the first that says one): none comes with
//! Avestruz, and no other language is asked about. A word the dictionary
//! does not have shows in the colour of what is wrong; a colour is all
//! the editor can be told, so there is no line under it. Ctrl+. with the
//! cursor in such a word or at its end, or a right click on it, offers
//! what it may have been meant to be in a list under the text, six at
//! most, and the same keys take one, which then stands in its place.
//! Only words are asked about: not links, addresses, hashtags, names
//! after an at sign, the short codes of emoji, code, anything with a
//! digit, a dot or an underscore in it, names in capitals or with a
//! capital inside (`NIP`, `GitHub`), or words in letters the dictionary
//! has no word in, which are another language. `Nostr`, `npub`, `nsec`,
//! `sats` and `zap` are words to any dictionary. With no dictionary for
//! the system's language nothing is checked, and Settings says so; one
//! of the same language for another place is taken if that is all there
//! is (`pt_PT` for `pt_BR`). There is nothing to set, and no list of
//! words of your own yet ([`crate::spelling`],
//! [`crate::handlers::spelling`]).
//!
//! What is named by its address is named for whoever reads the note,
//! too. An address pasted as it is copied elsewhere (`naddr1…`,
//! `nevent1…`, `note1…`, `npub1…`, `nprofile1…`) goes out with `nostr:`
//! before it (NIP-21), which is what makes it the note, the article or
//! the person to a client that reads it, and it is tagged as what it is.
//! Preview shows what it names: the quoted note, the card of the
//! article, the listing or the website, the person's name. One that is
//! in a web address, or in code, or has `nostr:` already, is left as it
//! is; and a secret key is no address
//! ([`addressed`](crate::nostr::mentions::addressed)).
//!
//! Text pasted into a new note from a page in a browser comes with the
//! page's address, where the browser says it (Firefox and Chromium do,
//! each in a kind of its own on the clipboard). It is then asked what is
//! meant, with the address shown: a highlight of that page (Enter); the
//! text alone (Backspace); or nothing (Esc). As a highlight, the passage
//! is not in the text: it shows over it, behind a bar, with the page it
//! is from and a way to take it out again, and what is written is what
//! is said of it, which may be nothing. What goes out is a highlight
//! (NIP-84, kind 9802): the passage, the page as its source, and the
//! text as its comment. The passage is kept with the draft. Text that is
//! an address by itself, that comes from anywhere else, or that is
//! pasted into a reply or a quote, is pasted as ever. Firefox says only
//! the site a passage is from, not the page, until it is set to say more
//! (`clipboard.copyFullSourceURL`, from Firefox 163).
//!
//! Where: [`crate::handlers::compose`], [`crate::nostr::compose`], [`crate::handlers::pasting`].
//!
//! # Attaching
//!
//! the paperclip under the text picks pictures, videos
//! and sounds in the desktop's file chooser, and Ctrl+V attaches files
//! copied in a file manager or a picture copied as one. The popup closes
//! while the chooser is open, and opens again on the composer. Each file
//! is sent to the account's media servers (Blossom): to the first that
//! takes it (BUD-02), after asking whether it would (BUD-06), and the
//! others are asked to fetch a copy from there (BUD-04), so that it is
//! still to be found when one of them is gone. Every request carries an
//! authorization the account signs for that one file (BUD-11, kind
//! 24242). While a file is on its way it shows under the text with how
//! far it has got, and can be called off; when it is there its address
//! goes at the end of the text, and the note says of it what kind of file
//! it is, its hash, its size and a picture's width and height (`imeta`,
//! NIP-92). Of a picture it says what it looks like from far off as
//! well (its blurhash, in the same tag): a few dozen characters that
//! whoever reads the note can show in the picture's place while it is
//! fetched. It is of the picture the way up it shows; of a GIF, of its
//! first frame; and a picture in a format that is not read here (AVIF,
//! HEIC, a drawing) goes without. Taking the address out of the text
//! takes the file out of the note. Files of up to 100 MB are attached.
//!
//! Where: [`crate::handlers::media`], [`crate::nostr::blossom`], [`crate::blurhash`].
//!
//! # Metadata stripped
//!
//! before a JPEG, a PNG or a WebP is sent,
//! everything in the file that is not the picture is left out: where and
//! when it was taken (EXIF, GPS), with what, what it was edited with, who
//! it is credited to (XMP, IPTC, content credentials), comments, embedded
//! thumbnails and second pictures, and whatever follows the end of the
//! picture. The picture data is not touched, so nothing of the picture is
//! lost; its colour profile, transparency and animation stay, and so does
//! which way up it is, alone. A picture whose file can't be taken apart
//! this way is not sent.
//!
//! Before an MP4 or a QuickTime video is sent, what it says beside the
//! video is wiped where it stands: where it was taken, with what, by
//! whom, its title and comments, what it was edited with (the `udta` and
//! `meta` boxes of the movie and of each of its tracks, and XMP). The
//! file stays as long as it was and the video is not touched; one whose
//! movie can't be gone through this way is not sent. **Not all a video
//! may say is there**, and this stays: when it was made; where it was
//! at each moment, where a camera records that as a track of its own (an
//! action camera's telemetry, some phones'); and the names of what its
//! pictures and sound were written with. A video in any other format
//! (WebM, Matroska) and every other file are sent as they are.
//!
//! Where: [`crate::media`].
//!
//! # Media servers
//!
//! **Media servers**, behind the cog above the feed,
//! shows the account's server list (BUD-03, kind 10063): the one files
//! are sent to first at the top. Servers are added, taken out and moved
//! there, and nothing is written until Save; a first list is only written
//! after saying so, since it replaces any such list kept elsewhere. No
//! server is built in: with none set, attaching opens this page instead.
//! Only `https` servers are used.
//!
//! Where: [`crate::nostr::blossom`], [`crate::handlers::media`].
//!
//! # Replies, reposts, reactions and zaps
//!
//! under every note, how many
//! answered it, how many reposted it, how many reacted to it and how many
//! sats it was zapped, counted from what the relays send and kept in the
//! event store. With full access, the speech bubble opens a reply and the
//! heart offers what to react with (see **Reacting**).
//!
//! Where: [`crate::nostr::engagement`], [`crate::handlers::engagement`].
//!
//! # Who reacted
//!
//! a click with the right button on a note's reposts,
//! its reactions or its zaps lists who they were under it: who reposted it,
//! the last first; who reacted and with what; who zapped it and how many
//! sats in all, the most first. A click on one of them opens their profile;
//! a click anywhere else, or Escape, puts the list away. It is read from
//! the event store, as the counts are, so who is listed is who was counted.
//! Who zapped is who the zap request inside the receipt was signed by
//! (NIP-57): a zap whose request is missing or does not hold is listed as
//! someone who does not say. A hundred are shown at the most.
//!
//! Where: [`crate::nostr::engagement`], [`crate::handlers::engagement`].
//!
//! # Reacting
//!
//! the heart under a note opens a row: a like, the emoji you
//! react with most, and a way to all the others (NIP-25). That way opens
//! every emoji there is, by group, with a field to find one by what it is
//! called. The reaction shows at once, in the heart's place, and is taken
//! back if no relay accepts it; a note is reacted to once. The emoji you
//! use are remembered, how often and when last, and the most used are
//! offered first the next time; a few common ones fill the row until there
//! are enough. That is kept in the settings of this machine and published
//! nowhere. Emoji that are pictures of somebody's own (NIP-30) are not
//! offered; a reaction that is one shows as its picture (see
//! [custom emoji](#custom-emoji)).
//!
//! Where: [`crate::emoji`], [`crate::views::components::reaction_menu`](mod@crate::views::components::reaction_menu).
//!
//! # Emoji
//!
//! drawn in colour, in notes and to react with, by the
//! system's emoji font, which is looked in before any text font that has a
//! few emoji of its own. Colour glyphs that are bitmaps can be drawn; the
//! ones made of gradients (`COLR` version 1), which is how some
//! distributions ship Noto Color Emoji, can't. Such a font is left out, and
//! emoji then show in one colour, if a font for that is installed (Noto
//! Emoji, for one). `just emoji-font-setup` puts that right: the
//! README says what it fetches, under Building.
//!
//! Where: [`crate::fonts`].
//!
//! # Reposting and quoting
//!
//! the two arrows under a note open a menu.
//! **Repost** passes the note on as it is (NIP-18): it shows at once, as a
//! like does, and is done once. The repost carries the note whole and names
//! a relay that has it, which is asked for first. **Quote** opens the
//! composer with the note on show under the text; what is written goes out
//! as a note of the account's own with the quoted note's address under it,
//! and may be nothing at all.
//!
//! Where: [`crate::nostr::engagement`], [`crate::nostr::compose`].
//!
//! # Reposts in the feed
//!
//! what the people followed repost is listed
//! with what they write, in the feed and among the notes on a profile, as
//! a note of its own under **Notes** whatever it answers: where they
//! reposted it, with who did in small print over it, which leads to their
//! profile. The note is its author's, with its own time, and everything
//! under it is about the note. A note is listed once: of those who
//! reposted it, and of the note itself if its author is followed too, the
//! newest listing is the one shown, and one that is being read stays where
//! it is when it is reposted again. Everyone followed who reposted it is
//! named in that line, each name leading to its own profile: the first
//! three, in the order their reposts came, and how many more there are.
//! They are named as their reposts come, further back in the list or
//! after it was shown, on a line that is there already: the row is no
//! taller for it. A note listed for itself has no such line, and gets
//! none. A repost carries the note it passes
//! on as text, which anybody can write: it is shown only if it is signed
//! as its author signed it and is the note the repost names, and looked
//! for by that name otherwise (where the repost says it is, and where its
//! author writes); one that nobody has is left out.
//!
//! Where: [`crate::nostr::engagement::reposted`], [`crate::nostr::feed`].
//!
//! # Highlights
//!
//! a passage one of the people followed marked in
//! something they read (NIP-84, kind 9802) is listed with their notes, in
//! the feed and on their profile: the passage, slanted behind a bar, as
//! somebody else's words; over it, whatever they said of it, read as a
//! note is; and under it, in small print, where it is from. A page on the
//! web is named by its site and path, which opens it, and is previewed as
//! a linked page is; a note shows under it as a quoted note does; an
//! article is named by who wrote it; a book or a talk by what the
//! highlight calls it. The passage is shown as it was marked: nothing in
//! it is a link, a mention or a mark, and one that goes on for pages is
//! cut. It can be answered (with a comment, NIP-22), reposted, reacted to
//! and zapped as a note can. One is written by pasting a passage from a
//! page on the web into a new note: see [Writing](#writing).
//!
//! Where: [`crate::nostr::content::parse_highlight`], [`crate::nostr::compose::highlight`].
//!
//! # Articles
//!
//! a piece of long-form writing (NIP-23, kind 30023) by one of the people
//! followed is listed with their notes, in the feed and on their profile,
//! as a card: its picture at the left end, and beside it how long it
//! takes to read, its title, and the first lines of what sums it up. The
//! card is the one a linked page is previewed with, and as tall whatever
//! the article says of itself, so its row is as tall as it was taken to
//! be. An article a note names by its address (`nostr:naddr1…`) shows
//! under the note as the same card, with who wrote it, found as a quoted
//! note is; one that was not found is a link, which looks for it again
//! when it is clicked.
//!
//! A click on the card opens the article, as the note a thread is for:
//! its title, how long it takes to read and when it was last changed,
//! what sums it up, its picture as a strip across, all it says, and its
//! topics. What it says is read as Markdown proper: a line break in a
//! paragraph is a space, as it is not in a note, and its pictures stand
//! where they are linked. Under it are its comments (NIP-22) and the
//! notes that answer it, found by its address as well as by its id: an
//! article is written again under the same address when it is changed,
//! and what answered an older version answers the one shown.
//!
//! It can be answered (with a comment), reposted, quoted, reacted to and
//! zapped as a note can; a quote and a share link name it by its address.
//! **Articles**, above a list, shows the articles alone. Articles are not
//! written here, and one that was changed is the
//! version the event store has until its author's notes are listed again.
//!
//! Where: [`crate::nostr::article`], [`crate::views::components::article`](mod@crate::views::components::article),
//! [`crate::nostr::content::parse_article`].
//!
//! # Video events
//!
//! A video can be posted as a thing of its own (NIP-71), and not as a
//! link in a note: an event that says what the video is called, what it
//! is about, and where it is, in however many sizes. Clients made for
//! video write these, and so do those that cut a clip out of a live
//! stream. One shows where a note would: in the feed and on a profile,
//! among **Notes**, and quoted in a note that names it. Its row has
//! what it is called, in bold, over what it says of itself, read as a
//! note is, and under that the video, which plays there as any video
//! does (see **Videos**), over the picture the event gives for it.
//!
//! Of several copies of the video the one played is a file this client
//! plays, the smallest that is as wide as a row: a playlist for
//! streaming, or sound alone, is passed over. With none it plays, the
//! first is a link. One written the way these events first were, with
//! the address in a tag of its own, is read too.
//!
//! It is answered with a comment (NIP-22), reposted, quoted, reacted to
//! and zapped as a note is. Opened, it has the comments under it: those
//! that name the version on show, and for one that can be changed after
//! it is out (kinds 34235 and 34236), those that named it by its
//! address when it was another version.
//!
//! Nothing is made of the tracks of sound and of text an event may list
//! beside the video, of its chapters, of a warning about what is in it,
//! or of how long it says it is. None is written here.
//!
//! A list the relays were asked for before video events were listed
//! does not have them: what was noted of which stretches the store has
//! all of is let go of whenever lists come to be made of other kinds
//! (see [`Coverage::load`](crate::nostr::coverage::Coverage::load)),
//! and the relays are asked again as the list is scrolled back.
//!
//! Where: [`crate::nostr::video_event`], [`crate::nostr::content::parse_video`].
//!
//! # Classified listings
//!
//! A classified listing (NIP-99, kind 30402) is something offered: for
//! sale, for hire, to give away. It is made as an article is, and shows
//! where an article shows and the same way: as a card in the feed and on
//! a profile, when someone followed publishes one; as a card under a
//! note that names it by its address; and opened, with all it says, and
//! what answers it under it. It is not in the list of articles alone.
//!
//! Where an article says how long it takes to read, a listing says what
//! it offers: that it is sold, if it says so; what it asks, as an amount
//! and what it is in, and for each of what if it is asked more than once
//! ("15 EUR per day"); and where it is. A price that is no number in
//! something is left out. Opened, its first picture is over what it
//! says, as an article's is, and the others it gives are under it, each
//! as a picture in what is read. A listing that is not out, or not any
//! more (kind 30403), is not read.
//!
//! Avestruz shows a listing and no more: nothing is bought, reserved or
//! paid for here, and whoever offers it is written to as anybody is, in
//! an answer under it.
//!
//! Where: [`crate::nostr::article`], [`crate::views::components::article`](mod@crate::views::components::article).
//!
//! # Magazines and ebooks
//!
//! Something published to be read as a file, a PDF or an EPUB, says so
//! on Nostr in an event of its own, of one of three kinds: a magazine
//! (kind 34609), an issue of a magazine (kind 39731), and an ebook
//! (kind 33953). They are from a NIP that is still a draft
//! ([NIP-PS](https://github.com/nostr-protocol/nips/pull/2581)), which
//! Ditto reads. Each is made as an article is, and shows
//! where an article shows and the same way: as a card in the feed and on
//! a profile, when someone followed publishes one; as a card under a
//! note that names it by its address; and opened, with what answers it
//! under it. An address of one typed where one searches, or opened from
//! outside as a `nostr:` link, opens it. They are not in the list of
//! articles alone.
//!
//! Where an article says how long it takes to read, one of these says
//! which of the three it is, and which issue ("Magazine issue 9"); who
//! wrote it, of an ebook that says, and else by whom it was published;
//! and what its file is and how large ("PDF · 41.3 MB"). Opened, it
//! says when it came out as well, which of an ebook may be years before
//! it was put on Nostr; an issue and an ebook show their cover, whole
//! and upright, in room that is as large before the picture is there as
//! after, whatever its proportions; and under that are the lines that
//! lead on. **Open the PDF** (or the EPUB) opens the file in the
//! browser, as a press on the cover does. **Its magazine** opens the
//! magazine an issue is of, here, as any article is opened. A magazine
//! shows what it is known by as an article shows its picture, and
//! **Its website** opens that. Under those is what its event says at
//! length, read as an article is: a word from its editor, what is in
//! it.
//!
//! The file is not fetched or read here: it is tens of megabytes, and
//! what shows a PDF is the browser's, or the desktop's. Only a file at
//! an `https` address is opened. An issue is taken to be of the
//! magazine it names only where that is a magazine of its own author's:
//! anyone can publish an issue and say it is of any magazine. The
//! issues a magazine has are not listed on it.
//!
//! Where: [`crate::nostr::publication`], [`crate::nostr::article`],
//! [`crate::views::components::article`](mod@crate::views::components::article).
//!
//! # Websites kept on Nostr
//!
//! A static website can be kept on Nostr (NIP-5A, an "nsite"): an event
//! lists its files, each by its hash, and the files are blobs on media
//! servers. Avestruz shows no web pages; a site shows as a card, as tall
//! as the preview of a link: what it says it is called and is about, and
//! how many files it has.
//!
//! The card is the row of the event itself, in the feed and on a
//! profile, when someone followed publishes a site or publishes one
//! again: the one of theirs that has no name (kind 15128), one that has
//! (kind 35128), or a snapshot of one as it was at one moment (kind
//! 5128), which says it is a snapshot. And it stands under a note that
//! names a site by its address (`nostr:naddr1…`), with whose it is;
//! until its manifest is found it says what its address calls it, and
//! it is as tall either way. A snapshot a note quotes is a quoted note
//! like any other, with the card for what it says.
//!
//! Pressing the card opens the site in your browser, and so does Space
//! on the marked note, if the card comes before anything else the note
//! links to. A site is read on
//! a host on the web that serves such sites, which knows each by a name
//! made of whose it is and what it is called, as NIP-5A lays down. No
//! event says which host has a site, and nothing on Nostr lists them, so
//! the hosts known to serve sites under those names are a list in the
//! source ([`SITE_GATEWAYS`](crate::nostr::site::SITE_GATEWAYS)), asked
//! one after the other until one answers for the site; the card says so
//! meanwhile, and if none has it that is said. A site whose name is no
//! name a host can be asked under (more than 13 characters, or other
//! than small letters, figures and hyphens) has a card that opens
//! nothing. The address of a site typed where things are searched for
//! opens it the same way.
//!
//! Where: [`crate::nostr::site`], [`crate::handlers::site`],
//! [`crate::views::components::site_card`](mod@crate::views::components::site_card).
//!
//! # Live streams
//!
//! Something streamed live says so on Nostr in an event of its own
//! (NIP-53, kind 30311), which whoever sends the stream out replaces as
//! it goes on: what the stream is called and about, a picture that
//! stands for it, whether it is to come, on or over, when it started,
//! how many are there, and where it is to be had. A note that names such
//! an event by its address (`nostr:naddr1…`) shows the stream as a card
//! where it was named, as tall as the preview of a link, before its
//! event is found and after: the picture, what it is called, what it is
//! about or else whose it is, and over those **LIVE**, with how many are
//! watching and how long ago it started, or that it is yet to start, or
//! over. One whose event says it is on and was not replaced for an hour
//! is taken to be over, as NIP-53 has it: whatever sent it out stopped
//! without saying so. The event is asked for afresh with the note:
//! what the store has of it is what it said when it was last looked at.
//!
//! Pressing the card of a stream that is on plays it where the card
//! was, and so does Space on the marked note, if the card comes before
//! anything else the note links to. It plays in the room and with the
//! bar a video has (see [Videos](#videos)), less what a live stream has
//! no use for: there is no slider, no going back or on and no speed, the
//! bar says **LIVE** where the time would be, and nothing is kept of
//! where it was left. That is the one time the row changes height, at
//! its reader's pressing. A stream that is over plays what was kept of
//! it, if its event says where that is, as any video; one that is over
//! with nothing kept, or yet to come, has a card that takes no press.
//!
//! What is played is what the event gives as an HLS playlist
//! (`.m3u8`), or as a video file; of several addresses the first of
//! those is taken. A stream that is only given some other way over
//! `https`, as a page that shows it, is opened in the browser, and what
//! is not `https` is not asked for at all. Playing is GStreamer's, with
//! its `hls` plugin, and how many streams play is up to it: one that
//! has shown nothing for twenty seconds says it is not starting, which
//! is all there is to say of it. A stream whose pictures and sound come
//! as separate playlists that do not line up in time is one such; those
//! of zap.stream are. The chat of a stream (kind 1311) is not read, and
//! nothing is published to one.
//!
//! Where: [`crate::nostr::stream`],
//! [`crate::views::components::stream_card`](mod@crate::views::components::stream_card),
//! [`crate::video::is_playlist`].
//!
//! # Apps
//!
//! An app says what it is in an event of its own (NIP-89, kind 31990):
//! the one the "via" of a note leads to. A note that names such an event
//! by its address (`nostr:naddr1…`) shows the app as a card where it was
//! named, between what is said before it and what is said after, as a
//! picture stands where it was linked: the address is not in the text.
//! The card is laid out as a profile is: across its top the picture the
//! app gives for there, all of it, or a plain band as large if it gives
//! none; over the foot of that the app's own picture, round as a
//! person's; and beside it its name. Under them are who speaks for it,
//! with their picture, and where its website is; what it says it is; and
//! then, each as a row of small rounded labels, the sorts of thing it
//! says it is, what else on Nostr is of it (where its source is
//! announced), the kinds of event it shows, by name where they have one
//! here, the NIPs it implements, and where it runs. The sorts of thing,
//! and the kinds Avestruz shows too, are set apart by the accent colour
//! behind them. The label of a NIP opens where that NIP is written
//! down, in your browser. Each of those has a row or two, and where
//! there are more labels than fit, the last says how many more: the
//! card is as tall whatever the app says, and before what it says is
//! found, when it has what its address calls it. A press on the label
//! that says how many more has the card show all of them, and all of
//! what the app says it is, growing down from where it is, as a long
//! note does when it is asked for the rest; **Show less**, at its foot,
//! puts them away again. Pressing the card anywhere else opens the
//! app's website in your browser, if it gives one.
//!
//! An app says something else of itself with every release, so the
//! relays are asked for it again whenever a note that names it is
//! fetched, and not only when the store has nothing of it.
//!
//! The first three apps a note names show so; one named again, or one
//! more than three, stays in the text as its address made short. An app
//! is not a row of its own in the feed when someone followed publishes
//! one, and its address typed where things are searched for opens
//! nothing.
//!
//! Where: [`crate::nostr::app`],
//! [`crate::views::components::app_card`](mod@crate::views::components::app_card).
//!
//! # Quoted notes
//!
//! a note another note names (NIP-18, NIP-21) shows
//! as a card where it was named, between what is said before it and
//! after: who wrote it and when, what it says, its images and
//! the preview of its link. A click on the card opens that note's thread.
//! An article and a website a note names stand where they were named
//! the same way.
//! The first three notes a note quotes are shown so. A page of notes comes
//! with the notes it quotes, from the event store or else from the relays,
//! so that a card is there when its row is first shown and doesn't turn up
//! under what is being read. A quoted note shows the notes it quotes the
//! same way, a card in its card, and there it ends: a note quoted deeper
//! than that shows as a link, and so does one that none of the relays has.
//! A note the account's own relays don't have is asked of the relays its
//! author writes to and of the relay its address names (NIP-19), where the
//! address says either; the link to one that wasn't found looks there
//! again when it is clicked.
//!
//! Where: [`crate::views::components::quoted_note`](mod@crate::views::components::quoted_note), [`crate::nostr::content`].
//!
//! # Notifications
//!
//! the bell above the feed opens what others did
//! that concerns you, newest first: replies to you, replies in a
//! conversation you are named in, mentions, quotes of your notes,
//! reactions to them (NIP-25), reposts of them (NIP-18) and zaps
//! (NIP-57). All of it, or one kind: **Mentions**, **Reactions**,
//! **Zaps**. What is itself a note shows as the note it is, under a line
//! that says which of those it is, and can be answered and reacted to
//! where it stands; a reaction, a repost or a zap is one short row, with
//! the start of the note it is about, which a click opens.
//! They are the events that name the account, asked of its own relays and
//! of the relays it reads (NIP-65), when it signs in and then as often as
//! the feed is looked at for new notes; scrolling towards the end asks for
//! older ones. A reaction or a repost shows when the note it is about is
//! yours, where that note can be found.
//! What was written since you last looked is new: the bell says how many
//! there are, the panel button has a dot over its corner while there are
//! any, and they are picked out in the list for as long as you look at
//! it. Opening the list is looking; when that was is kept in the
//! settings of this machine, for each account, and published nowhere. An
//! account that never looked starts with nothing new.
//! A zap shows once your own Lightning address has said which key its
//! receipts are signed with, and only if that key signed it: anyone can
//! write a receipt, for any amount. With no Lightning address, or one that
//! can't be asked, no zap shows. Follows are not notifications here: who
//! follows whom can't be told from a relay without asking for everyone's
//! contact list.
//! A reply, a mention or a quote from somebody outside your network (see
//! Threads) shows folded here as there: one line with who wrote it and
//! when, which a click, or Enter, shows in full. It is not counted
//! as new, and lights no dot. A reaction, a repost or a zap is one line
//! already, and shows whoever it is from.
//!
//! Where: [`crate::nostr::notifications`], [`crate::handlers::notifications`].
//!
//! # Being zapped
//!
//! when the relays say the account was zapped since they were last
//! asked, a bolt of lightning strikes across the whole screen: from
//! where the button is, as near as the window can tell, far into the
//! screen, over everything, for under a second. It takes no click and no
//! key, and what is under it is as it was. Only a zap the account's own
//! wallet service signed counts, as for the notifications: nobody lights
//! up a screen by claiming to have paid. It is as late as the relays are
//! asked, which is every few minutes while the popup is closed.
//! `cosmic-ext-applet-avestruz --strike` has one strike without a zap, to
//! see it.
//!
//! Where: [`crate::handlers::bolt`], [`crate::bolt`], [`crate::views::bolt`].
//!
//! # Bookmarks
//!
//! with full access, the ribbon at the right of the line
//! under a note bookmarks it, and takes the bookmark off again. Bookmarks
//! are private, always: they are kept in the private items of the
//! account's bookmark list (NIP-51, kind 10003), which are tags, as JSON,
//! encrypted to the account itself (NIP-44), and are there for any client
//! that reads the list as NIP-51 says. Content encrypted the older way
//! (NIP-04) is read too. The public items of that list, its tags, are
//! neither read nor changed: they go out with every new list as they came,
//! and a note bookmarked only there has an empty ribbon here. Everything
//! else among the private items stays as it was too. The list
//! is read when the popup opens, which takes the key: from the keyring,
//! or by asking the remote signer to decrypt it. It is asked of the
//! relays again before every change, and, as with following, a first list
//! is only written after saying so. A list whose private part can't be
//! read is never written over.
//!
//! Where: [`crate::nostr::bookmarks`], [`crate::handlers::bookmarks`].
//!
//! # Browsing bookmarks
//!
//! **Bookmarks**, behind the cog above the feed,
//! lists the notes bookmarked, the one bookmarked last first: the private
//! bookmarks, which are the only ones there are here. The notes are looked
//! up by their ids, in the event store
//! and on the relays, twenty at a time as the list is scrolled: the
//! account's own, and for a note they don't have the relay its bookmark
//! names, and the relays its author writes to if the bookmark says who
//! that is. Under the last
//! note it says how many bookmarks are not shown: notes no relay has, and
//! the articles, hashtags and links the same list can hold. A
//! click on a note opens its thread. Taking a bookmark off there leaves
//! the note where it is, with an empty ribbon, until the page is opened
//! again: nothing moves under the pointer.
//!
//! Where: [`crate::nostr::bookmarks`], [`crate::handlers::bookmarks`].
//!
//! # Copying a picture
//!
//! a click on a picture in a note with the right
//! button puts it on the clipboard, and the picture says so. What is
//! copied is the picture itself, fetched again from where it is, as a
//! PNG, the way up it says it is: not the smaller copy that is kept for
//! showing. It is there to paste after the popup has closed; pasted
//! before it has arrived, the paste waits for it. Where only text is
//! taken, what is pasted is the picture's address.
//!
//! Where: [`crate::handlers::images`].
//!
//! # Share links
//!
//! the chain link under a note, beside the ribbon, offers the ways to
//! share the note, in a menu under it that takes no room:
//!
//! - **Copy web link** copies a link to the note that anyone can open in
//!   a browser: `https://njump.me/` and the note's address.
//! - **Copy Nostr address** copies the address as a note names it,
//!   `nostr:` and the address (NIP-21): what to paste into a note of
//!   your own, where it shows as the note, or to give another client.
//! - **Open in browser** opens the web link, and copies nothing.
//!
//! The address is the note's `nevent` (NIP-19), which names the note,
//! who wrote it, what kind it is, and two of the relays it was seen on,
//! leaving out any that only this machine or this network can reach. Of
//! an article, a classified listing or a website it is the `naddr`,
//! which is the thing however often it is changed. The chain link turns
//! into a tick once something is copied. Nothing is sent anywhere to
//! make any of them: the site in the web link hears of the note when
//! someone opens the link, and not before. Read-only accounts have all
//! three.
//!
//! Where: [`crate::nostr::share`], [`crate::handlers::share`].
//!
//! # Seen on
//!
//! at the right end of the line under a note, how many relays
//! it was seen on: every relay that sent the note since the applet
//! started, and those that took one written here. Each relay is asked
//! whether it has the notes on show. A press on the count lists which
//! relays they are under it, over the list, where it takes no room; a
//! press on it again, one anywhere else, or Escape puts the list away.
//! A press on one of the relays opens a page of the notes that relay got
//! last, whoever wrote them: the page its address typed in
//! [search](#search) shows.
//!
//! Where: [`crate::nostr::sightings`], and
//! [`handle_open_relay`](crate::state::AppModel::handle_open_relay).
//!
//! # Zapping
//!
//! the bolt under a note whose author has a Lightning address
//! asks that address for an invoice of the amount chosen (NIP-57) and shows
//! it as a QR code, to scan with a wallet, or to copy. Avestruz holds no
//! money and pays nothing itself. While the invoice is on show it waits for
//! the receipt, and says when the zap went through. With full access the
//! zap is the account's; without, it is anonymous. **Zap** on somebody's
//! profile does the same for no note of theirs: the request names them
//! alone, and the zap shows under no note.
//!
//! Where: [`crate::nostr::zap`], [`crate::handlers::zap`].
//!
//! # Authors
//!
//! names and pictures from profiles, looked up in the event
//! store first and on the relays second. Until a picture loads, and for
//! people who have none, a disc in a colour of their own with their initial.
//! A picture that moves (a GIF, an animated WebP or PNG) moves wherever
//! it shows, over and over, for as long as it is in view: in a row, on
//! a profile, in the pill of somebody mentioned. Its frames are kept
//! round and at the size an avatar is, in no more than 10 MiB; one that
//! has more has every other frame left out, and again until they fit,
//! each one kept shown for as long as those left out after it were, so
//! it moves at its own pace in fewer steps.
//! A picture that was fetched is kept on disk, as it is shown, with its
//! frames if it moves, and is
//! there at the next start with nobody asked; after a week it is asked
//! for again, in case another is at the same address by then.
//!
//! Where: [`crate::views::components::avatar`](mod@crate::views::components::avatar), [`crate::images`],
//! [`crate::disk_cache`].
//!
//! # Note content
//!
//! links open in the browser and show as host and path; a site named
//! without `https://` before it is a link to it all the same, where its
//! name ends as a site's does, which the Public Suffix List the system
//! has tells ([`crate::nostr::domains`] says what counts: `primal.net`
//! and `damus.io` do, `main.rs` and `It.Now` don't). Its page is
//! previewed under its line as that of any link is (see
//! [Link previews](#link-previews)), and no picture or video is fetched
//! for a name that ends as a file's does. If it is not reached, and the
//! system says that no host goes by that name
//! ([`names_no_host`](crate::http::names_no_host)), it was a slip of
//! the keys or two words after all: it is text again, as it was
//! written, and no link. That is known of the names whose pages are
//! asked, which are the last two of a note; where the system could not
//! find out, as with no network, the name stays a link, and one that
//! was text is asked again when the popup next opens or Refresh is
//! pressed, staying text until it answers;
//! people mentioned show each as a pill in the line, their picture, small
//! and round, and their name, on a faint ground with a line around it,
//! which is in the accent colour under the pointer, and a click on it
//! opens their profile. A pill is never on two lines: it goes to the
//! next whole, and a name longer than twenty-four letters is cut there,
//! its last four fading out; one whose name is not known yet shows by
//! their key, cut short, and the disc that stands for a picture
//! ([`emoji_text`](mod@crate::views::components::emoji_text)). The same
//! pill is in the one line that stands for a note: among the
//! notifications, over the text of an answer or a quote being written,
//! and in what somebody a search found says about themselves. There a
//! click is the line's, not the pill's, and the pill stays as it is
//! under the pointer; a line cut for length is cut between two people,
//! never through one. Hashtags are picked
//! out (a number after a `#` is a number, as in `#2`, and no hashtag); images and videos show where they were linked (a picture is
//! what its address ends as one, or what the note's NIP-92 `imeta` tag
//! calls one, whatever its address ends in), between what is
//! said before them and what is said after, in the order it was written,
//! and never under text that came after them. Only one linked in a cell
//! of a table, or past where a long note is cut, shows under the text.
//! Images run from one edge of the note to the
//! other and are as tall as that makes them, unless they are narrower than
//! that themselves: a picture is made smaller to fit, never larger. They
//! keep their room while they load when the note says how large they are.
//! A note that also says what the picture looks like from far off (a
//! `blurhash` in its `imeta` tag) has that in the room meanwhile: the
//! picture out of focus, in its own colours. One that says so without
//! saying how large the picture is has the room as ever, with nothing in
//! it, and so has one whose blurhash is not put together as one is.
//! A spinner turns in that room until the picture is there, as in the
//! room of any picture that is on its way: the one across a profile or
//! an app's card, an article's, a profile picture shown large.
//! A drawing (SVG) is a picture as any other: drawn once, at the size it
//! is shown at, sharp on any screen, and with nothing fetched or opened
//! for it, whatever it names (see [`crate::vector`]).
//! A picture is kept at the size it is shown at on the screen, not as it
//! came: a list of them scrolls at the screen's pace, and they take a
//! fraction of the memory.
//! A picture that moves (a GIF, an animated WebP or PNG) moves where it
//! is, over and over, for as long as any of it is in view. The frames
//! of a short one are kept, and shown in turn. One of more frames than
//! there is room to keep is kept as the file it came as, and its frames
//! are read from that a few ahead of the one that shows, while it shows:
//! every frame of it, at its own pace, for the work of reading them. It
//! starts over when it has been out of view for a while. The picture
//! across a profile, an app's card or an opened article moves the same
//! way, each frame cut to the strip it is shown as; avatars move too
//! (see [Authors](#authors)). The pictures beside links stay still.
//! A click on a picture opens the note, as a click on its text does.
//! A picture that can't be had shows as the link it came as. Where that
//! is because nobody answered for it (no network, a server that failed),
//! it is asked for again when the popup next opens or Refresh is
//! pressed; where the answer was no, or what came is no picture, it is
//! not asked for again.
//!
//! Where: [`crate::nostr::content`], [`crate::views::components::note_row`](mod@crate::views::components::note_row), [`crate::views::components::picture`], [`crate::playing`].
//!
//! # Custom emoji
//!
//! a note may bring emoji of its own (NIP-30): a tag of it
//! names a short code and where a picture is, and `:shortcode:` in its
//! text is that picture, as tall as a line of the text and in the line,
//! which wraps with it as it would with a word. One that moves, moves.
//! Only a code the note itself has a tag for is an emoji: any other is
//! the text it is, and so is one in code. Its place is kept from the
//! first, empty until the picture has come, so nothing moves when it
//! does; one whose picture can't be had is written as it was.
//!
//! A reaction that is such an emoji shows as its picture too: among your
//! notifications, in the list of who reacted, and in the heart's place
//! if it is your own, made with another client. A heart stands in for one
//! whose picture can't be had.
//!
//! People bring them as well, in the tags of their profile, for their
//! name and for what they say about themselves. A name shows with them
//! where it heads something: over a note, a quoted note or a folded
//! reply, on a profile, among your notifications, among the people a
//! search found and those who reacted. Where a name is part of a
//! sentence (who reposted, who is mentioned in a note, a tooltip) it goes
//! without them: `liminal :cat:` is `liminal` there. What a profile says
//! about itself shows with them, on the profile and among the people a
//! search found.
//!
//! The one line that stands for a note shows the note's emoji too: the
//! note your notification is about, and the note you are answering or
//! quoting, over what you write.
//!
//! Their pictures are kept on disk with the avatars, so that they are
//! there at the next start: with their frames, if they move, up to a
//! size past which one is fetched every time
//! (see [`crate::images`]).
//!
//! They are read, and not written: none is offered to react with or to
//! put in a note, and the sets people keep of them (kinds 10030 and
//! 30030) are not asked for.
//!
//! Where: [`crate::nostr::content`] ([`CustomEmoji`](crate::nostr::content::CustomEmoji)),
//! [`crate::views::components::emoji_text`], [`crate::nostr::engagement`],
//! [`Profile::of`](crate::nostr::models::Profile::of).
//!
//! # Markdown
//!
//! what a note marks is shown as it marks it: `*slanted*`
//! and `_slanted_`, `**bold**` and `__bold__`, `~~struck out~~`,
//! `` `code` `` in a line and between two fences in lines of its own,
//! `# headings` (and a line with `===` under it), `> what is quoted`,
//! items behind `-`, `*` or `+`, boxes to tick (`- [x]`), a rule (`---`),
//! tables, links and pictures written `[with a label](https://…)`,
//! `<https://…>`, `<br>`, and a `\` before a mark that is to stay one.
//! What is quoted stands apart, quiet, beside a bar that runs down all
//! of it, however many lines it wraps to: the quoted lines that follow
//! one another are one quote, and it is cut where the text would be.
//! A table is laid out in columns as wide as what they hold, each set
//! left, right or in the middle as its `:---:` says; one too wide for the
//! row is given the row and wraps what its cells hold. Nothing in a note
//! says whether it is Markdown, so nothing decides that for the whole of
//! it: each mark is taken for one only where it could be nothing else, on
//! the edge of a word and closed on its line. `2*3*4`, `snake_case`,
//! `f**k`, a shrug, a lone dash before a signature and a `#hashtag` stay
//! as they were written, and so does a note that marks nothing, to the
//! letter. A link that is given a label shows where it goes beside
//! it — `the docs (docs.rs)` — since a label can say anything; what is
//! code is not read for links, mentions or hashtags, and is not tagged
//! when a note is published. The first three levels of heading are
//! larger than the text, and the room a row is given before it is drawn
//! counts them, tables and all. Left as written: numbered lists, which
//! read as what they are, code set in by four spaces, footnotes, links
//! whose address is given elsewhere (`[label][1]`), and HTML other than
//! `<br>`. Lines are not joined into paragraphs: a note's line breaks are
//! its author's.
//!
//! Some of what is shown is known to be Markdown, by where it was
//! written, and is read as that: an article, and what an item on
//! Stacker News says. There an item of a list is one though it is the
//! only one, and a `\` before any punctuation is that punctuation
//! (`Supply\&Demand`); an article's lines are joined into paragraphs
//! besides.
//!
//! Where: [`crate::nostr::markdown`].
//!
//! # Link previews
//!
//! under the line of a note that links to a web page, a card with
//! what the page says of itself: the picture it is shared with, the site,
//! its title and a few words about it. A click opens
//! the page. The card stands where the link does, between the line it
//! is in and the next, so a note reads in the order it was written:
//! text, card, text, card. A note that links to several pages has a
//! card for each of the last two; one it links to twice has one card,
//! under the line that links to it last; and one linked to in a table,
//! or past where a long note is cut, has its card under the text. Only the
//! head of the page is fetched, and read for its Open Graph tags and its
//! title; nothing of it is run. A page that names no picture to be
//! shared with has the icon of its site where the picture would be,
//! small and whole: the one the page names (a drawing before any other,
//! then the largest), or else the one at `/favicon.ico`, where a site's
//! icon is by custom. The picture is round where it is set against the
//! card's own corners, at its left end, as the card is, and square
//! where it meets the words; the picture of a video, at the top of its
//! card, the same ([`Picture`](crate::views::components::Picture)). The card is always the same height, and its
//! room is kept while the page is asked, with a spinner turning in it,
//! as in the room of its picture or its icon while that is on its way,
//! so nothing moves when the preview
//! arrives; a page that is gone, or says nothing of itself, gets no card.
//! Neither does one nobody answered for (no network, a server that
//! failed), until it is asked again: when the popup next opens or Refresh
//! is pressed, as a picture that could not be fetched is.
//!
//! A link to a post on X (`x.com`, or `twitter.com` as it was) is asked
//! for another way. X's page for a post says little of it, and what a
//! browser shows of one is X's own program in a frame, for which there
//! is no web engine here. That program is sent the post as JSON, from an
//! address that takes the post's number; so that is asked, and the card
//! says who wrote the post and how it starts, beside its first picture.
//! It is the card of any page, as tall, so nothing moves when X answers;
//! at the end of its first line it says **Show more**, since a press on
//! it does not lead to the browser as a press on another card does.
//! Pressed, it gives way to all of the post, drawn as a quoted note is:
//! who wrote it and how long ago, who it answers, what it says, its
//! pictures as wide as the row, its video in the player a note's video
//! has, and the post it quotes in a card of its own; under those,
//! **Open in the browser** and **Show less**. The row grows only then,
//! at its reader's asking, in the list it was asked in. X documents none
//! of this, and answers only what is asked as its embed asks: as from
//! the embed's page, and with a handful of words made of the post's
//! number, the way the embed's script makes them. That script is written
//! so as not to be read, and X has changed what it asks for before: when
//! it does again, X stops answering, and a post is a page again, shown by
//! what its page says. Of a long post X sends the first 280 characters or so;
//! links in what a post says are text, and polls, and the pages a post
//! shows a card for, are not drawn.
//!
//! A link to an item on Stacker News (`stacker.news/items/` and its
//! number) is asked for another way too. The page of one is sent to a
//! browser alone: anything else is sent a puzzle to solve first, which
//! is a program, so such a link had no card at all. The site's own
//! interface says what the page shows, as JSON, to whoever asks it; so
//! that is asked, and the card says what was put into the item, in
//! sats, under a bolt, where the picture of a page would be, and beside
//! that the territory it is in, what it is called, who posted it, how
//! many answered and how long ago, and what it links to or how it
//! starts. It is as tall as the card of any page, and says **Show
//! more**. Pressed, it gives way to all of the item: who posted it,
//! where and when; what it is called; what it links to, a press on
//! which opens that page and not Stacker News; what it says, which is
//! Markdown and shown as that (see [Markdown](#markdown)), its pictures
//! among it; what
//! its poll offers, each with how many of a hundred chose it and a bar
//! as far across; what was put into it, how many answered, what was
//! paid to have it higher up and what is offered for an answer; the
//! first three answers, each in a card of its own with who wrote it,
//! what was put into it and how many answered it in turn; and under
//! those, **Open in the browser** and **Show less**. What it shows is
//! as it was when the row came into view. Stacker News documents none
//! of this for others: if it stops answering, such a link has no card
//! again. Of what an item says the first two thousand five hundred
//! characters are kept, as it was written, and of an answer the first
//! four hundred: less, so that it ends where a paragraph does, or a
//! line, and under it an ellipsis on a line of its own. Nothing can be
//! put into an item from here, nor answered.
//!
//! Where: [`crate::previews`], [`crate::x_post`], [`crate::stacker_news`],
//! [`crate::views::components::link_preview`](mod@crate::views::components::link_preview).
//!
//! # Videos
//!
//! a link to a video plays where it is, in the note's row,
//! through GStreamer. A link is a video if its address ends like one
//! (`mp4`, `webm`, `mov`, `mkv`, `m4v`, `ogv`, `avi`) or if the note says it
//! is one (the media type in its NIP-92 `imeta` tag). Until it is pressed
//! there is a play button, over the picture the note gives for it if it
//! gives one. If it gives none, a picture is taken of the video itself
//! when its row comes into view: it is read as far as its first
//! picture, with no sound made, and that stands for it; if that shows
//! nothing, being all one shade as the black many start from is, the
//! picture a second in does, or the one six seconds in
//! ([`still`](crate::video::still)). While it is on its way a spinner
//! turns in the middle of the room, as it does while the picture a
//! note gives is, and the play button is there once it is here or is
//! known not to be had. Only what is read of the video is
//! fetched, by range, a piece at a time ([`crate::partial`]): what says
//! how it is laid out, wherever in the file that is, and its first few
//! pictures, which is a few hundred kilobytes of most. There is a most
//! to it, two megabytes ([`STILL_MAX_BYTES`](crate::video::STILL_MAX_BYTES)):
//! a video that would take more has no picture, and its room stays
//! dark. That is paid once: the picture is kept on disk, beside the
//! avatars and for as long, and two are taken at a time. It is in
//! the room the video has, so the row is as tall with it as without.
//! Nothing is fetched of the page of a video, whose host gives its
//! picture, nor of a video the note gives a picture for. Then it plays with its
//! sound, and under it are play and pause, ten seconds back and thirty
//! on, how far in it is and of how long, a slider to go elsewhere in it,
//! its sound, and the link itself, to open in the browser. Back and on
//! stop at its start and at its end, and leave it playing or held as it
//! was; one that is live, which has no length, has neither. The sound is
//! one button: pressed, it mutes and unmutes; pointed at, it shows a
//! slider beside it that sets how loud the video is, on the scale a mixer
//! shows; and its picture says how loud that is. Moving the slider up
//! unmutes. Both show the sound as the system has
//! it: where the system remembers how an app's sound was left (PipeWire,
//! PulseAudio), a video starts as the last one ended, as loud and as muted,
//! and what a mixer does to it shows there too. Beside the sound is how
//! fast the video plays, which opens a menu of speeds from 0.5× to 2×; its
//! sound keeps its pitch. The speed chosen holds for the videos played
//! after it, until the applet starts again. A video that was not played
//! to its end plays on from where it was left the next time it is
//! played, whether another was played since or the applet was started
//! again: it starts, and goes there. Where it is left is kept as it
//! plays, every ten seconds, and when it is held or let go of; nothing
//! is kept of one left within five seconds of its start or of its end,
//! so one that played out, or was taken back to its start, starts over,
//! and nothing of one that is live. It is kept beside the event store
//! for as many days as the settings say notes are, counted from when it
//! was left, by a hash of the video's address and not the address
//! ([`crate::nostr::watched`]). One video plays at a time,
//! and only while it is on screen: scrolled out of view, with another view
//! in the list's place or with the popup closed it is held where it was. Its room in the row is
//! settled before anything of it is known (the proportions the note says,
//! or 16:9, never taller than wide), so playing it moves nothing. A link
//! that gives nothing away and turns out to be a video when it is asked
//! for its preview gets a card that says so, and plays in its place once
//! that is pressed. Which videos play is up to the GStreamer plugins on the
//! machine; one that can't be played says why. A video is read as it
//! comes. One that has had nothing to show for six seconds, and is not
//! still filling up, says it is slow to start and offers a button,
//! **Fetch it whole**: some files have all their pictures before any of
//! their sound, and never start read front to back. Pressed, the video is
//! fetched whole, as sound is, and played from that. It is never done
//! unasked.
//!
//! Where: [`crate::video`], [`crate::views::components::video_box`](mod@crate::views::components::video_box).
//!
//! # Sound
//!
//! a link to sound alone, a song or something said, plays where it is as
//! a video does, and by the same player. A link is sound if the note says
//! it is (an `audio/…` media type in its NIP-92 `imeta` tag), or, the note
//! not calling it a video, if its address ends like a sound file's (`mp3`,
//! `m4a`, `ogg`, `oga`, `opus`, `wav`, `flac`, `aac`). It has the bar a
//! video has, and no room over it: play and pause, how far in it is and of
//! how long, a slider to go elsewhere in it, its sound, how fast it plays,
//! and the link itself, to open in the browser. Until it is pressed the
//! bar has the link in short and nothing of it is fetched; that it is on
//! its way, and why it can't be played if it can't, are said on the bar.
//! Space plays it from the keyboard, as it does a video. One thing plays
//! at a time, a video or sound, and sound too plays only while its row is
//! on screen: scrolled out of view or with the popup closed it is held.
//! Pressed, it is fetched whole, into a file that is removed when
//! something else plays; one left behind because the applet was ended
//! first is removed the next time anything is played. A link that gives
//! nothing away, and that the note says nothing of, is not asked whether
//! it is sound: it stays a link.
//!
//! Where: [`crate::video`], [`crate::views::components::video_box`](mod@crate::views::components::video_box),
//! [`crate::nostr::content`].
//!
//! # YouTube videos
//!
//! a link to a YouTube video (its page, a short, a
//! live one, an embedded one, or the short `youtu.be` address) plays in
//! its row as any video does, in the same player: not in YouTube's own,
//! which is a program for a web engine, and there is none here. Under it
//! is what the video is called, and over it, until it is played, the
//! picture YouTube keeps for it. Pressing play asks
//! [yt-dlp](https://github.com/yt-dlp/yt-dlp), which has to be installed,
//! for a stream of the video, and plays that. It takes a few seconds, and
//! a few more when YouTube says the stream is only good to fetch a moment
//! later, which is waited for. The stream is the one YouTube keeps as a
//! single file of pictures and sound, which is small (360 lines): enough
//! for a row, and the link opens the video in the browser for more. A
//! video that is live has no such file, and is played as it comes,
//! pictures and sound, in a size near 720 lines if it comes in one: how
//! long it has gone on is shown, with no slider to go elsewhere in it
//! and no choice of speed. yt-dlp runs as you have set it up, its
//! configuration file included, so whatever it needs to get past YouTube
//! on your machine is said there; if it can't find the video, what it
//! says is shown in the video's place. YouTube changes what it sends
//! every few weeks, and a yt-dlp older than the change no longer gets its
//! streams: the video's place then says that yt-dlp wants updating, which
//! is the way out.
//!
//! Where: [`crate::youtube`].
//!
//! # What is asked of whom
//!
//! Nothing is fetched that a note, a profile or the account itself did
//! not point to, and whatever is asked of a server is seen by that server.
//!
//! Pictures are fetched over `https` only, straight from wherever a profile or a
//! note points, and are kept at the size they are shown at, in memory, within
//! a budget, and not on disk. The pages notes link to are asked the same
//! way, once each for as long as the applet runs, when the note comes into
//! view: as with a picture, the page's server sees the request. So are a
//! post on X, of X, and an item on Stacker News, of Stacker News, each by
//! its number. A video is
//! fetched by GStreamer, over `https` only, and not before it is played;
//! one that brings no picture is read as far as its first when the note
//! comes into view, and no further. Its
//! server sees those requests, and no other. A live stream is fetched
//! the same way, for as long as it plays, and not before its card is
//! pressed; the picture on its card is asked for as any picture is. Of a YouTube video, YouTube is
//! asked what it is called and for its picture when the note comes into view,
//! as any linked page is; and when it is played, yt-dlp asks YouTube for it
//! and GStreamer fetches the stream from there. Lightning
//! addresses are asked over `https` only as well, and an invoice is shown only
//! if it is for the amount chosen.
//! So are the domains of NIP-05 names, and only for a profile that is opened.
//! Relays other than the ones the config names are connected to as well: those
//! the account's relay list names, those the relay lists of the people it
//! follows or reads name, the one a bookmark of its own names, and the one the
//! address of a quoted note, a repost or a highlight names, which is whatever
//! relay its writer chose. Each of them sees the request, and where it comes
//! from. A search goes to the account's search relays, which see the words
//! searched for; a name at a domain typed there goes to that domain, and a
//! relay's address to that relay. A file that is attached goes to the
//! account's media servers, and to no other; a share link names
//! `njump.me`, which hears of nothing until somebody opens the link.
//!
//! Where: [`crate::http`], [`crate::images`], [`crate::previews`], [`crate::video`], [`crate::guide::relays`].
