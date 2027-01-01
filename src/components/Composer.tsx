import { useEffect, useMemo, useRef, useState } from "react";
import { open as pickFiles } from "@tauri-apps/plugin-dialog";
import {
  Bold, Eraser, ExternalLink, FileStack, Image as ImageIcon, Italic, Link as LinkIcon, List, ListOrdered, Maximize2, Minimize2,
  Clock, Paperclip, Quote, Send, Strikethrough, Trash2, Underline, X,
} from "lucide-react";
import { WhenDialog } from "./WhenDialog";
import { api, errorText, isTauri } from "../api";
import { useMail } from "../store";
import type { Contact, Draft } from "../types";
import { signatureHtml, toOutgoing } from "../lib/compose";
import { emailOf, fileSize, fileToBase64, formatAddress, isEmail } from "../lib/format";
import { folderByKind } from "../lib/threads";
import { canPopOut, closeThisWindow, notifyMain, popOutComposer } from "../lib/windows";
import { IconButton, Menu } from "./ui";

// Proton refuses messages above 25 MB in total.
const SIZE_LIMIT = 25 * 1024 * 1024;
const AUTOSAVE_MS = 15_000;

interface RecipientsProps {
  label: string;
  accountId: string;
  value: string[];
  onChange: (v: string[]) => void;
  autoFocus?: boolean;
  trailing?: React.ReactNode;
}

function Recipients({ label, accountId, value, onChange, autoFocus, trailing }: RecipientsProps) {
  const [text, setText] = useState("");
  const [hits, setHits] = useState<Contact[]>([]);
  const [cursor, setCursor] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const q = text.trim();
    if (q.length < 2) return setHits([]);
    let live = true;
    void api.contacts(accountId, q).then((found) => {
      if (!live) return;
      const have = new Set(value.map(emailOf));
      setHits(found.filter((c) => !have.has(c.email.toLowerCase())));
      setCursor(0);
    });
    return () => {
      live = false;
    };
  }, [text, accountId, value]);

  // Opening the window with the keyboard can leave the focus where it was (the list or the
  // open message) a beat longer than the field takes to appear; ask again once it has settled,
  // so typing straight away lands in the field.
  useEffect(() => {
    if (!autoFocus) return;
    input.current?.focus();
    const timer = window.setTimeout(() => {
      const active = document.activeElement;
      if (!active || active === document.body || !active.closest(".composer")) input.current?.focus();
    }, 60);
    return () => window.clearTimeout(timer);
    // Only when the field first appears.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const add = (raw: string) => {
    const parts = raw.split(/[,;\n]+/).map((p) => p.trim()).filter(Boolean);
    if (!parts.length) return;
    const have = new Set(value.map(emailOf));
    onChange([...value, ...parts.filter((p) => !have.has(emailOf(p)))]);
    setText("");
    setHits([]);
  };

  const onKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (hits.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      setCursor((c) => (c + (e.key === "ArrowDown" ? 1 : hits.length - 1)) % hits.length);
    } else if (e.key === "Enter" || e.key === "Tab" || e.key === "," || e.key === ";") {
      // Tab finishes the address and moves on to the next field, as in any form. The other
      // keys finish it and stay, ready for another address.
      const stay = e.key !== "Tab";
      if (hits.length && e.key !== "," && e.key !== ";") {
        if (stay) e.preventDefault();
        add(formatAddress(hits[cursor]));
      } else if (text.trim()) {
        if (stay) e.preventDefault();
        add(text);
      }
    } else if (e.key === "Backspace" && !text && value.length) {
      onChange(value.slice(0, -1));
    } else if (e.key === "Escape" && hits.length) {
      e.stopPropagation();
      setHits([]);
    }
  };

  return (
    <div className="compose-line" onClick={() => input.current?.focus()}>
      <span className="compose-label">{label}</span>
      <div className="tokens">
        {value.map((token, i) => (
          <span key={`${token}-${i}`} className={`token${isEmail(token) ? "" : " is-bad"}`} title={isEmail(token) ? emailOf(token) : "Not a valid address"}>
            {token.replace(/\s*<[^>]+>$/, "") || token}
            <button type="button" aria-label={`Remove ${token}`} onClick={() => onChange(value.filter((_, j) => j !== i))}><X size={11} /></button>
          </span>
        ))}
        <input
          ref={input}
          value={text}
          autoFocus={autoFocus}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKey}
          onBlur={() => window.setTimeout(() => text.trim() && add(text), 120)}
          onPaste={(e) => {
            const pasted = e.clipboardData.getData("text");
            if (/[,;\n]/.test(pasted)) {
              e.preventDefault();
              add(pasted);
            }
          }}
          spellCheck={false}
          aria-label={label}
        />
        {hits.length > 0 && (
          <ul className="suggest">
            {hits.map((c, i) => (
              <li key={c.email} className={i === cursor ? "is-on" : ""} onMouseDown={(e) => { e.preventDefault(); add(formatAddress(c)); }}>
                <strong>{c.name || c.email}</strong>
                {c.name && <span>{c.email}</span>}
              </li>
            ))}
          </ul>
        )}
      </div>
      {trailing}
    </div>
  );
}

type Prompt = { kind: "link" | "template"; value: string } | null;

interface Props {
  draft: Draft;
  /** The composer fills a window of its own instead of floating over the mailbox. */
  windowed?: boolean;
}

export function Composer({ draft, windowed = false }: Props) {
  const accounts = useMail((s) => s.accounts);
  const foldersBy = useMail((s) => s.foldersBy);
  const templates = useMail((s) => s.settings.templates);
  const updateSettings = useMail((s) => s.updateSettings);
  const deliver = useMail((s) => s.deliver);
  const deliverLater = useMail((s) => s.deliverLater);
  const [later, setLater] = useState(false);
  const closeInline = useMail((s) => s.closeComposer);
  const toast = useMail((s) => s.toast);
  const refreshFolders = useMail((s) => s.refreshFolders);
  const account = accounts.find((a) => a.id === draft.accountId)!;
  const drafts = folderByKind(foldersBy[draft.accountId], "drafts");

  const [from, setFrom] = useState(draft.from);
  const [to, setTo] = useState(draft.to);
  const [cc, setCc] = useState(draft.cc);
  const [bcc, setBcc] = useState(draft.bcc);
  const [showCc, setShowCc] = useState(draft.cc.length > 0 || draft.bcc.length > 0);
  const [subject, setSubject] = useState(draft.subject);
  const [files, setFiles] = useState(draft.attachments);
  const [large, setLarge] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmBlank, setConfirmBlank] = useState(false);
  const [prompt, setPrompt] = useState<Prompt>(null);
  const [dropping, setDropping] = useState(false);
  const [savedAt, setSavedAt] = useState<Date | null>(null);
  const editor = useRef<HTMLDivElement>(null);
  const imageInput = useRef<HTMLInputElement>(null);
  const savedRange = useRef<Range | null>(null);
  /** Something changed since the draft was last stored. */
  const dirty = useRef(false);
  const saving = useRef(false);
  const draftUid = useRef(draft.draftUid);
  const closed = useRef(false);

  const touch = () => {
    dirty.current = true;
  };

  // The editor is uncontrolled: set its content once and let the browser own it from there.
  useEffect(() => {
    if (!editor.current) return;
    editor.current.innerHTML = draft.html;
    // Replies start typing above the quote; new messages start in the recipient field.
    if (draft.to.length) {
      editor.current.focus();
      window.getSelection()?.collapse(editor.current, 0);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const totalSize = useMemo(() => files.reduce((n, f) => n + f.size, 0), [files]);
  const tooBig = totalSize > SIZE_LIMIT;

  // Always read the latest field values, also from timers that were set up earlier.
  const fields = useRef({ from, to, cc, bcc, subject, files });
  fields.current = { from, to, cc, bcc, subject, files };
  const snapshot = (): Draft => {
    const f = fields.current;
    return { ...draft, from: f.from, to: f.to, cc: f.cc, bcc: f.bcc, subject: f.subject, attachments: f.files, html: editor.current?.innerHTML ?? "", draftUid: draftUid.current };
  };
  const plainText = () => editor.current?.innerText ?? "";

  /** Wait for an autosave that is in flight, so two saves never race each other. */
  const settle = async () => {
    while (saving.current) await new Promise((r) => window.setTimeout(r, 40));
  };

  const storeDraft = async (): Promise<boolean> => {
    if (!drafts || saving.current) return false;
    saving.current = true;
    dirty.current = false;
    try {
      const snap = snapshot();
      const uid = await api.saveDraft(draft.accountId, toOutgoing(snap, plainText()), drafts.path, draftUid.current);
      draftUid.current = uid ?? undefined;
      if (!closed.current) setSavedAt(new Date());
      return true;
    } catch (e) {
      dirty.current = true;
      throw e;
    } finally {
      saving.current = false;
    }
  };

  // Autosave quietly while writing. A failed autosave is retried on the next tick.
  useEffect(() => {
    const timer = window.setInterval(() => {
      const f = fields.current;
      const worthSaving = f.subject.trim() || f.to.length || plainText().trim();
      if (!closed.current && dirty.current && worthSaving) void storeDraft().catch(() => {});
    }, AUTOSAVE_MS);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const exec = (command: string, value?: string) => {
    editor.current?.focus();
    document.execCommand(command, false, value);
    touch();
  };

  const leave = () => {
    closed.current = true;
    if (windowed) void notifyMain("popout-changed").then(closeThisWindow);
    else closeInline();
  };

  const attachPicked = async () => {
    if (!isTauri) return toast("Drop files onto the message to attach them.", "info");
    try {
      const picked = await pickFiles({ multiple: true, title: "Attach files" });
      if (!picked) return;
      const info = await api.fileInfo(Array.isArray(picked) ? picked : [picked]);
      setFiles((cur) => [...cur, ...info.filter((f) => !cur.some((c) => c.path === f.path)).map((f) => ({ path: f.path, name: f.name, size: f.size }))]);
      touch();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  /** Files that were dropped or pasted come as data, not as paths on disk. */
  const attachFiles = async (list: File[]) => {
    const room = SIZE_LIMIT - fields.current.files.reduce((n, f) => n + f.size, 0);
    let used = 0;
    const added: Draft["attachments"] = [];
    for (const file of list) {
      if (used + file.size > room) {
        toast(`${file.name} would take the message over 25 MB.`, "error");
        continue;
      }
      used += file.size;
      added.push({ name: file.name || "file", size: file.size, data: { name: file.name || "file", mime: file.type, base64: await fileToBase64(file) } });
    }
    if (added.length) {
      setFiles((cur) => [...cur, ...added]);
      touch();
    }
  };

  const insertImages = async (list: File[]) => {
    for (const file of list) {
      if (file.size > 8 * 1024 * 1024) {
        toast(`${file.name || "That picture"} is too large to place in the text. Attach it instead.`, "error");
        continue;
      }
      const src = `data:${file.type};base64,${await fileToBase64(file)}`;
      editor.current?.focus();
      document.execCommand("insertHTML", false, `<img src="${src}" alt="" style="max-width:100%">`);
      touch();
    }
  };

  const onPaste = (e: React.ClipboardEvent) => {
    const pasted = Array.from(e.clipboardData.files);
    if (!pasted.length) return;
    e.preventDefault();
    void insertImages(pasted.filter((f) => f.type.startsWith("image/")));
    void attachFiles(pasted.filter((f) => !f.type.startsWith("image/")));
  };

  const send = async (at?: number) => {
    const all = [...to, ...cc, ...bcc];
    if (!all.length) return toast("Add at least one recipient.", "error");
    const bad = all.find((t) => !isEmail(t));
    if (bad) return toast(`"${bad}" is not a valid email address.`, "error");
    if (tooBig) return toast("Attachments are over the 25 MB limit.", "error");
    if (!subject.trim() && !confirmBlank) return setConfirmBlank(true);
    // Stop autosaving and let a save that is under way finish, so the draft it wrote gets cleaned up too.
    closed.current = true;
    await settle();
    const snap = snapshot();
    const outgoing = toOutgoing(snap, plainText());
    if (!windowed) return at ? void deliverLater(snap, outgoing, at) : deliver(snap, outgoing);

    // A window of its own has nowhere to show an Undo toast, so it sends straight away.
    setBusy(true);
    try {
      const fromDrafts = snap.draftUid !== undefined && drafts ? { folder: drafts.path, uid: snap.draftUid } : undefined;
      if (at) await api.sendLater(snap.accountId, outgoing, at, snap.repliedTo, fromDrafts);
      else await api.send(snap.accountId, outgoing, snap.repliedTo, fromDrafts);
      await notifyMain("popout-changed");
      await closeThisWindow();
    } catch (e) {
      closed.current = false;
      setBusy(false);
      toast(errorText(e), "error");
    }
  };

  const saveAndClose = async () => {
    await settle();
    if (!dirty.current || !drafts) return leave();
    setBusy(true);
    try {
      await storeDraft();
      if (!windowed) toast("Draft saved", "ok");
      void refreshFolders(draft.accountId);
      leave();
    } catch (e) {
      toast(`Draft not saved: ${errorText(e)}`, "error");
      setBusy(false);
    }
  };

  const discard = async () => {
    closed.current = true;
    await settle();
    dirty.current = false;
    if (draftUid.current !== undefined && drafts) {
      await api.remove(draft.accountId, drafts.path, [draftUid.current]).catch(() => {});
      void refreshFolders(draft.accountId);
    }
    leave();
  };

  const popOut = async () => {
    await settle();
    try {
      await popOutComposer(snapshot());
      closed.current = true;
      closeInline();
    } catch {
      toast("This message has attachments too large to move to another window.", "error");
    }
  };

  const changeFrom = (address: string) => {
    setFrom(address);
    // Swap in the signature that belongs to the new address.
    const block = editor.current?.querySelector(".signature");
    if (block) block.innerHTML = signatureHtml(account, address);
    touch();
  };

  const startLink = () => {
    const sel = window.getSelection();
    savedRange.current = sel && sel.rangeCount ? sel.getRangeAt(0).cloneRange() : null;
    setPrompt({ kind: "link", value: "https://" });
  };

  const applyPrompt = () => {
    if (!prompt) return;
    const value = prompt.value.trim();
    setPrompt(null);
    if (prompt.kind === "template") {
      if (!value) return;
      const template = { id: `${Date.now()}`, name: value.slice(0, 60), subject: subject.trim(), html: editor.current?.innerHTML ?? "" };
      updateSettings({ templates: [...templates.filter((t) => t.name !== template.name), template] });
      return toast(`Template "${template.name}" saved`, "ok");
    }
    if (!/^https?:\/\/\S+\.\S+/.test(value) && !value.startsWith("mailto:")) return;
    editor.current?.focus();
    const sel = window.getSelection();
    if (savedRange.current && sel) {
      sel.removeAllRanges();
      sel.addRange(savedRange.current);
    }
    if (sel && sel.isCollapsed) document.execCommand("insertHTML", false, `<a href="${value.replace(/"/g, "%22")}">${value.replace(/</g, "&lt;")}</a>`);
    else document.execCommand("createLink", false, value);
    touch();
  };

  const applyTemplate = (id: string) => {
    const t = templates.find((x) => x.id === id);
    if (!t || !editor.current) return;
    if (!subject.trim() && t.subject) setSubject(t.subject);
    // Templates go above whatever is already there (a signature, a quoted message).
    editor.current.innerHTML = t.html + editor.current.innerHTML;
    touch();
  };

  return (
    <div
      className={`composer${large ? " is-large" : ""}${windowed ? " is-window" : ""}${dropping ? " is-dropping" : ""}`}
      role="dialog"
      aria-label="New message"
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
          e.preventDefault();
          void send();
        }
        if (e.key === "Escape" && prompt === null && !windowed) void saveAndClose();
        e.stopPropagation();
      }}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        setDropping(true);
      }}
      onDragLeave={(e) => e.currentTarget === e.target && setDropping(false)}
      onDrop={(e) => {
        if (!e.dataTransfer.files.length) return;
        e.preventDefault();
        setDropping(false);
        void attachFiles(Array.from(e.dataTransfer.files));
      }}
    >
      <header className="composer-head">
        <strong>{subject.trim() || (draft.repliedTo ? "Reply" : "New message")}</strong>
        {savedAt && <small className="saved-note">Saved {savedAt.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}</small>}
        {!windowed && canPopOut && <IconButton label="Open in a new window" onClick={() => void popOut()}><ExternalLink size={14} /></IconButton>}
        {!windowed && <IconButton label={large ? "Smaller" : "Larger"} onClick={() => setLarge((v) => !v)}>{large ? <Minimize2 size={14} /> : <Maximize2 size={14} />}</IconButton>}
        <IconButton label="Save draft and close" hint={windowed ? undefined : "Esc"} onClick={() => void saveAndClose()} disabled={busy}><X size={16} /></IconButton>
      </header>

      {account.addresses.length > 1 && (
        <div className="compose-line">
          <span className="compose-label">From</span>
          <select value={from} onChange={(e) => changeFrom(e.target.value)} className="compose-from">
            {account.addresses.map((a) => <option key={a} value={a}>{account.displayName ? `${account.displayName} <${a}>` : a}</option>)}
          </select>
        </div>
      )}

      <Recipients
        label="To"
        accountId={draft.accountId}
        value={to}
        onChange={(v) => { setTo(v); touch(); }}
        autoFocus={!draft.to.length}
        trailing={!showCc && <button type="button" className="cc-toggle" tabIndex={-1} onClick={(e) => { e.stopPropagation(); setShowCc(true); }}>Cc Bcc</button>}
      />
      {showCc && <Recipients label="Cc" accountId={draft.accountId} value={cc} onChange={(v) => { setCc(v); touch(); }} />}
      {showCc && <Recipients label="Bcc" accountId={draft.accountId} value={bcc} onChange={(v) => { setBcc(v); touch(); }} />}

      <div className="compose-line">
        <input
          className="compose-subject"
          placeholder="Subject"
          value={subject}
          onChange={(e) => { setSubject(e.target.value); setConfirmBlank(false); touch(); }}
          maxLength={500}
        />
      </div>

      <div
        ref={editor}
        className="compose-editor"
        contentEditable
        suppressContentEditableWarning
        role="textbox"
        aria-multiline
        aria-label="Message"
        onInput={touch}
        onPaste={onPaste}
      />

      {files.length > 0 && (
        <div className="compose-files">
          {files.map((f, i) => (
            <span key={`${f.name}-${i}`} className="file-chip">
              <Paperclip size={12} />
              {f.name}
              <small>{fileSize(f.size)}</small>
              <button type="button" aria-label={`Remove ${f.name}`} onClick={() => { setFiles(files.filter((_, j) => j !== i)); touch(); }}><X size={11} /></button>
            </span>
          ))}
          {tooBig && <span className="file-warning">{fileSize(totalSize)} is over the 25 MB limit</span>}
        </div>
      )}

      {prompt !== null && (
        <div className="compose-link">
          {prompt.kind === "link" ? <LinkIcon size={14} /> : <FileStack size={14} />}
          <input
            autoFocus
            value={prompt.value}
            onChange={(e) => setPrompt({ ...prompt, value: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Enter") { e.preventDefault(); applyPrompt(); }
              if (e.key === "Escape") { e.stopPropagation(); setPrompt(null); }
            }}
            placeholder={prompt.kind === "link" ? "https://" : "Name this template"}
          />
          <button type="button" className="btn sm" onClick={applyPrompt}>{prompt.kind === "link" ? "Add link" : "Save template"}</button>
        </div>
      )}

      <footer className="composer-foot">
        <button type="button" className="btn primary" onClick={() => void send()} disabled={busy}>
          <Send size={14} />
          {busy && windowed ? "Sending..." : confirmBlank ? "Send without a subject" : "Send"}
        </button>
        <IconButton label="Send later" active={later} disabled={busy} onClick={() => setLater(true)}><Clock size={15} /></IconButton>
        {later && (
          <WhenDialog
            title="Send later"
            verb="Schedule"
            note="The message is kept on this computer and goes out at that time if Relay Inbox is running, or as soon as it next starts."
            onClose={() => setLater(false)}
            onPick={(at) => {
              setLater(false);
              void send(at);
            }}
          />
        )}
        <div className="format">
          <IconButton label="Bold" hint="Ctrl+B" onClick={() => exec("bold")}><Bold size={15} /></IconButton>
          <IconButton label="Italic" hint="Ctrl+I" onClick={() => exec("italic")}><Italic size={15} /></IconButton>
          <IconButton label="Underline" hint="Ctrl+U" onClick={() => exec("underline")}><Underline size={15} /></IconButton>
          <IconButton label="Strikethrough" onClick={() => exec("strikeThrough")}><Strikethrough size={15} /></IconButton>
          <span className="bar-sep" />
          <IconButton label="Bulleted list" onClick={() => exec("insertUnorderedList")}><List size={15} /></IconButton>
          <IconButton label="Numbered list" onClick={() => exec("insertOrderedList")}><ListOrdered size={15} /></IconButton>
          <IconButton label="Quote" onClick={() => exec("formatBlock", "blockquote")}><Quote size={15} /></IconButton>
          <IconButton label="Link" onClick={startLink}><LinkIcon size={15} /></IconButton>
          <IconButton label="Picture" onClick={() => imageInput.current?.click()}><ImageIcon size={15} /></IconButton>
          <IconButton label="Clear formatting" onClick={() => exec("removeFormat")}><Eraser size={15} /></IconButton>
        </div>
        <div className="spacer" />
        <Menu
          align="right"
          trigger={(open, toggle) => <IconButton label="Templates" active={open} quiet={open} onClick={toggle}><FileStack size={16} /></IconButton>}
          items={[
            ...templates.map((t) => ({ label: t.name, onSelect: () => applyTemplate(t.id) })),
            { label: "Save this message as a template", divider: templates.length > 0, onSelect: () => setPrompt({ kind: "template", value: subject.trim() }) },
          ]}
        />
        <IconButton label="Attach files" onClick={() => void attachPicked()}><Paperclip size={16} /></IconButton>
        <IconButton label="Discard" onClick={() => void discard()}><Trash2 size={16} /></IconButton>
      </footer>

      <input
        ref={imageInput}
        type="file"
        accept="image/*"
        multiple
        hidden
        onChange={(e) => {
          void insertImages(Array.from(e.target.files ?? []));
          e.target.value = "";
        }}
      />
      {dropping && <div className="drop-hint"><Paperclip size={20} />Drop to attach</div>}
    </div>
  );
}
