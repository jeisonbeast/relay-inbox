export interface Account {
  id: string;
  name: string;
  displayName: string;
  username: string;
  host: string;
  imapPort: number;
  smtpPort: number;
  security: "starttls" | "ssl";
  addresses: string[];
  /** Default signature. */
  signature: string;
  /** Signatures for individual addresses (lowercase address -> text). */
  signatures: Record<string, string>;
  /** "proton" (through Bridge), "gmail", "icloud", "yahoo", "fastmail" or "other". Empty means Proton. */
  provider?: string;
  /** Outgoing server when it differs from `host`. */
  smtpHost?: string;
  /** Security for the outgoing server. Empty means the same as incoming. */
  smtpSecurity?: "" | "starttls" | "ssl";
  /** Empty for the initial, "badge" for the provider badge, or a small picture as a data URL. */
  avatar?: string;
}

export type AccountInput = Account & { password: string };

export type FolderKind =
  | "inbox" | "drafts" | "sent" | "starred" | "archive" | "spam" | "trash" | "all" | "folder" | "label" | "other";

export interface Folder {
  path: string;
  name: string;
  kind: FolderKind;
  total: number;
  unread: number;
}

export interface Contact {
  name: string;
  email: string;
}

export interface MessageSummary {
  account: string;
  uid: number;
  folder: string;
  messageId: string;
  subject: string;
  from: Contact;
  to: Contact[];
  date: number;
  preview: string;
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  hasAttachments: boolean;
  size: number;
  threadId: string;
  labels: string[];
}

export interface AttachmentInfo {
  index: number;
  name: string;
  mime: string;
  size: number;
}

export interface PrivacyReport {
  trackers: string[];
  blockedImages: number;
  cleanedLinks: number;
  trackedLinks: number;
  /** Cleaned link -> the link as the sender wrote it. */
  originals?: Record<string, string>;
}

export interface Unsubscribe {
  oneClick: string | null;
  mailto: string | null;
  link: string | null;
}

export interface Invite {
  method: string;
  uid: string;
  sequence: number;
  summary: string;
  location: string;
  description: string;
  start: string;
  end: string;
  timezone: string;
  organizerName: string;
  organizerEmail: string;
  attendees: number;
}

export interface MessageDetail {
  account: string;
  uid: number;
  folder: string;
  messageId: string;
  references: string[];
  subject: string;
  from: Contact;
  to: Contact[];
  cc: Contact[];
  bcc: Contact[];
  replyTo: Contact[];
  date: number;
  html: string;
  text: string;
  isHtml: boolean;
  attachments: AttachmentInfo[];
  privacy: PrivacyReport;
  unsubscribe: Unsubscribe;
  imagesLoaded: boolean;
  /** Pictures were fetched through the proxy and are embedded; the window must not fetch any. */
  imagesProxied: boolean;
  imagesFailed: number;
  /** Pictures still on their way through the proxy; ask again to get them. */
  imagesPending?: number;
  /** Private picture addresses in `html`, each with the real address behind it. */
  pictureSources?: [string, string][];
  invite: Invite | null;
}

export interface LinkReport {
  original: string;
  cleaned: string;
  host: string;
  removedParams: string[];
  unwrappedFrom: string | null;
  tracked: boolean;
  warning: string | null;
}

export interface SyncResult {
  messages: MessageSummary[];
  total: number;
  newUids: number[];
  /** Offline changes the server refused when they were replayed. */
  rejected: number;
}

export interface OutgoingAttachment {
  path?: string;
  source?: { folder: string; uid: number; index: number };
  /** A file dropped or pasted into the composer. */
  data?: { name: string; mime: string; base64: string };
}

export interface Outgoing {
  from: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  html: string;
  text: string;
  inReplyTo?: string | null;
  references: string[];
  attachments: OutgoingAttachment[];
}

export interface MessageRef {
  folder: string;
  uid: number;
}

export interface BookContact {
  id: number;
  name: string;
  email: string;
  note: string;
}

export interface Template {
  id: string;
  name: string;
  subject: string;
  html: string;
}

export interface PrivacyTotals {
  trackers: number;
  links: number;
  images: number;
  unsubscribes: number;
  messages: number;
}

export interface FileInfo {
  path: string;
  name: string;
  size: number;
}

export interface RuleCondition {
  field: "from" | "to" | "subject" | "preview";
  op: "contains" | "notContains" | "is";
  value: string;
}

/** Something done to new mail as it arrives in the inbox. */
export interface Rule {
  id: string;
  name: string;
  enabled: boolean;
  account: string;
  match: "all" | "any";
  conditions: RuleCondition[];
  /** A folder path, or "@archive", "@trash", "@spam". Empty leaves the message where it is. */
  moveTo: string;
  /** Path of a label to add. */
  label: string;
  markRead: boolean;
  star: boolean;
}

export interface Snoozed {
  account: string;
  messageId: string;
  subject: string;
  /** The folder it is waiting in. */
  folder: string;
  /** Seconds since 1970. */
  until: number;
}

export interface AutoReply {
  enabled: boolean;
  /** First and last day, as YYYY-MM-DD. Empty means no limit on that side. */
  from: string;
  until: string;
  subject: string;
  body: string;
  /** Answer the same person again only after this many days. */
  days: number;
}

export interface VpnStatus {
  connected: boolean;
  /** Local port of the tunnel's door, while it is up. */
  port: number;
  server: string;
  hasConfig: boolean;
}

export interface ScheduledMessage {
  id: number;
  account: string;
  at: number;
  subject: string;
  to: string[];
}

export interface Settings {
  theme: "system" | "light" | "dark";
  density: "comfortable" | "compact";
  /** The highlight colour used for buttons, links and selection. */
  accent: "ember" | "blue";
  blockImages: boolean;
  cleanLinks: boolean;
  confirmLinks: boolean;
  notifications: boolean;
  pollSeconds: number;
  markReadOnOpen: boolean;
  undoSeconds: number;
  /** Senders whose remote images load without asking. */
  trustedSenders: string[];
  autoCheckUpdates: boolean;
  lastSeenVersion: string;
  /** Group replies with the message they answer. */
  conversations: boolean;
  /** Recolour HTML mail to match the dark theme. */
  darkMessages: boolean;
  /** Closing the window keeps the app running in the tray. Read by the Rust side too. */
  closeToTray: boolean;
  templates: Template[];
  /** New mail from these addresses goes straight to Spam. */
  blockedSenders: string[];
  /** Fetch remote pictures through this proxy instead of straight from the sender. */
  imageProxy: string;
  /** With a proxy set, show pictures without asking each time. */
  proxyAutoLoad: boolean;
  /** Fetch the pictures of the newest messages through the VPN or proxy before they are opened. */
  preloadPictures: boolean;
  /** Bring the built-in WireGuard tunnel up when the app starts. */
  vpnAutoConnect: boolean;
  /** Show the icon of a sender's website as their picture. */
  senderIcons: boolean;
  /** With a proxy set, open links in a private window that goes through it. */
  linksThroughProxy: boolean;
  rules: Rule[];
  snoozed: Snoozed[];
  /** Away messages, by account id. */
  autoReply: Record<string, AutoReply>;
}

export const defaultSettings: Settings = {
  theme: "system",
  density: "comfortable",
  accent: "ember",
  blockImages: true,
  cleanLinks: true,
  confirmLinks: true,
  notifications: true,
  pollSeconds: 60,
  markReadOnOpen: true,
  undoSeconds: 5,
  trustedSenders: [],
  autoCheckUpdates: true,
  lastSeenVersion: "",
  conversations: true,
  darkMessages: true,
  closeToTray: false,
  templates: [],
  blockedSenders: [],
  imageProxy: "",
  proxyAutoLoad: false,
  preloadPictures: false,
  vpnAutoConnect: false,
  senderIcons: false,
  linksThroughProxy: false,
  rules: [],
  snoozed: [],
  autoReply: {},
};

/** What the composer is working on. */
export interface Draft {
  key: number;
  accountId: string;
  from: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  html: string;
  attachments: (OutgoingAttachment & { name: string; size: number })[];
  inReplyTo?: string | null;
  references: string[];
  repliedTo?: MessageRef;
  /** Set when this was opened from the Drafts folder. */
  draftUid?: number;
}

/**
 * Saved settings laid over the defaults. Anything with the wrong shape (a file edited by
 * hand, or written by a newer version) falls back to its default instead of breaking the app.
 */
export function mergeSettings(saved: unknown): Settings {
  const out: Settings = { ...defaultSettings };
  if (!saved || typeof saved !== "object") return out;
  const source = saved as Record<string, unknown>;
  const target = out as unknown as Record<string, unknown>;
  for (const [key, fallback] of Object.entries(defaultSettings)) {
    const value = source[key];
    if (value === undefined || value === null) continue;
    const same = Array.isArray(fallback) ? Array.isArray(value) : typeof value === typeof fallback && !Array.isArray(value);
    if (same) target[key] = value;
  }
  out.rules = out.rules.filter((r) => r && typeof r === "object" && Array.isArray(r.conditions));
  out.snoozed = out.snoozed.filter((x) => x && typeof x === "object" && typeof x.messageId === "string" && typeof x.until === "number");
  return out;
}

export interface SpeedReport {
  firstMs: number;
  roundTripMs: number;
  mbps: number;
  ip: string;
}
