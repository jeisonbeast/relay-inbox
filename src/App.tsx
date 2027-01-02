import { useEffect, useState } from "react";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { api, isTauri } from "./api";
import { accountOf, currentAccount, useMail } from "./store";
import type { Draft } from "./types";
import { forward, newMessage, reply } from "./lib/compose";
import { displayName } from "./lib/format";
import { ALL_INBOXES, conversations, folderByKind, rowKey } from "./lib/threads";
import type { Row } from "./lib/threads";
import { closeThisWindow, notifyMain, popView, takePoppedDraft } from "./lib/windows";
import { AccountForm, Welcome } from "./components/AccountForm";
import { applyRules, sendAutoReplies, sendScheduled, wakeSnoozed } from "./lib/automation";
import { Composer } from "./components/Composer";
import { Contacts } from "./components/Contacts";
import { LinkDialog } from "./components/LinkDialog";
import { MessageList } from "./components/MessageList";
import { Reader } from "./components/Reader";
import { Settings, Shortcuts } from "./components/Settings";
import { Sidebar } from "./components/Sidebar";
import { Toasts } from "./components/Toasts";
import { UpdateDialog, WhatsNew, useUpdater } from "./components/Updater";
import { Modal } from "./components/ui";

async function notify(title: string, body: string) {
  if (!isTauri) return;
  try {
    let allowed = await isPermissionGranted();
    if (!allowed) allowed = (await requestPermission()) === "granted";
    if (allowed) sendNotification({ title, body });
  } catch {
    // Notifications are a nicety; never let them break a sync.
  }
}

/**
 * Look for new mail in the inboxes: all of them on a timed check, or just one when Bridge
 * pushed a change for that account.
 */
async function checkMail(only?: string) {
  const s = useMail.getState();
  const targets = s.accounts.filter((a) => !only || a.id === only);
  const onScreen = (id: string) => s.folderPath === ALL_INBOXES || (id === s.accountId && s.folderPath === "INBOX");
  const blocked = new Set(s.settings.blockedSenders);
  let shown = false;

  for (const account of targets) {
    try {
      // A short look at the newest mail only: quick, so a new message is on screen and
      // announced at once. The full sync of the folder follows behind.
      const res = await api.sync(account.id, "INBOX", 60);
      let fresh = res.messages.filter((m) => res.newUids.includes(m.uid));
      const unwanted = fresh.filter((m) => blocked.has(m.from.email.toLowerCase()));
      const spam = folderByKind(s.foldersBy[account.id], "spam");
      if (unwanted.length && spam) await api.move(account.id, "INBOX", unwanted.map((m) => m.uid), spam.path).catch(() => {});
      fresh = fresh.filter((m) => !blocked.has(m.from.email.toLowerCase()));
      // Rules first, so mail a rule files away is neither announced nor answered twice.
      const filed = await applyRules(account, fresh);
      if (filed.length) fresh = fresh.filter((m) => !filed.includes(m));
      if (onScreen(account.id)) {
        shown = true;
        if (res.newUids.length) await s.showCached();
      }
      // The words of the new mail are fetched straight away, so opening it does not wait.
      if (fresh.length) void api.prefetchBodies(account.id, "INBOX", 60).catch(() => undefined);
      void sendAutoReplies(account, fresh);
      void s.refreshFolders(account.id);
      // No need to announce mail the person is already looking at.
      if (!fresh.length || !s.settings.notifications || (document.hasFocus() && onScreen(account.id))) continue;
      const one = fresh.length === 1 ? fresh[0] : null;
      await notify(one ? displayName(one.from) : `${fresh.length} new messages`, one ? one.subject || "(no subject)" : account.name);
    } catch {
      // Bridge is probably closed; the list shows that state already.
    }
  }
  // Then everything else about the folder on screen: read marks, what was moved elsewhere.
  if (shown || !only) void s.sync();
}

function useShortcuts(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      const s = useMail.getState();
      const el = document.activeElement as HTMLElement | null;
      const typing = !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        return s.setPanel("settings");
      }
      if (e.key === "F5") {
        e.preventDefault();
        void s.sync();
        return void s.refreshFolders();
      }
      if (typing || s.panel || s.linkPrompt || s.draft || e.ctrlKey || e.metaKey || e.altKey) return;

      const rows = (s.results ?? s.messages).filter((r) => s.selected.includes(rowKey(r)));
      const detail = s.detail;
      const account = detail ? accountOf(s, detail.account) : currentAccount(s);
      const flagged = rows.some((r) => r.flagged);
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;

      const actions: Record<string, () => void> = {
        c: () => account && s.compose(newMessage(account)),
        r: () => account && detail && s.compose(reply(account, detail, false)),
        a: () => account && detail && s.compose(reply(account, detail, true)),
        f: () => account && detail && s.compose(forward(account, detail)),
        j: () => s.step(1),
        k: () => s.step(-1),
        ArrowDown: () => s.step(1),
        ArrowUp: () => s.step(-1),
        e: () => rows.length && void s.archive(rows),
        Delete: () => rows.length && void s.trash(rows),
        "#": () => rows.length && void s.trash(rows),
        s: () => rows.length && void s.setFlag(flagged ? rows.filter((r) => r.flagged) : [rows[0]], "flagged", !flagged),
        u: () => {
          if (!rows.length) return;
          void s.setFlag(rows, "seen", false);
          s.closeMessage();
        },
        "/": () => window.dispatchEvent(new Event("relayinbox:focus-search")),
        "?": () => s.setPanel("shortcuts"),
        Escape: () => s.closeMessage(),
      };
      const run = actions[key];
      if (run) {
        e.preventDefault();
        run();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}

/** A window that shows one conversation. */
function MessageWindow({ account, folder, uid }: { account: string; folder: string; uid: number }) {
  const ready = useMail((s) => s.ready);
  const draft = useMail((s) => s.draft);
  const openKey = useMail((s) => s.openKey);
  const [opened, setOpened] = useState(false);
  const [missing, setMissing] = useState(false);

  useEffect(() => {
    void (async () => {
      const s = useMail.getState();
      await s.boot(account);
      const rows = await api.cached(account, folder, 5000).catch(() => [] as Row[]);
      const row = rows.find((r) => r.uid === uid);
      if (!row) return setMissing(true);
      // Give the store the same picture the main window had: the folder and this conversation's rows.
      const mine = useMail.getState().settings.conversations ? rows.filter((r) => r.threadId === row.threadId) : [row];
      useMail.setState({ folderPath: folder, messages: mine });
      const conv = conversations(mine, useMail.getState().settings.conversations)[0];
      await useMail.getState().open(conv);
      setOpened(true);
    })();
  }, [account, folder, uid]);

  // Archiving or deleting from here leaves nothing to show.
  useEffect(() => {
    if (opened && openKey === null) void notifyMain("popout-changed").then(closeThisWindow);
  }, [opened, openKey]);

  if (missing) return <div className="pop-note">This message is no longer in that folder.</div>;
  if (!ready || !opened) return <div className="boot" />;
  return (
    <>
      <Reader standalone />
      {draft && <Composer key={draft.key} draft={draft} />}
      <LinkDialog />
      <Toasts />
    </>
  );
}

/** A window that holds one composer. */
function ComposeWindow({ id }: { id: string }) {
  const ready = useMail((s) => s.ready);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [missing, setMissing] = useState(false);

  useEffect(() => {
    void (async () => {
      const d = takePoppedDraft(id);
      if (!d) return setMissing(true);
      await useMail.getState().boot(d.accountId);
      setDraft(d);
    })();
  }, [id]);

  if (missing) return <div className="pop-note">This draft was already opened. Close this window.</div>;
  if (!ready || !draft) return <div className="boot" />;
  return (
    <>
      <Composer draft={draft} windowed />
      <Toasts />
    </>
  );
}

function MainWindow() {
  const ready = useMail((s) => s.ready);
  const hasAccount = useMail((s) => s.accounts.length > 0);
  const panel = useMail((s) => s.panel);
  const draft = useMail((s) => s.draft);
  const reading = useMail((s) => s.openKey !== null);
  const pollSeconds = useMail((s) => s.settings.pollSeconds);
  const folderName = useMail((s) => s.folders.find((f) => f.path === s.folderPath)?.name);
  const [confirmEmpty, setConfirmEmpty] = useState(false);

  useShortcuts(true);

  // Start-up: settings, accounts, then the version checks.
  useEffect(() => {
    void (async () => {
      await useMail.getState().init();
      const version = await useUpdater.getState().loadVersion();
      const { settings, updateSettings, setPanel } = useMail.getState();
      if (settings.lastSeenVersion !== version) {
        // Only greet people who just updated, not fresh installs.
        if (settings.lastSeenVersion) setPanel("whats-new");
        updateSettings({ lastSeenVersion: version });
      }
      if (settings.autoCheckUpdates) void useUpdater.getState().check(true);
    })();
    const every6h = window.setInterval(() => {
      if (useMail.getState().settings.autoCheckUpdates) void useUpdater.getState().check(true);
    }, 6 * 60 * 60 * 1000);
    return () => window.clearInterval(every6h);
  }, []);

  // Once a minute: bring back snoozed mail and send scheduled mail that is due.
  useEffect(() => {
    if (!hasAccount) return;
    const tick = async () => {
      const woken = await wakeSnoozed();
      if (woken.length && useMail.getState().settings.notifications) {
        await notify(woken.length === 1 ? "Back in your inbox" : `${woken.length} snoozed messages are back`, woken.length === 1 ? woken[0] : woken.slice(0, 3).join(", "));
      }
      const sent = await sendScheduled();
      if (sent) useMail.getState().toast(sent === 1 ? "Scheduled message sent" : `${sent} scheduled messages sent`, "ok");
    };
    const first = window.setTimeout(() => void tick(), 4000);
    const timer = window.setInterval(() => void tick(), 60_000);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(timer);
    };
  }, [hasAccount]);

  // The timed check. Every fifth round also refreshes Sent and the label folders.
  useEffect(() => {
    if (!pollSeconds || !hasAccount) return;
    let round = 0;
    const timer = window.setInterval(() => {
      void checkMail();
      if (++round % 5 === 0) void useMail.getState().syncBackground();
    }, pollSeconds * 1000);
    return () => window.clearInterval(timer);
  }, [pollSeconds, hasAccount]);

  // Push from Bridge, the tray menu and pop-out windows.
  useEffect(() => {
    if (!isTauri) return;
    const timers = new Map<string, number>();
    const stops: (() => void)[] = [];
    let gone = false;
    void import("@tauri-apps/api/event").then(async ({ listen }) => {
      const subs = await Promise.all([
        listen<string>("mail-changed", (e) => {
          // Act on the first sign at once. The server reports a change in bursts, so whatever
          // follows within a moment is gathered into one more look afterwards.
          const id = e.payload;
          if (!timers.has(id)) {
            void checkMail(id);
            timers.set(id, window.setTimeout(() => timers.delete(id), 1200));
          } else {
            window.clearTimeout(timers.get(id));
            timers.set(
              id,
              window.setTimeout(() => {
                timers.delete(id);
                void checkMail(id);
              }, 1200),
            );
          }
        }),
        listen("tray-compose", () => {
          const s = useMail.getState();
          const account = currentAccount(s);
          if (account && !s.draft) s.compose(newMessage(account));
        }),
        listen("tray-sync", () => void checkMail()),
        listen("popout-changed", () => {
          void useMail.getState().sync();
          void useMail.getState().refreshFolders();
        }),
      ]);
      if (gone) subs.forEach((stop) => stop());
      else stops.push(...subs);
    });
    return () => {
      gone = true;
      stops.forEach((stop) => stop());
      timers.forEach((t) => window.clearTimeout(t));
    };
  }, []);

  useEffect(() => {
    const ask = () => setConfirmEmpty(true);
    window.addEventListener("relayinbox:empty-folder", ask);
    return () => window.removeEventListener("relayinbox:empty-folder", ask);
  }, []);

  if (!ready) return <div className="boot" />;

  return (
    <>
      {hasAccount ? (
        <div className={`shell${reading ? " is-reading" : ""}`}>
          <Sidebar />
          <MessageList />
          <Reader />
        </div>
      ) : (
        <Welcome />
      )}

      {draft && <Composer key={draft.key} draft={draft} />}
      {panel === "settings" && <Settings />}
      {panel === "shortcuts" && <Shortcuts />}
      {panel === "whats-new" && <WhatsNew />}
      {panel === "contacts" && <Contacts />}
      {panel === "add-account" && (
        <Modal title="Add account" onClose={() => useMail.getState().setPanel(null)} width={520}>
          <AccountForm
            onCancel={() => useMail.getState().setPanel(null)}
            onSaved={(a) => {
              useMail.getState().setPanel(null);
              void useMail.getState().reloadAccounts(a.id);
            }}
          />
        </Modal>
      )}
      {confirmEmpty && (
        <Modal
          title={`Empty ${folderName ?? "this folder"}?`}
          onClose={() => setConfirmEmpty(false)}
          width={420}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirmEmpty(false)}>Cancel</button>
              <button type="button" className="btn danger" onClick={() => { setConfirmEmpty(false); void useMail.getState().emptyFolder(); }}>Delete everything</button>
            </>
          }
        >
          <p className="muted">Every message in {folderName ?? "this folder"} is deleted permanently. This cannot be undone.</p>
        </Modal>
      )}
      <LinkDialog />
      <UpdateDialog />
      <Toasts />
    </>
  );
}

export default function App() {
  const [pop] = useState(popView);
  if (pop?.view === "message") return <MessageWindow account={pop.account!} folder={pop.folder!} uid={pop.uid!} />;
  if (pop?.view === "compose") return <ComposeWindow id={pop.id!} />;
  return <MainWindow />;
}
