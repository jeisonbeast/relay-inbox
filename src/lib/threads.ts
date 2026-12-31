import type { Folder, FolderKind, MessageSummary } from "../types";

/** The virtual folder that shows every account's inbox together. */
export const ALL_INBOXES = "@inboxes";

export type Row = MessageSummary;

export const rowKey = (m: Pick<Row, "account" | "folder" | "uid">) => `${m.account}|${m.folder}|${m.uid}`;

export interface Conversation {
  /** Key of the newest row; identifies the conversation in the list. */
  key: string;
  /** The rows of this conversation that are in the current view, newest first. */
  rows: Row[];
  newest: Row;
  unread: boolean;
  flagged: boolean;
  hasAttachments: boolean;
  /** Distinct sender names, oldest first, for the list row. */
  people: string[];
  labels: string[];
}

/** Fold a date-sorted list into conversations. With grouping off every message stands alone. */
export function conversations(rows: Row[], group: boolean): Conversation[] {
  const out: Conversation[] = [];
  const index = new Map<string, Conversation>();
  for (const row of rows) {
    const id = group ? `${row.account}|${row.threadId || rowKey(row)}` : rowKey(row);
    const existing = index.get(id);
    if (existing) {
      existing.rows.push(row);
      continue;
    }
    const conv: Conversation = {
      key: rowKey(row), rows: [row], newest: row, unread: false, flagged: false, hasAttachments: false, people: [], labels: [],
    };
    index.set(id, conv);
    out.push(conv);
  }
  for (const c of out) {
    c.unread = c.rows.some((r) => !r.seen);
    c.flagged = c.rows.some((r) => r.flagged);
    c.hasAttachments = c.rows.some((r) => r.hasAttachments);
    c.labels = [...new Set(c.rows.flatMap((r) => r.labels))];
    const names: string[] = [];
    for (const r of [...c.rows].reverse()) {
      const name = r.from.name || r.from.email;
      if (name && !names.includes(name)) names.push(name);
    }
    c.people = names;
  }
  return out;
}

export function groupByFolder(rows: Row[]): { account: string; folder: string; rows: Row[] }[] {
  const map = new Map<string, { account: string; folder: string; rows: Row[] }>();
  for (const row of rows) {
    const id = `${row.account}|${row.folder}`;
    const entry = map.get(id) ?? { account: row.account, folder: row.folder, rows: [] };
    entry.rows.push(row);
    map.set(id, entry);
  }
  return [...map.values()];
}

export function folderByKind(folders: Folder[] | undefined, kind: FolderKind): Folder | undefined {
  const found = folders?.find((f) => f.kind === kind);
  // Gmail has no Archive folder: archiving there means leaving the message in All Mail only.
  if (!found && kind === "archive") return folders?.find((f) => f.kind === "all");
  return found;
}

/** A stable colour for a label, since Bridge does not pass Proton's label colours along. */
export function labelHue(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 33 + name.charCodeAt(i)) >>> 0;
  return [8, 28, 48, 140, 168, 200, 224, 262, 292, 330][h % 10];
}
