import { useState } from "react";
import {
  Archive, BookUser, ChevronsUpDown, CircleAlert, FileText, Folder as FolderIcon, Inbox, Layers, Mails, MoreHorizontal, PenLine,
  Plus, Send, Settings as Cog, Star, Tag, Trash2, Check, UserPlus,
} from "lucide-react";
import { api, errorText } from "../api";
import { currentAccount, useMail } from "../store";
import type { Folder, FolderKind } from "../types";
import { newMessage } from "../lib/compose";
import { isProton } from "../lib/providers";
import { ALL_INBOXES } from "../lib/threads";
import { dragged } from "./MessageList";
import { Menu, Modal } from "./ui";
import { UpdateCard } from "./Updater";
import { openSettingsAt } from "./Settings";
import { Clock } from "lucide-react";

const SYSTEM_ORDER: FolderKind[] = ["inbox", "drafts", "sent", "starred", "archive", "spam", "trash", "all"];

const ICONS: Record<FolderKind, typeof Inbox> = {
  inbox: Inbox, drafts: FileText, sent: Send, starred: Star, archive: Archive, spam: CircleAlert,
  trash: Trash2, all: Mails, folder: FolderIcon, label: Tag, other: FolderIcon,
};

// Folders a message can be dropped on. Sent, Drafts and All Mail are managed by Proton.
const DROP_KINDS: FolderKind[] = ["inbox", "archive", "spam", "trash", "folder", "label", "starred"];

function FolderRow({ folder, onManage }: { folder: Folder; onManage?: (f: Folder, action: "rename" | "delete") => void }) {
  const active = useMail((s) => s.folderPath === folder.path);
  const openFolder = useMail((s) => s.openFolder);
  const [over, setOver] = useState(false);
  const Icon = ICONS[folder.kind];
  const droppable = DROP_KINDS.includes(folder.kind);

  const drop = () => {
    setOver(false);
    const s = useMail.getState();
    // Folders belong to one account, so only that account's messages can land here.
    const rows = dragged.rows.filter((r) => r.account === s.accountId && r.folder !== folder.path);
    if (!rows.length) return;
    if (folder.kind === "label") void s.applyLabel(rows, folder);
    else if (folder.kind === "starred") void s.setFlag(rows, "flagged", true);
    else if (folder.kind === "trash") void s.trash(rows);
    else void s.moveRows(rows, { path: folder.path, name: folder.name }, `Moved to ${folder.name}`);
  };
  // Drafts shows how many there are; everything else shows unread.
  const count = folder.kind === "drafts" ? folder.total : folder.unread;
  const depth = folder.kind === "folder" ? folder.name.split("/").length - 1 : 0;
  const label = folder.kind === "folder" ? folder.name.split("/").pop()! : folder.name;

  return (
    <div
      className={`nav-row${active ? " is-active" : ""}${over ? " is-drop" : ""}`}
      style={{ paddingLeft: 10 + depth * 14 }}
      onDragOver={(e) => {
        if (!droppable || !dragged.rows.length) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = folder.kind === "label" || folder.kind === "starred" ? "copy" : "move";
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        drop();
      }}
    >
      <button type="button" className="nav-main" onClick={() => void openFolder(folder.path)} title={folder.name}>
        <Icon size={16} strokeWidth={1.75} />
        <span className="nav-label">{label}</span>
        {count > 0 && <span className={`nav-count${folder.kind === "inbox" ? " is-strong" : ""}`}>{count > 9999 ? "9999+" : count}</span>}
      </button>
      {onManage && (
        <Menu
          align="right"
          trigger={(open, toggle) => (
            <button type="button" className={`nav-more${open ? " is-open" : ""}`} onClick={toggle} aria-label={`Options for ${folder.name}`}>
              <MoreHorizontal size={14} />
            </button>
          )}
          items={[
            { label: "Rename", onSelect: () => onManage(folder, "rename") },
            { label: "Delete", danger: true, onSelect: () => onManage(folder, "delete") },
          ]}
        />
      )}
    </div>
  );
}

type Prompt =
  | { mode: "create"; kind: "folder" | "label" }
  | { mode: "rename"; folder: Folder }
  | { mode: "delete"; folder: Folder };

export function Sidebar() {
  const accounts = useMail((s) => s.accounts);
  const account = useMail(currentAccount);
  const folders = useMail((s) => s.folders);
  const selectAccount = useMail((s) => s.selectAccount);
  const openFolder = useMail((s) => s.openFolder);
  const unified = useMail((s) => s.folderPath === ALL_INBOXES);
  const unifiedUnread = useMail((s) => s.accounts.reduce((n, a) => n + (s.foldersBy[a.id]?.find((f) => f.kind === "inbox")?.unread ?? 0), 0));
  const setPanel = useMail((s) => s.setPanel);
  const compose = useMail((s) => s.compose);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const scheduled = useMail((s) => s.scheduled.length);
  const gmail = account?.provider === "gmail";

  const system = SYSTEM_ORDER.map((k) => folders.find((f) => f.kind === k)).filter((f): f is Folder => !!f);
  // Servers list folders in whatever order they like; people expect A to Z, with 2 before 10.
  const byName = (a: Folder, b: Folder) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
  const custom = folders.filter((f) => f.kind === "folder").sort(byName);
  const labels = folders.filter((f) => f.kind === "label").sort(byName);
  const other = folders.filter((f) => f.kind === "other");

  return (
    <aside className="sidebar">
      <Menu
        trigger={(open, toggle) => (
          <button type="button" className={`account-switch${open ? " is-open" : ""}`} onClick={toggle}>
            <span className="account-mark">{(account?.name ?? "B")[0].toUpperCase()}</span>
            <span className="account-text">
              <strong>{account?.name ?? "Relay Inbox"}</strong>
              <small>{account?.addresses[0] ?? ""}</small>
            </span>
            <ChevronsUpDown size={14} />
          </button>
        )}
        items={[
          ...accounts.map((a) => ({
            label: a.name,
            icon: a.id === account?.id ? <Check size={14} /> : <span />,
            onSelect: () => void selectAccount(a.id),
          })),
          { label: "Add account", icon: <UserPlus size={14} />, divider: true, onSelect: () => setPanel("add-account") },
        ]}
      />

      <button type="button" className="compose-btn" onClick={() => account && compose(newMessage(account))}>
        <PenLine size={15} />
        New message
      </button>

      <nav className="nav">
        {accounts.length > 1 && (
          <div className={`nav-row${unified ? " is-active" : ""}`}>
            <button type="button" className="nav-main" onClick={() => void openFolder(ALL_INBOXES)} title="Every account's inbox in one list">
              <Layers size={16} strokeWidth={1.75} />
              <span className="nav-label">All inboxes</span>
              {unifiedUnread > 0 && <span className="nav-count is-strong">{unifiedUnread > 9999 ? "9999+" : unifiedUnread}</span>}
            </button>
          </div>
        )}
        {system.map((f) => <FolderRow key={f.path} folder={f} />)}

        {scheduled > 0 && (
          <div className="nav-row">
            <button type="button" className="nav-main" onClick={() => { openSettingsAt("automation"); setPanel("settings"); }} title="Messages waiting for their send time">
              <Clock size={16} strokeWidth={1.75} />
              <span className="nav-label">Scheduled</span>
              <span className="nav-count">{scheduled}</span>
            </button>
          </div>
        )}

        {/* Gmail has labels instead of folders. */}
        {!gmail && (
          <>
            <div className="nav-heading">
              <span>Folders</span>
              <button type="button" aria-label="New folder" data-tip="New folder" onClick={() => setPrompt({ mode: "create", kind: "folder" })}><Plus size={14} /></button>
            </div>
            {custom.map((f) => <FolderRow key={f.path} folder={f} onManage={(folder, mode) => setPrompt({ mode, folder })} />)}
            {!custom.length && <p className="nav-empty">No folders yet</p>}
          </>
        )}

        {/* Proton and Gmail have labels. On other servers everything is a folder. */}
        {(isProton(account) || gmail) && (
          <>
            <div className="nav-heading">
              <span>Labels</span>
              <button type="button" aria-label="New label" data-tip="New label" onClick={() => setPrompt({ mode: "create", kind: "label" })}><Plus size={14} /></button>
            </div>
            {labels.map((f) => <FolderRow key={f.path} folder={f} onManage={(folder, mode) => setPrompt({ mode, folder })} />)}
            {!labels.length && <p className="nav-empty">No labels yet</p>}
          </>
        )}

        {other.length > 0 && (
          <>
            <div className="nav-heading"><span>More</span></div>
            {other.map((f) => <FolderRow key={f.path} folder={f} />)}
          </>
        )}
      </nav>

      <div className="sidebar-foot">
        <UpdateCard />
        <button type="button" className="nav-row nav-main foot-btn" onClick={() => setPanel("contacts")}>
          <BookUser size={16} strokeWidth={1.75} />
          <span className="nav-label">Contacts</span>
        </button>
        <button type="button" className="nav-row nav-main foot-btn" onClick={() => setPanel("settings")}>
          <Cog size={16} strokeWidth={1.75} />
          <span className="nav-label">Settings</span>
        </button>
      </div>

      {prompt && <FolderPrompt prompt={prompt} onClose={() => setPrompt(null)} />}
    </aside>
  );
}

function FolderPrompt({ prompt, onClose }: { prompt: Prompt; onClose: () => void }) {
  const accountId = useMail((s) => s.accountId)!;
  const refreshFolders = useMail((s) => s.refreshFolders);
  const openFolder = useMail((s) => s.openFolder);
  const folderPath = useMail((s) => s.folderPath);
  const toast = useMail((s) => s.toast);
  const initial = prompt.mode === "rename" ? prompt.folder.name.split("/").pop()! : "";
  const [name, setName] = useState(initial);
  const [busy, setBusy] = useState(false);

  const noun = prompt.mode === "create" ? prompt.kind : prompt.folder.kind === "label" ? "label" : "folder";

  const run = async () => {
    setBusy(true);
    try {
      if (prompt.mode === "create") await api.createFolder(accountId, prompt.kind, name);
      else if (prompt.mode === "rename") {
        const path = await api.renameFolder(accountId, prompt.folder.path, name);
        if (folderPath === prompt.folder.path) void openFolder(path);
      } else {
        await api.deleteFolder(accountId, prompt.folder.path);
        if (folderPath === prompt.folder.path) void openFolder("INBOX");
      }
      await refreshFolders();
      onClose();
    } catch (e) {
      toast(errorText(e), "error");
      setBusy(false);
    }
  };

  if (prompt.mode === "delete") {
    return (
      <Modal
        title={`Delete ${noun} "${prompt.folder.name}"?`}
        onClose={onClose}
        width={420}
        footer={
          <>
            <button type="button" className="btn" onClick={onClose}>Cancel</button>
            <button type="button" className="btn danger" disabled={busy} onClick={() => void run()} data-autofocus>Delete {noun}</button>
          </>
        }
      >
        <p className="muted">
          {noun === "label"
            ? "The label is removed from every message. The messages themselves stay where they are."
            : "Messages in this folder stay in All Mail."}
        </p>
      </Modal>
    );
  }

  return (
    <Modal
      title={prompt.mode === "create" ? `New ${noun}` : `Rename ${noun}`}
      onClose={onClose}
      width={380}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose}>Cancel</button>
          <button type="button" className="btn primary" disabled={busy || !name.trim() || name === initial} onClick={() => void run()}>
            {prompt.mode === "create" ? "Create" : "Rename"}
          </button>
        </>
      }
    >
      <input
        className="field"
        value={name}
        placeholder={noun === "label" ? "Label name" : "Folder name"}
        onChange={(e) => setName(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && name.trim() && void run()}
        maxLength={80}
      />
    </Modal>
  );
}
