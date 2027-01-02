# Changelog

Every release is listed here. The app shows the matching section after it updates, and the
same text goes on the GitHub release page.

## 0.7.1 — 2027-01-02

### Fixed
- **Empty Trash and Empty Spam.** The folder was emptied in one long request with nothing on screen while it ran; on a server that deletes slowly (Proton Mail Bridge with a full Trash, above all) that could run into the time limit and end with nothing visibly done. The list now clears at once and the server is emptied a batch at a time with a running count ("300 of 1,240 deleted"), on its own connection so reading mail carries on. If the server refuses, the app says so and says why.

### Faster
- **New mail shows up the moment the server reports it.** The app used to wait 1.2 seconds after the first sign of new mail and then sync the whole folder before showing anything. It now looks at the newest mail straight away, puts it in the list, announces it, and fetches its words so it opens without waiting; the full sync follows behind.
- **No more missed arrivals.** A change the server mentioned in the gap between two waits was thrown away unseen, and that message then sat unnoticed until the next timed check. Nothing is thrown away now, and every quiet wait ends by asking the server outright.

### Good to know
- With Proton Mail, a new message reaches the app when Proton Mail Bridge has downloaded it; the app cannot see it before Bridge does.

## 0.7.0 — 2027-01-01

Everything in a folder is listed, and pictures through the VPN are kept and shown faster.

### Fixed
- **Folders show all of their mail.** Only the newest 100 messages were listed, with a button at the very bottom for more. A folder now fills in by itself after it opens, a batch at a time, until everything is there (up to 5,000 messages; past that, older mail loads as you scroll). Long lists stay quick: only the rows that change are redrawn, and rows far off screen are not drawn at all.
- **A message that could not be sent no longer stops mail from coming in.** With a queued or scheduled message waiting and the outgoing server unreachable, every refresh failed with "Could not reach the mail server" and the inbox stopped updating. The message now simply waits, and everything else carries on.
- **"Run on the inbox now" covers the whole inbox**, not only its newest 200 messages.
- **Pictures no longer fail for five minutes** after a message was opened while the VPN was still connecting.
- The on/off switch next to each rule was squashed and sat on top of the rule's name.

### Faster pictures through the VPN or a proxy
- **Pictures are kept on your computer** once fetched (for 30 days, up to 400 MB). Opening the message again, today or after restarting the app, shows them without asking the sender's server at all.
- **Pictures go straight to the window.** Each one used to be packed into the message, which was then sent to the window again for every batch that arrived. The window now asks the app for each picture directly, so a picture shows the moment it is here and the message itself is loaded once. Where a system does not allow this, the app notices at start and uses the previous way.
- **New option: get pictures ready before you open a message** (Settings, Privacy; off by default). The newest messages' pictures are fetched through the VPN ahead of time, so they are already there when you open one. A sender can then see that a picture was fetched when the message arrived, but no longer whether or when you read it.
- Messages that scroll into view are prepared, so they open at once too, not only the top of the list.
- A picture that did not arrive leaves a gap instead of a broken-image box.

### New
- **Test speed** in the VPN settings: times a first connection to a site, a round trip, and a short download through your VPN, so "slow" can be told apart from "far away".

### Good to know
- With "Clear cache" the kept pictures are removed together with downloaded mail.

## 0.6.0 — 2027-01-01

The VPN release: pictures and links through the built-in VPN were slow because of faults in the tunnel itself, not your connection. They are fixed, and the whole app was gone through again.

### Fixed: the built-in VPN
- **Only one connection at a time really worked.** Opening a second connection through the tunnel silently cut off the one before it, which then hung until it timed out. A message with a dozen pictures asks for them together, so most of them stalled and many never arrived. Every connection now runs side by side.
- **Each packet waited for a timer.** The tunnel handled one packet, then waited for the next millisecond tick before the next one. Packets are now handled as they arrive and in batches.
- **Every step of a secure connection waited up to 40 ms** on the short hop between the app and its own tunnel. That wait is gone.
- A connection now and then failed at once for no reason when the local port it picked was taken.

### Faster
- **Pictures appear the moment they arrive**, swapped into the open message in place. The message is no longer reloaded for each batch, so nothing flickers or jumps while it fills in.
- Connections to a sender's picture host are kept and reused for the next picture and the next message, and HTTP/2 is used where the host offers it.
- Sixteen pictures are fetched at once, and name lookups through the VPN are remembered for ten minutes.

Measured against a test VPN server on this project's test rig, before and after: twelve pictures requested together went from one arriving and eleven timing out after six seconds, to all twelve in 0.02 s, or 0.55 s with 80 ms of round-trip delay added to imitate a distant server. A 3 MB download through the tunnel went from 1.7 MB/s to about 200 MB/s on the local rig. A sixteen-picture newsletter opened in the app through the delayed tunnel had all its pictures in about two seconds.

### Fixed: everywhere else
- **Writing a message with the keyboard.** Pressing C and typing straight away could lose the first letters because the address field did not have the focus yet. Tab in the address field now finishes the address and moves on to the subject; it used to stay put, so a subject typed next became a second "address".
- **Notices no longer cover the Send button.** "Archived", "Message sent" and the like appeared on top of the toolbar of a message being written.
- **Folder and label menus work from the keyboard**: type a few letters and press Enter, or use the arrow keys. Folders are listed in the same order as the sidebar, and the button's tooltip no longer sits on top of the search box.
- Replying to a message that has no date of its own no longer quotes it as "On , Sender wrote:".
- An attachment without a file name is named for what it is ("invitation.ics", "attachment-2.pdf") instead of "attachment-1", so it opens in the right app.
- The link check and the pictures notice say "VPN" when the VPN is what is in use, instead of "proxy".

### Good to know
- Through a VPN, each new host still costs a few round trips before its first picture (name lookup, connection, secure handshake). With a nearby server that is a fraction of a second; a far-away server multiplies it. Choosing a VPN server close to you is the one thing that still makes a visible difference.

## 0.5.4 — 2027-01-01

### Fixed
- **The subject no longer appears a second time inside the message.** Many senders put the subject in the message's hidden page title; its words were being shown as the first line of the mail. Titles are now left out, as in any other mail app.

## 0.5.3 — 2026-12-31

Messages open at once.

### Faster
- **Messages are downloaded before you open them.** Until now only the list was kept on your computer, and each message was fetched from the server the first time you clicked it. The newest 200 messages of the folder you are in (and your recent sent mail) are now downloaded in the background right after the list, so opening one needs no trip to the server.
- **The messages you are likely to read next are prepared ahead**: the top of the list, the ones beside the message you have open, and the one the pointer rests on. Clicking shows them straight away, with no loading state in between.
- A message you have already looked at reappears instantly when you go back to it.
- The same message filed in several places (a label and All Mail, for example) is downloaded once.
- Downloading ahead uses its own connection, so it never holds up opening, moving or marking mail.

### Good to know
- Preparing a message ahead never contacts the sender: no pictures are fetched and nothing counts as read until you really open it.
- Messages over 4 MB are still fetched when opened. Downloaded messages are kept up to 1 GB in total; past that the oldest are dropped and fetched again if needed. "Clear cache" in Settings removes them all.
- Messages that were downloaded can be read while the mail server or Proton Mail Bridge is unreachable.

## 0.5.2 — 2026-12-31

More speed for pictures and links through the VPN.

### Faster
- **Pictures appear one by one as they arrive.** A message no longer waits for its slowest picture: what has arrived is shown after a couple of seconds at most, and the rest fill in.
- Up to twelve pictures are fetched at the same time, and a picture that failed is not asked for again until you press "Try again".
- The VPN accepts data in much larger pieces, which lifts the ceiling on download speed for pages and large pictures over an ordinary internet connection.

### Fixed
- Following a click-tracking link to see where it leads ("Find out where this goes") went out directly even with the VPN or a proxy on. It now goes through them like everything else.

## 0.5.1 — 2026-12-31

A speed release.

### Fixed
- **The built-in VPN was about forty times slower than it should be.** Every connection through it waited up to a second at each step, so pictures timed out and showed "could not be loaded". A picture that took nearly two seconds now takes a twentieth of one.
- **Messages no longer wait for their pictures.** With the VPN or a proxy on, the text shows at once and pictures are swapped in as they arrive.
- "Try again" only fetches the pictures that are still missing, and pictures already fetched are remembered while the app is open.
- A slow or dead picture server can hold a message for 25 seconds at most, not minutes.
- **The folder list no longer holds up the message list.** Counting unread mail in every folder used the same connection as loading the list, so with many folders or labels everything queued behind it. It now has its own connection, asks for all counts in one request where the server allows it, and repeated requests are merged.
- The sidebar appears at once at start, from what it showed last time.
- Connecting to the mail server is quicker: the secure-connection setup is done once, not for every connection.
- Sent and label folders are refreshed after the inbox is on screen, not at the same moment.

## 0.5.0 — 2026-12-31

### New
- **Built-in VPN (WireGuard)**: paste a WireGuard config under Settings > Privacy and press Save and connect. The tunnel runs inside Relay Inbox: no Docker, no terminal, no administrator rights, and the rest of the computer is not touched. Pictures in mail, sender icons and private link windows go through it. With "Connect when Relay Inbox starts" on, nothing is loaded outside the VPN while it is down.
- **Sender pictures from website icons**: optionally show the icon of a sender's website instead of initials. Off by default; when on it goes through the VPN or proxy, asks each site at most once a month and never looks up personal mailboxes such as Gmail.
- **Account icon from the provider's website**: when choosing how an account is shown, "Icon from ...'s website" downloads the icon that Proton, Gmail, iCloud, Yahoo or Fastmail show for themselves.
- **Run the Docker VPN from a terminal**: for an OpenVPN login, a "Run in a terminal" button opens a terminal that starts the container and asks before installing anything. Relay Inbox now says up front when Docker is missing or not running.

### Good to know
- The built-in VPN does not support WireGuard configs with a preshared key yet.
- The config is stored in the system keychain because it holds a private key.

## 0.4.0 — 2026-12-31

### New
- **Accent colour**: choose between the orange and a new blue in Settings > General. It applies to buttons, links, selection and unread markers, in light and dark.
- **Account pictures**: each account can show its initial, a coloured provider badge, or a picture of your own (a logo or a photo). Set it when adding or editing the account.

### Fixed
- In the dark theme, plain-text messages were drawn on a white panel that made them unreadable.

## 0.3.1 — 2026-12-31

A hardening release from a full review of the app before wider use.

### Fixed
- A mail connection that died quietly (the computer slept, the network or VPN dropped) could leave the app waiting for ever. Connections now have time limits and recover on their own.
- A wrong port or security setting when adding an account now fails within seconds with a plain message instead of hanging.
- "Open through proxy" could fail to open its window on Windows.
- One malformed message can no longer close the whole app.
- On servers that do not file sent mail themselves, the copy in Sent now keeps its Bcc line.
- A scheduled message whose attachment was moved or deleted is put in Drafts instead of being retried for ever.
- A broken settings file no longer stops the app from starting.

### Safer
- Attachments that can run programs (.exe, .bat, .scr, macro-enabled Office files and the like) can be saved but are never opened from Relay Inbox.
- Adding an account now also signs in to the outgoing server, so wrong sending settings show up at setup instead of on the first message.
- If a screen fails to draw, you get an explanation and a Reload button instead of an empty window.

### Changed
- macOS 14 or newer is now required. The private link window added in 0.3.0 depends on it, and that version did not start on older systems.
- Every provider except Proton has a "Sign-in name" field under Connection details, for mailboxes where the sign-in is not the email address (some iCloud accounts).

## 0.3.0 — 2026-12-31

### New
- **Rules**: file, label, star or mark mail as read as it arrives, by sender, recipient, subject or text. Settings > Rules & away, with a button to run them over what is already in the inbox.
- **Snooze**: the alarm clock above a message hides it until the time you pick, then it comes back to the inbox as unread.
- **Send later**: the clock next to Send holds a message until the time you pick. Waiting messages are listed under Scheduled and can be cancelled back into Drafts.
- **Auto-reply**: an away message per account, with optional first and last day. Each person is answered once; newsletters, mailing lists and no-reply addresses are never answered.
- **Gmail labels**: on Gmail accounts, labels show as labels. A message keeps its label chips, and adding or removing one works the same as on Proton.
- **Open links through the proxy**: with a proxy set, a link can open in a private window inside Relay Inbox that goes through it and keeps no cookies or history. Settings > Privacy can make that the default.
- **WireGuard**: the VPN guide in Settings > Privacy now also takes a pasted WireGuard configuration.
- The link check shows the address as written in the message next to the cleaned one that will open.

### Fixed
- Links in messages did nothing when clicked on macOS and Linux.
- The link check now lists the tracking tags that were removed from a link. Before, it was only ever shown the cleaned link and had nothing to report.

### Good to know
- Rules, snooze, send later and the auto-reply run inside Relay Inbox, so it has to be open (in the tray is fine). Anything that came due while it was closed is handled when it next starts.

## 0.2.0 — 2026-12-31

### New
- **Gmail, iCloud, Yahoo, Fastmail and any other IMAP/SMTP mailbox** work next to Proton. Pick the provider when adding an account and the server settings fill themselves in; "Other" takes any incoming and outgoing server.
- Setup steps for each provider on the first screen, including where to get the app password each one asks for.
- On servers that do not file sent mail themselves, a copy of what you send is put in Sent.
- Archive works on Gmail, which has no Archive folder: the message leaves the inbox and stays in All Mail.
- **Proton VPN for pictures in mail**: Settings > Privacy has a short guide that turns your Proton VPN OpenVPN username and password into a small local proxy, so remote images load through the VPN.

### Changed
- Messages about a lost connection no longer assume the account is a Proton one.

### Not yet
- Outlook, Hotmail and Microsoft 365. Microsoft only accepts its own sign-in window, which is not built yet. The account form says so instead of failing with a password error.

## 0.1.0 — 2026-12-30

First release.

### Mail
- Connects to Proton Mail through Proton Mail Bridge, with support for several accounts and several addresses per account.
- **Conversations**: a message and its replies show as one row, including the replies you sent. Turn it off in Settings if you prefer one row per message.
- **All inboxes**: with more than one account, a combined inbox sits at the top of the sidebar.
- Inbox, Drafts, Sent, Starred, Archive, Spam, Trash and All Mail, plus your Proton folders and labels. Create, rename and delete folders and labels from the sidebar.
- **Labels on messages**: label chips show in the list and on the open message, and can be removed with a click.
- Reply, reply all, forward, archive, delete, move, label, star and mark unread, one message at a time or in bulk.
- **Undo** for archive, delete and move, and for send.
- **Drag and drop**: drag messages onto a folder or label in the sidebar.
- Instant search as you type, in the current folder or everywhere, with full-text search on Bridge when you press Enter.
- **Calendar invitations**: see the event and answer with Accept, Maybe or Decline.
- **Attachment preview** for pictures, PDFs, text, audio and video, without leaving the app.
- Print a message, save it as a PDF from the print dialog, or save it as an `.eml` file.
- Open a message or the composer in a window of its own.

### Writing
- Rich text composer with attachments, Cc and Bcc, drafts and undo send.
- Drafts save themselves while you type.
- Paste or insert pictures into the text, and drop files onto the composer to attach them.
- **Templates** for messages you write often.
- A signature per address, with a default for the rest.
- **Contacts**: keep an address book, import and export `.vcf` files, and get suggestions while typing recipients.

### Privacy
- **Tracker blocking**: open-tracking pixels are removed before a message is displayed.
- **Remote images** stay hidden until you ask, with an allow list for senders you trust.
- **Image proxy**: load remote pictures through an HTTP or SOCKS5 proxy of your choice, so senders see the proxy's address instead of yours.
- **Link cleaner**: tracking tags such as `utm_source` and `fbclid` are stripped and known redirect wrappers are skipped.
- **Link check**: see where a link really goes before it opens, and look up the real destination behind click-tracking links.
- **One-click unsubscribe** for newsletters that support it.
- **Block a sender**: their new mail goes straight to Spam while Relay Inbox is running.
- **Privacy totals**: Settings shows how many trackers, links and images have been dealt with.
- Messages are shown in a locked-down frame where scripts cannot run.

### App
- New mail arrives the moment Bridge has it, with desktop notifications.
- **Works while Bridge is closed**: read what is already downloaded, and archive, delete, flag or send. Changes are saved and go through when Bridge is back.
- **Runs in the background**: optional tray icon, start with your computer, and an unread badge on the taskbar or dock.
- Light and dark themes, with dark rendering for HTML messages. Comfortable and compact lists. Keyboard shortcuts (press `?`).
- Built-in updates: Relay Inbox checks GitHub for a new version and installs it for you.
