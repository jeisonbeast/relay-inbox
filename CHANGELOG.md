# Changelog

Every release is listed here. The app shows the matching section after it updates, and the
same text goes on the GitHub release page.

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
