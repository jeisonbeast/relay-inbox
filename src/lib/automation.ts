// What happens to mail without anyone clicking: rules, the away message, snoozed mail coming
// back and scheduled mail going out. All of it runs in the app, so it works while the app is
// open (the tray counts) and catches up the next time it starts.

import { api } from "../api";
import { useMail } from "../store";
import type { Account, AutoReply, Folder, MessageSummary, Rule, RuleCondition } from "../types";
import { folderByKind } from "./threads";

const FIELD: Record<RuleCondition["field"], (m: MessageSummary) => string> = {
  from: (m) => `${m.from.name} ${m.from.email}`,
  to: (m) => m.to.map((c) => `${c.name} ${c.email}`).join(" "),
  subject: (m) => m.subject,
  preview: (m) => m.preview,
};

function holds(c: RuleCondition, m: MessageSummary): boolean {
  const have = FIELD[c.field](m).toLowerCase();
  const want = c.value.trim().toLowerCase();
  if (!want) return false;
  if (c.op === "is") return c.field === "from" ? m.from.email.toLowerCase() === want : have.trim() === want;
  return have.includes(want) === (c.op === "contains");
}

export function ruleMatches(rule: Rule, m: MessageSummary): boolean {
  const usable = rule.conditions.filter((c) => c.value.trim());
  if (!rule.enabled || !usable.length || rule.account !== m.account) return false;
  return rule.match === "any" ? usable.some((c) => holds(c, m)) : usable.every((c) => holds(c, m));
}

export function ruleDestination(rule: Rule, folders: Folder[] | undefined): string | undefined {
  if (!rule.moveTo) return undefined;
  if (rule.moveTo.startsWith("@")) return folderByKind(folders, rule.moveTo.slice(1) as Folder["kind"])?.path;
  return folders?.find((f) => f.path === rule.moveTo)?.path;
}

/**
 * Run the rules over mail that just arrived. Rules are tried top to bottom and every match
 * applies, until one moves the message. Returns the messages that left the inbox.
 */
export async function applyRules(account: Account, fresh: MessageSummary[]): Promise<MessageSummary[]> {
  const s = useMail.getState();
  const rules = s.settings.rules.filter((r) => r.enabled && r.account === account.id);
  if (!rules.length || !fresh.length) return [];
  const folders = s.foldersBy[account.id];
  const moved: MessageSummary[] = [];
  let left = fresh;

  for (const rule of rules) {
    const hits = left.filter((m) => ruleMatches(rule, m));
    if (!hits.length) continue;
    const byFolder = new Map<string, number[]>();
    for (const m of hits) byFolder.set(m.folder, [...(byFolder.get(m.folder) ?? []), m.uid]);
    const dest = ruleDestination(rule, folders);
    const label = folders?.find((f) => f.kind === "label" && f.path === rule.label)?.path;
    for (const [folder, uids] of byFolder) {
      try {
        if (rule.markRead) await api.setFlag(account.id, folder, uids, "seen", true);
        if (rule.star) await api.setFlag(account.id, folder, uids, "flagged", true);
        if (label) await api.copy(account.id, folder, uids, label);
        if (dest && dest !== folder) await api.move(account.id, folder, uids, dest);
      } catch {
        // A rule that fails once is tried again on the next new message; mail is never lost to it.
      }
    }
    if (dest) {
      moved.push(...hits);
      left = left.filter((m) => !hits.includes(m));
    }
  }
  return moved;
}

const today = () => {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

export function autoReplyActive(cfg: AutoReply | undefined, day = today()): boolean {
  if (!cfg?.enabled || !cfg.body.trim()) return false;
  return (!cfg.from || day >= cfg.from) && (!cfg.until || day <= cfg.until);
}

export async function sendAutoReplies(account: Account, fresh: MessageSummary[]) {
  const cfg = useMail.getState().settings.autoReply[account.id];
  if (!cfg || !autoReplyActive(cfg) || !fresh.length) return;
  const byFolder = new Map<string, number[]>();
  for (const m of fresh) byFolder.set(m.folder, [...(byFolder.get(m.folder) ?? []), m.uid]);
  for (const [folder, uids] of byFolder) {
    await api.autoReply(account.id, folder, uids, cfg.subject, cfg.body, cfg.days || 4).catch(() => {});
  }
}

/** Bring back snoozed mail whose time has come. Returns the subjects that returned. */
export async function wakeSnoozed(): Promise<string[]> {
  const s = useMail.getState();
  const now = Date.now() / 1000;
  const due = s.settings.snoozed.filter((x) => x.until <= now);
  if (!due.length) return [];
  const groups = new Map<string, typeof due>();
  for (const x of due) groups.set(`${x.account}|${x.folder}`, [...(groups.get(`${x.account}|${x.folder}`) ?? []), x]);
  const done: typeof due = [];
  for (const group of groups.values()) {
    // An account that was removed takes its snoozes with it.
    if (!s.accounts.some((a) => a.id === group[0].account)) {
      done.push(...group);
      continue;
    }
    try {
      await api.wakeSnoozed(group[0].account, group[0].folder, group.map((x) => x.messageId));
      done.push(...group);
    } catch {
      // Offline: they stay on the list and come back on the next round.
    }
  }
  if (!done.length) return [];
  const latest = useMail.getState();
  latest.updateSettings({ snoozed: latest.settings.snoozed.filter((x) => !done.some((d) => d.account === x.account && d.messageId === x.messageId)) });
  void latest.sync();
  void latest.refreshFolders();
  return done.filter((x) => s.accounts.some((a) => a.id === x.account)).map((x) => x.subject || "(no subject)");
}

/** Send scheduled mail that is due. Returns how many went out. */
export async function sendScheduled(): Promise<number> {
  const list = await api.scheduled().catch(() => []);
  const now = Date.now() / 1000;
  const accounts = [...new Set(list.filter((m) => m.at <= now).map((m) => m.account))];
  let sent = 0;
  for (const account of accounts) {
    try {
      sent += (await api.outboxFlush(account)).done;
    } catch {
      // Offline: it goes out when the server is back.
    }
  }
  await useMail.getState().refreshScheduled();
  return sent;
}
