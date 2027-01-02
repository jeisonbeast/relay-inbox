import { create } from "zustand";
import { forgetLetters, warm } from "./lib/letters";
import { probePictures } from "./lib/pictures";
import { api, errorText } from "./api";
import { defaultSettings, mergeSettings } from "./types";
import type { Account, Draft, Folder, FolderKind, LinkReport, MessageDetail, Outgoing, ScheduledMessage, Settings, VpnStatus } from "./types";
import { plural } from "./lib/format";
import { whenLabel } from "./lib/when";
import { ALL_INBOXES, conversations, folderByKind, groupByFolder, rowKey } from "./lib/threads";
import type { Conversation, Row } from "./lib/threads";

export interface Toast {
  id: number;
  text: string;
  kind: "info" | "ok" | "error";
  /** Shows a spinner instead of an icon and stays until dismissed. */
  busy?: boolean;
  action?: { label: string; run: () => void };
}

export type Panel = null | "settings" | "add-account" | "shortcuts" | "whats-new" | "contacts";
export type Filter = "all" | "unread" | "starred";
export type Scope = "folder" | "everywhere";
type MoveTarget = { kind: FolderKind } | { path: string; name: string };

// How many messages of a folder are listed: a first screenful at once, then older ones in
// steps, by themselves up to FILL_TO and beyond that as you scroll.
const PAGE = 200;
const MORE = 500;
const FILL_TO = 5000;
let fillTimer = 0;
let toastId = 0;
let draftKey = 0;

interface State {
  ready: boolean;
  accounts: Account[];
  /** The account whose folders are in the sidebar and that new messages are written from. */
  accountId: string | null;
  foldersBy: Record<string, Folder[]>;
  /** Folders of the active account. */
  folders: Folder[];
  /** An IMAP path, or ALL_INBOXES. */
  folderPath: string;
  messages: Row[];
  total: number;
  limit: number;
  syncing: boolean;
  /** Set to the error text while Bridge cannot be reached. */
  offline: string | null;
  /** Changes made offline that are waiting to be replayed. */
  pending: number;

  /** Row keys. */
  selected: string[];
  /** Key of the open conversation (its newest row in the list). */
  openKey: string | null;
  /** Every message of the open conversation, oldest first. */
  thread: Row[];
  /** The newest message of the open conversation, once loaded. Shortcuts act on this. */
  detail: MessageDetail | null;

  filter: Filter;
  query: string;
  scope: Scope;
  results: Row[] | null;
  searching: boolean;

  settings: Settings;
  draft: Draft | null;
  panel: Panel;
  linkPrompt: LinkReport | null;
  toasts: Toast[];

  init: () => Promise<void>;
  /** Start-up for a pop-out window: settings and one account, without syncing a mailbox. */
  boot: (account: string) => Promise<void>;
  reloadAccounts: (selectId?: string) => Promise<void>;
  selectAccount: (id: string) => Promise<void>;
  refreshFolders: (account?: string) => Promise<void>;
  openFolder: (path: string) => Promise<void>;
  /** Sync what is on screen. Resolves with the unread messages that just arrived. */
  sync: () => Promise<Row[]>;
  syncBackground: (account?: string) => Promise<void>;
  loadMore: () => Promise<void>;

  open: (conv: Conversation) => Promise<void>;
  closeMessage: () => void;
  setDetail: (detail: MessageDetail | null) => void;
  setSelected: (keys: string[]) => void;
  step: (delta: 1 | -1) => void;

  setFlag: (rows: Row[], flag: "seen" | "flagged", value: boolean) => Promise<void>;
  moveRows: (rows: Row[], target: MoveTarget, done: string) => Promise<void>;
  archive: (rows: Row[]) => Promise<void>;
  trash: (rows: Row[]) => Promise<void>;
  spam: (rows: Row[]) => Promise<void>;
  applyLabel: (rows: Row[], label: Folder) => Promise<void>;
  removeLabel: (row: Row, label: string) => Promise<void>;
  markAllRead: () => Promise<void>;
  emptyFolder: () => Promise<void>;
  /** Show the folder on screen as the local copy has it now, without asking the server. */
  showCached: () => Promise<void>;
  blockSender: (email: string, row?: Row) => Promise<void>;

  setFilter: (f: Filter) => void;
  setScope: (s: Scope) => void;
  search: (q: string) => Promise<void>;
  searchServer: () => Promise<void>;

  updateSettings: (patch: Partial<Settings>) => void;
  setPanel: (p: Panel) => void;
  setLinkPrompt: (r: LinkReport | null) => void;
  compose: (d: Partial<Draft>) => void;
  closeComposer: () => void;
  deliver: (draft: Draft, outgoing: Outgoing) => void;
  /** Hold the message and send it at `at` (seconds since 1970). */
  deliverLater: (draft: Draft, outgoing: Outgoing, at: number) => Promise<void>;
  /** Hide messages until `until`, then bring them back to the inbox as unread. */
  snooze: (rows: Row[], until: number) => Promise<void>;
  /** The built-in WireGuard tunnel. */
  vpn: VpnStatus;
  refreshVpn: () => Promise<void>;
  /** Connect with a new config, or with the saved one when none is given. Throws with the reason. */
  connectVpn: (config?: string) => Promise<void>;
  disconnectVpn: (forget?: boolean) => Promise<void>;
  /** Messages waiting for their send time. */
  scheduled: ScheduledMessage[];
  refreshScheduled: () => Promise<void>;
  refreshPending: () => Promise<void>;

  toast: (text: string, kind?: Toast["kind"], extra?: { action?: Toast["action"]; busy?: boolean; ttl?: number }) => number;
  /** Change the words of a toast that is showing (progress). */
  updateToast: (id: number, text: string) => void;
  dismissToast: (id: number) => void;
}

function applyTheme(theme: Settings["theme"], density: Settings["density"], accent: Settings["accent"] = "ember") {
  document.documentElement.dataset.accent = accent === "blue" ? "blue" : "ember";
  const dark = theme === "dark" || (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  document.documentElement.dataset.density = density;
}

/** The rows the list is showing right now, after search and the filter chips. */
export function visibleRows(s: Pick<State, "results" | "messages" | "filter" | "selected">): Row[] {
  const base = s.results ?? s.messages;
  if (s.filter === "unread") {
    // Keep what is open in view even after it has been marked read.
    const keep = new Set(s.selected);
    return base.filter((m) => !m.seen || keep.has(rowKey(m)));
  }
  if (s.filter === "starred") return base.filter((m) => m.flagged);
  return base;
}

export function visibleConversations(s: Pick<State, "results" | "messages" | "filter" | "selected" | "settings">): Conversation[] {
  return conversations(visibleRows(s), s.settings.conversations);
}

const byDate = (a: Row, b: Row) => b.date - a.date || b.uid - a.uid;

/** Record the VPN's state. Messages prepared for the old route are prepared again. */
function vpnChanged(vpn: VpnStatus) {
  const was = useMail.getState().vpn;
  const moved = was.connected !== vpn.connected || was.port !== vpn.port;
  if (moved) forgetLetters();
  useMail.setState({ vpn });
  if (moved && vpn.connected) window.setTimeout(warmTop, 0);
}

const fetching = new Map<string, Promise<void>>();

/**
 * Bring the newest bodies of a folder onto this computer, then get the top of the list ready
 * to show. One run per folder at a time; asking again while one is under way joins it.
 */
function prefetch(account: string, folder: string, limit: number): Promise<void> {
  const key = `${account}\n${folder}`;
  const running = fetching.get(key);
  if (running) return running;
  const run = api
    .prefetchBodies(account, folder, limit)
    .then(() => warmTop())
    .catch(() => {
      // Offline; they are fetched when opened instead.
    })
    .finally(() => fetching.delete(key));
  fetching.set(key, run);
  return run;
}

/** Prepare the conversations at the top of the list, so the first clicks are instant. */
function warmTop() {
  const s = useMail.getState();
  if (s.results) return;
  warm(visibleConversations(s).slice(0, 12).map((c) => c.newest), s.settings, activeProxy(s));
}

/** Pop-out windows know about one account only, so they leave the app-wide unread badge alone. */
const isMainWindow = !new URLSearchParams(window.location.search).get("view");

/** Folder-count requests in flight, by account. */
const folderRefresh = new Map<string, { again: boolean; done: Promise<void> }>();

export const useMail = create<State>((set, get) => {
  /** Guards against a slow response landing after the user has moved to another folder. */
  const viewKey = () => `${get().accountId}|${get().folderPath}`;

  /** Which (account, folder) pairs make up the current view. */
  const viewSources = (): { account: string; folder: string }[] => {
    const s = get();
    if (s.folderPath === ALL_INBOXES) return s.accounts.map((a) => ({ account: a.id, folder: "INBOX" }));
    return s.accountId ? [{ account: s.accountId, folder: s.folderPath }] : [];
  };

  const patchRows = (rows: Row[], patch: (r: Row) => Partial<Row>) => {
    const hit = new Set(rows.map(rowKey));
    const apply = (list: Row[]) => list.map((m) => (hit.has(rowKey(m)) ? { ...m, ...patch(m) } : m));
    set((s) => ({ messages: apply(s.messages), results: s.results ? apply(s.results) : null, thread: apply(s.thread) }));
  };

  /** Drop rows from the list right away and move the reader to a sensible neighbour. */
  const dropFromView = (rows: Row[]) => {
    const hit = new Set(rows.map(rowKey));
    const s = get();
    const before = visibleConversations(s);
    const at = before.findIndex((c) => c.key === s.openKey);
    const openGone = at >= 0 && before[at].rows.every((r) => hit.has(rowKey(r)));

    set({
      messages: s.messages.filter((m) => !hit.has(rowKey(m))),
      results: s.results ? s.results.filter((m) => !hit.has(rowKey(m))) : null,
      thread: s.thread.filter((m) => !hit.has(rowKey(m))),
      total: Math.max(0, s.total - rows.length),
      selected: s.selected.filter((k) => !hit.has(k)),
    });

    if (!openGone) return;
    const survives = (c: Conversation) => c.rows.some((r) => !hit.has(rowKey(r)));
    const next = before.slice(at + 1).find(survives) ?? [...before.slice(0, at)].reverse().find(survives);
    if (!next) return set({ openKey: null, thread: [], detail: null, selected: [] });
    // Re-read the conversation from the trimmed list so it no longer holds removed rows.
    const fresh = visibleConversations(get()).find((c) => c.rows.some((r) => next.rows.some((n) => rowKey(n) === rowKey(r))));
    if (fresh) void get().open(fresh);
  };

  const fail = (e: unknown) => {
    get().toast(errorText(e), "error");
  };

  const queuedNote = () => {
    get().toast("The mail server can't be reached. The change is saved and will go through when it is back.", "info");
    void get().refreshPending();
  };

  const folderKind = (row: Pick<Row, "account" | "folder">): FolderKind | undefined =>
    get().foldersBy[row.account]?.find((f) => f.path === row.folder)?.kind;

  const updateBadge = () => {
    if (!isMainWindow) return;
    const s = get();
    const unread = s.accounts.reduce((n, a) => n + (folderByKind(s.foldersBy[a.id], "inbox")?.unread ?? 0), 0);
    void api.setUnread(unread).catch(() => {});
  };

  /** Mail from blocked senders never gets to sit in an inbox. */
  const enforceBlocked = async () => {
    const s = get();
    if (!s.settings.blockedSenders.length) return;
    const blocked = new Set(s.settings.blockedSenders);
    const hits = s.messages.filter((m) => folderKind(m) === "inbox" && blocked.has(m.from.email.toLowerCase()));
    if (!hits.length) return;
    dropFromView(hits);
    for (const g of groupByFolder(hits)) {
      const spam = folderByKind(s.foldersBy[g.account], "spam");
      if (spam) await api.move(g.account, g.folder, g.rows.map((r) => r.uid), spam.path).catch(() => {});
    }
  };

  /**
   * After the list is refreshed the open conversation may have a new newest message, which
   * changes the key the list knows it by. Find it again so it stays highlighted and complete.
   */
  const reanchor = () => {
    const s = get();
    if (!s.openKey) return;
    const convs = visibleConversations(s);
    const known = new Set(s.thread.map(rowKey));
    const conv = convs.find((c) => c.key === s.openKey) ?? convs.find((c) => c.rows.some((r) => known.has(rowKey(r))));
    if (!conv) return;
    const grew = conv.rows.some((r) => !known.has(rowKey(r)));
    if (conv.key === s.openKey && !grew) return;
    set({ openKey: conv.key, selected: conv.rows.map(rowKey) });
    if (!s.settings.conversations) return set({ thread: [...conv.rows].reverse() });
    const newest = conv.newest;
    const drafts = folderByKind(s.foldersBy[newest.account], "drafts")?.path ?? null;
    void api.thread(newest.account, newest.threadId, newest.folder, drafts).then((full) => {
      if (get().openKey === conv.key && full.length) set({ thread: full });
    }).catch(() => {});
  };

  const loadCached = async (limit = get().limit): Promise<Row[]> => {
    const lists = await Promise.all(viewSources().map((v) => api.cached(v.account, v.folder, limit).catch(() => [] as Row[])));
    return lists.flat().sort(byDate);
  };

  return {
    ready: false,
    accounts: [],
    accountId: null,
    foldersBy: {},
    folders: [],
    folderPath: "INBOX",
    messages: [],
    total: 0,
    limit: PAGE,
    syncing: false,
    offline: null,
    pending: 0,
    scheduled: [],
    vpn: { connected: false, port: 0, server: "", hasConfig: false },
    selected: [],
    openKey: null,
    thread: [],
    detail: null,
    filter: "all",
    query: "",
    scope: "folder",
    results: null,
    searching: false,
    settings: defaultSettings,
    draft: null,
    panel: null,
    linkPrompt: null,
    toasts: [],

    async init() {
      // Find out how this system lets the window ask for pictures; ready long before the
      // first message is opened.
      void probePictures();
      try {
        const raw = await api.getSettings();
        if (raw) set({ settings: mergeSettings(JSON.parse(raw)) });
      } catch {
        // First run or unreadable settings: defaults are fine.
      }
      const { settings } = get();
      applyTheme(settings.theme, settings.density, settings.accent);
      window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
        const s = get().settings;
        applyTheme(s.theme, s.density, s.accent);
      });
      // The tunnel comes up first, so the first pictures already have it to go through.
      await get().refreshVpn();
      if (isMainWindow && get().settings.vpnAutoConnect && get().vpn.hasConfig && !get().vpn.connected) {
        void get().connectVpn().catch((e) => get().toast(`The VPN did not connect: ${errorText(e)}`, "error"));
      }
      await get().reloadAccounts();
      void get().refreshPending();
      set({ ready: true });
    },

    async boot(account) {
      try {
        const raw = await api.getSettings();
        if (raw) set({ settings: mergeSettings(JSON.parse(raw)) });
      } catch {
        // Defaults are fine.
      }
      const { settings } = get();
      applyTheme(settings.theme, settings.density, settings.accent);
      void get().refreshVpn();
      const accounts = await api.accounts();
      set({ accounts, accountId: accounts.some((a) => a.id === account) ? account : (accounts[0]?.id ?? null) });
      await get().refreshFolders(get().accountId ?? undefined);
      set({ ready: true });
    },

    async reloadAccounts(selectId) {
      const accounts = await api.accounts();
      set({ accounts });
      const current = get().accountId;
      const target = selectId ?? (accounts.some((a) => a.id === current) ? current : accounts[0]?.id);
      if (!target) {
        set({ accountId: null, folders: [], messages: [], detail: null, openKey: null, thread: [] });
        return;
      }
      // The other accounts' folders are needed for the combined inbox and the unread badge.
      for (const a of accounts) if (a.id !== target) void get().refreshFolders(a.id);
      if (target !== current || selectId) await get().selectAccount(target);
    },

    async selectAccount(id) {
      set({
        accountId: id, folders: get().foldersBy[id] ?? [], messages: [], total: 0, detail: null, openKey: null, thread: [],
        selected: [], offline: null,
      });
      // The sidebar as it was last time, at once; the server's answer replaces it when it comes.
      if (!get().foldersBy[id]) {
        void api.foldersCached(id).then((cached) => {
          if (cached.length && !get().foldersBy[id]) {
            set((s) => ({ foldersBy: { ...s.foldersBy, [id]: cached }, ...(s.accountId === id ? { folders: cached } : {}) }));
          }
        }).catch(() => {});
      }
      // Sent and the label folders are housekeeping: they wait until the inbox is on screen.
      void get().refreshFolders(id).then(() => window.setTimeout(() => void get().syncBackground(id), 4000));
      await get().openFolder("INBOX");
    },

    async refreshFolders(account) {
      const id = account ?? get().accountId;
      if (!id) return;
      // Many things ask for fresh counts (reading, moving, new mail). One request at a time
      // per account is enough: callers that arrive meanwhile share one follow-up.
      const busy = folderRefresh.get(id);
      if (busy) {
        busy.again = true;
        return busy.done;
      }
      const state: { again: boolean; done: Promise<void> } = { again: false, done: Promise.resolve() };
      const run = async () => {
        do {
          state.again = false;
          try {
            const folders = await api.folders(id);
            set((s) => ({
              foldersBy: { ...s.foldersBy, [id]: folders },
              ...(s.accountId === id ? { folders, offline: null } : {}),
            }));
            updateBadge();
          } catch (e) {
            if (get().accountId === id && !get().messages.length) set({ offline: errorText(e) });
          }
        } while (state.again);
        folderRefresh.delete(id);
      };
      state.done = run();
      folderRefresh.set(id, state);
      return state.done;
    },

    async openFolder(path) {
      if (!get().accountId) return;
      set({
        folderPath: path, limit: PAGE, selected: [], openKey: null, thread: [], detail: null,
        query: "", results: null, filter: "all", scope: "folder", messages: [], total: 0,
      });
      const key = viewKey();
      window.clearTimeout(fillTimer);
      // Everything already on this computer is listed at once, not just the first page.
      const cached = await loadCached(FILL_TO);
      if (viewKey() === key) {
        const sources = Math.max(1, viewSources().length);
        set({ messages: cached, limit: Math.max(PAGE, Math.min(FILL_TO, Math.ceil(cached.length / sources))) });
        warmTop();
      }
      await get().sync();
    },

    async showCached() {
      const key = viewKey();
      const cached = await loadCached();
      if (viewKey() !== key) return;
      set({ messages: cached });
      reanchor();
      warmTop();
    },

    async sync() {
      const sources = viewSources();
      if (!sources.length) return [];
      const key = viewKey();
      set({ syncing: true });
      try {
        const results = await Promise.all(sources.map((v) => api.sync(v.account, v.folder, get().limit)));
        const fresh = results.flatMap((r) => r.messages.filter((m) => r.newUids.includes(m.uid)));
        if (viewKey() === key) {
          set({ messages: results.flatMap((r) => r.messages).sort(byDate), total: results.reduce((n, r) => n + r.total, 0), offline: null });
          reanchor();
          await enforceBlocked();
          // A folder with more mail than is listed keeps filling in by itself, a batch at a
          // time, until all of it is there (or FILL_TO, past which scrolling asks for more).
          window.clearTimeout(fillTimer);
          const limit = get().limit;
          if (limit < FILL_TO && results.some((r) => r.total > limit && r.messages.length >= limit)) {
            fillTimer = window.setTimeout(() => {
              if (viewKey() === key && !get().syncing) void get().loadMore();
            }, 200);
          }
        }
        for (const v of sources) void prefetch(v.account, v.folder, 200);
        if (results.some((r) => r.rejected > 0)) {
          get().toast("A change made while offline was refused by the server. Any unsent message is in Drafts.", "error");
        }
        void get().refreshPending();
        return fresh;
      } catch (e) {
        if (viewKey() === key) set({ offline: errorText(e) });
        return [];
      } finally {
        if (viewKey() === key) set({ syncing: false });
      }
    },

    /** Keep Sent and the label folders fresh; they feed conversations and label chips. */
    async syncBackground(account) {
      const id = account ?? get().accountId;
      const folders = id ? get().foldersBy[id] : undefined;
      if (!id || !folders) return;
      // All Mail fills in the parts of a conversation that were archived or filed elsewhere.
      const wanted = folders.filter((f) => f.kind === "sent" || f.kind === "all" || f.kind === "label").slice(0, 60).map((f) => f.path);
      if (!wanted.length) return;
      const key = viewKey();
      try {
        await api.syncBackground(id, wanted, 150);
        // Replies live in Sent; have them ready for the conversations they belong to.
        const sent = folders.find((f) => f.kind === "sent");
        if (sent) void prefetch(id, sent.path, 60);
        // Pick up label chips for what is on screen.
        if (viewKey() === key && !get().syncing) {
          const cached = await loadCached();
          if (viewKey() === key && cached.length) {
            set({ messages: cached });
            reanchor();
          }
        }
      } catch {
        // Offline; the banner already says so.
      }
    },

    async loadMore() {
      window.clearTimeout(fillTimer);
      set((s) => ({ limit: s.limit + MORE }));
      await get().sync();
    },

    async open(conv) {
      const { settings } = get();
      const key = conv.key;
      // Start with what the list already has so the reader appears at once.
      // Clicking the conversation that is already open must not throw away what is loaded.
      const same = get().openKey === key;
      set({ openKey: key, selected: conv.rows.map(rowKey), thread: same ? get().thread : [...conv.rows].reverse(), detail: same ? get().detail : null });

      // Whatever is read next is most likely right beside this one.
      {
        const list = visibleConversations(get());
        const at = list.findIndex((c) => c.key === key);
        if (at >= 0) warm([at + 1, at - 1, at + 2, at + 3].map((i) => list[i]?.newest).filter((r): r is Row => !!r), settings, activeProxy(get()));
      }

      const newest = conv.newest;
      const kind = folderKind(newest);
      if (settings.conversations && kind !== "drafts") {
        try {
          const drafts = folderByKind(get().foldersBy[newest.account], "drafts")?.path ?? null;
          const full = await api.thread(newest.account, newest.threadId, newest.folder, drafts);
          if (get().openKey === key && full.length >= conv.rows.length) set({ thread: full });
        } catch {
          // The rows from the list are enough to read the conversation.
        }
      }
      const unread = conv.rows.filter((r) => !r.seen);
      if (unread.length && settings.markReadOnOpen && get().openKey === key) void get().setFlag(unread, "seen", true);
    },

    closeMessage() {
      set({ openKey: null, thread: [], detail: null, selected: [] });
    },

    setDetail(detail) {
      set({ detail });
    },

    setSelected(keys) {
      set({ selected: keys });
    },

    step(delta) {
      const s = get();
      const list = visibleConversations(s);
      if (!list.length) return;
      const at = list.findIndex((c) => c.key === s.openKey);
      const next = list[Math.min(list.length - 1, Math.max(0, at + delta))];
      if (next && next.key !== s.openKey) void s.open(next);
    },

    async setFlag(rows, flag, value) {
      if (!rows.length) return;
      patchRows(rows, () => (flag === "seen" ? { seen: value } : { flagged: value }));
      try {
        let queued = false;
        for (const g of groupByFolder(rows)) {
          queued = (await api.setFlag(g.account, g.folder, g.rows.map((r) => r.uid), flag, value)) || queued;
        }
        if (queued) void get().refreshPending();
        else for (const account of new Set(rows.map((r) => r.account))) void get().refreshFolders(account);
      } catch (e) {
        patchRows(rows, () => (flag === "seen" ? { seen: !value } : { flagged: !value }));
        fail(e);
      }
    },

    async moveRows(rows, target, done) {
      const foldersBy = get().foldersBy;
      const jobs = groupByFolder(rows)
        .map((g) => ({ ...g, dest: "path" in target ? target.path : folderByKind(foldersBy[g.account], target.kind)?.path }))
        .filter((g): g is typeof g & { dest: string } => !!g.dest && g.dest !== g.folder);
      if (!jobs.length) {
        if (!("path" in target)) fail(`This account has no ${target.kind} folder.`);
        return;
      }
      const moving = jobs.flatMap((j) => j.rows);
      dropFromView(moving);

      let queued = false;
      try {
        for (const j of jobs) queued = (await api.move(j.account, j.folder, j.rows.map((r) => r.uid), j.dest)) || queued;
      } catch (e) {
        fail(e);
        void get().sync();
        return;
      }
      const accounts = new Set(jobs.map((j) => j.account));
      if (queued) return queuedNote();
      for (const account of accounts) void get().refreshFolders(account);

      const text = moving.length === 1 ? done : `${plural(moving.length, "message")}: ${done.toLowerCase()}`;
      // Undo finds the messages again by Message-ID, so it needs every one to have an ID.
      const canUndo = moving.every((r) => r.messageId);
      get().toast(text, "ok", {
        ttl: 7000,
        action: canUndo
          ? {
              label: "Undo",
              run: () =>
                void (async () => {
                  try {
                    for (const j of jobs) await api.undoMove(j.account, j.dest, j.folder, j.rows.map((r) => r.messageId));
                    await get().sync();
                    for (const account of accounts) void get().refreshFolders(account);
                  } catch (e) {
                    fail(e);
                  }
                })(),
            }
          : undefined,
      });
    },

    async archive(rows) {
      await get().moveRows(rows, { kind: "archive" }, "Archived");
    },

    async trash(rows) {
      if (!rows.length) return;
      // In Trash and Spam delete means gone for good; in a label it only removes the label.
      const final = rows.filter((r) => {
        const kind = folderKind(r);
        return kind === "trash" || kind === "spam" || kind === "label" || !folderByKind(get().foldersBy[r.account], "trash");
      });
      const rest = rows.filter((r) => !final.includes(r));
      if (final.length) {
        const fromLabel = final.every((r) => folderKind(r) === "label");
        dropFromView(final);
        try {
          let queued = false;
          for (const g of groupByFolder(final)) queued = (await api.remove(g.account, g.folder, g.rows.map((r) => r.uid))) || queued;
          if (queued) queuedNote();
          else {
            get().toast(fromLabel ? "Label removed" : "Deleted permanently", "ok");
            for (const account of new Set(final.map((r) => r.account))) void get().refreshFolders(account);
          }
        } catch (e) {
          fail(e);
          void get().sync();
        }
      }
      if (rest.length) await get().moveRows(rest, { kind: "trash" }, "Moved to Trash");
    },

    async spam(rows) {
      const inSpam = rows.filter((r) => folderKind(r) === "spam");
      const others = rows.filter((r) => !inSpam.includes(r));
      if (inSpam.length) await get().moveRows(inSpam, { kind: "inbox" }, "Moved to Inbox");
      if (others.length) await get().moveRows(others, { kind: "spam" }, "Marked as spam");
    },

    async applyLabel(rows, label) {
      const account = get().accounts.find((a) => get().foldersBy[a.id]?.includes(label))?.id ?? get().accountId;
      const mine = rows.filter((r) => r.account === account && !r.labels.includes(label.name));
      if (!account || !mine.length) return;
      patchRows(mine, (r) => ({ labels: [...r.labels, label.name].sort((a, b) => a.localeCompare(b)) }));
      try {
        let queued = false;
        for (const g of groupByFolder(mine)) queued = (await api.copy(g.account, g.folder, g.rows.map((r) => r.uid), label.path)) || queued;
        if (queued) queuedNote();
        else {
          get().toast(`Labelled "${label.name}"`, "ok");
          void get().refreshFolders(account);
        }
      } catch (e) {
        patchRows(mine, (r) => ({ labels: r.labels.filter((l) => l !== label.name) }));
        fail(e);
      }
    },

    async removeLabel(row, name) {
      const label = get().foldersBy[row.account]?.find((f) => f.kind === "label" && f.name === name);
      if (!label || !row.messageId) return;
      // Every copy of this message in view loses the chip, not only the row that was clicked.
      const same = [...get().messages, ...(get().results ?? []), ...get().thread].filter((r) => r.account === row.account && r.messageId === row.messageId);
      patchRows(same, (r) => ({ labels: r.labels.filter((l) => l !== name) }));
      try {
        await api.removeLabel(row.account, label.path, row.messageId);
        void get().refreshFolders(row.account);
      } catch (e) {
        patchRows(same, (r) => ({ labels: [...r.labels, name] }));
        fail(e);
      }
    },

    async markAllRead() {
      patchRows(get().messages, () => ({ seen: true }));
      try {
        for (const v of viewSources()) await api.markAllRead(v.account, v.folder);
        for (const v of viewSources()) void get().refreshFolders(v.account);
      } catch (e) {
        fail(e);
        void get().sync();
      }
    },

    async emptyFolder() {
      const { accountId: id, folderPath, folders } = get();
      if (!id || folderPath === ALL_INBOXES) return;
      const name = folders.find((f) => f.path === folderPath)?.name ?? "the folder";
      const here = () => get().accountId === id && get().folderPath === folderPath;
      // The list clears at once; the server is then emptied a batch at a time, with a running
      // count, because deleting thousands of messages for good can take it minutes.
      window.clearTimeout(fillTimer);
      set({ messages: [], results: null, total: 0, openKey: null, thread: [], detail: null, selected: [] });
      const note = get().toast(`Emptying ${name}...`, "info", { busy: true });
      let deleted = 0;
      try {
        for (;;) {
          const step = await api.emptyFolderStep(id, folderPath, 100);
          deleted += step.deleted;
          if (step.left === 0 || step.deleted === 0) {
            if (step.left > 0) throw new Error(`The server kept ${plural(step.left, "message")} it was asked to delete.`);
            break;
          }
          get().updateToast(note, `Emptying ${name}... ${deleted.toLocaleString()} of ${(deleted + step.left).toLocaleString()} deleted`);
          // Mail that arrived or was listed again meanwhile should not reappear here.
          if (here() && get().messages.length) set({ messages: [], total: 0 });
        }
        get().dismissToast(note);
        get().toast(deleted ? `${plural(deleted, "message")} deleted for good` : `${name} was already empty`, "ok");
      } catch (e) {
        get().dismissToast(note);
        get().toast(`${name} could not be emptied${deleted ? ` completely (${plural(deleted, "message")} deleted)` : ""}: ${errorText(e)}`, "error");
      }
      // Show what is really there now, whichever way it went.
      if (here()) void get().sync();
      void get().refreshFolders();
    },

    async blockSender(email, row) {
      const address = email.trim().toLowerCase();
      if (!address) return;
      const { settings } = get();
      if (!settings.blockedSenders.includes(address)) get().updateSettings({ blockedSenders: [...settings.blockedSenders, address] });
      get().toast(`Blocked ${address}. New mail from them goes to Spam.`, "ok");
      if (row && folderKind(row) !== "spam") await get().moveRows([row], { kind: "spam" }, "Marked as spam");
      await enforceBlocked();
    },

    setFilter(filter) {
      set({ filter });
    },

    setScope(scope) {
      set({ scope });
      void get().search(get().query);
    },

    async search(q) {
      set({ query: q });
      if (!q.trim()) {
        set({ results: null, searching: false, scope: "folder" });
        return;
      }
      const everywhere = get().scope === "everywhere";
      try {
        const lists = await Promise.all(viewSources().map((v) => api.searchLocal(v.account, everywhere ? null : v.folder, q)));
        if (get().query === q) set({ results: lists.flat().sort(byDate) });
      } catch (e) {
        fail(e);
      }
    },

    async searchServer() {
      const { query, scope, foldersBy } = get();
      if (!query.trim()) return;
      set({ searching: true });
      try {
        const lists = await Promise.all(
          viewSources().map((v) => {
            // "Everywhere" on the server means All Mail, which Bridge keeps for exactly this.
            const all = scope === "everywhere" ? folderByKind(foldersBy[v.account], "all")?.path : undefined;
            return api.searchServer(v.account, all ?? v.folder, query);
          }),
        );
        if (get().query === query) set({ results: lists.flat().sort(byDate) });
      } catch (e) {
        fail(e);
      } finally {
        set({ searching: false });
      }
    },

    updateSettings(patch) {
      const settings = { ...get().settings, ...patch };
      set({ settings });
      applyTheme(settings.theme, settings.density, settings.accent);
      void api.setSettings(JSON.stringify(settings)).catch(() => {});
    },

    setPanel(panel) {
      set({ panel });
    },

    setLinkPrompt(linkPrompt) {
      set({ linkPrompt });
    },

    compose(d) {
      const s = get();
      const account = s.accounts.find((a) => a.id === (d.accountId ?? s.accountId));
      if (!account) return;
      set({
        draft: {
          key: ++draftKey,
          accountId: account.id,
          from: account.addresses[0] ?? "",
          to: [], cc: [], bcc: [], subject: "", html: "", attachments: [], references: [],
          ...d,
        },
      });
    },

    closeComposer() {
      set({ draft: null });
    },

    /** Hold the message for a few seconds so Send can still be undone, then hand it to Bridge. */
    deliver(draft, outgoing) {
      const wait = get().settings.undoSeconds * 1000;
      const drafts = folderByKind(get().foldersBy[draft.accountId], "drafts");
      const fromDrafts = draft.draftUid !== undefined && drafts ? { folder: drafts.path, uid: draft.draftUid } : undefined;
      set({ draft: null });

      const go = async () => {
        const sending = get().toast("Sending...", "info", { busy: true });
        try {
          const queued = await api.send(draft.accountId, outgoing, draft.repliedTo, fromDrafts);
          get().dismissToast(sending);
          if (queued) {
            get().toast("The mail server can't be reached. Your message will be sent as soon as it is back.", "info");
            void get().refreshPending();
          } else {
            get().toast("Message sent", "ok");
          }
          const replied = draft.repliedTo;
          if (replied) patchRows(get().thread.concat(get().messages).filter((r) => r.account === draft.accountId && r.folder === replied.folder && r.uid === replied.uid), () => ({ answered: true }));
          void get().refreshFolders(draft.accountId);
          void get().syncBackground(draft.accountId);
        } catch (e) {
          get().dismissToast(sending);
          fail(e);
          set({ draft: { ...draft, key: ++draftKey } });
        }
      };

      if (wait <= 0) return void go();
      let cancelled = false;
      const pending = get().toast("Sending in a moment", "info", {
        busy: true,
        action: {
          label: "Undo",
          run: () => {
            cancelled = true;
            set({ draft: { ...draft, key: ++draftKey } });
          },
        },
      });
      window.setTimeout(() => {
        get().dismissToast(pending);
        if (!cancelled) void go();
      }, wait);
    },

    async deliverLater(draft, outgoing, at) {
      const drafts = folderByKind(get().foldersBy[draft.accountId], "drafts");
      const fromDrafts = draft.draftUid !== undefined && drafts ? { folder: drafts.path, uid: draft.draftUid } : undefined;
      set({ draft: null });
      try {
        await api.sendLater(draft.accountId, outgoing, at, draft.repliedTo, fromDrafts);
        get().toast(`Scheduled for ${whenLabel(at)}`, "ok");
        void get().refreshScheduled();
        void get().refreshFolders(draft.accountId);
      } catch (e) {
        fail(e);
        set({ draft: { ...draft, key: ++draftKey } });
      }
    },

    async snooze(rows, until) {
      const usable = rows.filter((r) => r.messageId);
      if (!usable.length) return fail("This message has no ID to find it by later, so it cannot be snoozed.");
      const accounts = [...new Set(usable.map((r) => r.account))];
      const added: Settings["snoozed"] = [];
      for (const account of accounts) {
        const mine = usable.filter((r) => r.account === account);
        try {
          const isSnoozed = (f: Folder) => (f.kind === "folder" || f.kind === "label") && f.name === "Snoozed";
          let folder = get().foldersBy[account]?.find(isSnoozed);
          if (!folder) {
            const path = await api.createFolder(account, "folder", "Snoozed");
            if (!path) throw new Error("The Snoozed folder could not be created.");
            await get().refreshFolders(account);
            folder = get().foldersBy[account]?.find((f) => f.path === path) ?? { path, name: "Snoozed", kind: "folder", total: 0, unread: 0 };
          }
          const dest = folder;
          await get().moveRows(mine.filter((r) => r.folder !== dest.path), { path: dest.path, name: dest.name }, `Snoozed until ${whenLabel(until)}`);
          for (const r of mine) added.push({ account, messageId: r.messageId, subject: r.subject, folder: dest.path, until });
        } catch (e) {
          fail(e);
        }
      }
      if (added.length) {
        const kept = get().settings.snoozed.filter((x) => !added.some((a) => a.account === x.account && a.messageId === x.messageId));
        get().updateSettings({ snoozed: [...kept, ...added] });
      }
    },

    async refreshVpn() {
      try {
        vpnChanged(await api.vpnStatus());
      } catch {
        // Not worth surfacing.
      }
    },

    async connectVpn(config) {
      vpnChanged(await api.vpnConnect(config ?? null));
    },

    async disconnectVpn(forget = false) {
      vpnChanged(await api.vpnDisconnect(forget));
    },

    async refreshScheduled() {
      try {
        set({ scheduled: await api.scheduled() });
      } catch {
        // Not worth surfacing.
      }
    },

    async refreshPending() {
      try {
        set({ pending: await api.outboxCount() });
      } catch {
        // Not worth surfacing.
      }
    },

    toast(text, kind = "info", extra = {}) {
      const id = ++toastId;
      set((s) => ({ toasts: [...s.toasts.slice(-3), { id, text, kind, action: extra.action, busy: extra.busy }] }));
      // Spinner toasts are dismissed by whoever raised them; the rest time out.
      const ttl = extra.ttl ?? (extra.busy ? 0 : kind === "error" ? 7000 : 3200);
      if (ttl) window.setTimeout(() => get().dismissToast(id), ttl);
      return id;
    },

    updateToast(id, text) {
      set((s) => ({ toasts: s.toasts.map((t) => (t.id === id ? { ...t, text } : t)) }));
    },

    dismissToast(id) {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    },
  };
});

export function currentAccount(s: Pick<State, "accounts" | "accountId">): Account | undefined {
  return s.accounts.find((a) => a.id === s.accountId);
}

export function accountOf(s: Pick<State, "accounts">, id: string): Account | undefined {
  return s.accounts.find((a) => a.id === id);
}

/**
 * Where pictures, site icons and private link windows go out through: the built-in VPN when
 * it is up, otherwise the proxy typed into settings, otherwise nothing (a direct connection).
 * If the VPN is meant to be on but is not connected, the answer is a dead address on purpose:
 * loading fails instead of quietly going out without the VPN.
 */
/** Where pictures and links are pointed while the VPN is expected but not up: nowhere. */
export const HELD_BACK = "socks5://127.0.0.1:9";

export function activeProxy(s: Pick<State, "settings" | "vpn"> = useMail.getState()): string {
  if (s.vpn.connected) return `socks5://127.0.0.1:${s.vpn.port}`;
  if (s.settings.vpnAutoConnect && s.vpn.hasConfig) return HELD_BACK;
  return s.settings.imageProxy.trim();
}
