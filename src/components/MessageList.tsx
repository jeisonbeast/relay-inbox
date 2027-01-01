import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Archive, CheckCheck, CloudOff, CornerUpLeft, MailOpen, Mail, Paperclip, RefreshCw, Search, Star, Trash2, X, WifiOff } from "lucide-react";
import { useMail, visibleConversations, activeProxy } from "../store";
import { warm } from "../lib/letters";
import type { Filter } from "../store";
import { displayName, listDate, plural } from "../lib/format";
import { ALL_INBOXES, labelHue, rowKey } from "../lib/threads";
import type { Conversation, Row } from "../lib/threads";
import { Avatar, IconButton } from "./ui";

let hoverTimer = 0;
let scrollTimer = 0;

const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "unread", label: "Unread" },
  { id: "starred", label: "Starred" },
];

/** The rows being dragged. Kept outside React because drag events only carry strings. */
export const dragged: { rows: Row[] } = { rows: [] };

export function LabelChip({ name, onRemove }: { name: string; onRemove?: () => void }) {
  return (
    <span className="label-chip" style={{ ["--hue" as string]: labelHue(name) }} title={`Label: ${name}`}>
      {name}
      {onRemove && (
        <button
          type="button"
          aria-label={`Remove label ${name}`}
          onClick={(e) => {
            e.stopPropagation();
            onRemove();
          }}
        >
          <X size={10} />
        </button>
      )}
    </span>
  );
}

interface RowProps {
  conv: Conversation;
  index: number;
  showRecipient: boolean;
  accountName?: string;
  onClick: (e: React.MouseEvent, index: number) => void;
}

// Remembered, so a list of thousands only redraws the rows that actually changed.
const ConversationRow = memo(function ConversationRow({ conv, index, showRecipient, accountName, onClick }: RowProps) {
  const open = useMail((s) => s.openKey === conv.key);
  const picked = useMail((s) => conv.rows.some((r) => s.selected.includes(rowKey(r))));
  const setFlag = useMail((s) => s.setFlag);
  const m = conv.newest;

  // In Sent and Drafts the interesting person is who it went to.
  const who = showRecipient && m.to.length ? m.to[0] : m.from;
  let name: string;
  if (showRecipient && m.to.length) name = `${displayName(who)}${m.to.length > 1 ? ` +${m.to.length - 1}` : ""}`;
  else if (conv.people.length > 1) name = conv.people.map((p) => p.split(/[\s@]/)[0]).slice(-3).join(", ");
  else name = displayName(who);

  return (
    <li
      className={`row${open ? " is-open" : ""}${picked ? " is-picked" : ""}${conv.unread ? " is-unread" : ""}`}
      data-i={index}
      onClick={(e) => onClick(e, index)}
      onMouseEnter={() => {
        // Resting the pointer on a conversation gets it ready, so the click shows it at once.
        window.clearTimeout(hoverTimer);
        hoverTimer = window.setTimeout(() => {
          const all = useMail.getState();
          warm([conv.newest], all.settings, activeProxy(all));
        }, 70);
      }}
      draggable
      onDragStart={(e) => {
        // Dragging a selected row takes the whole selection along.
        const all = useMail.getState();
        const pool = all.results ?? all.messages;
        const selected = all.selected;
        dragged.rows = picked && selected.length > conv.rows.length ? pool.filter((r) => selected.includes(rowKey(r))) : conv.rows;
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", m.subject);
        document.body.classList.add("is-dragging-mail");
      }}
      onDragEnd={() => {
        dragged.rows = [];
        document.body.classList.remove("is-dragging-mail");
      }}
    >
      <Avatar contact={who} />
      <div className="row-body">
        <div className="row-top">
          <span className="row-from">{name}</span>
          {conv.rows.length > 1 && <span className="row-count" title={`${conv.rows.length} messages`}>{conv.rows.length}</span>}
          {m.answered && <CornerUpLeft size={12} className="row-meta-icon" aria-label="Replied" />}
          {conv.hasAttachments && <Paperclip size={12} className="row-meta-icon" aria-label="Has attachments" />}
          <time className="row-date">{listDate(m.date)}</time>
        </div>
        <div className="row-subject">{m.subject || "(no subject)"}</div>
        <div className="row-preview">{m.preview}</div>
        {(conv.labels.length > 0 || accountName) && (
          <div className="row-labels">
            {accountName && <span className="account-chip">{accountName}</span>}
            {conv.labels.slice(0, 3).map((l) => <LabelChip key={l} name={l} />)}
            {conv.labels.length > 3 && <span className="label-more">+{conv.labels.length - 3}</span>}
          </div>
        )}
      </div>
      <button
        type="button"
        className={`row-star${conv.flagged ? " is-on" : ""}`}
        aria-label={conv.flagged ? "Remove star" : "Star"}
        onClick={(e) => {
          e.stopPropagation();
          // Unstarring clears every message of the conversation; starring marks the newest.
          void setFlag(conv.flagged ? conv.rows.filter((r) => r.flagged) : [m], "flagged", !conv.flagged);
        }}
      >
        <Star size={15} fill={conv.flagged ? "currentColor" : "none"} />
      </button>
      {conv.unread && <span className="row-dot" aria-label="Unread" />}
    </li>
  );
});

export function MessageList() {
  const s = useMail();
  const unified = s.folderPath === ALL_INBOXES;
  const folder = s.folders.find((f) => f.path === s.folderPath);
  const searchRef = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const anchor = useRef<number | null>(null);

  // Reset the box when the folder changes.
  useEffect(() => setText(""), [s.folderPath, s.accountId]);

  // Search the cache as you type, but not on every single keystroke.
  useEffect(() => {
    const t = window.setTimeout(() => void s.search(text), 140);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text]);

  useEffect(() => {
    const focus = () => searchRef.current?.focus();
    window.addEventListener("relayinbox:focus-search", focus);
    return () => window.removeEventListener("relayinbox:focus-search", focus);
  }, []);

  const list = useMemo(
    () => visibleConversations(s),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    // The selection only matters to the Unread filter (it keeps the open message in view);
    // leaving it out otherwise means opening a message does not rebuild the whole list.
    [s.results, s.messages, s.filter, s.filter === "unread" ? s.selected : null, s.settings.conversations],
  );
  const pool = s.results ?? s.messages;
  const picked = pool.filter((r) => s.selected.includes(rowKey(r)));
  const openConv = list.find((c) => c.key === s.openKey);
  // "Many" means more than the conversation that happens to be open.
  const many = picked.length > 1 && (!openConv || picked.some((r) => !openConv.rows.includes(r)));

  const click = useRef<(e: React.MouseEvent, index: number) => void>(() => {});
  // One handler for the life of the list, so rows are not redrawn just because it changed.
  const onRowClick = useCallback((e: React.MouseEvent, index: number) => click.current(e, index), []);
  click.current = (e: React.MouseEvent, index: number) => {
    const conv = list[index];
    const keys = conv.rows.map(rowKey);
    if (e.shiftKey && anchor.current !== null) {
      const [a, b] = [anchor.current, index].sort((x, y) => x - y);
      s.setSelected(list.slice(a, b + 1).flatMap((c) => c.rows.map(rowKey)));
      return;
    }
    anchor.current = index;
    if (e.ctrlKey || e.metaKey) {
      const on = keys.every((k) => s.selected.includes(k));
      s.setSelected(on ? s.selected.filter((k) => !keys.includes(k)) : [...new Set([...s.selected, ...keys])]);
      return;
    }
    void s.open(conv);
  };

  const rowsRef = useRef<HTMLUListElement>(null);
  const listRef = useRef(list);
  listRef.current = list;
  const warmVisible = useCallback(() => {
    const box = rowsRef.current?.getBoundingClientRect();
    if (!box) return;
    const seen = new Set<number>();
    for (let y = box.top + 20; y < box.bottom; y += 50) {
      const row = document.elementFromPoint(box.left + box.width / 2, y)?.closest<HTMLElement>(".row");
      const at = row?.dataset.i;
      if (at !== undefined) seen.add(Number(at));
    }
    const all = useMail.getState();
    const rows = [...seen].map((i) => listRef.current[i]?.newest).filter((r): r is Row => !!r);
    if (rows.length) warm(rows, all.settings, activeProxy(all));
  }, []);

  // Scrolling to the end of what is listed fetches the next older batch by itself.
  const moreRef = useRef<HTMLLIElement>(null);
  const canLoadMore = !s.results && s.filter === "all" && s.messages.length > 0 && s.messages.length < s.total;
  useEffect(() => {
    const el = moreRef.current;
    if (!el || !canLoadMore) return;
    const seen = new IntersectionObserver((entries) => {
      const all = useMail.getState();
      if (entries.some((e) => e.isIntersecting) && !all.syncing) void all.loadMore();
    }, { rootMargin: "600px" });
    seen.observe(el);
    return () => seen.disconnect();
  }, [canLoadMore, s.messages.length, s.syncing]);

  const anyUnread = picked.some((m) => !m.seen);
  const showRecipient = folder?.kind === "sent" || folder?.kind === "drafts";
  const canEmpty = (folder?.kind === "trash" || folder?.kind === "spam") && s.messages.length > 0 && !s.results;
  const title = unified ? "All inboxes" : (folder?.name ?? "Inbox");
  const unread = unified
    ? s.accounts.reduce((n, a) => n + (s.foldersBy[a.id]?.find((f) => f.kind === "inbox")?.unread ?? 0), 0)
    : (folder?.unread ?? 0);
  const total = s.total || folder?.total || 0;
  const accountName = (id: string) => (unified ? s.accounts.find((a) => a.id === id)?.name : undefined);

  return (
    <section className="list-pane">
      <header className="list-head">
        <div className="list-title">
          <h1>{title}</h1>
          <span className="list-sub">
            {s.results ? plural(list.length, "result") : unread ? `${unread.toLocaleString()} unread` : plural(total, "message")}
          </span>
          <div className="spacer" />
          {unread > 0 && !s.results && (
            <IconButton label="Mark all as read" onClick={() => void s.markAllRead()}><CheckCheck size={16} /></IconButton>
          )}
          <IconButton label="Refresh" hint="F5" onClick={() => { void s.sync(); void s.refreshFolders(); }}>
            <RefreshCw size={15} className={s.syncing ? "spin" : ""} />
          </IconButton>
        </div>

        <label className="search">
          <Search size={15} />
          <input
            ref={searchRef}
            value={text}
            placeholder={s.scope === "everywhere" ? "Search all mail" : `Search ${title}`}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void s.searchServer();
              if (e.key === "Escape") {
                setText("");
                e.currentTarget.blur();
              }
            }}
            spellCheck={false}
          />
          {text && <button type="button" aria-label="Clear search" onClick={() => setText("")}><X size={14} /></button>}
        </label>

        <div className="filters">
          {text ? (
            <>
              <button type="button" className={`chip${s.scope === "folder" ? " is-on" : ""}`} onClick={() => s.setScope("folder")}>{title}</button>
              <button type="button" className={`chip${s.scope === "everywhere" ? " is-on" : ""}`} onClick={() => s.setScope("everywhere")}>Everywhere</button>
            </>
          ) : (
            FILTERS.map((f) => (
              <button key={f.id} type="button" className={`chip${s.filter === f.id ? " is-on" : ""}`} onClick={() => s.setFilter(f.id)}>{f.label}</button>
            ))
          )}
          {canEmpty && <button type="button" className="chip chip-danger" onClick={() => window.dispatchEvent(new Event("relayinbox:empty-folder"))}>Empty {title}</button>}
        </div>
      </header>

      {s.offline && (
        <div className="offline">
          <WifiOff size={15} />
          <span>
            {s.offline}
            {s.pending > 0 && ` ${plural(s.pending, "change")} will go through when it is back.`}
          </span>
          <button type="button" onClick={() => { void s.sync(); void s.refreshFolders(); }}>Retry</button>
        </div>
      )}
      {!s.offline && s.pending > 0 && (
        <div className="offline is-quiet">
          <CloudOff size={15} />
          <span>Finishing {plural(s.pending, "change")} made while offline.</span>
        </div>
      )}

      {many && (
        <div className="bulk">
          <strong>{picked.length} selected</strong>
          <div className="spacer" />
          <IconButton label={anyUnread ? "Mark as read" : "Mark as unread"} onClick={() => void s.setFlag(picked, "seen", anyUnread)}>
            {anyUnread ? <MailOpen size={16} /> : <Mail size={16} />}
          </IconButton>
          <IconButton label="Archive" onClick={() => void s.archive(picked)}><Archive size={16} /></IconButton>
          <IconButton label="Delete" onClick={() => void s.trash(picked)}><Trash2 size={16} /></IconButton>
          <IconButton label="Clear selection" onClick={() => s.setSelected(openConv ? openConv.rows.map(rowKey) : [])}><X size={16} /></IconButton>
        </div>
      )}

      <ul
        className="rows"
        ref={rowsRef}
        onScroll={() => {
          // When scrolling stops, get what is now on screen ready to open.
          window.clearTimeout(scrollTimer);
          scrollTimer = window.setTimeout(warmVisible, 160);
        }}
      >
        {list.map((c, i) => (
          <ConversationRow key={c.key} conv={c} index={i} showRecipient={showRecipient} accountName={accountName(c.newest.account)} onClick={onRowClick} />
        ))}

        {!list.length && (
          <li className="rows-empty">
            {s.syncing ? (
              <p>Fetching your mail...</p>
            ) : s.results ? (
              <>
                <p>No matches in what has been downloaded so far.</p>
                <button type="button" className="btn" onClick={() => void s.searchServer()} disabled={s.searching}>
                  {s.searching ? "Searching..." : s.scope === "everywhere" ? "Search all mail on the server" : "Search the whole folder"}
                </button>
              </>
            ) : s.filter !== "all" ? (
              <p>Nothing {s.filter} here.</p>
            ) : (
              <p>Nothing in {title}.</p>
            )}
          </li>
        )}

        {s.results && list.length > 0 && (
          <li className="rows-more">
            <button type="button" className="btn ghost" onClick={() => void s.searchServer()} disabled={s.searching}>
              {s.searching ? "Searching..." : "Search full text on the server"}
            </button>
          </li>
        )}
        {!s.results && s.filter === "all" && s.messages.length > 0 && s.messages.length < s.total && (
          <li className="rows-more" ref={moreRef}>
            <button type="button" className="btn ghost" onClick={() => void s.loadMore()} disabled={s.syncing}>
              {s.syncing ? "Loading..." : `Load older messages (${(s.total - s.messages.length).toLocaleString()} more)`}
            </button>
          </li>
        )}
      </ul>
    </section>
  );
}
