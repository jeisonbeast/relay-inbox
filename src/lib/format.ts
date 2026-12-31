import type { Contact } from "../types";

const DAY = 86_400_000;

function startOfDay(d: Date) {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** Short date for list rows: time today, weekday this week, otherwise day and month. */
export function listDate(seconds: number): string {
  if (!seconds) return "";
  const d = new Date(seconds * 1000);
  const now = new Date();
  const age = startOfDay(now) - startOfDay(d);
  if (age <= 0) return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (age === DAY) return "Yesterday";
  if (age < 7 * DAY) return d.toLocaleDateString([], { weekday: "short" });
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString([], { month: "short", day: "numeric" });
  return d.toLocaleDateString([], { year: "2-digit", month: "numeric", day: "numeric" });
}

export function fullDate(seconds: number): string {
  if (!seconds) return "";
  return new Date(seconds * 1000).toLocaleString([], {
    weekday: "short", year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit",
  });
}

export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
}

export function displayName(c: Contact): string {
  return c.name || c.email || "Unknown sender";
}

export function initials(c: Contact): string {
  const source = (c.name || c.email).replace(/["'()]/g, "").trim();
  if (!source) return "?";
  const parts = source.split(/[\s._-]+/).filter(Boolean);
  const first = parts[0]?.[0] ?? "?";
  const second = parts.length > 1 ? parts[parts.length - 1][0] : "";
  return (first + second).toUpperCase();
}

// Muted hues that sit well on both themes.
const AVATAR_HUES = [12, 38, 96, 152, 188, 214, 262, 318];

export function avatarHue(c: Contact): number {
  const key = (c.email || c.name).toLowerCase();
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0;
  return AVATAR_HUES[h % AVATAR_HUES.length];
}

export function formatAddress(c: Contact): string {
  if (!c.name || c.name === c.email) return c.email;
  const safe = /[",<>@;:]/.test(c.name) ? `"${c.name.replace(/"/g, "'")}"` : c.name;
  return `${safe} <${c.email}>`;
}

export function emailOf(token: string): string {
  const m = token.match(/<([^>]+)>/);
  return (m ? m[1] : token).trim().toLowerCase();
}

export function isEmail(token: string): boolean {
  return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(emailOf(token));
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

const ICS_STAMP = /^(\d{4})(\d{2})(\d{2})(?:T(\d{2})(\d{2})(\d{2})?(Z)?)?$/;

function icsDate(value: string): { date: Date; allDay: boolean } | null {
  const m = ICS_STAMP.exec(value.trim());
  if (!m) return null;
  const [y, mo, d, h, mi] = [m[1], m[2], m[3], m[4] ?? "0", m[5] ?? "0"].map(Number);
  if (!m[4]) return { date: new Date(y, mo - 1, d), allDay: true };
  // "Z" times are UTC. Anything else is wall-clock time in the invite's own time zone, shown as written.
  return { date: m[7] ? new Date(Date.UTC(y, mo - 1, d, h, mi)) : new Date(y, mo - 1, d, h, mi), allDay: false };
}

/** When an invitation takes place, in plain words. */
export function inviteWhen(start: string, end: string, timezone: string): string {
  const from = icsDate(start);
  if (!from) return start;
  const to = icsDate(end);
  const day: Intl.DateTimeFormatOptions = { weekday: "long", year: "numeric", month: "long", day: "numeric" };
  const time: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };

  if (from.allDay) {
    // An all-day event's end date is the day after it finishes.
    const last = to ? new Date(to.date.getTime() - 86_400_000) : from.date;
    const first = from.date.toLocaleDateString([], day);
    return last > from.date ? `${first} to ${last.toLocaleDateString([], day)}` : `${first}, all day`;
  }
  const floating = !start.trim().endsWith("Z");
  const zone = floating && timezone ? ` (${timezone.replace(/_/g, " ")})` : "";
  const begins = `${from.date.toLocaleDateString([], day)}, ${from.date.toLocaleTimeString([], time)}`;
  if (!to) return begins + zone;
  const sameDay = to.date.toDateString() === from.date.toDateString();
  const ends = sameDay ? to.date.toLocaleTimeString([], time) : `${to.date.toLocaleDateString([], day)}, ${to.date.toLocaleTimeString([], time)}`;
  return `${begins} to ${ends}${zone}`;
}

export function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  const binary = atob(base64);
  const bytes = new Uint8Array(new ArrayBuffer(binary.length));
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/** Read a File into base64 without building one giant argument list. */
export async function fileToBase64(file: Blob): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(binary);
}
