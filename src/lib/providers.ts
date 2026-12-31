import type { Account } from "../types";

export type ProviderId = "proton" | "gmail" | "icloud" | "yahoo" | "fastmail" | "other";

type Server = Pick<Account, "host" | "imapPort" | "security" | "smtpHost" | "smtpPort" | "smtpSecurity">;

export interface Provider {
  id: ProviderId;
  name: string;
  server: Server;
  example: string;
  /** What the password field should be called, and what to tell people about it. */
  passwordLabel: string;
  passwordHint: string;
  /** Shown on the first-run screen. */
  steps: [string, string][];
}

export const PROVIDERS: Provider[] = [
  {
    id: "proton",
    name: "Proton",
    server: { host: "127.0.0.1", imapPort: 1143, security: "starttls", smtpHost: "", smtpPort: 1025, smtpSecurity: "" },
    example: "you@proton.me",
    passwordLabel: "Bridge password",
    passwordHint: "Paste from Bridge, not your Proton password",
    steps: [
      ["Open Proton Mail Bridge", "and sign in to your Proton account."],
      ["Click your account", "in Bridge to see its mailbox details."],
      ["Copy the username and password", "shown there into this form. The Bridge password is different from your Proton password."],
    ],
  },
  {
    id: "gmail",
    name: "Gmail",
    server: { host: "imap.gmail.com", imapPort: 993, security: "ssl", smtpHost: "smtp.gmail.com", smtpPort: 465, smtpSecurity: "ssl" },
    example: "you@gmail.com",
    passwordLabel: "App password",
    passwordHint: "16 letters from your Google Account, not your normal password",
    steps: [
      ["Turn on 2-Step Verification", "in your Google Account, under Security. App passwords only exist once it is on."],
      ["Create an app password", "at myaccount.google.com/apppasswords. Name it Relay Inbox."],
      ["Paste the 16 letters", "into this form along with your Gmail address."],
    ],
  },
  {
    id: "icloud",
    name: "iCloud",
    server: { host: "imap.mail.me.com", imapPort: 993, security: "ssl", smtpHost: "smtp.mail.me.com", smtpPort: 587, smtpSecurity: "starttls" },
    example: "you@icloud.com",
    passwordLabel: "App-specific password",
    passwordHint: "From account.apple.com, not your Apple Account password",
    steps: [
      ["Sign in at account.apple.com", "and open Sign-In and Security."],
      ["Choose App-Specific Passwords", "and create one named Relay Inbox."],
      ["Paste it into this form", "along with your iCloud address."],
    ],
  },
  {
    id: "yahoo",
    name: "Yahoo",
    server: { host: "imap.mail.yahoo.com", imapPort: 993, security: "ssl", smtpHost: "smtp.mail.yahoo.com", smtpPort: 465, smtpSecurity: "ssl" },
    example: "you@yahoo.com",
    passwordLabel: "App password",
    passwordHint: "From Yahoo Account Security, not your normal password",
    steps: [
      ["Open Yahoo Account Security", "at login.yahoo.com/account/security."],
      ["Choose Generate app password", "and name it Relay Inbox."],
      ["Paste it into this form", "along with your Yahoo address."],
    ],
  },
  {
    id: "fastmail",
    name: "Fastmail",
    server: { host: "imap.fastmail.com", imapPort: 993, security: "ssl", smtpHost: "smtp.fastmail.com", smtpPort: 465, smtpSecurity: "ssl" },
    example: "you@fastmail.com",
    passwordLabel: "App password",
    passwordHint: "From Fastmail's Privacy & Security settings",
    steps: [
      ["Open Fastmail settings", "and go to Privacy & Security."],
      ["Add an app password", "with access to Mail (IMAP and SMTP)."],
      ["Paste it into this form", "along with your Fastmail address."],
    ],
  },
  {
    id: "other",
    name: "Other",
    server: { host: "", imapPort: 993, security: "ssl", smtpHost: "", smtpPort: 465, smtpSecurity: "ssl" },
    example: "you@example.com",
    passwordLabel: "Password",
    passwordHint: "The password for this mailbox",
    steps: [
      ["Find your provider's mail settings.", "They are usually listed under IMAP and SMTP in its help pages."],
      ["Enter the incoming and outgoing servers", "below, with the ports and security your provider gives."],
      ["Use an app password if your provider offers one.", "Many refuse your normal password from mail apps."],
    ],
  },
];

export function provider(id: string | undefined): Provider {
  return PROVIDERS.find((p) => p.id === id) ?? PROVIDERS[0];
}

/** Accounts saved before other providers existed have no provider and are Proton. */
export function isProton(account: Pick<Account, "provider"> | undefined): boolean {
  return !account?.provider || account.provider === "proton";
}
