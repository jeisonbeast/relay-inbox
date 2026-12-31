import { useState } from "react";
import { ChevronRight, CircleCheck, Eye, EyeOff } from "lucide-react";
import { api, errorText } from "../api";
import logo from "../assets/logo.svg";
import { useMail } from "../store";
import type { Account, AccountInput } from "../types";

const BLANK: Account = {
  id: "", name: "", displayName: "", username: "", host: "127.0.0.1", imapPort: 1143, smtpPort: 1025,
  security: "starttls", addresses: [], signature: "", signatures: {},
};

interface Props {
  account?: Account;
  onSaved: (a: Account) => void;
  onCancel?: () => void;
}

export function AccountForm({ account, onSaved, onCancel }: Props) {
  const toast = useMail((s) => s.toast);
  const [form, setForm] = useState<Account>(account ?? BLANK);
  const [password, setPassword] = useState("");
  const [reveal, setReveal] = useState(false);
  const [extra, setExtra] = useState((account?.addresses ?? []).slice(1).join("\n"));
  const [advanced, setAdvanced] = useState(false);
  const [busy, setBusy] = useState<"" | "test" | "save">("");
  const [tested, setTested] = useState("");
  const [error, setError] = useState("");
  /** Which signature is being edited: "" for the default, otherwise an address. */
  const [sigFor, setSigFor] = useState("");

  const set = <K extends keyof Account>(key: K, value: Account[K]) => {
    setForm((f) => ({ ...f, [key]: value }));
    setTested("");
    setError("");
  };

  const allAddresses = () => {
    const primary = form.username.trim().toLowerCase();
    const others = extra.split(/[\s,;]+/).map((a) => a.trim().toLowerCase()).filter((a) => a.includes("@") && a !== primary);
    return [primary, ...others].filter((a) => a.includes("@"));
  };

  const input = (): AccountInput => ({ ...form, addresses: allAddresses(), password: password.trim() });

  const addresses = allAddresses();
  const editingOwn = sigFor !== "" && addresses.includes(sigFor);
  const sigValue = editingOwn ? (form.signatures?.[sigFor] ?? "") : form.signature;
  const setSig = (value: string) => {
    if (editingOwn) set("signatures", { ...(form.signatures ?? {}), [sigFor]: value });
    else set("signature", value);
  };

  const ready = form.username.includes("@") && (password.trim().length > 0 || !!account);

  const run = async (mode: "test" | "save") => {
    setBusy(mode);
    setError("");
    try {
      if (mode === "test") {
        const n = await api.testAccount(input());
        setTested(`Connected. Bridge reports ${n} folders and labels.`);
      } else {
        const saved = await api.saveAccount(input());
        toast(account ? "Account updated" : "Account added", "ok");
        onSaved(saved);
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy("");
    }
  };

  return (
    <form
      className="form"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready) void run("save");
      }}
    >
      <label>
        <span>Bridge username</span>
        <input className="field" value={form.username} onChange={(e) => set("username", e.target.value)} placeholder="you@proton.me" spellCheck={false} autoComplete="off" data-autofocus />
      </label>

      <label>
        <span>Bridge password</span>
        <div className="field-with-btn">
          <input
            className="field"
            type={reveal ? "text" : "password"}
            value={password}
            onChange={(e) => { setPassword(e.target.value); setTested(""); setError(""); }}
            placeholder={account ? "Leave empty to keep the saved password" : "Paste from Bridge, not your Proton password"}
            spellCheck={false}
            autoComplete="off"
          />
          <button type="button" aria-label={reveal ? "Hide password" : "Show password"} onClick={() => setReveal((v) => !v)}>{reveal ? <EyeOff size={15} /> : <Eye size={15} />}</button>
        </div>
      </label>

      <div className="form-pair">
        <label>
          <span>Your name</span>
          <input className="field" value={form.displayName} onChange={(e) => set("displayName", e.target.value)} placeholder="Shown to people you email" />
        </label>
        <label>
          <span>Account label</span>
          <input className="field" value={form.name} onChange={(e) => set("name", e.target.value)} placeholder="Personal, Work..." />
        </label>
      </div>

      <label>
        <span>Other addresses on this account <em>optional</em></span>
        <textarea className="field" rows={2} value={extra} onChange={(e) => { setExtra(e.target.value); setTested(""); }} placeholder="One per line. You can send from any of them." spellCheck={false} />
      </label>

      <label>
        <span>
          Signature <em>optional</em>
          {addresses.length > 1 && (
            <select className="sig-pick" value={editingOwn ? sigFor : ""} onChange={(e) => setSigFor(e.target.value)} aria-label="Which signature">
              <option value="">Default for all addresses</option>
              {addresses.map((a) => <option key={a} value={a}>Only for {a}</option>)}
            </select>
          )}
        </span>
        <textarea
          className="field"
          rows={3}
          value={sigValue}
          onChange={(e) => setSig(e.target.value)}
          placeholder={editingOwn ? "Leave empty to use the default signature" : ""}
        />
      </label>

      <button type="button" className={`disclosure${advanced ? " is-open" : ""}`} onClick={() => setAdvanced((v) => !v)}>
        <ChevronRight size={14} />Connection details
      </button>
      {advanced && (
        <div className="form-grid">
          <label>
            <span>Host</span>
            <input className="field" value={form.host} onChange={(e) => set("host", e.target.value)} spellCheck={false} />
          </label>
          <label>
            <span>IMAP port</span>
            <input className="field" type="number" value={form.imapPort} onChange={(e) => set("imapPort", Number(e.target.value) || 0)} />
          </label>
          <label>
            <span>SMTP port</span>
            <input className="field" type="number" value={form.smtpPort} onChange={(e) => set("smtpPort", Number(e.target.value) || 0)} />
          </label>
          <label>
            <span>Security</span>
            <select className="field" value={form.security} onChange={(e) => set("security", e.target.value as Account["security"])}>
              <option value="starttls">STARTTLS</option>
              <option value="ssl">SSL</option>
            </select>
          </label>
          <p className="hint">These are Bridge's defaults. Only change them if Bridge shows different values under Settings &gt; Advanced.</p>
        </div>
      )}

      {error && <p className="form-error">{error}</p>}
      {tested && <p className="form-ok"><CircleCheck size={15} />{tested}</p>}

      <div className="form-actions">
        {onCancel && <button type="button" className="btn ghost" onClick={onCancel}>Cancel</button>}
        <div className="spacer" />
        <button type="button" className="btn" disabled={!ready || !!busy} onClick={() => void run("test")}>{busy === "test" ? "Testing..." : "Test connection"}</button>
        <button type="submit" className="btn primary" disabled={!ready || !!busy}>{busy === "save" ? "Connecting..." : account ? "Save changes" : "Add account"}</button>
      </div>
    </form>
  );
}

/** First-run screen. */
export function Welcome() {
  const reloadAccounts = useMail((s) => s.reloadAccounts);
  return (
    <div className="welcome">
      <div className="welcome-side">
        <div className="brand"><img className="brand-mark" src={logo} alt="" />Relay Inbox</div>
        <h1>Your Proton mailbox, on your desktop.</h1>
        <p>Relay Inbox talks to Proton Mail Bridge running on this computer. Your mail stays encrypted with Proton and never passes through anyone else's server.</p>
        <ol className="steps">
          <li><strong>Open Proton Mail Bridge</strong> and sign in to your Proton account.</li>
          <li><strong>Click your account</strong> in Bridge to see its mailbox details.</li>
          <li><strong>Copy the username and password</strong> shown there into this form. The Bridge password is different from your Proton password.</li>
        </ol>
        <p className="welcome-note">The password is stored in your system keychain, not in a file.</p>
      </div>
      <div className="welcome-form">
        <h2>Connect your mailbox</h2>
        <AccountForm onSaved={(a) => void reloadAccounts(a.id)} />
      </div>
    </div>
  );
}
