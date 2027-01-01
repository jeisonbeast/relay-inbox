import { useEffect, useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { api, errorText } from "../api";
import { useMail } from "../store";
import { applyRules, autoReplyActive, wakeSnoozed } from "../lib/automation";
import { whenLabel } from "../lib/when";
import type { AutoReply, Folder, Rule, RuleCondition } from "../types";
import { Toggle } from "./ui";

const BLANK_REPLY: AutoReply = { enabled: false, from: "", until: "", subject: "", body: "", days: 4 };

const FIELDS: { id: RuleCondition["field"]; label: string }[] = [
  { id: "from", label: "From" },
  { id: "to", label: "To" },
  { id: "subject", label: "Subject" },
  { id: "preview", label: "Message text" },
];
const OPS: { id: RuleCondition["op"]; label: string }[] = [
  { id: "contains", label: "contains" },
  { id: "notContains", label: "does not contain" },
  { id: "is", label: "is exactly" },
];

function describe(rule: Rule, folders: Folder[] | undefined): string {
  const when = rule.conditions
    .filter((c) => c.value.trim())
    .map((c) => `${FIELDS.find((f) => f.id === c.field)?.label.toLowerCase()} ${OPS.find((o) => o.id === c.op)?.label} "${c.value.trim()}"`)
    .join(rule.match === "any" ? " or " : " and ");
  const name = (path: string) => folders?.find((f) => f.path === path)?.name ?? path;
  const then = [
    rule.moveTo && (rule.moveTo.startsWith("@") ? `move to ${rule.moveTo.slice(1)}` : `move to ${name(rule.moveTo)}`),
    rule.label && `label ${name(rule.label)}`,
    rule.markRead && "mark read",
    rule.star && "star",
  ].filter(Boolean).join(", ");
  return `If ${when || "..."}: ${then || "do nothing"}`;
}

function RuleEditor({ rule, onSave, onCancel }: { rule: Rule; onSave: (r: Rule) => void; onCancel: () => void }) {
  const accounts = useMail((s) => s.accounts);
  const foldersBy = useMail((s) => s.foldersBy);
  const [draft, setDraft] = useState(rule);
  const folders = foldersBy[draft.account] ?? [];
  const set = (patch: Partial<Rule>) => setDraft((d) => ({ ...d, ...patch }));
  const setCondition = (i: number, patch: Partial<RuleCondition>) => set({ conditions: draft.conditions.map((c, n) => (n === i ? { ...c, ...patch } : c)) });
  const hasCondition = draft.conditions.some((c) => c.value.trim());
  const hasAction = !!draft.moveTo || !!draft.label || draft.markRead || draft.star;
  const moveTargets = folders.filter((f) => f.kind === "folder");
  const labels = folders.filter((f) => f.kind === "label");

  return (
    <div className="rule-editor">
      <div className="form-pair">
        <label>
          <span>Name</span>
          <input className="field" value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder="Receipts, Newsletters..." data-autofocus />
        </label>
        <label>
          <span>Account</span>
          <select className="field" value={draft.account} onChange={(e) => set({ account: e.target.value, moveTo: draft.moveTo.startsWith("@") ? draft.moveTo : "", label: "" })}>
            {accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </label>
      </div>

      <div className="rule-part">
        <span>
          When new mail matches
          <select className="sig-pick" value={draft.match} onChange={(e) => set({ match: e.target.value as Rule["match"] })} aria-label="How conditions combine">
            <option value="all">all of these</option>
            <option value="any">any of these</option>
          </select>
        </span>
        {draft.conditions.map((c, i) => (
          <div className="rule-row" key={i}>
            <select className="field" value={c.field} onChange={(e) => setCondition(i, { field: e.target.value as RuleCondition["field"] })} aria-label="Part of the message">
              {FIELDS.map((f) => <option key={f.id} value={f.id}>{f.label}</option>)}
            </select>
            <select className="field" value={c.op} onChange={(e) => setCondition(i, { op: e.target.value as RuleCondition["op"] })} aria-label="Comparison">
              {OPS.map((o) => <option key={o.id} value={o.id}>{o.label}</option>)}
            </select>
            <input className="field" value={c.value} onChange={(e) => setCondition(i, { value: e.target.value })} placeholder={c.field === "from" ? "name or address" : "text"} spellCheck={false} />
            <button type="button" className="icon-btn" aria-label="Remove condition" disabled={draft.conditions.length === 1} onClick={() => set({ conditions: draft.conditions.filter((_, n) => n !== i) })}><Trash2 size={14} /></button>
          </div>
        ))}
        <button type="button" className="inline-btn" onClick={() => set({ conditions: [...draft.conditions, { field: "subject", op: "contains", value: "" }] })}>Add a condition</button>
      </div>

      <div className="rule-part">
        <span>Then</span>
        <div className="form-pair">
          <label>
            <span>Move to</span>
            <select className="field" value={draft.moveTo} onChange={(e) => set({ moveTo: e.target.value })}>
              <option value="">Leave in the inbox</option>
              <option value="@archive">Archive</option>
              <option value="@trash">Trash</option>
              <option value="@spam">Spam</option>
              {moveTargets.map((f) => <option key={f.path} value={f.path}>{f.name}</option>)}
            </select>
          </label>
          <label>
            <span>Add label</span>
            <select className="field" value={draft.label} onChange={(e) => set({ label: e.target.value })} disabled={!labels.length}>
              <option value="">{labels.length ? "None" : "This account has no labels"}</option>
              {labels.map((f) => <option key={f.path} value={f.path}>{f.name}</option>)}
            </select>
          </label>
        </div>
        <label className="check"><input type="checkbox" checked={draft.markRead} onChange={(e) => set({ markRead: e.target.checked })} />Mark as read</label>
        <label className="check"><input type="checkbox" checked={draft.star} onChange={(e) => set({ star: e.target.checked })} />Star it</label>
      </div>

      <div className="form-actions">
        <button type="button" className="btn ghost" onClick={onCancel}>Cancel</button>
        <div className="spacer" />
        <button type="button" className="btn primary" disabled={!hasCondition || !hasAction} onClick={() => onSave({ ...draft, name: draft.name.trim() || "Untitled rule" })}>Save rule</button>
      </div>
    </div>
  );
}

function Rules() {
  const rules = useMail((s) => s.settings.rules);
  const accounts = useMail((s) => s.accounts);
  const accountId = useMail((s) => s.accountId);
  const foldersBy = useMail((s) => s.foldersBy);
  const update = useMail((s) => s.updateSettings);
  const toast = useMail((s) => s.toast);
  const [editing, setEditing] = useState<Rule | null>(null);
  const [running, setRunning] = useState(false);

  const fresh = (): Rule => ({
    id: `${Date.now().toString(36)}${Math.floor(Math.random() * 1296).toString(36)}`, name: "", enabled: true,
    account: accountId ?? accounts[0]?.id ?? "", match: "all", conditions: [{ field: "from", op: "contains", value: "" }],
    moveTo: "", label: "", markRead: false, star: false,
  });
  const save = (rule: Rule) => {
    update({ rules: rules.some((r) => r.id === rule.id) ? rules.map((r) => (r.id === rule.id ? rule : r)) : [...rules, rule] });
    setEditing(null);
  };

  /** Apply the rules to what is in the inbox now, not only to mail that arrives later. */
  const runNow = async () => {
    setRunning(true);
    try {
      let filed = 0;
      for (const account of accounts) {
        // The whole inbox, not only the newest page of it.
        const res = await api.sync(account.id, "INBOX", 50_000);
        filed += (await applyRules(account, res.messages)).length;
      }
      toast(filed ? `Rules filed ${filed} ${filed === 1 ? "message" : "messages"}` : "Nothing in the inbox needed filing", "ok");
      void useMail.getState().sync();
      void useMail.getState().refreshFolders();
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      setRunning(false);
    }
  };

  if (editing) return <RuleEditor rule={editing} onSave={save} onCancel={() => setEditing(null)} />;
  return (
    <>
      {rules.length ? (
        <ul className="plain-list rule-list">
          {rules.map((r) => (
            <li key={r.id}>
              <Toggle label={`Rule ${r.name}`} checked={r.enabled} onChange={(enabled) => update({ rules: rules.map((x) => (x.id === r.id ? { ...x, enabled } : x)) })} />
              <div className="rule-text">
                <strong>{r.name}</strong>
                <small>{accounts.length > 1 ? `${accounts.find((a) => a.id === r.account)?.name ?? "Removed account"}: ` : ""}{describe(r, foldersBy[r.account])}</small>
              </div>
              <button type="button" className="icon-btn" aria-label={`Edit ${r.name}`} onClick={() => setEditing(r)}><Pencil size={14} /></button>
              <button type="button" className="icon-btn" aria-label={`Delete ${r.name}`} onClick={() => update({ rules: rules.filter((x) => x.id !== r.id) })}><Trash2 size={14} /></button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">No rules yet. A rule can file, label, star or mark mail as it arrives.</p>
      )}
      <div className="row-actions">
        <button type="button" className="btn" onClick={() => setEditing(fresh())} disabled={!accounts.length}><Plus size={14} />New rule</button>
        {rules.length > 0 && <button type="button" className="btn ghost" disabled={running} onClick={() => void runNow()}>{running ? "Working..." : "Run on the inbox now"}</button>}
      </div>
    </>
  );
}

function Away() {
  const accounts = useMail((s) => s.accounts);
  const current = useMail((s) => s.accountId);
  const all = useMail((s) => s.settings.autoReply);
  const update = useMail((s) => s.updateSettings);
  const [id, setId] = useState(current ?? accounts[0]?.id ?? "");
  const cfg = all[id] ?? BLANK_REPLY;
  const set = (patch: Partial<AutoReply>) => update({ autoReply: { ...all, [id]: { ...cfg, ...patch } } });
  const live = autoReplyActive(cfg);

  return (
    <div className="away">
      {accounts.length > 1 && (
        <label>
          <span>Account</span>
          <select className="field" value={id} onChange={(e) => setId(e.target.value)}>
            {accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </label>
      )}
      <div className="setting">
        <div>
          <strong>Send an automatic reply</strong>
          <p>{cfg.enabled ? (live ? "On now. People who write to you get this message once." : cfg.body.trim() ? "Switched on, but outside the dates below." : "Write a message below to start.") : "Off."}</p>
        </div>
        <div className="setting-control"><Toggle label="Automatic reply" checked={cfg.enabled} onChange={(enabled) => set({ enabled })} /></div>
      </div>
      <div className="form-pair">
        <label>
          <span>First day <em>optional</em></span>
          <input className="field" type="date" value={cfg.from} onChange={(e) => set({ from: e.target.value })} />
        </label>
        <label>
          <span>Last day <em>optional</em></span>
          <input className="field" type="date" value={cfg.until} min={cfg.from || undefined} onChange={(e) => set({ until: e.target.value })} />
        </label>
      </div>
      <label>
        <span>Subject <em>optional</em></span>
        <input className="field" value={cfg.subject} onChange={(e) => set({ subject: e.target.value })} placeholder="Automatic reply: followed by their subject" />
      </label>
      <label>
        <span>Message</span>
        <textarea className="field" rows={4} value={cfg.body} onChange={(e) => set({ body: e.target.value })} placeholder="I am away until Monday and will answer when I am back." />
      </label>
      <label className="away-days">
        <span>Answer the same person again after</span>
        <input className="field" type="number" min={1} max={30} value={cfg.days} onChange={(e) => set({ days: Math.min(30, Math.max(1, Number(e.target.value) || 1)) })} />
        <span>days</span>
      </label>
      <p className="fineprint">
        Replies are sent by Relay Inbox, so it has to be running (in the tray is fine). Newsletters, mailing lists, no-reply addresses and other automatic mail are never answered.
        Proton's own auto-reply, set at mail.proton.me, works even when this computer is off.
      </p>
    </div>
  );
}

function Waiting() {
  const scheduled = useMail((s) => s.scheduled);
  const snoozed = useMail((s) => s.settings.snoozed);
  const accounts = useMail((s) => s.accounts);
  const update = useMail((s) => s.updateSettings);
  const refresh = useMail((s) => s.refreshScheduled);
  const toast = useMail((s) => s.toast);
  const name = (id: string) => (accounts.length > 1 ? `${accounts.find((a) => a.id === id)?.name ?? "Removed account"} · ` : "");

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const cancel = async (id: number) => {
    try {
      await api.cancelScheduled(id);
      toast("Not sending. The message is in Drafts.", "ok");
      void useMail.getState().refreshFolders();
    } catch (e) {
      toast(errorText(e), "error");
    }
    void refresh();
  };

  const wakeNow = async (account: string, messageId: string) => {
    update({ snoozed: snoozed.map((x) => (x.account === account && x.messageId === messageId ? { ...x, until: 0 } : x)) });
    await wakeSnoozed();
  };

  return (
    <>
      <h3>Scheduled to send</h3>
      {scheduled.length ? (
        <ul className="plain-list rule-list">
          {scheduled.map((m) => (
            <li key={m.id}>
              <div className="rule-text">
                <strong>{m.subject || "(no subject)"}</strong>
                <small>{name(m.account)}to {m.to.join(", ")} · {whenLabel(m.at)}</small>
              </div>
              <button type="button" className="btn sm" onClick={() => void cancel(m.id)}>Cancel</button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">Nothing scheduled. Use the clock next to Send to pick a time.</p>
      )}

      <h3>Snoozed</h3>
      {snoozed.length ? (
        <ul className="plain-list rule-list">
          {[...snoozed].sort((a, b) => a.until - b.until).map((x) => (
            <li key={`${x.account}|${x.messageId}`}>
              <div className="rule-text">
                <strong>{x.subject || "(no subject)"}</strong>
                <small>{name(x.account)}back {whenLabel(x.until)}</small>
              </div>
              <button type="button" className="btn sm" onClick={() => void wakeNow(x.account, x.messageId)}>Bring back now</button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">Nothing snoozed. Use the alarm clock above an open message.</p>
      )}
    </>
  );
}

export function Automation() {
  return (
    <>
      <h3>Rules</h3>
      <Rules />
      <h3>Auto-reply</h3>
      <Away />
      <Waiting />
    </>
  );
}
