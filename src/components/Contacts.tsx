import { useEffect, useState } from "react";
import { open as pickFile, save } from "@tauri-apps/plugin-dialog";
import { Download, PenLine, Plus, Search, Trash2, Upload } from "lucide-react";
import { api, errorText, isTauri } from "../api";
import { currentAccount, useMail } from "../store";
import type { BookContact } from "../types";
import { newMessage } from "../lib/compose";
import { formatAddress, plural } from "../lib/format";
import { Avatar, IconButton, Modal } from "./ui";

const BLANK: BookContact = { id: 0, name: "", email: "", note: "" };

export function Contacts() {
  const setPanel = useMail((s) => s.setPanel);
  const account = useMail(currentAccount);
  const compose = useMail((s) => s.compose);
  const toast = useMail((s) => s.toast);
  const [query, setQuery] = useState("");
  const [list, setList] = useState<BookContact[]>([]);
  const [editing, setEditing] = useState<BookContact | null>(null);
  const [error, setError] = useState("");

  const load = (q = query) => api.book(q).then(setList).catch((e) => toast(errorText(e), "error"));

  useEffect(() => {
    const t = window.setTimeout(() => void load(query), 120);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query]);

  const saveContact = async () => {
    if (!editing) return;
    try {
      await api.saveContact(editing);
      setEditing(null);
      setError("");
      await load();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const remove = async (c: BookContact) => {
    await api.deleteContact(c.id).catch((e) => toast(errorText(e), "error"));
    await load();
  };

  const importFile = async () => {
    if (!isTauri) return;
    try {
      const path = await pickFile({ title: "Import contacts", filters: [{ name: "vCard", extensions: ["vcf", "vcard"] }] });
      if (typeof path !== "string") return;
      const n = await api.importContacts(path);
      toast(`${plural(n, "contact")} imported`, "ok");
      await load();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  const exportFile = async () => {
    if (!isTauri) return;
    try {
      const path = await save({ title: "Export contacts", defaultPath: "contacts.vcf", filters: [{ name: "vCard", extensions: ["vcf"] }] });
      if (!path) return;
      const n = await api.exportContacts(path);
      toast(`${plural(n, "contact")} exported`, "ok");
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  return (
    <Modal title="Contacts" onClose={() => setPanel(null)} width={620} className="contacts">
      <div className="contacts-bar">
        <label className="search">
          <Search size={15} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search contacts" spellCheck={false} data-autofocus />
        </label>
        <button type="button" className="btn primary" onClick={() => { setEditing(BLANK); setError(""); }}><Plus size={14} />New</button>
        <IconButton label="Import a .vcf file" onClick={() => void importFile()}><Upload size={16} /></IconButton>
        <IconButton label="Export as .vcf" onClick={() => void exportFile()}><Download size={16} /></IconButton>
      </div>

      {editing && (
        <form className="contact-form" onSubmit={(e) => { e.preventDefault(); void saveContact(); }}>
          <input className="field" placeholder="Name" value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} autoFocus />
          <input className="field" placeholder="Email address" value={editing.email} onChange={(e) => setEditing({ ...editing, email: e.target.value })} spellCheck={false} />
          <input className="field" placeholder="Note (optional)" value={editing.note} onChange={(e) => setEditing({ ...editing, note: e.target.value })} />
          {error && <p className="form-error">{error}</p>}
          <div className="form-actions">
            <div className="spacer" />
            <button type="button" className="btn ghost" onClick={() => setEditing(null)}>Cancel</button>
            <button type="submit" className="btn primary" disabled={!editing.email.includes("@")}>{editing.id ? "Save" : "Add contact"}</button>
          </div>
        </form>
      )}

      <ul className="contact-list">
        {list.map((c) => (
          <li key={c.id}>
            <Avatar contact={c} size={34} />
            <div>
              <strong>{c.name || c.email}</strong>
              <small>{c.name ? c.email : ""}{c.note && `${c.name ? " · " : ""}${c.note}`}</small>
            </div>
            <IconButton label={`Write to ${c.name || c.email}`} onClick={() => { if (account) { compose(newMessage(account, [formatAddress(c)])); setPanel(null); } }}><PenLine size={15} /></IconButton>
            <button type="button" className="btn sm ghost" onClick={() => { setEditing(c); setError(""); }}>Edit</button>
            <IconButton label={`Delete ${c.name || c.email}`} onClick={() => void remove(c)}><Trash2 size={15} /></IconButton>
          </li>
        ))}
        {!list.length && (
          <li className="contacts-empty">
            {query ? "Nobody matches that." : "No contacts yet. Add people here, import a .vcf file exported from Proton, or use \"Add sender to contacts\" on a message."}
          </li>
        )}
      </ul>
    </Modal>
  );
}
