// In-memory stand-in for the Rust backend, used when the UI runs in a normal browser
// (npm run dev). Nothing here ships behaviour to the desktop app; it only makes design work quick.

import type { Account, BookContact, Contact, Folder, Invite, LinkReport, MessageDetail, MessageSummary } from "./types";

const account: Account = {
  id: "demo", name: "Personal", displayName: "Alex Rivera", username: "alex@proton.me", host: "127.0.0.1",
  imapPort: 1143, smtpPort: 1025, security: "starttls", addresses: ["alex@proton.me", "hello@alexrivera.dev"], signature: "Alex",
  signatures: { "hello@alexrivera.dev": "Alex Rivera\nalexrivera.dev" },
};
const work: Account = {
  id: "demo-work", name: "Studio", displayName: "Alex Rivera", username: "alex@riverastudio.example", host: "127.0.0.1",
  imapPort: 1143, smtpPort: 1025, security: "starttls", addresses: ["alex@riverastudio.example"], signature: "", signatures: {}, provider: "proton",
};
const accounts = [account, work];
const vpn = { connected: false, port: 0, server: "", hasConfig: false };
/** Made-up marks for the demo's made-up companies, so the sender-icon setting has something to show. */
const mark = (bg: string, fg: string, letter: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="${bg}"/><text x="32" y="43" font-family="Arial,sans-serif" font-size="32" font-weight="700" text-anchor="middle" fill="${fg}">${letter}</text></svg>`)}`;
const DEMO_ICONS: Record<string, string> = {
  "harborcu.example": mark("#0b4f6c", "#fff", "H"),
  "fieldnotes.example": mark("#2f6f4e", "#fff", "F"),
  "parcelway.example": mark("#f2a900", "#1c1b19", "P"),
  "osdigest.example": mark("#1c1b19", "#7ee787", ">"),
};
const scheduled: { id: number; account: string; at: number; subject: string; to: string[] }[] = [];
let scheduledId = 0;

const now = Math.floor(Date.now() / 1000);
const HOUR = 3600;
const me: Contact = { name: "Alex Rivera", email: "alex@proton.me" };

interface Seed {
  folder: string;
  from: Contact;
  subject: string;
  preview: string;
  ago: number;
  html: string;
  seen?: boolean;
  flagged?: boolean;
  answered?: boolean;
  attachments?: { name: string; mime: string; size: number }[];
  trackers?: string[];
  cleaned?: number;
  tracked?: number;
  images?: number;
  unsubscribe?: boolean;
  plain?: boolean;
  account?: string;
  thread?: string;
  labels?: string[];
  invite?: Invite;
}

const seeds: Seed[] = [
  {
    folder: "INBOX", from: { name: "Maya Okafor", email: "maya@northfield.studio" }, subject: "Site photos and the revised floor plan",
    preview: "Hi Alex, the survey came back this morning. I marked up the plan with the two changes we talked about on Friday.", ago: 0.4 * HOUR,
    html: "<p>Hi Alex,</p><p>The survey came back this morning. I marked up the plan with the two changes we talked about on Friday: the stair moves 40 cm toward the north wall, and the utility room loses the second door.</p><p>Photos from the walk-through are attached. The crack by the back window is cosmetic according to the engineer, but I would still like you to see it before we close the wall.</p><p>Are you free Thursday after 2 for a quick call?</p><p>Maya</p>",
    attachments: [{ name: "Floor plan rev C.pdf", mime: "application/pdf", size: 1_840_000 }, { name: "walkthrough-photos.zip", mime: "application/zip", size: 14_200_000 }],
    labels: ["Clients", "Follow up"],
  },
  {
    folder: "INBOX", from: { name: "Dana Whitfield", email: "dana@harborview.example" }, subject: "Invitation: Kitchen walkthrough",
    preview: "You are invited to Kitchen walkthrough on Monday. Please let me know if the time works.", ago: 1.3 * HOUR,
    html: "<p>You are invited to <b>Kitchen walkthrough</b>. Please let me know if the time works.</p>",
    attachments: [{ name: "invite.ics", mime: "text/calendar", size: 1_200 }],
    invite: {
      method: "REQUEST", uid: "kw-1", sequence: 0, summary: "Kitchen walkthrough", location: "14 Alder Lane", description: "",
      start: "20270104T150000", end: "20270104T160000", timezone: "America/New_York", organizerName: "Dana Whitfield",
      organizerEmail: "dana@harborview.example", attendees: 3,
    },
  },
  {
    folder: "INBOX", from: { name: "Fieldnotes Weekly", email: "editors@fieldnotes.example" }, subject: "The quiet return of the paper map",
    preview: "This week: why hikers are printing again, a long read on tide tables, and five small tools we keep coming back to.", ago: 2.2 * HOUR,
    html: "<div style=\"max-width:560px;margin:0 auto;font-family:Georgia,serif\"><h2 style=\"font-weight:normal;border-bottom:1px solid #ddd;padding-bottom:10px\">Fieldnotes Weekly</h2><p>Good morning. This week we look at why hikers are printing maps again, spend some time with tide tables, and share five small tools we keep coming back to.</p><h3>The quiet return of the paper map</h3><p>Batteries die. Paper does not. A growing number of trail clubs now hand out printed sheets at the trailhead. <a href=\"https://fieldnotes.example/paper-maps\">Read the story</a></p><h3>How to read a tide table</h3><p>It is simpler than it looks, and it might keep your boots dry. <a href=\"https://fieldnotes.example/tides\">Read the guide</a></p><p style=\"color:#888;font-size:12px;margin-top:30px\">You are getting this because you signed up at fieldnotes.example.</p></div>",
    trackers: ["open.fieldnotes.example"], cleaned: 4, images: 3, unsubscribe: true,
  },
  {
    folder: "INBOX", from: { name: "Harbor Credit Union", email: "statements@harborcu.example" }, subject: "Your December statement is ready",
    preview: "Your statement for the period ending December 28 is now available in online banking.", ago: 5 * HOUR, seen: true,
    html: "<p>Hello Alex,</p><p>Your statement for the period ending December 28 is now available in online banking.</p><p><a href=\"https://click.harborcu.example/ls/click?upn=u001.k3JwQmZ8s9TtV2xYpLr7NnB4cD6fGhJ1aS5eW0oIuYq\">View statement</a></p><p>Thank you for banking with us.</p>",
    trackers: ["click.harborcu.example"], tracked: 1,
  },
  {
    folder: "INBOX", from: { name: "Jonas Lindqvist", email: "jonas.lindqvist@example.org" }, subject: "Re: Saturday ride",
    preview: "Works for me. I can bring the spare tube and the pump. Meet at the bridge at 8?", ago: 9 * HOUR, flagged: true, answered: true, seen: true, plain: true, thread: "ride",
    html: "<div style=\"white-space:pre-wrap\">Works for me. I can bring the spare tube and the pump.\n\nMeet at the bridge at 8? Forecast says dry until noon.\n\nJonas\n\n> On Tue, Alex Rivera wrote:\n> Thinking of the river loop this Saturday, about 60 km. In?</div>",
  },
  {
    folder: "INBOX", from: { name: "Parcelway", email: "tracking@parcelway.example" }, subject: "Your parcel is out for delivery",
    preview: "Good news. Your order from Cedar & Pine is with the driver and should arrive today between 1 and 5 pm.", ago: 26 * HOUR, seen: true,
    html: "<table width=\"100%\" cellpadding=\"0\" cellspacing=\"0\"><tr><td align=\"center\"><table width=\"520\" cellpadding=\"24\" style=\"border:1px solid #e6e6e6;border-radius:8px\"><tr><td><h2 style=\"margin:0 0 8px\">Out for delivery</h2><p style=\"color:#555\">Your order from Cedar &amp; Pine is with the driver and should arrive today between 1 and 5 pm.</p><p><a href=\"https://parcelway.example/track/PW88201934\" style=\"background:#1f6f54;color:#fff;padding:10px 18px;border-radius:6px;text-decoration:none;display:inline-block\">Track parcel</a></p></td></tr></table></td></tr></table>",
    trackers: ["px.parcelway.example"], cleaned: 1, images: 1,
  },
  {
    folder: "INBOX", from: { name: "Priya Raman", email: "priya@lanternworks.example" }, subject: "Contract draft, two small questions",
    preview: "Thanks for sending this over so quickly. Clause 4 mentions a 30 day notice period but the summary says 45.", ago: 30 * HOUR, seen: true,
    html: "<p>Hi Alex,</p><p>Thanks for sending this over so quickly. Two small things before I sign:</p><ol><li>Clause 4 mentions a 30 day notice period but the summary says 45. Which one is right?</li><li>Could we add the second invoice address from my last email?</li></ol><p>Otherwise it all looks good.</p><p>Priya</p>",
    attachments: [{ name: "Services agreement v2.docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", size: 86_000 }],
    labels: ["Clients"],
  },
  {
    folder: "INBOX", from: { name: "Open Source Digest", email: "digest@osdigest.example" }, subject: "12 releases you might have missed",
    preview: "A new SQLite, a faster bundler, and a terminal that renders images. Here is what shipped this week.", ago: 52 * HOUR, seen: true,
    html: "<h2>12 releases you might have missed</h2><p>A new SQLite, a faster bundler, and a terminal that renders images. Here is what shipped this week.</p><ul><li><a href=\"https://osdigest.example/r/sqlite\">SQLite point release</a></li><li><a href=\"https://osdigest.example/r/bundler\">A faster bundler</a></li></ul>",
    trackers: ["t.osdigest.example"], cleaned: 12, unsubscribe: true,
  },
  {
    folder: "INBOX", from: { name: "Tomás Herrera", email: "tomas@herrera.example" }, subject: "Dinner on the 4th?",
    preview: "We finally have the new table. Come by on the 4th, I will cook. Bring nothing.", ago: 4 * 24 * HOUR, seen: true, plain: true,
    html: "<div style=\"white-space:pre-wrap\">We finally have the new table. Come by on the 4th, I will cook.\n\nBring nothing.\n\nT.</div>",
  },
  {
    folder: "INBOX", from: { name: "Jonas Lindqvist", email: "jonas.lindqvist@example.org" }, subject: "Re: Saturday ride",
    preview: "One more thing: the cafe at the halfway point closes at 11 now.", ago: 3 * HOUR, plain: true, thread: "ride",
    html: "<div style=\"white-space:pre-wrap\">One more thing: the cafe at the halfway point closes at 11 now. Earlier start?</div>",
  },
  {
    folder: "INBOX", from: { name: "Lena Brandt", email: "lena@brandtprint.example" }, subject: "Proofs for the spring catalogue",
    preview: "The proofs are ready. Two pages have a colour shift I would like you to look at before we print.", ago: 1.8 * HOUR, account: "demo-work",
    html: "<p>Hi Alex,</p><p>The proofs are ready. Two pages have a colour shift I would like you to look at before we print.</p><p>Lena</p>",
    attachments: [{ name: "catalogue-proofs.pdf", mime: "application/pdf", size: 6_400_000 }],
  },
  {
    folder: "INBOX", from: { name: "Northside Coworking", email: "front-desk@northside.example" }, subject: "Your desk booking for January",
    preview: "Your booking for desk 14 is confirmed for the whole of January.", ago: 28 * HOUR, seen: true, account: "demo-work",
    html: "<p>Your booking for desk 14 is confirmed for the whole of January.</p>",
  },
  {
    folder: "Sent", from: me, subject: "Saturday ride", preview: "Thinking of the river loop this Saturday, about 60 km. In?", ago: 20 * HOUR, seen: true, plain: true, thread: "ride",
    html: "<div style=\"white-space:pre-wrap\">Thinking of the river loop this Saturday, about 60 km. In?</div>",
  },
  {
    folder: "Drafts", from: me, subject: "Notes for Thursday", preview: "Stair position, utility room door, crack by the back window", ago: 1 * HOUR, seen: true, plain: true,
    html: "<div>Stair position, utility room door, crack by the back window</div>",
  },
  {
    folder: "Folders/Receipts", from: { name: "Cedar & Pine", email: "orders@cedarandpine.example" }, subject: "Order confirmation 48213",
    preview: "Thanks for your order. One oak shelf bracket set, shipping to your saved address.", ago: 3 * 24 * HOUR, seen: true,
    html: "<p>Thanks for your order.</p><p>1 x Oak shelf bracket set</p><p>Shipping to your saved address.</p>",
  },
];

interface Stored extends MessageSummary {
  seed: Seed;
}

let uid = 100;
let store: Stored[] = seeds.map((seed) => ({
  account: seed.account ?? "demo",
  threadId: seed.thread ?? `t${uid + 1}`,
  labels: seed.labels ?? [],
  uid: ++uid,
  folder: seed.folder,
  messageId: `${uid}@demo`,
  subject: seed.subject,
  from: seed.from,
  to: seed.from === me ? [{ name: "Jonas Lindqvist", email: "jonas.lindqvist@example.org" }] : [me],
  date: Math.floor(now - seed.ago),
  preview: seed.preview,
  seen: seed.seen ?? false,
  flagged: seed.flagged ?? false,
  answered: seed.answered ?? false,
  hasAttachments: !!seed.attachments?.length,
  size: 20_000,
  seed,
}));

const tree: [string, string, Folder["kind"]][] = [
  ["INBOX", "Inbox", "inbox"], ["Drafts", "Drafts", "drafts"], ["Sent", "Sent", "sent"], ["Starred", "Starred", "starred"],
  ["Archive", "Archive", "archive"], ["Spam", "Spam", "spam"], ["Trash", "Trash", "trash"], ["All Mail", "All Mail", "all"],
  ["Folders/Receipts", "Receipts", "folder"], ["Folders/Travel", "Travel", "folder"], ["Folders/House", "House", "folder"],
  ["Labels/Follow up", "Follow up", "label"], ["Labels/Clients", "Clients", "label"],
];

const inFolder = (path: string, acc = "demo") =>
  store
    .filter((m) => m.account === acc)
    .filter((m) => (path === "Starred" ? m.flagged : path === "All Mail" ? true : path.startsWith("Labels/") ? m.labels.includes(path.slice(7)) : m.folder === path))
    .sort((a, b) => b.date - a.date);

const book: BookContact[] = [
  { id: 1, name: "Maya Okafor", email: "maya@northfield.studio", note: "Architect" },
  { id: 2, name: "Jonas Lindqvist", email: "jonas.lindqvist@example.org", note: "" },
  { id: 3, name: "Priya Raman", email: "priya@lanternworks.example", note: "Lanternworks" },
];

const strip = ({ seed: _seed, ...rest }: Stored): MessageSummary => rest;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

function detail(m: Stored, loadImages: boolean): MessageDetail {
  const s = m.seed;
  return {
    account: m.account, invite: s.invite ?? null, imagesProxied: false, imagesFailed: 0,
    uid: m.uid, folder: m.folder, messageId: m.messageId, references: [], subject: m.subject, from: m.from, to: m.to,
    cc: [], bcc: [], replyTo: [], date: m.date, html: s.html, text: s.html.replace(/<[^>]+>/g, " "), isHtml: !s.plain,
    attachments: (s.attachments ?? []).map((a, index) => ({ index, ...a })),
    privacy: { trackers: s.trackers ?? [], blockedImages: loadImages ? 0 : (s.images ?? 0), cleanedLinks: s.cleaned ?? 0, trackedLinks: s.tracked ?? 0 },
    unsubscribe: { oneClick: s.unsubscribe ? "https://example.com/unsubscribe" : null, mailto: null, link: null },
    imagesLoaded: loadImages,
  };
}

function inspect(url: string): LinkReport {
  let host = "";
  let cleaned = url;
  const removed: string[] = [];
  try {
    const u = new URL(url);
    host = u.hostname;
    for (const key of [...u.searchParams.keys()]) {
      if (/^(utm_|fbclid|gclid|mc_)/.test(key)) {
        removed.push(key);
        u.searchParams.delete(key);
      }
    }
    cleaned = u.toString();
  } catch {
    // leave as typed
  }
  return { original: url, cleaned, host, removedParams: removed, unwrappedFrom: null, tracked: /\/ls\/click|^click\./.test(host + new URL(url).pathname), warning: null };
}

type Args = Record<string, any>;

export async function handle(cmd: string, a: Args): Promise<unknown> {
  await wait(cmd === "sync_folder" || (cmd === "message" && !a.peek) ? 180 : 20);
  const pick = (uids: number[]) => store.filter((m) => uids.includes(m.uid));
  switch (cmd) {
    case "accounts_list": return accounts;
    case "account_test": return tree.length;
    case "account_save": {
      const target = accounts.find((x) => x.id === a.input.id) ?? account;
      const { password: _password, ...rest } = a.input;
      Object.assign(target, rest, { id: target.id });
      return target;
    }
    case "folders":
      return tree.filter(([, , kind]) => a.account === "demo" || !["folder", "label"].includes(kind)).map(([path, name, kind]) => {
        const list = inFolder(path, a.account);
        return { path, name, kind, total: list.length, unread: list.filter((m) => !m.seen).length } satisfies Folder;
      });
    case "folder_create": {
      const path = `${a.kind === "label" ? "Labels" : "Folders"}/${a.name}`;
      tree.push([path, a.name, a.kind]);
      return path;
    }
    case "messages_cached": return inFolder(a.folder, a.account).map(strip);
    case "sync_folder": {
      const list = inFolder(a.folder, a.account).map(strip);
      return { messages: list, total: list.length, newUids: [], rejected: 0 };
    }
    case "thread":
      return store.filter((m) => m.account === a.account && m.threadId === a.threadId && m.folder !== "Drafts").sort((x, y) => x.date - y.date).map(strip);
    case "copy_messages":
      pick(a.uids).forEach((m) => m.labels.includes(a.dest.slice(7)) || m.labels.push(a.dest.slice(7)));
      return false;
    case "remove_label":
      store.filter((m) => m.messageId === a.messageId).forEach((m) => (m.labels = m.labels.filter((l) => l !== a.label.slice(7))));
      return null;
    case "undo_move":
      store.filter((m) => a.messageIds.includes(m.messageId) && m.folder === a.from).forEach((m) => (m.folder = a.to));
      return a.messageIds.length;
    case "book_list": {
      const q = String(a.query).toLowerCase();
      return book.filter((c) => `${c.name} ${c.email} ${c.note}`.toLowerCase().includes(q));
    }
    case "book_save": {
      const at = book.findIndex((c) => c.id === a.contact.id);
      if (at >= 0) book[at] = a.contact;
      else book.push({ ...a.contact, id: Date.now() });
      return null;
    }
    case "book_delete":
      book.splice(book.findIndex((c) => c.id === a.id), 1);
      return null;
    case "privacy_stats":
      return { allTime: { trackers: 1284, links: 3907, images: 5120, unsubscribes: 41, messages: 2210 }, last30: { trackers: 212, links: 640, images: 811, unsubscribes: 6, messages: 388 } };
    case "folders_cached": return [];
    case "outbox_count": return 0;
    case "vpn_status": return { ...vpn };
    case "vpn_connect":
      if (a.config && !/PrivateKey/i.test(a.config)) throw "This does not look like a complete WireGuard config: PrivateKey is missing.";
      if (a.config) vpn.hasConfig = true;
      Object.assign(vpn, { connected: true, port: 49152, server: "185.159.157.10:51820" });
      return { ...vpn };
    case "vpn_disconnect":
      Object.assign(vpn, { connected: false, port: 0, server: "", hasConfig: a.forget ? false : vpn.hasConfig });
      return { ...vpn };
    case "docker_status": return "missing";
    case "vpn_terminal": return null;
    case "sender_icons": return Object.fromEntries((a.domains as string[]).filter((d) => DEMO_ICONS[d]).map((d) => [d, DEMO_ICONS[d]]));
    case "site_icon": throw "Website icons need the desktop app.";
    case "sender_icons_clear": return null;
    case "send_later":
      scheduled.push({ id: ++scheduledId, account: a.account, at: a.at, subject: a.outgoing.subject, to: a.outgoing.to });
      return null;
    case "scheduled_list": return [...scheduled].sort((x, y) => x.at - y.at);
    case "scheduled_cancel":
      scheduled.splice(scheduled.findIndex((x) => x.id === a.id), 1);
      return null;
    case "wake_snoozed":
      store.filter((m) => a.messageIds.includes(m.messageId) && m.folder === a.from).forEach((m) => { m.folder = "INBOX"; m.seen = false; });
      return a.messageIds.length;
    case "auto_reply": return 0;
    case "proxy_test": return "185.159.157.12";
    case "save_draft": return 999;
    case "send_message": return false;
    case "attachment_data": return { name: "note.txt", mime: "text/plain", base64: btoa("This is where the attachment would be shown.") };
    case "search_local":
    case "search_server": {
      const q = String(a.query).toLowerCase();
      return inFolder(a.folder ?? "All Mail", a.account).filter((m) => `${m.subject} ${m.from.name} ${m.from.email} ${m.preview}`.toLowerCase().includes(q)).map(strip);
    }
    case "contacts": {
      const q = String(a.query).toLowerCase();
      const seen = new Map<string, Contact>();
      store.forEach((m) => m.from !== me && seen.set(m.from.email, m.from));
      return [...seen.values()].filter((c) => `${c.name} ${c.email}`.toLowerCase().includes(q)).slice(0, 6);
    }
    case "message": {
      const m = store.find((x) => x.uid === a.uid);
      if (!m) throw "This message is no longer on the server.";
      return detail(m, a.loadImages);
    }
    case "message_headers": return "From: demo@example.com\nSubject: Demo message\nMessage-ID: <demo>";
    case "set_flag":
      pick(a.uids).forEach((m) => (a.flag === "seen" ? (m.seen = a.value) : (m.flagged = a.value)));
      return false;
    case "mark_all_read":
      inFolder(a.folder, a.account).forEach((m) => (m.seen = true));
      return null;
    case "move_messages":
      pick(a.uids).forEach((m) => (m.folder = a.dest));
      return false;
    case "delete_messages":
      store = store.filter((m) => !a.uids.includes(m.uid));
      return false;
    case "empty_folder_step": {
      const n = inFolder(a.folder, a.account).length;
      store = store.filter((m) => m.folder !== a.folder);
      return { deleted: n, left: 0 };
    }
    case "inspect_link": {
      // Demo mail is stored already cleaned, so make up what the sender would have written.
      const dirty = /parcelway|fieldnotes|osdigest/.test(a.url) && !a.url.includes("utm_") ? `${a.url}${a.url.includes("?") ? "&" : "?"}utm_source=newsletter&utm_medium=email&utm_campaign=dec-31&mc_eid=8f2b61c9aa` : a.url;
      return inspect(dirty);
    }
    case "resolve_link": return { ...inspect("https://online.harborcu.example/statements/2026-12"), original: a.url, unwrappedFrom: "click.harborcu.example" };
    case "open_external": window.open(a.url, "_blank", "noopener");
      return null;
    case "settings_get": return localStorage.getItem("relayinbox-demo-settings");
    case "settings_set": localStorage.setItem("relayinbox-demo-settings", a.value);
      return null;
    case "cache_stats": return { messages: store.length, bytes: 4_812_000 };
    case "file_info": return [];
    case "prefetch_bodies": return 0;
    case "picture_bases": return [];
    case "proxy_speed": return { firstMs: 412, roundTripMs: 38, mbps: 86.4, ip: "203.0.113.24" };
    case "message_opened": return null;
    default: return null;
  }
}
