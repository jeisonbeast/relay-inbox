// Pop-out windows. Each one is a second copy of the app that shows a single message or composer.

import { isTauri } from "../api";
import type { Draft } from "../types";
import type { Row } from "./threads";

const DRAFT_PREFIX = "relayinbox-popout-draft-";

async function openWindow(query: string, title: string, width: number, height: number) {
  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  const label = `pop-${Date.now().toString(36)}${Math.floor(Math.random() * 1296).toString(36)}`;
  const win = new WebviewWindow(label, {
    url: `index.html?${query}`,
    title,
    width,
    height,
    minWidth: 520,
    minHeight: 420,
    // Leave drag and drop to the page, the same as the main window.
    dragDropEnabled: false,
  });
  return new Promise<void>((resolve, reject) => {
    void win.once("tauri://created", () => resolve());
    void win.once("tauri://error", (e) => reject(new Error(String(e.payload))));
  });
}

export const canPopOut = isTauri;

export function popOutMessage(row: Row) {
  const q = new URLSearchParams({ view: "message", account: row.account, folder: row.folder, uid: String(row.uid) });
  return openWindow(q.toString(), row.subject || "Message", 920, 780);
}

/** Windows share localStorage, which is how the draft travels to the new window. */
export function popOutComposer(draft: Draft) {
  const id = `${Date.now().toString(36)}${draft.key}`;
  localStorage.setItem(DRAFT_PREFIX + id, JSON.stringify(draft));
  const q = new URLSearchParams({ view: "compose", id });
  return openWindow(q.toString(), draft.subject || "New message", 780, 720);
}

export function takePoppedDraft(id: string): Draft | null {
  const raw = localStorage.getItem(DRAFT_PREFIX + id);
  if (!raw) return null;
  localStorage.removeItem(DRAFT_PREFIX + id);
  try {
    return JSON.parse(raw) as Draft;
  } catch {
    return null;
  }
}

export interface PopView {
  view: "message" | "compose";
  account?: string;
  folder?: string;
  uid?: number;
  id?: string;
}

/** What this window was opened to show, or null for the main window. */
export function popView(): PopView | null {
  const q = new URLSearchParams(window.location.search);
  const view = q.get("view");
  if (view === "message") return { view, account: q.get("account") ?? "", folder: q.get("folder") ?? "", uid: Number(q.get("uid")) };
  if (view === "compose") return { view, id: q.get("id") ?? "" };
  return null;
}

export async function closeThisWindow() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().close();
}

/** Tell the main window something changed so it can refresh. */
export async function notifyMain(event: "popout-changed") {
  const { emitTo } = await import("@tauri-apps/api/event");
  await emitTo("main", event, null).catch(() => {});
}

/** The proxy address in the form a browser window understands. */
export function windowProxy(proxy: string): string {
  let p = proxy.trim();
  if (!p) return "";
  if (!/^[a-z0-9+]+:\/\//i.test(p)) p = `http://${p}`;
  return p.replace(/^socks5h:/i, "socks5:").replace(/^socks:/i, "socks5:");
}

/**
 * Open a web page in a window of its own whose traffic goes through the proxy. The window
 * keeps no cookies or history, and the page in it cannot reach anything in Relay Inbox.
 */
export async function openPrivately(url: string, proxy: string) {
  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  let host = url;
  try {
    host = new URL(url).host;
  } catch {
    // Keep the raw text as the title.
  }
  // The "view-" windows are given no permissions at all in src-tauri/capabilities.
  const label = `view-${Date.now().toString(36)}${Math.floor(Math.random() * 1296).toString(36)}`;
  // On Windows a window with different network settings needs a data folder of its own, one
  // per proxy, or it refuses to open next to the main window.
  const via = windowProxy(proxy);
  let tag = 0;
  for (const ch of via) tag = (tag * 31 + ch.charCodeAt(0)) >>> 0;
  const win = new WebviewWindow(label, {
    url,
    dataDirectory: `private-${tag.toString(36)}`,
    title: `${host} (private, through the proxy)`,
    width: 1180,
    height: 820,
    minWidth: 480,
    minHeight: 360,
    proxyUrl: via,
    incognito: true,
  });
  return new Promise<void>((resolve, reject) => {
    void win.once("tauri://created", () => resolve());
    void win.once("tauri://error", (e) => reject(new Error(String(e.payload))));
  });
}
