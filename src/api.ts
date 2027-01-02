// Thin typed wrapper around the Rust commands. In a plain browser (npm run dev without the
// Tauri shell) it falls back to an in-memory demo mailbox, which makes UI work much quicker.

import { invoke } from "@tauri-apps/api/core";
import type {
  Account, AccountInput, BookContact, Contact, FileInfo, Folder, LinkReport, MessageDetail, MessageRef,
  MessageSummary, Outgoing, PrivacyTotals, ScheduledMessage, SyncResult, VpnStatus, SpeedReport } from "./types";

export const isTauri = "__TAURI_INTERNALS__" in window;

type Args = Record<string, unknown>;

let demo: Promise<(cmd: string, args: Args) => unknown> | null = null;

async function call<T>(cmd: string, args: Args = {}): Promise<T> {
  if (isTauri) return invoke<T>(cmd, args);
  demo ??= import("./demo").then((m) => m.handle);
  return (await demo)(cmd, args) as T;
}

export const api = {
  accounts: () => call<Account[]>("accounts_list"),
  testAccount: (input: AccountInput) => call<number>("account_test", { input }),
  saveAccount: (input: AccountInput) => call<Account>("account_save", { input }),
  deleteAccount: (account: string) => call<void>("account_delete", { account }),

  foldersCached: (account: string) => call<Folder[]>("folders_cached", { account }),
  folders: (account: string) => call<Folder[]>("folders", { account }),
  createFolder: (account: string, kind: "folder" | "label", name: string) => call<string>("folder_create", { account, kind, name }),
  renameFolder: (account: string, path: string, name: string) => call<string>("folder_rename", { account, path, name }),
  deleteFolder: (account: string, path: string) => call<void>("folder_delete", { account, path }),

  cached: (account: string, folder: string, limit: number) => call<MessageSummary[]>("messages_cached", { account, folder, limit }),
  sync: (account: string, folder: string, limit: number) => call<SyncResult>("sync_folder", { account, folder, limit }),
  searchLocal: (account: string, folder: string | null, query: string) => call<MessageSummary[]>("search_local", { account, folder, query }),
  searchServer: (account: string, folder: string, query: string) => call<MessageSummary[]>("search_server", { account, folder, query }),
  contacts: (account: string, query: string) => call<Contact[]>("contacts", { account, query }),

  message: (account: string, folder: string, uid: number, loadImages: boolean, cleanLinks: boolean, proxy: string | null = null, retry = false, peek = false, waitMs = 2500, pictureBase: string | null = null, fetchNow: boolean | null = null) =>
    call<MessageDetail>("message", { account, folder, uid, loadImages, cleanLinks, proxy, waitMs, retry, peek, pictureBase, fetchNow }),
  /** The addresses the window can try for asking the app for pictures, best first. */
  pictureBases: () => call<string[]>("picture_bases"),
  /** Time the VPN or proxy: a first request, a round trip, and a short download. */
  proxySpeed: (proxy: string) => call<SpeedReport>("proxy_speed", { proxy }),
  /** A message prepared ahead of time is now being read. */
  messageOpened: (account: string, folder: string, uid: number, cleanLinks: boolean) => call<void>("message_opened", { account, folder, uid, cleanLinks }),
  /** Download the newest bodies in a folder so opening them needs no network. Resolves with how many arrived. */
  prefetchBodies: (account: string, folder: string, limit: number) => call<number>("prefetch_bodies", { account, folder, limit }),
  /** Resolves with the IP address the outside world sees through the proxy. */
  proxyTest: (proxy: string) => call<string>("proxy_test", { proxy }),
  vpnStatus: () => call<VpnStatus>("vpn_status"),
  /** With a config: check it, connect, then save it. Without: connect with the saved one. */
  vpnConnect: (config: string | null = null) => call<VpnStatus>("vpn_connect", { config }),
  vpnDisconnect: (forget = false) => call<VpnStatus>("vpn_disconnect", { forget }),
  dockerStatus: () => call<"missing" | "stopped" | "ready">("docker_status"),
  vpnTerminal: (env: [string, string][]) => call<void>("vpn_terminal", { env }),
  senderIcons: (domains: string[], proxy: string | null) => call<Record<string, string>>("sender_icons", { domains, proxy }),
  siteIcon: (host: string, proxy: string | null) => call<string>("site_icon", { host, proxy }),
  clearSenderIcons: () => call<void>("sender_icons_clear"),
  headers: (account: string, folder: string, uid: number) => call<string>("message_headers", { account, folder, uid }),
  saveAttachment: (account: string, folder: string, uid: number, index: number, path: string) =>
    call<void>("attachment_save", { account, folder, uid, index, path }),
  openAttachment: (account: string, folder: string, uid: number, index: number) =>
    call<void>("attachment_open", { account, folder, uid, index }),

  // The four calls below answer true when Bridge was away and the change was queued instead.
  setFlag: (account: string, folder: string, uids: number[], flag: "seen" | "flagged", value: boolean) =>
    call<boolean>("set_flag", { account, folder, uids, flag, value }),
  move: (account: string, folder: string, uids: number[], dest: string) => call<boolean>("move_messages", { account, folder, uids, dest }),
  copy: (account: string, folder: string, uids: number[], dest: string) => call<boolean>("copy_messages", { account, folder, uids, dest }),
  remove: (account: string, folder: string, uids: number[]) => call<boolean>("delete_messages", { account, folder, uids }),
  markAllRead: (account: string, folder: string) => call<void>("mark_all_read", { account, folder }),
  undoMove: (account: string, from: string, to: string, messageIds: string[]) => call<number>("undo_move", { account, from, to, messageIds }),
  removeLabel: (account: string, label: string, messageId: string) => call<void>("remove_label", { account, label, messageId }),
  /** Delete the next batch of a folder's messages for good; resolves with how many went and how many are left. */
  emptyFolderStep: (account: string, folder: string, batch: number) => call<{ deleted: number; left: number }>("empty_folder_step", { account, folder, batch }),
  sendLater: (account: string, outgoing: Outgoing, at: number, repliedTo?: MessageRef, draft?: MessageRef) =>
    call<void>("send_later", { account, outgoing, repliedTo, draft, at }),
  scheduled: () => call<ScheduledMessage[]>("scheduled_list"),
  cancelScheduled: (id: number) => call<void>("scheduled_cancel", { id }),
  wakeSnoozed: (account: string, from: string, messageIds: string[]) => call<number>("wake_snoozed", { account, from, messageIds }),
  autoReply: (account: string, folder: string, uids: number[], subject: string, body: string, days: number) =>
    call<number>("auto_reply", { account, folder, uids, subject, body, days }),
  outboxCount: () => call<number>("outbox_count"),
  outboxFlush: (account: string) => call<{ done: number; rejected: number }>("outbox_flush", { account }),

  syncBackground: (account: string, folders: string[], limit: number) => call<void>("sync_background", { account, folders, limit }),
  thread: (account: string, threadId: string, folder: string, draftsFolder: string | null) =>
    call<MessageSummary[]>("thread", { account, threadId, folder, draftsFolder }),

  /** True when the message was queued to go out once Bridge is back. */
  send: (account: string, outgoing: Outgoing, repliedTo?: MessageRef, draft?: MessageRef) =>
    call<boolean>("send_message", { account, outgoing, repliedTo: repliedTo ?? null, draft: draft ?? null }),
  /** Returns the UID the draft was stored under. */
  saveDraft: (account: string, outgoing: Outgoing, draftsFolder: string, replace?: number) =>
    call<number | null>("save_draft", { account, outgoing, draftsFolder, replace: replace ?? null }),
  fileInfo: (paths: string[]) => call<FileInfo[]>("file_info", { paths }),
  inviteReply: (account: string, from: string, folder: string, uid: number, response: "accepted" | "tentative" | "declined") =>
    call<void>("invite_reply", { account, from, folder, uid, response }),

  saveEml: (account: string, folder: string, uid: number, path: string) => call<void>("message_save_eml", { account, folder, uid, path }),
  attachmentData: (account: string, folder: string, uid: number, index: number) =>
    call<{ name: string; mime: string; base64: string }>("attachment_data", { account, folder, uid, index }),
  print: () => (isTauri ? call<void>("print_window") : Promise.resolve(window.print())),

  book: (query: string) => call<BookContact[]>("book_list", { query }),
  saveContact: (contact: BookContact) => call<void>("book_save", { contact }),
  deleteContact: (id: number) => call<void>("book_delete", { id }),
  importContacts: (path: string) => call<number>("book_import", { path }),
  exportContacts: (path: string) => call<number>("book_export", { path }),

  privacyStats: () => call<{ allTime: PrivacyTotals; last30: PrivacyTotals }>("privacy_stats"),
  setUnread: (count: number) => call<void>("set_unread", { count }),

  inspectLink: (url: string) => call<LinkReport>("inspect_link", { url }),
  resolveLink: (url: string, proxy: string | null = null) => call<LinkReport>("resolve_link", { url, proxy }),
  openExternal: (url: string) => call<void>("open_external", { url }),
  unsubscribeOneClick: (url: string) => call<void>("unsubscribe_one_click", { url }),
  unsubscribeMailto: (account: string, from: string, mailto: string) => call<void>("unsubscribe_mailto", { account, from, mailto }),

  getSettings: () => call<string | null>("settings_get"),
  setSettings: (value: string) => call<void>("settings_set", { value }),
  cacheStats: () => call<{ messages: number; bytes: number }>("cache_stats"),
  clearCache: () => call<void>("cache_clear"),
};

/** Errors come back from Rust as plain strings. */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return "Something went wrong.";
}
