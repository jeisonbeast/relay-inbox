# Security

## Reporting a problem

Please report security problems privately, not in a public issue: use **Report a vulnerability** under the Security tab of this repository (GitHub private advisories). Include what you found, how to reproduce it and which version you used.

Only the latest release gets fixes. The app updates itself, so staying current takes no effort.

## How Relay Inbox protects you

- **No server of ours.** The app talks to Proton Mail Bridge on your computer, or straight to your mail provider. There is no account with us, no telemetry and no analytics.
- **Passwords** are kept in the operating system keychain (Windows Credential Manager, macOS Keychain, Secret Service on Linux), never in a file. So is the built-in VPN's WireGuard config, which holds a private key.
- **Encryption in transit.** Every mail connection uses TLS with normal certificate checks. The single exception is Proton Mail Bridge on `127.0.0.1`, which uses a self-signed certificate on your own machine.
- **Mail content** is sanitised before it is shown, then drawn in a sandboxed frame under two separate content policies, each of which blocks scripts on its own.
- **Remote content** is off until you ask for it, and can be fetched through the built-in VPN or your own proxy. With the VPN set to connect at start, nothing is fetched outside it while it is down.
- **Attachments** that can run programs can be saved but are never opened by the app.
- **Updates** are downloaded from this repository's releases and only installed if their signature matches the key built into the app.
- **The private link window** has no access to your mail, settings or anything else inside the app.

## What it does not protect against

- The installers are not code-signed yet, so Windows and macOS warn on first launch.
- Mail cached on your computer is stored in a local database that is not encrypted by the app. Use full-disk encryption (BitLocker, FileVault, LUKS).
- A proxy or VPN hides where a picture or link is opened from, not that it was opened.
