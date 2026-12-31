<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="96" alt="Relay Inbox logo">
</p>

# Relay Inbox

A desktop mail client built around Proton Mail. It talks to [Proton Mail Bridge](https://proton.me/mail/bridge) on your own machine, so your mail stays end-to-end encrypted with Proton and nothing goes through a server of mine. Gmail, iCloud, Yahoo, Fastmail and any other IMAP/SMTP mailbox can sit next to it and get the same privacy tools.

I built it because I wanted the privacy tools from Proton's web app (tracker blocking, clean links) in a native window that opens fast and gets out of the way.

Windows is the main target right now. macOS and Linux builds come out of the same code and are published with each release, but they get less testing.

![A conversation open in Relay Inbox, with the folder list and inbox beside it](docs/screenshots/conversation.png)

| | |
| --- | --- |
| ![Checking where a tracking link really goes before opening it](docs/screenshots/link-check.png) Check where a link really goes before it opens | ![A calendar invitation with Accept, Maybe and Decline](docs/screenshots/invitation.png) Answer invitations in place |
| ![Writing a reply](docs/screenshots/compose.png) Write with templates, pictures and drafts that save themselves | ![Totals of trackers, links and images dealt with](docs/screenshots/privacy.png) See what has been kept out |

| ![Rules that file mail as it arrives](docs/screenshots/rules.png) Rules that file, label and mark mail as it arrives | ![Picking when a snoozed message comes back](docs/screenshots/snooze.png) Snooze a message until you can deal with it |
| ![Adding a Gmail account](docs/screenshots/accounts.png) Proton, Gmail, iCloud, Yahoo, Fastmail or any IMAP server | ![An away message with dates](docs/screenshots/auto-reply.png) An away message that never answers newsletters |

![The dark theme, with an HTML newsletter recoloured to match](docs/screenshots/dark.png)

![The blue accent colour](docs/screenshots/blue.png)

| ![The built-in VPN, connected](docs/screenshots/vpn.png) A WireGuard VPN built into the app | ![Website icons as sender pictures](docs/screenshots/sender-icons.png) Website icons as sender pictures |
| --- | --- |

Screenshots show sample mail.

## What it does

**Mail**

- Several accounts, several addresses per account, and a combined "All inboxes" view
- Conversations: a message and its replies as one row, your own replies included
- All the Proton system folders, plus your own folders and labels (create, rename, delete)
- Label chips on messages; drag messages onto folders and labels
- Reply, reply all, forward, archive, move, label, star, mark unread, one at a time or in bulk, with undo
- Search as you type in the current folder or everywhere, full-text search through Bridge on Enter
- Calendar invitations with Accept / Maybe / Decline
- Attachment preview (pictures, PDF, text, audio, video), print, save as PDF or `.eml`. Attachments that can run programs can be saved but are never opened
- Rules that file, label, star or mark mail as it arrives
- Snooze a message until later
- Auto-reply while you are away, which never answers newsletters or other automatic mail
- Pop-out windows for a message or the composer

**Writing**

- Rich text composer with attachments, Cc/Bcc, drafts that save themselves, undo send and send later
- Paste pictures into the text, drop files to attach
- Templates, and a signature per address
- An address book with `.vcf` import and export

**Privacy**

- Open-tracking pixels are stripped before a message is shown
- Remote images stay hidden until you ask, with an allow list for senders you trust
- Built-in WireGuard VPN for pictures, sender icons and links: paste a config and connect, with no Docker, driver or administrator rights
- Or your own HTTP or SOCKS5 proxy, so senders never see your IP address
- Optional sender pictures from website icons, fetched through the VPN or proxy
- Tracking tags (`utm_*`, `fbclid`, `gclid` and friends) are removed from links, and known redirect wrappers (Google, Outlook Safe Links, Proofpoint and others) are skipped
- Before a link opens you see where it really goes, next to what the sender wrote. For click-tracking links you can look up the real destination first
- With a proxy set, links can open in a private window that goes through it instead of in your browser
- One-click unsubscribe (RFC 8058), with mailto and web fallbacks
- Block a sender, and see running totals of what has been blocked
- Messages are sanitised and shown in a sandboxed frame under two separate content policies, each of which blocks scripts on its own
- Your Bridge password lives in the system keychain (Credential Manager, Keychain, Secret Service)

**App**

- New mail is pushed the moment Bridge has it (IMAP IDLE), with notifications
- Keeps working while Bridge is closed: changes and outgoing mail are queued and go through when it is back
- Optional tray icon, start with the computer, unread badge
- Light and dark themes (HTML mail is recoloured for dark), orange or blue accent, a picture or badge per account, compact list option, keyboard shortcuts (press `?`)

## Install

Grab the installer for your system from the [latest release](https://github.com/jeisonbeast/relay-inbox/releases/latest).

| System  | File |
| ------- | ---- |
| Windows | `Relay.Inbox_x.y.z_x64-setup.exe` |
| macOS 14 or newer | `Relay.Inbox_x.y.z_universal.dmg` |
| Linux   | `.AppImage` or `.deb` |

The Windows installer is not code-signed yet, so SmartScreen will warn the first time. Choose "More info", then "Run anyway". On macOS, right-click the app and pick Open the first time.

After that the app keeps itself up to date. It checks GitHub when it starts, shows what changed, and installs the update when you say so.

## Setting it up

1. Install Proton Mail Bridge and sign in. (Bridge needs a paid Proton plan.)
2. In Bridge, click your account to see its mailbox details.
3. Open Relay Inbox and paste the **username** and **password** Bridge shows you. This is the Bridge password, not your Proton password.

The defaults (`127.0.0.1`, IMAP 1143, SMTP 1025, STARTTLS) match Bridge out of the box. If you changed them in Bridge, open "Connection details" in the account form.

### Other providers

Pick the provider at the top of the account form. The servers are filled in for you; what you need is an **app password**, because none of these accept your normal password from a mail app.

| Provider | Where the app password comes from |
| --- | --- |
| Gmail | Google Account > Security, with 2-Step Verification on, then `myaccount.google.com/apppasswords` |
| iCloud | `account.apple.com` > Sign-In and Security > App-Specific Passwords |
| Yahoo | Yahoo Account Security > Generate app password |
| Fastmail | Settings > Privacy & Security > App passwords |
| Other | Enter the incoming (IMAP) and outgoing (SMTP) servers your provider lists |

Outlook, Hotmail and Microsoft 365 are not supported yet. Microsoft switched off passwords and app passwords for mail apps and only accepts its own sign-in window.

## Building from source

You need Node 22 or newer, Rust (stable) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
npm install
npm run app          # run the desktop app with hot reload
npm run tauri build  # build an installer
```

`npm run dev` on its own serves the interface in a browser with a small demo mailbox. Handy when you only want to work on the UI.

Tests for the mail engine (link cleaner, sanitiser, parser, cache, invitations):

```sh
cargo test --manifest-path src-tauri/Cargo.toml
```

Two more tests run against a real mailbox. They create their own messages (subject "Relay Inbox self-test") and clean up after themselves:

```sh
RELAYINBOX_TEST_USER=you@proton.me RELAYINBOX_TEST_PASS=bridge-password \
  cargo test --manifest-path src-tauri/Cargo.toml live_ -- --ignored
```

## How it is put together

```
src/                 React + TypeScript interface
  components/        sidebar, list, reader, composer, settings, updater
  store.ts           app state
  api.ts             typed calls into the Rust side
src-tauri/src/
  commands.rs        everything the interface can ask for, and the offline queue
  watch.rs           one push (IDLE) watcher per account
  shell.rs           tray icon, unread badge, running in the background
  mail/
    imap_client.rs   IMAP: folders, sync, flags, move, search, push
    smtp.rs          building and sending mail
    ics.rs           calendar invitations and replies
    sanitize.rs      HTML clean-up, tracker and image blocking
    remote_images.rs loading pictures through a proxy
    links.rs         link cleaner and redirect unwrapping
    trackers.rs      the lists the privacy features use
    store.rs         SQLite cache
```

## Releasing

1. `npm run bump 0.2.0`
2. Write what changed under the new heading in `CHANGELOG.md`
3. Commit and push to `main`

The release workflow builds the installers, signs the update files, writes `latest.json` for the in-app updater and publishes the release with the changelog section as its notes. The app shows the same text when it offers the update and again after it has updated. A push that does not change the version number does not release anything, and the workflow refuses to release a version that has no changelog entry.

The workflow needs one repository secret, `TAURI_SIGNING_PRIVATE_KEY`, holding the update signing key that matches the public key in `src-tauri/tauri.conf.json`.

## Good to know

- Rules, snooze, send later and the auto-reply run inside Relay Inbox, not on the mail server. They work while it is open (in the tray counts) and catch up when it next starts. For an away message that works with the computer off, use your provider's own (for Proton, at mail.proton.me).
- "Open through proxy" shows the page in a small private window inside Relay Inbox. It is a plain page viewer without tabs, an address bar or downloads.
- Blocking a sender happens in Relay Inbox, not in your Proton account. Proton's own block list, filters and auto-reply are not reachable through Bridge.
- Conversations are built from the mail Relay Inbox has downloaded: the folder you are in, Sent, your labels and the most recent part of All Mail. A very old message filed away long ago may be missing from a thread until that folder has been opened once.
- Label chips appear once the label folders have been fetched, a few seconds after the first start.
- The built-in VPN is a WireGuard tunnel that lives inside the app (Settings > Privacy). It carries only what Relay Inbox itself fetches for you: pictures in mail, sender icons and the private link window. Your mail connection and the rest of the computer are not routed through it; for that, run your VPN's own app. Configs with a preshared key are not supported yet.
- If you only have an OpenVPN username and password, Settings > Privacy can start a small Docker container ([Gluetun](https://github.com/qdm12/gluetun)) from a terminal and use it as a proxy. That route needs Docker.
- A plain HTTP or SOCKS5 proxy works too, for example a local Tor service (`socks5://127.0.0.1:9050`) or an SSH tunnel to a server of your own (`ssh -D 1080 you@server`, then `socks5://127.0.0.1:1080`).
- Sender icons and the "icon from the provider's website" option download a site's own icon at your request. Relay Inbox does not ship anyone's logo.
- On Linux the tray icon needs `libayatana-appindicator3`. Without it Relay Inbox runs as a normal window.

## Not there yet

- Languages other than English
- Outlook, Hotmail and Microsoft 365 (needs Microsoft's sign-in window)
- Encrypted-to-outside and expiring messages (Bridge does not expose them)
- Code signing for the Windows and macOS installers

## License

MIT. See [LICENSE](LICENSE).

Relay Inbox is an independent project and is not affiliated with Proton AG.
