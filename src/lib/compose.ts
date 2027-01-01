import type { Account, Draft, MessageDetail, Outgoing } from "../types";
import { withRealPictures } from "./pictures";
import { displayName, escapeHtml, formatAddress, fullDate } from "./format";

type NewDraft = Partial<Draft>;

/** The signature for one sending address: its own if it has one, otherwise the account default. */
export function signatureText(account: Account, address: string): string {
  return (account.signatures?.[address.toLowerCase()] ?? account.signature ?? "").trim();
}

export function signatureHtml(account: Account, address: string): string {
  return escapeHtml(signatureText(account, address)).replace(/\n/g, "<br>");
}

function signatureBlock(account: Account, address: string): string {
  const sig = signatureHtml(account, address);
  // The wrapper is kept even when empty so switching the From address can fill it in later.
  return `<div><br></div><div><br></div><div class="signature">${sig}</div>`;
}

function prefixed(subject: string, prefix: "Re" | "Fwd"): string {
  const pattern = prefix === "Re" ? /^\s*re\s*:/i : /^\s*(fwd?|fw)\s*:/i;
  return pattern.test(subject) ? subject : `${prefix}: ${subject}`;
}

/** Reply from the address the message was sent to, when it is one of ours. */
function pickFrom(account: Account, detail: MessageDetail): string {
  const mine = new Set(account.addresses.map((a) => a.toLowerCase()));
  const hit = [...detail.to, ...detail.cc].find((c) => mine.has(c.email.toLowerCase()));
  return hit?.email.toLowerCase() ?? account.addresses[0] ?? "";
}

function thread(detail: MessageDetail): Pick<Draft, "inReplyTo" | "references"> {
  const id = detail.messageId;
  return { inReplyTo: id || null, references: id ? [...detail.references, id].slice(-20) : detail.references };
}

export function newMessage(account: Account, to: string[] = []): NewDraft {
  const from = account.addresses[0] ?? "";
  return { accountId: account.id, from, to, html: signatureBlock(account, from) };
}

export function reply(account: Account, detail: MessageDetail, all: boolean): NewDraft {
  const mine = new Set(account.addresses.map((a) => a.toLowerCase()));
  const sentByMe = mine.has(detail.from.email.toLowerCase());
  const primary = sentByMe ? detail.to : detail.replyTo.length ? detail.replyTo : [detail.from];
  const to = primary.map(formatAddress);
  let cc: string[] = [];
  if (all) {
    const taken = new Set(primary.map((c) => c.email.toLowerCase()));
    cc = [...(sentByMe ? [] : detail.to), ...detail.cc]
      .filter((c) => !mine.has(c.email.toLowerCase()) && !taken.has(c.email.toLowerCase()))
      .map(formatAddress);
  }
  const quoted =
    // A message without a date of its own gets no "On ," with nothing after it.
    `<br><br><div class="quote-intro">${detail.date ? `On ${escapeHtml(fullDate(detail.date))}, ` : ""}${escapeHtml(displayName(detail.from))} wrote:</div>` +
    `<blockquote style="margin:8px 0 0;padding-left:12px;border-left:2px solid #c9c6bf;color:#555">${withRealPictures(detail)}</blockquote>`;
  const from = pickFrom(account, detail);
  return {
    accountId: account.id,
    from,
    to,
    cc,
    subject: prefixed(detail.subject, "Re"),
    html: signatureBlock(account, from) + quoted,
    repliedTo: { folder: detail.folder, uid: detail.uid },
    ...thread(detail),
  };
}

export function forward(account: Account, detail: MessageDetail): NewDraft {
  const line = (label: string, value: string) => (value ? `<b>${label}:</b> ${escapeHtml(value)}<br>` : "");
  const header =
    `<br><br><div class="quote-intro">---------- Forwarded message ----------<br>` +
    line("From", formatAddress(detail.from)) +
    (detail.date ? line("Date", fullDate(detail.date)) : "") +
    line("Subject", detail.subject) +
    line("To", detail.to.map(formatAddress).join(", ")) +
    line("Cc", detail.cc.map(formatAddress).join(", ")) +
    `</div><br>`;
  const from = pickFrom(account, detail);
  return {
    accountId: account.id,
    from,
    subject: prefixed(detail.subject, "Fwd"),
    html: signatureBlock(account, from) + header + withRealPictures(detail),
    attachments: detail.attachments.map((a) => ({
      source: { folder: detail.folder, uid: detail.uid, index: a.index },
      name: a.name,
      size: a.size,
    })),
    references: [],
  };
}

/** Reopen something from the Drafts folder. */
export function editDraft(account: Account, detail: MessageDetail): NewDraft {
  const mine = account.addresses.find((a) => a.toLowerCase() === detail.from.email.toLowerCase());
  return {
    accountId: account.id,
    from: mine ?? account.addresses[0] ?? "",
    to: detail.to.map(formatAddress),
    cc: detail.cc.map(formatAddress),
    bcc: detail.bcc.map(formatAddress),
    subject: detail.subject,
    html: withRealPictures(detail),
    attachments: detail.attachments.map((a) => ({
      source: { folder: detail.folder, uid: detail.uid, index: a.index },
      name: a.name,
      size: a.size,
    })),
    references: detail.references,
    draftUid: detail.uid,
  };
}

export function toOutgoing(draft: Draft, text: string): Outgoing {
  return {
    from: draft.from,
    to: draft.to,
    cc: draft.cc,
    bcc: draft.bcc,
    subject: draft.subject,
    html: draft.html,
    text,
    inReplyTo: draft.inReplyTo ?? null,
    references: draft.references,
    attachments: draft.attachments.map(({ path, source, data }) => ({ path, source, data })),
  };
}
