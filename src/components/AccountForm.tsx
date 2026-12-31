import { useRef, useState } from "react";
import { ChevronRight, CircleCheck, Eye, EyeOff } from "lucide-react";
import { api, errorText, isTauri } from "../api";
import logo from "../assets/logo.svg";
import { activeProxy, useMail } from "../store";
import { PROVIDERS, provider as providerOf } from "../lib/providers";
import { AccountMark, pictureFromFile } from "./AccountMark";
import type { ProviderId } from "../lib/providers";
import type { Account, AccountInput } from "../types";

const BLANK: Account = {
  id: "", name: "", displayName: "", username: "", host: "127.0.0.1", imapPort: 1143, smtpPort: 1025,
  security: "starttls", addresses: [], signature: "", signatures: {}, provider: "proton", smtpHost: "", smtpSecurity: "", avatar: "",
};

/** Where each provider's own icon is downloaded from when the person asks for it. */
const SITE_OF: Partial<Record<ProviderId, string>> = {
  proton: "mail.proton.me",
  gmail: "mail.google.com",
  icloud: "www.icloud.com",
  yahoo: "mail.yahoo.com",
  fastmail: "app.fastmail.com",
};

interface Props {
  account?: Account;
  onSaved: (a: Account) => void;
  onCancel?: () => void;
  /** Told which provider is picked, so the first-run screen can show the matching steps. */
  onProvider?: (id: ProviderId) => void;
}

export function AccountForm({ account, onSaved, onCancel, onProvider }: Props) {
  const toast = useMail((s) => s.toast);
  const [form, setForm] = useState<Account>(account ? { ...account, provider: account.provider || "proton" } : BLANK);
  /** The address mail is sent from. The sign-in name is the same unless `login` says otherwise. */
  const [email, setEmail] = useState(account ? (account.addresses[0] ?? account.username) : "");
  const [login, setLogin] = useState(account && account.username.toLowerCase() !== (account.addresses[0] ?? "") ? account.username : "");
  const who = providerOf(form.provider);
  const custom = who.id === "other";
  const [password, setPassword] = useState("");
  const [reveal, setReveal] = useState(false);
  const [extra, setExtra] = useState((account?.addresses ?? []).slice(1).join("\n"));
  const [advanced, setAdvanced] = useState(false);
  const [busy, setBusy] = useState<"" | "test" | "save">("");
  const [tested, setTested] = useState("");
  const [error, setError] = useState("");
  /** Which signature is being edited: "" for the default, otherwise an address. */
  const [sigFor, setSigFor] = useState("");
  const picker = useRef<HTMLInputElement>(null);
  const [fetching, setFetching] = useState(false);
  /** The website whose own icon stands for this account. */
  const siteHost = () => SITE_OF[providerOf(form.provider).id] ?? (email.split("@")[1] ?? "").trim().toLowerCase();
  const fromSite = async () => {
    const host = siteHost();
    if (!host) return setError("Enter the email address first.");
    setFetching(true);
    setError("");
    try {
      set("avatar", await api.siteIcon(host, activeProxy() || null));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setFetching(false);
    }
  };

  const set = <K extends keyof Account>(key: K, value: Account[K]) => {
    setForm((f) => ({ ...f, [key]: value }));
    setTested("");
    setError("");
  };

  const pick = (id: ProviderId) => {
    setForm((f) => ({ ...f, provider: id, ...providerOf(id).server }));
    if (id === "proton") setLogin("");
    setAdvanced(id === "other");
    setTested("");
    setError("");
    onProvider?.(id);
  };

  const allAddresses = () => {
    const primary = email.trim().toLowerCase();
    const others = extra.split(/[\s,;]+/).map((a) => a.trim().toLowerCase()).filter((a) => a.includes("@") && a !== primary);
    return [primary, ...others].filter((a) => a.includes("@"));
  };

  const input = (): AccountInput => ({
    ...form,
    username: (who.id !== "proton" && login.trim()) || email.trim(),
    host: form.host.trim(),
    // Most providers name the two servers alike, so an empty outgoing server is guessed.
    smtpHost: (form.smtpHost ?? "").trim() || (custom ? form.host.trim().replace(/^imap\./i, "smtp.") : ""),
    addresses: allAddresses(),
    password: password.trim(),
  });

  const addresses = allAddresses();
  const editingOwn = sigFor !== "" && addresses.includes(sigFor);
  const sigValue = editingOwn ? (form.signatures?.[sigFor] ?? "") : form.signature;
  const setSig = (value: string) => {
    if (editingOwn) set("signatures", { ...(form.signatures ?? {}), [sigFor]: value });
    else set("signature", value);
  };

  const ready = email.includes("@") && (password.trim().length > 0 || !!account) && (!custom || form.host.trim().length > 0);

  const run = async (mode: "test" | "save") => {
    setBusy(mode);
    setError("");
    try {
      if (mode === "test") {
        const n = await api.testAccount(input());
        setTested(who.id === "proton" ? `Connected. Bridge reports ${n} folders and labels.` : `Connected. Found ${n} folders.`);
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
      {!account && (
        <div className="provider-pick" role="radiogroup" aria-label="Mail provider">
          {PROVIDERS.map((p) => (
            <button key={p.id} type="button" role="radio" aria-checked={p.id === who.id} className={p.id === who.id ? "is-on" : ""} onClick={() => pick(p.id)}>{p.name}</button>
          ))}
        </div>
      )}

      <label>
        <span>{who.id === "proton" ? "Bridge username" : "Email address"}</span>
        <input className="field" value={email} onChange={(e) => { setEmail(e.target.value); setTested(""); setError(""); }} placeholder={who.example} spellCheck={false} autoComplete="off" data-autofocus />
      </label>

      <label>
        <span>{who.passwordLabel}</span>
        <div className="field-with-btn">
          <input
            className="field"
            type={reveal ? "text" : "password"}
            value={password}
            onChange={(e) => { setPassword(e.target.value); setTested(""); setError(""); }}
            placeholder={account ? "Leave empty to keep the saved password" : who.passwordHint}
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

      <div className="mark-pick">
        <AccountMark account={{ name: form.name || email || "R", provider: form.provider, avatar: form.avatar }} size={40} />
        <div>
          <span>Shown as</span>
          <div className="mark-options" role="radiogroup" aria-label="How this account is shown">
            <button type="button" role="radio" aria-checked={!form.avatar} className={!form.avatar ? "is-on" : ""} onClick={() => set("avatar", "")}>Initial</button>
            <button type="button" role="radio" aria-checked={form.avatar === "badge"} className={form.avatar === "badge" ? "is-on" : ""} onClick={() => set("avatar", "badge")}>{who.name} badge</button>
            {isTauri && (
              <button type="button" disabled={fetching} onClick={() => void fromSite()} title={`Downloads the icon that ${siteHost()} shows for itself`}>
                {fetching ? "Getting it..." : `Icon from ${custom ? "its website" : `${who.name}'s website`}`}
              </button>
            )}
            <button type="button" role="radio" aria-checked={!!form.avatar?.startsWith("data:")} className={form.avatar?.startsWith("data:") ? "is-on" : ""} onClick={() => picker.current?.click()}>Your own picture...</button>
            <input
              ref={picker}
              type="file"
              accept="image/*"
              hidden
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = "";
                if (file) void pictureFromFile(file).then((data) => set("avatar", data)).catch((err) => setError(errorText(err)));
              }}
            />
          </div>
        </div>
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
            <span>{who.id === "proton" ? "Host" : "Incoming server (IMAP)"}</span>
            <input className="field" value={form.host} onChange={(e) => set("host", e.target.value)} placeholder={custom ? "imap.example.com" : ""} spellCheck={false} />
          </label>
          <label>
            <span>{who.id === "proton" ? "IMAP port" : "Port"}</span>
            <input className="field" type="number" value={form.imapPort} onChange={(e) => set("imapPort", Number(e.target.value) || 0)} />
          </label>
          {who.id === "proton" && (
            <label>
              <span>SMTP port</span>
              <input className="field" type="number" value={form.smtpPort} onChange={(e) => set("smtpPort", Number(e.target.value) || 0)} />
            </label>
          )}
          <label className={who.id === "proton" ? "" : "span-2"}>
            <span>Security</span>
            <select className="field" value={form.security} onChange={(e) => set("security", e.target.value as Account["security"])}>
              <option value="starttls">STARTTLS</option>
              <option value="ssl">SSL/TLS</option>
            </select>
          </label>
          {who.id !== "proton" && (
            <>
              <label>
                <span>Outgoing server (SMTP)</span>
                <input className="field" value={form.smtpHost ?? ""} onChange={(e) => set("smtpHost", e.target.value)} placeholder={custom ? form.host.trim().replace(/^imap\./i, "smtp.") || "smtp.example.com" : ""} spellCheck={false} />
              </label>
              <label>
                <span>Port</span>
                <input className="field" type="number" value={form.smtpPort} onChange={(e) => set("smtpPort", Number(e.target.value) || 0)} />
              </label>
              <label className="span-2">
                <span>Security</span>
                <select className="field" value={form.smtpSecurity || form.security} onChange={(e) => set("smtpSecurity", e.target.value as Account["security"])}>
                  <option value="starttls">STARTTLS</option>
                  <option value="ssl">SSL/TLS</option>
                </select>
              </label>
            </>
          )}
          {who.id !== "proton" && (
            <label className="span-all">
              <span>Sign-in name <em>{who.id === "icloud" ? "if signing in fails, try the part of your address before the @" : "only if it is not your email address"}</em></span>
              <input className="field" value={login} onChange={(e) => { setLogin(e.target.value); setTested(""); setError(""); }} spellCheck={false} autoComplete="off" />
            </label>
          )}
          <p className="hint">
            {who.id === "proton"
              ? "These are Bridge's defaults. Only change them if Bridge shows different values under Settings > Advanced."
              : custom
                ? "The usual ports are 993 for incoming mail, and 465 (SSL/TLS) or 587 (STARTTLS) for outgoing."
                : `These are ${who.name}'s published settings. They rarely need changing.`}
          </p>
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
  const [id, setId] = useState<ProviderId>("proton");
  const who = providerOf(id);
  return (
    <div className="welcome">
      <div className="welcome-side">
        <div className="brand"><img className="brand-mark" src={logo} alt="" />Relay Inbox</div>
        <h1>{id === "proton" ? "Your Proton mailbox, on your desktop." : "Your mail, without the tracking."}</h1>
        <p>
          {id === "proton"
            ? "Relay Inbox talks to Proton Mail Bridge running on this computer. Your mail stays encrypted with Proton and never passes through anyone else's server."
            : "Relay Inbox connects straight from this computer to your provider. Nothing passes through a server of ours, because there isn't one."}
        </p>
        <ol className="steps" key={id}>
          {who.steps.map(([lead, rest]) => <li key={lead}><strong>{lead}</strong> {rest}</li>)}
        </ol>
        <p className="welcome-note">The password is stored in your system keychain, not in a file. You can add more accounts later.</p>
      </div>
      <div className="welcome-form">
        <h2>Connect your mailbox</h2>
        <AccountForm onSaved={(a) => void reloadAccounts(a.id)} onProvider={setId} />
      </div>
    </div>
  );
}
