import { api } from "../api";
import { pictureBase } from "./pictures";
import type { MessageDetail, Settings } from "../types";

/**
 * Messages that are ready to show. Once a message has been prepared it is kept here, so
 * opening it (again, or for the first time after it was prepared ahead) takes no round trip.
 * A message's content never changes, so there is nothing to refresh.
 */

interface RowLike {
  account: string;
  folder: string;
  uid: number;
  size: number;
  from: { email: string };
}

const kept = new Map<string, MessageDetail>();
let keptChars = 0;
const MAX_CHARS = 48_000_000;
const MAX_ENTRIES = 240;
// Past this size a message is fetched when opened, not ahead of time.
const WARM_MAX_BYTES = 4 * 1024 * 1024;

const weight = (d: MessageDetail) => d.html.length + d.text.length + 2000;

export function letterKey(row: Pick<RowLike, "account" | "folder" | "uid">, pictures: boolean, clean: boolean, proxied: boolean): string {
  return `${row.account}\n${row.folder}\n${row.uid}\n${pictures ? 1 : 0}${clean ? 1 : 0}${proxied ? 1 : 0}`;
}

export function recall(key: string): MessageDetail | null {
  const d = kept.get(key);
  if (!d) return null;
  // Move to the back: the least recently used goes first when room is needed.
  kept.delete(key);
  kept.set(key, d);
  return d;
}

export function remember(key: string, d: MessageDetail) {
  const old = kept.get(key);
  if (old) {
    keptChars -= weight(old);
    kept.delete(key);
  }
  if (weight(d) > MAX_CHARS / 4) return;
  kept.set(key, d);
  keptChars += weight(d);
  for (const [k, v] of kept) {
    if (keptChars <= MAX_CHARS && kept.size <= MAX_ENTRIES) break;
    kept.delete(k);
    keptChars -= weight(v);
  }
}

export function forgetLetters() {
  kept.clear();
  keptChars = 0;
}

/** Whether pictures are shown for this sender without asking. */
export function picturesFor(row: Pick<RowLike, "from">, settings: Settings, proxy: string): boolean {
  const trusted = settings.trustedSenders.includes(row.from.email.toLowerCase());
  return !settings.blockImages || trusted || (!!proxy && settings.proxyAutoLoad);
}

/** The best prepared copy of a message for the current settings, if there is one. */
export function ready(row: RowLike, settings: Settings, proxy: string, pictures = picturesFor(row, settings, proxy)): MessageDetail | null {
  if (pictures && proxy) {
    return recall(letterKey(row, true, settings.cleanLinks, true)) ?? recall(letterKey(row, false, settings.cleanLinks, false));
  }
  return recall(letterKey(row, pictures, settings.cleanLinks, false));
}

const flying = new Set<string>();
const queue: (() => Promise<void>)[] = [];
let running = 0;

function pump() {
  while (running < 2 && queue.length) {
    const job = queue.shift()!;
    running++;
    void job().finally(() => {
      running--;
      pump();
    });
  }
}

/**
 * Prepare messages before they are opened. Nothing is fetched from senders here: with a VPN
 * or proxy only the words are prepared, and pictures wait until the message is really opened.
 */
export function warm(rows: RowLike[], settings: Settings, proxy: string) {
  // While the VPN is expected but not up yet, nothing can be fetched; prepare then, not now.
  if (proxy.endsWith("127.0.0.1:9")) return;
  const base = pictureBase();
  for (const row of rows) {
    if (row.size > WARM_MAX_BYTES) continue;
    const wants = picturesFor(row, settings, proxy);
    // Through a VPN or proxy, on a system where pictures can be handed over one by one, the
    // version with pictures is prepared: its HTML only points at them, so preparing it
    // fetches nothing unless "get pictures ready ahead" is on.
    const ticketed = wants && !!proxy && !!base;
    const pictures = ticketed || (wants && !proxy);
    const key = letterKey(row, pictures, settings.cleanLinks, ticketed);
    if (kept.has(key) || flying.has(key)) continue;
    flying.add(key);
    // Newest request first: what the pointer is on now matters more than what it passed.
    queue.unshift(async () => {
      try {
        remember(
          key,
          ticketed
            ? await api.message(row.account, row.folder, row.uid, true, settings.cleanLinks, proxy, false, true, 0, base, settings.preloadPictures)
            : await api.message(row.account, row.folder, row.uid, pictures, settings.cleanLinks, null, false, true),
        );
      } catch {
        // Offline or gone; opening it will say so.
      } finally {
        flying.delete(key);
      }
    });
  }
  if (queue.length > 40) queue.length = 40;
  pump();
}

const noted = new Set<string>();

/** Tell the engine a message is really being read (once), so the privacy totals stay right. */
export function noteOpened(row: Pick<RowLike, "account" | "folder" | "uid">, clean: boolean) {
  const key = `${row.account}\n${row.folder}\n${row.uid}`;
  if (noted.has(key)) return;
  noted.add(key);
  if (noted.size > 5000) noted.clear();
  void api.messageOpened(row.account, row.folder, row.uid, clean).catch(() => undefined);
}
