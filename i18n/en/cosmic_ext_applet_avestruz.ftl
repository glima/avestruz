app-name = Avestruz

# Signing in
sign-in-prompt = Sign in with a Nostr key or a remote signer
sign-in-placeholder = nsec1…, npub1… or bunker://…
sign-in-help = A secret key (nsec) gives full access and is kept in the system keyring. A public key (npub) is read-only. A bunker address (bunker://) gives full access through a remote signer, where the key stays.
sign-in = Sign in
signing-in = Signing in…
sign-in-connecting = Connecting…
sign-in-waiting = Waiting for the remote signer. If it asks, approve the connection there.
sign-in-cancel = Cancel
sign-in-refused = The remote signer could not be connected to: { $error }
sign-in-client-key-help = If the signer only answers clients it knows, authorize this one there by its key, then sign in again. The key stays the same for this signer.
sign-in-secret-help = A bunker address with a secret in it is usually good for one use only: if it was used before, get a new one from the signer.
sign-in-copy-client-key = Copy client key
sign-in-client-key-copied = Copied
sign-out = Sign out
read-only = read-only

sign-in-error-empty = Enter a key to sign in.
sign-in-error-not-a-key = That is neither an nsec, an npub nor a bunker address.
sign-in-error-invalid-secret = That secret key (nsec) is not valid.
sign-in-error-invalid-public = That public key (npub) is not valid.
sign-in-error-invalid-bunker = That bunker address is not valid: it has to name a signer and a relay to reach it by.

# The feed
feed-mode-notes = Notes
feed-mode-replies = + Replies
feed-mode-articles = Articles
feed-look-further = Look further back
feed-new-note = Show 1 new note
feed-new-notes = Show { $count } new notes
feed-new-notes-key = Or press .
feed-nothing-recent = Nothing to show among the latest notes.
feed-following-nobody = You don't follow anyone yet.
feed-following-unknown = Finding out who you follow…
feed-refresh = Refresh
feed-search = Search
feed-notifications = Notifications
feed-notifications-new = { $count ->
    [one] One new notification
   *[other] { $count } new notifications
}
feed-compose = New note
feed-settings = Settings
feed-menu = Bookmarks, relays and settings
menu-bookmarks = Bookmarks
menu-relays = Relays
menu-media = Media servers
menu-keys = Keyboard and mouse (?)
feed-profile = Your profile
feed-loading = Loading notes…
feed-loading-older = Loading older notes…
feed-empty = No notes yet. Refresh to look again.
feed-empty-articles = No articles yet. Refresh to look again.
feed-end = That is everything the relays have.

# A note's actions
note-reply = Reply (r)
note-repost = Repost
note-reposted-by = { $name } reposted
note-reposted-by-more = { $name } and { $count } more reposted
note-via = via { $client }
note-work = PoW { $bits }
note-work-tip = Proof of work: its id was made to start with { $bits } zero bits, which costs its author some computing
via-asking = Looking up what { $client } says of itself…
via-nowhere = Nothing was found of what { $client } says of itself.
note-highlight-from = From
note-highlight-from-article = From an article by { $name }
note-highlight-from-named = From { $what }
article-card = Article · { $minutes } min read
article-card-by = Article by { $name } · { $minutes } min read
article-read = { $minutes } min read · last edited { $when }
article-untitled = Untitled
classified-card = Listing
classified-card-by = Listing by { $name }
classified-sold = Sold
classified-price-per = { $price } per { $per }
classified-edited = last edited { $when }
publication-magazine = Magazine
publication-issue = Magazine issue
publication-issue-numbered = Magazine issue { $issue }
publication-ebook = Ebook
publication-by = { $what } by { $name }
publication-published = published { $when } ago
publication-open = Open the { $format }
publication-open-file = Open the file
publication-website = Its website
publication-magazine-of = Its magazine: { $name }
article-not-found = That article could not be found.
site-card = Website · { $files ->
        [one] 1 file
       *[other] { $files } files
    }
site-card-by = Website by { $name } · { $files ->
        [one] 1 file
       *[other] { $files } files
    }
site-card-unknown = Website by { $name }
site-snapshot = Snapshot of a website · { $files ->
        [one] 1 file
       *[other] { $files } files
    }
site-snapshot-by = Snapshot of a website by { $name } · { $files ->
        [one] 1 file
       *[other] { $files } files
    }
app-by = by { $name }
app-categories = Categories
app-related = Related
app-handles = Handles
app-implements = Implements
app-available = Available on
app-show-less = Show less
app-unknown = Nothing it says of itself has been found yet.
app-kind-profiles = profiles
app-kind-notes = notes
app-kind-reposts = reposts
app-kind-reactions = reactions
app-kind-messages = direct messages
app-kind-pictures = pictures
app-kind-videos = videos
app-kind-comments = comments
app-kind-snapshots = website snapshots
app-kind-zaps = zaps
app-kind-highlights = highlights
app-kind-websites = websites
app-kind-articles = articles
app-kind-streams = live streams
app-kind-listings = classified listings
app-kind-repository = Git repository
app-kind-ebooks = ebooks
app-kind-magazines = magazines
app-kind-issues = magazine issues
app-kind-other = kind { $kind }
site-of = { $name }'s website
site-opening = Looking for a host that has it…
site-not-found = None of the hosts that serve websites kept on Nostr has that one.
note-repost-how = Repost or quote (R)
note-quote = Quote
note-like = Like
note-react = React
note-reacted = You reacted
note-react-more = More emoji
emoji-search-placeholder = Find an emoji
emoji-search-nothing = No emoji is called that.
note-show-more = Show more
note-show-less = Show less
note-zap = Zap (z)
who-reposted = Reposted by
who-reacted = Reactions
who-zapped = Zapped by
who-reading = Looking…
who-nobody = Nobody, as far as is known here
who-unsaid = Someone who does not say
who-sats = { $sats } sats
who-more = { $count ->
        [one] and 1 more
       *[other] and { $count } more
    }
note-zap-unavailable = No Lightning address to zap
note-seen-on = { $count ->
        [one] Seen on 1 relay
       *[other] Seen on { $count } relays
    }
note-share = Share (y)
note-share-copied = Copied
note-share-link = Copy web link
note-share-address = Copy Nostr address
note-share-open = Open in browser
note-bookmark = Bookmark (b)
note-bookmark-remove = Remove bookmark (b)
note-bookmark-unreadable = Your bookmarks could not be read. { $error }
note-error-gone = That note is no longer at hand, so it was not reposted. Open its thread again and repost it from there.

# Threads
thread-title = Thread
thread-back = Back (h)
thread-looking = Looking for the note…
thread-not-found = That note could not be found on the relays.
thread-loading = Loading replies…
thread-no-replies = No replies yet.
thread-reply = Reply
thread-outside-network = Outside your network · click to show
thread-folded-replies = { $count ->
    [one] +{ $count } reply
   *[other] +{ $count } replies
}

# Profiles
profile-title = Profile
profile-back = Back (h)
profile-loading = Loading notes…
profile-no-notes = No notes yet.
profile-no-articles = No articles yet.
profile-copy-npub = Copy npub
profile-npub-copied = Copied
profile-picture-failed = This picture could not be loaded.
profile-verified = This name is theirs: its domain says so
profile-show-code = Show their key as a QR code
profile-code-scan = Scan it with a Nostr client on another device to open this profile.
profile-no-code = No QR code could be made of this key.
profile-zap = Zap
profile-recommends = Recommends
profile-following = Following
profile-relays = { $count ->
        [one] Relay
       *[other] Relays
    }
profile-relay-both = read and write
profile-relay-write = write
profile-relay-read = read
search-followed-by = { $name } follows { $count ->
        [one] 1 person
       *[other] { $count } people
    }
profile-follow = Follow
profile-unfollow = Unfollow
profile-follow-anyway = Follow anyway
profile-follow-no-list = None of your relays has a follow list of yours. Following { $name } starts a new one, which replaces any list you have elsewhere.
profile-follow-error = Your follow list was not changed: { $error }
profile-follow-unreachable = no relay could be reached

# Settings
settings-title = Settings
settings-back = Back (h)
settings-version = Version { $version }
settings-account = Account
settings-text-size = Text size
settings-text-size-description = How large notes are set.
settings-text-size-sample = Notes are set like this: the quick brown fox jumps over the lazy dog.
settings-keep-open = Keep the window open
settings-keep-open-description = Avestruz stays open, over other windows, when you click something else. An outline in the colour of the desktop's window hint shows when it has the keyboard. Your shortcut brings the keyboard back to it, and closes it once it has it; Escape and its button in the panel close it.
settings-name-client = Say it was written with Avestruz
settings-name-client-description = Notes, replies and comments you publish name Avestruz as the client they were written with, which other clients may show as "via Avestruz". Reposts and reactions never do.
settings-keep = Notes kept
settings-keep-days = { $days ->
        [7] For a week
        [30] For a month
        [90] For three months
        [365] For a year
       *[other] For { $days } days
    }
settings-keep-forever = For good
settings-keep-description = How long other people's notes, and the reactions, reposts and zaps on them, stay on this machine once they were read. Older ones are asked of the relays again when they are looked at. Where you left a video is kept as long. Your own notes and your bookmarks stay.
settings-spelling = Spelling
settings-spelling-reading = Reading the dictionary…
settings-spelling-ready = What you write is checked against the system's { $name } dictionary. The words it does not have are marked; Ctrl+. with the cursor on one, or a right click on it, offers what it may have been meant to be.
settings-spelling-no-language = The system does not say what language it is set to, so the spelling of what you write is not checked.
settings-spelling-no-dictionary = No Hunspell dictionary for the system's language ({ $language }) is installed, so the spelling of what you write is not checked. With one installed (your distribution has it as a package), it is checked from the next time Avestruz starts.
settings-spelling-unreadable = The system's { $name } dictionary could not be read, so the spelling of what you write is not checked.
settings-network = Your network
settings-network-provider = In a thread and among your notifications, notes from people outside your network start folded. Your network is you, the people you follow, and anyone your trust provider ranks { $rank } or higher. Its scores are read from { $relay }, as your account's list of trust providers says (NIP-85).
settings-network-none = Your account names no trust provider (NIP-85), so no reply is folded. Name one with a client that edits that list, and notes from people it does not rank will start folded in threads and among your notifications.
settings-updates = Check for updates
settings-updates-description = Once each time it starts, Avestruz asks GitHub whether a newer release is out, and says so here if one is. Nothing about you or your account is sent.
update-available = Avestruz { $version } is out
update-whats-new = What's new
settings-logging = Logging
settings-logging-description = How much Avestruz writes to the system journal. Applies immediately.

# What the keys do
keys-title = Keyboard and mouse
keys-back = Back (h)
keys-about = Getting about
keys-note = The marked note
keys-elsewhere = Elsewhere
keys-step = The next note, and the one before. It is marked, and put at the top.
keys-top = The very top of the list
keys-page = A page down, and up, in any view that scrolls
keys-open = Open the marked note: its thread
keys-go-back = Back, as the arrow at the top left
keys-share = Share the marked note: the arrows up and down choose how, and Enter does it
keys-play = Play the marked note's video, or hold it. If a link or a website's card comes first in the note, open it
keys-fold = Show more of the marked note, a step at each press (all of a long one, then all of each card under it), and less again, the last first
keys-reply = Reply to the marked note
keys-repost = Repost or quote the marked note: the arrows up and down choose which, and Enter does it
keys-react = React to the marked note: the arrows to the side choose what with, and Enter does it
keys-zap = Zap the marked note
keys-bookmark = Bookmark the marked note, or take its bookmark off
keys-author = Show the profile of the marked note's author
keys-compose = Write a new note
keys-bookmarks = Show your bookmarks
keys-search = Search
keys-notifications = Show your notifications
keys-own-profile = Show your own profile
keys-new = Show the new notes that wait
keys-feed-mode = Above the feed or a profile's notes: the choice beside the one made, of Notes, + Replies and Articles
keys-help = Show this list
keys-publish = Publish what is being written
keys-preview = See what is being written as it will show, and go back to writing it
keys-emoji = While writing, with two letters or more of an emoji's name after it: offers the emoji (↑ ↓, Enter)
keys-mention = While writing, with the start of a name after it: offers who to mention, those you follow first (↑ ↓, Enter)
keys-spelling = While writing, on a word marked as misspelt: offers what it may have been meant to be (↑ ↓, Enter)
keys-word-move = While writing: back a word, or forward one
keys-word-delete = While writing: delete the word before the cursor, or the one after (also Ctrl+W, Ctrl+Backspace and Ctrl+Delete)
keys-line-delete = While writing: delete to the start of the line, or to its end (Ctrl+E goes to its end)
keys-leave-composer = Leave what is being written: at once if nothing is, and after asking whether to keep it as a draft if something is. In the text it rubs out first
keys-escape = Put a menu away, or close Avestruz
keys-screenshot = Save a picture of Avestruz to your pictures folder
keys-copy-picture = On a picture: copy it
keys-who = On a note's count of reposts, of reactions or of zaps: who they were
keys-open-share = On a note's share link: open it in the browser
keys-spelling-click = On a word marked as misspelt, while writing: what it may have been meant to be
keys-right-click = Right click
keys-description = The keys work on any list of notes, and are the text's where something is being typed. To open Avestruz with a key from anywhere, bind one to “cosmic-ext-applet-avestruz --toggle” in the desktop's Settings, under Keyboard, Shortcuts, Custom shortcuts.
picture-copied = Copied

# The composer
compose-title-note = New note
compose-title-reply = Reply
compose-title-quote = Quote
compose-back = Back
compose-tab-write = Write
compose-tab-preview = Preview
compose-preview-empty = Nothing written yet.
compose-spelling-none = Nothing like “{ $word }” in the dictionary
compose-placeholder-note = What's on your mind?
compose-placeholder-reply = Write a reply…
compose-placeholder-quote = Say something about it…
compose-placeholder-highlight = Say something about it, or nothing…
compose-highlight-from = From { $source }
compose-highlight-drop = Take the passage out: what is written is then a note of its own
compose-count = { $count ->
        [one] { $count } character
       *[other] { $count } characters
    }
compose-shortcut = Ctrl+Enter
compose-publish = Publish
compose-reply = Reply
compose-publishing = Publishing…
compose-cancel = Cancel
compose-cancel-tip = Leave, and keep nothing of what was written
compose-leaving = Keep what you wrote as a draft?
compose-leaving-keep = Keep it (Enter)
compose-leaving-discard = Discard it (Backspace)
compose-leaving-stay = Go on writing (Esc)
compose-pasting = Copied from { $source }. Make it a highlight of that page? What you write is then your comment on it.
compose-pasting-highlight = As a highlight (Enter)
compose-pasting-text = Text only (Backspace)
compose-pasting-nothing = Don't paste (Esc)
compose-attach = Attach a picture, a video or a sound
compose-attach-title = Attach to your note
compose-attach-kinds = Pictures, videos and sounds
compose-upload-preparing = Getting it ready…
compose-upload-sent = { $percent }%
compose-upload-cancel = Don't attach it
compose-error-parent-gone = The note you are replying to is no longer at hand. Open its thread again and reply from there.
compose-error-refused = No relay took it: { $reason }
compose-error-failed = It could not be sent: { $error }

# Zapping
zap-title = Zap
zap-back = Back (h)
zap-to = Zap { $name }
zap-sats = sats
zap-amount-placeholder = Amount
zap-comment-placeholder = Say something with it (optional)
zap-anonymous = You are not signed in with a key, so this zap will be anonymous.
zap-get-invoice = Get invoice
zap-requesting = Asking for an invoice…
zap-invoice-for = { $sats } sats for { $name }
zap-scan = Scan it with a Lightning wallet to pay.
zap-waiting = Waiting for the payment…
zap-not-seen = No payment was seen yet. If you paid, the zap will show under the note once the relays have it.
zap-plain-payment = { $name }'s wallet does not do zaps: this is a plain payment, and will not show under the note.
zap-not-seen-person = No payment was seen yet. If you paid, the zap went through all the same.
zap-plain-payment-person = { $name }'s wallet does not do zaps: this is a plain payment.
zap-no-code = This invoice is too long for a QR code. Copy it instead.
zap-copy = Copy invoice
zap-copied = Copied
zap-done = Done
zap-paid = Zapped { $sats } sats to { $name }
zap-error-address = That Lightning address cannot be used.
zap-error-unreachable = The Lightning address did not answer: { $error }
zap-error-refused = The Lightning address refused: { $reason }
zap-error-range = It takes between { $min } and { $max } sats.
zap-error-wrong-amount = The invoice that came back was not for the amount asked, and was thrown away.

# Bookmarks
bookmark-no-list = None of your relays has a bookmark list of yours. Bookmark the note again to start a new one, which replaces any list you have elsewhere.
bookmark-error = Your bookmarks were not changed: { $error }
bookmark-unreachable = no relay could be reached
bookmark-unreadable = Your bookmarks could not be read, so they were not changed. { $error }

notifications-title = Notifications
notifications-back = Back (h)
notifications-tab-all = All
notifications-tab-mentions = Mentions
notifications-tab-reactions = Reactions
notifications-tab-zaps = Zaps
notifications-loading = Looking for what is new for you…
notifications-loading-older = Looking further back…
notifications-end = That is all the relays have.
notifications-failed = No relay could be asked. They are asked again in a minute.
notifications-empty = Nothing yet. Replies, mentions, reactions, reposts and zaps show here.
notifications-empty-mentions = Nobody has replied to you or mentioned you yet.
notifications-empty-reactions = Nobody has reacted to your notes or reposted them yet.
notifications-empty-zaps = No zaps to show. A zap shows once your Lightning address says it was paid.
notification-reply = Replied to you
notification-thread-reply = Replied in a thread you are in
notification-mention = Mentioned you
notification-quote = Quoted you
notification-reaction = reacted to your note
notification-repost = reposted your note
notification-zap = zapped you { $sats } sats
bookmarks-title = Bookmarks
bookmarks-back = Back (h)
bookmarks-reading = Reading your bookmarks…
bookmarks-loading = Looking up the notes…
bookmarks-none = No bookmarks yet. The ribbon under a note bookmarks it.
bookmarks-end = That is all of them.
bookmarks-hidden = { $count ->
        [one] 1 bookmark is not shown: your relays don't have it, or it is not a note.
       *[other] { $count } bookmarks are not shown: your relays don't have them, or they are not notes.
    }

# Errors
error-dismiss = Dismiss
error-storage = The local event store could not be opened: { $error }
error-feed = Could not load notes from the relays: { $error }
error-relays-incomplete = not all of your relays answered, and those that did have no such list of yours
error-no-relay = No relay could be reached. Refresh to try again.
error-keyring = The system keyring refused: { $error }
error-remote-signer = The remote signer refused, or did not answer: { $error }
error-cipher = It could not be encrypted or decrypted with your key: { $error }
error-open-link = The link could not be opened: { $error }

relays-title = Relays
relays-back = Back (h)
relays-save = Save
relays-saving = Saving…
relays-reading = Asking your relays for your lists…
relays-read-only = Signed in read-only: your relays show here, and can't be changed.
relays-outbox = Outbox relays
relays-outbox-description = Where your notes are kept. What you write is sent here, and others look here for it. One to three is plenty.
relays-inbox = Inbox relays
relays-inbox-description = Where replies, comments, likes and zaps meant for you are sent. Others write here to reach you.
relays-messages = Direct message relays
relays-messages-description = Where direct messages for you are sent. Anyone can read which they are, and should find one to three here. They should ask who is reading (NIP-42), so that only you get yours.
relays-search = Search relays
relays-search-description = The relays asked when you search. They have to support search (NIP-50).
relays-indexer = Indexer relays
relays-indexer-description = Relays that keep everyone's profile and relay list. Asked about the people your own relays don't know.
relays-trusted = Trusted relays
relays-trusted-description = Relays you trust with who you are. Kept in your list for the clients that go by it.
relays-blocked = Blocked relays
relays-blocked-description = Relays that are never connected to because a note or someone else's list names them.
relays-use-connected = connected
relays-use-disconnected = not connected
relays-use-traffic = { $down } down, { $up } up
relays-use-attempts = { $worked } of { $all } connections worked
relays-use-latency = { $ms } ms
relays-lacks-search = Does not say it supports search (NIP-50), so a search may find nothing here.
relays-lacks-auth = Does not say it asks who is reading (NIP-42), so anyone can see which messages wait for you here, though not read them.
relays-lacks-nip = Does not say it supports NIP-{ $nip }, which the relays of this list have to.
relays-restricted-writes = Says it takes notes only from some people, so what others send you here may be refused.
relays-payment-required = Says it has to be paid before it is used, so what others send you here may be refused.
relays-auth-to-write = Says whoever connects has to say who they are first (NIP-42), so clients that don't will not reach you here.
relays-auth-to-read = Says whoever connects has to say who they are first (NIP-42), so clients that don't will not see your notes here.
relays-up = Move up
relays-down = Move down
relays-none = None set.
relays-add-placeholder = relay.example.com
relays-add = Add
relays-remove = Remove
relays-not-a-relay = “{ $typed }” is not a relay's address.
relays-not-read = Your relay lists could not be read: { $error }
relays-list-unreadable = The private part of this list could not be read, so it can't be changed here. { $error }
relays-list-unread = The private part of this list was not read.
relays-no-list = None of your relays has a list of yours for “{ $list }”. Save again to write a first one, which replaces any such list you have elsewhere.
relays-error = Your relays were not saved: { $error }
relays-unreadable = One of your lists could not be read, so it was not changed. { $error }

search-back = Back (h)
search-placeholder = People, notes, a name@domain, or an address
search-go = Search
search-people = People
search-following = following
search-notes = Notes
search-hint = Search for people by name and for notes by what they say. A name@domain, an npub, a note or an nevent is opened; a relay's address (wss://…) shows what the relay has. Nothing you search for is kept.
search-reading-relays = Asking your relays which relays you search…
search-no-relays = You have no search relays set. Add one under Relays: it has to support search (NIP-50).
search-open-relays = Relays
search-searching = Searching…
search-nothing = Nothing found.
search-failed = The search did not go through: { $error }
search-no-such-name = Nobody goes by { $name } there, or the domain did not answer.
search-relay-people = A relay's address shows the notes it got last. Search for people by name.
search-relay-searches = searches (NIP-50)
search-relay-no-search = does not say it searches
search-relay-end = That is everything this relay has.
follow-no-list-elsewhere = None of your relays has a contact list of yours. Open their profile to follow them all the same.
search-secret = That is a secret key. It was not sent anywhere, and has been cleared.

# Videos
video-play = Play (Space)
video-pause = Pause (Space)
video-back = Back { $seconds } seconds
video-forward = Forward { $seconds } seconds
video-mute = Mute
video-unmute = Unmute
video-speed = Playback speed
video-open = Open in the browser
video-loading = Loading…
video-stalled = This is slow to start. Some videos only play once they are fetched whole.
video-stalled-stream = This stream is not starting. It may be over, or one that can't be played here.
video-fetch-whole = Fetch it whole
video-failed = This video can't be played here. { $error }
video-offer = Video
post-answers = Replying to { $name }
stream-card = Live stream
stream-live = LIVE
stream-watching = { $count } watching
stream-started = started { $ago } ago
stream-planned = Live stream · yet to start
stream-ended = Live stream · over
stream-recorded = Live stream · over · recording
stream-unknown = Not found on the relays asked.
stream-of = Live stream by { $name }
stream-by = by { $name }
stacker-sats-unit = sats
stacker-comments = { $count ->
        [one] 1 comment
       *[other] { $count } comments
    }
stacker-replies = { $count ->
        [one] 1 reply
       *[other] { $count } replies
    }
stacker-votes = { $count ->
        [one] 1 vote
       *[other] { $count } votes
    }
stacker-boost = boost { $sats }
stacker-bounty = bounty { $sats }
stacker-under = Re: { $title }
stacker-comment = Comment
sound-failed = This can't be played here. { $error }
video-ytdlp-missing = Playing a YouTube video takes yt-dlp, which is not installed.
video-ytdlp-slow = yt-dlp did not answer in time.
video-ytdlp-runtime = yt-dlp has no JavaScript runtime to read YouTube with. Its wiki says how to give it one: github.com/yt-dlp/yt-dlp/wiki/EJS
video-ytdlp-outdated = YouTube has changed since your yt-dlp was made, and it can no longer read it. Update yt-dlp, then play this again.
video-ytdlp-failed = yt-dlp says: { $error }

# Media servers
media-title = Media servers
media-back = Back (h)
media-save = Save
media-saving = Saving…
media-reading = Asking your relays for your list…
media-read-only = Signed in read-only: your media servers show here, and can't be changed.
media-description = Where the pictures, videos and sounds you attach to a note are kept (Blossom). A file is sent to the first server that takes it, and the others fetch a copy from there, so that it is still to be found when one of them is gone.
media-none = None set. Add one to attach files to your notes.
media-first = Files are sent here first
media-copy = Fetches a copy
media-up = Move up
media-down = Move down
media-remove = Remove
media-add-placeholder = cdn.example.com
media-add = Add
media-privacy = Before a JPEG, a PNG or a WebP is sent, everything in the file that is not the picture is left out: where and when it was taken, with what, and by whom. Other files, videos among them, are sent as they are.
media-needed = Add a media server to attach files to your notes.
media-not-a-server = “{ $typed }” is not a media server's address. It has to be an https one.
media-not-read = Your media server list could not be read: { $error }
media-no-list = None of your relays has a media server list of yours. Save again to write a first one, which replaces any such list you have elsewhere.
media-error = Your media servers were not saved: { $error }

# Attaching
attach-unreachable = could not be reached ({ $error }).
attach-refused = said no ({ $status }): { $reason }.
attach-unreadable-answer = took it, and what it said of where it is could not be read ({ $error }).
attach-error-chooser = The file chooser could not be opened: { $error }
attach-error-read = { $name } could not be read: { $error }
attach-error-empty = { $name } is empty.
attach-error-too-large = { $name } is { $size }, and the most that is attached is { $most }.
attach-error-unreadable = { $name } is not put together as a file of its kind is, so what it says beside what it shows could not be left out. It was not sent.
attach-error-damaged = { $name } did not come through having what it says beside the picture left out. It was not sent.
attach-error-sign = { $name } was not sent. { $error }
attach-error-refused = No media server took { $name }. { $servers }
