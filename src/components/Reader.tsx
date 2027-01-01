import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { save } from "@tauri-apps/plugin-dialog";
import {
  Archive, ArrowLeft, Ban, BellOff, CalendarDays, CalendarPlus, ChevronDown, CircleAlert, Code2, CornerUpLeft, CornerUpRight,
  Download, ExternalLink, Eye, FileDown, FileText, FolderInput, ImageOff, Inbox, Mail, MapPin, MoreHorizontal, Palette, PenLine,
  Printer, ReplyAll, ShieldCheck, Star, Tag, Trash2, UserPlus,
} from "lucide-react";
import { api, errorText, isTauri } from "../api";
import { accountOf, activeProxy, useMail, visibleConversations } from "../store";
import type { AttachmentInfo, Contact, MessageDetail } from "../types";
import { editDraft, forward, newMessage, reply } from "../lib/compose";
import { base64ToBytes, displayName, fileSize, fullDate, inviteWhen, listDate, plural } from "../lib/format";
import { rowKey } from "../lib/threads";
import type { Row } from "../lib/threads";
import { canPopOut, popOutMessage } from "../lib/windows";
import { Avatar, IconButton, Menu, Modal } from "./ui";
import type { MenuItem } from "./ui";
import { LabelChip } from "./MessageList";
import { MailFrame } from "./MailFrame";
import { openLink } from "../lib/links";
import { letterKey, noteOpened, ready, recall, remember } from "../lib/letters";
import { pictureBase } from "../lib/pictures";
import { WhenDialog } from "./WhenDialog";
import { AlarmClock } from "lucide-react";

function People({ label, list }: { label: string; list: Contact[] }) {
  if (!list.length) return null;
  return (
    <div className="people">
      <span>{label}</span>
      <p>{list.map((c, i) => <span key={i} title={c.email}>{c.name ? `${c.name} <${c.email}>` : c.email}{i < list.length - 1 ? ", " : ""}</span>)}</p>
    </div>
  );
}

// ---------- attachments ----------

function previewKind(a: AttachmentInfo): "image" | "pdf" | "text" | "audio" | "video" | null {
  const mime = a.mime.toLowerCase();
  if (mime.startsWith("image/")) return "image";
  if (mime === "application/pdf" || a.name.toLowerCase().endsWith(".pdf")) return "pdf";
  if (mime.startsWith("audio/")) return "audio";
  if (mime.startsWith("video/")) return "video";
  // HTML is deliberately not previewed: it would run as a page of its own.
  if ((mime.startsWith("text/") && mime !== "text/html") || /\.(txt|md|csv|log|json|xml|ya?ml|ics|vcf)$/i.test(a.name)) return "text";
  return null;
}

function useAttachmentActions(detail: MessageDetail) {
  const toast = useMail((s) => s.toast);
  return {
    open: (a: AttachmentInfo) => api.openAttachment(detail.account, detail.folder, detail.uid, a.index).catch((e) => toast(errorText(e), "error")),
    save: async (a: AttachmentInfo) => {
      try {
        const path = isTauri ? await save({ defaultPath: a.name, title: "Save attachment" }) : a.name;
        if (!path) return;
        await api.saveAttachment(detail.account, detail.folder, detail.uid, a.index, path);
        toast(`Saved ${a.name}`, "ok");
      } catch (err) {
        toast(errorText(err), "error");
      }
    },
  };
}

function AttachmentPreview({ detail, a, onClose }: { detail: MessageDetail; a: AttachmentInfo; onClose: () => void }) {
  const actions = useAttachmentActions(detail);
  const kind = previewKind(a);
  const [url, setUrl] = useState<string | null>(null);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let made: string | null = null;
    let live = true;
    api.attachmentData(detail.account, detail.folder, detail.uid, a.index)
      .then((data) => {
        if (!live) return;
        const bytes = base64ToBytes(data.base64);
        if (kind === "text") return setText(new TextDecoder().decode(bytes.subarray(0, 512 * 1024)));
        // The type is pinned to what we decided to show, never taken from the message as is.
        const type = kind === "pdf" ? "application/pdf" : data.mime;
        made = URL.createObjectURL(new Blob([bytes], { type }));
        setUrl(made);
      })
      .catch((e) => live && setError(errorText(e)));
    return () => {
      live = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [detail.account, detail.folder, detail.uid, a.index, kind]);

  return (
    <Modal
      title={a.name}
      onClose={onClose}
      width={kind === "audio" ? 480 : 980}
      className="preview"
      footer={
        <>
          <span className="muted">{fileSize(a.size)}</span>
          <div className="spacer" />
          <button type="button" className="btn" onClick={() => void actions.open(a)}><ExternalLink size={14} />Open</button>
          <button type="button" className="btn primary" onClick={() => void actions.save(a)}><Download size={14} />Save as</button>
        </>
      }
    >
      {error ? (
        <p className="muted">{error}</p>
      ) : !url && text === null ? (
        <div className="skeleton"><i /><i /><i /></div>
      ) : kind === "image" ? (
        <img className="preview-image" src={url!} alt={a.name} />
      ) : kind === "pdf" ? (
        <iframe className="preview-pdf" src={url!} title={a.name} />
      ) : kind === "audio" ? (
        <audio controls src={url!} />
      ) : kind === "video" ? (
        <video className="preview-image" controls src={url!} />
      ) : (
        <pre className="headers">{text}</pre>
      )}
    </Modal>
  );
}

function AttachmentChip({ a, detail }: { a: AttachmentInfo; detail: MessageDetail }) {
  const actions = useAttachmentActions(detail);
  const [preview, setPreview] = useState(false);
  const canPreview = previewKind(a) !== null;
  const activate = () => (canPreview ? setPreview(true) : void actions.open(a));

  return (
    <>
      <div className="attachment" role="button" tabIndex={0} onClick={activate} onKeyDown={(e) => e.key === "Enter" && activate()} title={canPreview ? `Preview ${a.name}` : `Open ${a.name}`}>
        {canPreview ? <Eye size={18} strokeWidth={1.6} /> : <FileText size={18} strokeWidth={1.6} />}
        <span className="attachment-text">
          <strong>{a.name}</strong>
          <small>{fileSize(a.size)}</small>
        </span>
        <button type="button" aria-label={`Save ${a.name}`} data-tip="Save as" onClick={(e) => { e.stopPropagation(); void actions.save(a); }}><Download size={15} /></button>
      </div>
      {preview && <AttachmentPreview detail={detail} a={a} onClose={() => setPreview(false)} />}
    </>
  );
}

// ---------- privacy, unsubscribe, invitations ----------

function PrivacyChip({ detail }: { detail: MessageDetail }) {
  const p = detail.privacy;
  const [open, setOpen] = useState(false);
  const bits = [
    p.trackers.length && plural(p.trackers.length, "tracker") + " blocked",
    p.cleanedLinks && plural(p.cleanedLinks, "link") + " cleaned",
  ].filter(Boolean) as string[];
  if (!bits.length && !p.trackedLinks) return null;

  return (
    <>
      <button type="button" className="shield" onClick={() => setOpen(true)}>
        <ShieldCheck size={14} />
        {bits.length ? bits.join(" · ") : plural(p.trackedLinks, "tracking link")}
      </button>
      {open && (
        <Modal title="Privacy report" onClose={() => setOpen(false)} width={440}>
          <dl className="report">
            <dt>{p.trackers.length ? plural(p.trackers.length, "tracker") + " blocked" : "No trackers found"}</dt>
            <dd>
              {p.trackers.length
                ? <>Invisible images that tell the sender when and where you opened this message. They were removed before the message was shown.<ul>{p.trackers.map((t) => <li key={t}><code>{t}</code></li>)}</ul></>
                : "This message has no open-tracking images."}
            </dd>
            <dt>{plural(p.cleanedLinks, "link")} cleaned</dt>
            <dd>Tracking tags such as <code>utm_source</code> and <code>fbclid</code> were stripped, and redirect wrappers were replaced by the real address.</dd>
            {p.trackedLinks > 0 && (
              <>
                <dt>{plural(p.trackedLinks, "link")} go through a click tracker</dt>
                <dd>The sender hides the real destination behind their tracking service. You will be asked before one of these opens, and can look up where it goes first.</dd>
              </>
            )}
            {p.blockedImages > 0 && (
              <>
                <dt>{plural(p.blockedImages, "remote image")} held back</dt>
                <dd>Loading images from the internet shows the sender your IP address. They load only when you ask.</dd>
              </>
            )}
          </dl>
        </Modal>
      )}
    </>
  );
}

function UnsubscribeButton({ detail }: { detail: MessageDetail }) {
  const account = useMail((s) => accountOf(s, detail.account));
  const toast = useMail((s) => s.toast);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const u = detail.unsubscribe;
  if (!account || (!u.oneClick && !u.mailto && !u.link)) return null;

  const how = u.oneClick
    ? "Relay Inbox will send the sender's server a one-click unsubscribe request. Nothing opens in your browser."
    : u.mailto
      ? `Relay Inbox will send an unsubscribe email from ${account.addresses[0]} on your behalf.`
      : "This sender only offers an unsubscribe page, which will open in your browser.";

  const run = async () => {
    setBusy(true);
    try {
      if (u.oneClick) await api.unsubscribeOneClick(u.oneClick);
      else if (u.mailto) await api.unsubscribeMailto(account.id, account.addresses[0], u.mailto);
      else if (u.link) await openLink(u.link);
      toast(u.oneClick || u.mailto ? "Unsubscribe request sent" : "Unsubscribe page opened", "ok");
      setConfirm(false);
    } catch (e) {
      // Fall back to the web page when the automatic route fails.
      if (u.link && (u.oneClick || u.mailto)) {
        await openLink(u.link).catch(() => {});
        toast("The automatic request failed, so the unsubscribe page was opened instead.", "info");
        setConfirm(false);
      } else toast(errorText(e), "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <button type="button" className="pill" onClick={() => setConfirm(true)}><BellOff size={13} />Unsubscribe</button>
      {confirm && (
        <Modal
          title={`Unsubscribe from ${displayName(detail.from)}?`}
          onClose={() => setConfirm(false)}
          width={430}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirm(false)}>Cancel</button>
              <button type="button" className="btn primary" disabled={busy} onClick={() => void run()}>{busy ? "Working..." : "Unsubscribe"}</button>
            </>
          }
        >
          <p className="muted">{how}</p>
        </Modal>
      )}
    </>
  );
}

function InviteCard({ detail }: { detail: MessageDetail }) {
  const account = useMail((s) => accountOf(s, detail.account));
  const toast = useMail((s) => s.toast);
  const [busy, setBusy] = useState("");
  const [answered, setAnswered] = useState("");
  const invite = detail.invite!;
  if (!account) return null;

  const mine = account.addresses.map((a) => a.toLowerCase());
  const from = [...detail.to, ...detail.cc].find((c) => mine.includes(c.email.toLowerCase()))?.email.toLowerCase() ?? account.addresses[0];
  const cancelled = invite.method === "CANCEL";
  // You can answer an invitation someone else sent you; not your own, and not a notice.
  const canAnswer = invite.method === "REQUEST" && !!invite.organizerEmail && !mine.includes(invite.organizerEmail);
  const file = detail.attachments.find((a) => a.mime.toLowerCase() === "text/calendar" || a.name.toLowerCase().endsWith(".ics"));

  const answer = async (response: "accepted" | "tentative" | "declined") => {
    setBusy(response);
    try {
      await api.inviteReply(detail.account, from, detail.folder, detail.uid, response);
      setAnswered(response);
      toast(`${invite.organizerName || invite.organizerEmail} has been told you ${response === "tentative" ? "might come" : response}.`, "ok");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      setBusy("");
    }
  };

  return (
    <section className={`invite${cancelled ? " is-cancelled" : ""}`}>
      <div className="invite-icon"><CalendarDays size={20} strokeWidth={1.6} /></div>
      <div className="invite-main">
        <small>{cancelled ? "Cancelled event" : invite.method === "REPLY" ? "Reply to your invitation" : "Invitation"}</small>
        <h3>{invite.summary || "(no title)"}</h3>
        <p>{inviteWhen(invite.start, invite.end, invite.timezone)}</p>
        {invite.location && <p className="invite-where"><MapPin size={13} />{invite.location}</p>}
        {(invite.organizerName || invite.organizerEmail) && (
          <p className="invite-who">
            Organised by {invite.organizerName || invite.organizerEmail}
            {invite.attendees > 1 && `, ${invite.attendees} invited`}
          </p>
        )}
        <div className="invite-actions">
          {canAnswer && (
            <>
              <button type="button" className={`btn sm${answered === "accepted" ? " primary" : ""}`} disabled={!!busy} onClick={() => void answer("accepted")}>{busy === "accepted" ? "Sending..." : "Accept"}</button>
              <button type="button" className={`btn sm${answered === "tentative" ? " primary" : ""}`} disabled={!!busy} onClick={() => void answer("tentative")}>{busy === "tentative" ? "Sending..." : "Maybe"}</button>
              <button type="button" className={`btn sm${answered === "declined" ? " primary" : ""}`} disabled={!!busy} onClick={() => void answer("declined")}>{busy === "declined" ? "Sending..." : "Decline"}</button>
            </>
          )}
          {file && !cancelled && (
            <button type="button" className="btn sm ghost" onClick={() => void api.openAttachment(detail.account, detail.folder, detail.uid, file.index).catch((e) => toast(errorText(e), "error"))}>
              <CalendarPlus size={14} />Add to calendar
            </button>
          )}
        </div>
      </div>
    </section>
  );
}

// ---------- printing ----------

/** A plain copy of the message that only shows up on paper. See the print rules in app.css. */
function PrintSheet({ detail }: { detail: MessageDetail }) {
  return createPortal(
    <div className="print-sheet">
      <h1>{detail.subject || "(no subject)"}</h1>
      <table>
        <tbody>
          <tr><th>From</th><td>{detail.from.name ? `${detail.from.name} <${detail.from.email}>` : detail.from.email}</td></tr>
          {detail.to.length > 0 && <tr><th>To</th><td>{detail.to.map((c) => (c.name ? `${c.name} <${c.email}>` : c.email)).join(", ")}</td></tr>}
          {detail.cc.length > 0 && <tr><th>Cc</th><td>{detail.cc.map((c) => (c.name ? `${c.name} <${c.email}>` : c.email)).join(", ")}</td></tr>}
          {detail.date > 0 && <tr><th>Date</th><td>{fullDate(detail.date)}</td></tr>}
          {detail.attachments.length > 0 && <tr><th>Attached</th><td>{detail.attachments.map((a) => a.name).join(", ")}</td></tr>}
        </tbody>
      </table>
      {/* Already sanitised by the Rust side, and scripts cannot run under the app's content policy. */}
      <div className="print-body" dangerouslySetInnerHTML={{ __html: detail.html }} />
    </div>,
    document.body,
  );
}

// ---------- one message ----------

interface LetterProps {
  row: Row;
  /** The newest message of the conversation: shortcuts and the toolbar's Reply act on it. */
  focus: boolean;
  alone: boolean;
  expanded: boolean;
  onToggle: () => void;
}

function Letter({ row, focus, alone, expanded, onToggle }: LetterProps) {
  const s = useMail();
  const account = accountOf(s, row.account);
  const [error, setError] = useState("");
  const [showPeople, setShowPeople] = useState(false);
  const [original, setOriginal] = useState(false);
  const [headers, setHeaders] = useState<string | null>(null);
  const [printing, setPrinting] = useState(false);
  const sender = row.from.email.toLowerCase();
  const trusted = s.settings.trustedSenders.includes(sender);
  const [images, setImages] = useState<boolean | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [fetchingPictures, setFetchingPictures] = useState(false);
  // Pictures handed over one by one report their own progress from inside the message.
  const [pics, setPics] = useState({ left: 0, failed: 0 });
  const [frameAttempt, setFrameAttempt] = useState(0);
  // "On the way" is only worth saying when it lasts; quick pictures should not flash a notice.
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!pics.left) return setSlow(false);
    const timer = window.setTimeout(() => setSlow(true), 600);
    return () => window.clearTimeout(timer);
  }, [pics.left > 0]);
  const lastAttempt = useRef(0);
  const proxy = activeProxy(s);
  const loadImages = images ?? (!s.settings.blockImages || trusted || (!!proxy && s.settings.proxyAutoLoad));
  // A message that was prepared ahead is on screen with the first paint.
  const [detail, setDetail] = useState<MessageDetail | null>(() => (expanded ? ready(row, s.settings, proxy, loadImages) : null));
  const shownRef = useRef<MessageDetail | null>(null);
  shownRef.current = detail;
  const setFocusDetail = s.setDetail;

  useEffect(() => {
    if (!expanded) return;
    let live = true;
    setError("");
    const show = (d: MessageDetail) => {
      if (!live) return;
      setDetail(d);
      if (focus) setFocusDetail(d);
    };
    const viaProxy = loadImages && !!proxy;
    const clean = s.settings.cleanLinks;
    // "Try again" is the only thing that changes `attempt`, and it means: ask again for the
    // pictures that failed.
    const retry = attempt !== lastAttempt.current;
    lastAttempt.current = attempt;

    if (!viaProxy) {
      // Nothing to wait for but the message itself, and a prepared one is already here.
      const key = letterKey(row, loadImages, clean, false);
      const have = recall(key);
      if (have) {
        noteOpened(row, clean);
        show(have);
        setFetchingPictures(false);
        return;
      }
      setFetchingPictures(false);
      api
        .message(row.account, row.folder, row.uid, loadImages, clean, null)
        .then((d) => {
          remember(key, d);
          show(d);
        })
        .catch((e) => live && setError(errorText(e)));
      return () => {
        live = false;
      };
    }

    const fullKey = letterKey(row, true, clean, true);
    const base = pictureBase();
    if (base) {
      // The quick path: the message points at its pictures and the window asks the app for
      // each one, so every picture shows the moment it is here. A version prepared ahead is
      // on screen at once; the call below starts (or restarts) the fetching either way.
      const have = retry ? null : recall(fullKey);
      if (have?.pictureSources) show(have);
      setFetchingPictures(false);
      api
        .message(row.account, row.folder, row.uid, true, clean, proxy, retry, false, 0, base, true)
        .then((d) => {
          remember(fullKey, d);
          show(d);
          if (retry && live) setFrameAttempt(attempt);
        })
        .catch((e) => live && setError(errorText(e)));
      return () => {
        live = false;
      };
    }
    const full = retry ? null : recall(fullKey);
    if (full && !full.pictureSources?.length) {
      noteOpened(row, clean);
      show(full);
      setFetchingPictures(false);
      return;
    }
    setFetchingPictures(true);
    // When this message is already on screen (trying again for missing pictures), keep what
    // is shown instead of blanking the pictures that did arrive.
    const shown = shownRef.current;
    const already = !!shown && shown.uid === row.uid && shown.folder === row.folder && shown.account === row.account;
    // Pictures that come through the VPN or a proxy take a moment. The words do not have to
    // wait for them: show the message first, then swap the pictures in when they arrive.
    const textKey = letterKey(row, false, clean, false);
    const words = recall(textKey);
    if (words) noteOpened(row, clean);
    if (words && !already) show(words);
    const text = words || already
      ? Promise.resolve()
      : api.message(row.account, row.folder, row.uid, false, clean, null).then((d) => {
          remember(textKey, d);
          show(d);
        });
    const load = async () => {
      await text;
      // Each answer carries the pictures that have arrived so far. Keep asking while some are
      // still on their way, so the message fills in picture by picture.
      const began = Date.now();
      for (let round = 0; live && Date.now() - began < 90_000; round++) {
        const d = await api.message(row.account, row.folder, row.uid, true, clean, proxy || null, retry && round === 0);
        show(d);
        if (!d.imagesPending) {
          if (!d.imagesFailed) remember(fullKey, d);
          break;
        }
      }
    };
    load()
      .catch((e) => live && setError(errorText(e)))
      .finally(() => live && setFetchingPictures(false));
    return () => {
      live = false;
    };
  }, [expanded, row.account, row.folder, row.uid, loadImages, s.settings.cleanLinks, proxy, focus, setFocusDetail, attempt]);

  // Keep the store's copy in step: it is what Reply and the keyboard shortcuts work from.
  const published = s.detail;
  useEffect(() => {
    if (focus && detail && published !== detail) setFocusDetail(detail);
  }, [focus, detail, published, setFocusDetail]);

  // Only one message may be laid out for printing at a time.
  useEffect(() => {
    const clear = () => setPrinting(false);
    window.addEventListener("afterprint", clear);
    window.addEventListener("relayinbox:clear-print", clear);
    return () => {
      window.removeEventListener("afterprint", clear);
      window.removeEventListener("relayinbox:clear-print", clear);
    };
  }, []);

  const onLink = async (href: string) => {
    if (href.toLowerCase().startsWith("mailto:")) {
      const to = decodeURIComponent(href.slice(7).split("?")[0]);
      if (account && to) s.compose(newMessage(account, [to]));
      return;
    }
    try {
      // The message shows cleaned links; look up what the sender wrote so the check can show both.
      const report = await api.inspectLink(detail?.privacy.originals?.[href] ?? href);
      if (s.settings.confirmLinks || report.tracked || report.warning) s.setLinkPrompt(report);
      else await openLink(report.cleaned);
    } catch (e) {
      s.toast(errorText(e), "error");
    }
  };

  const print = () => {
    window.dispatchEvent(new Event("relayinbox:clear-print"));
    setPrinting(true);
    // Give React a moment to put the printable copy on the page.
    window.setTimeout(() => void api.print().catch((e) => s.toast(errorText(e), "error")), 80);
  };

  const saveEml = async () => {
    try {
      const name = `${(row.subject || "message").replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").trim().slice(0, 80) || "message"}.eml`;
      const path = isTauri ? await save({ defaultPath: name, title: "Save message", filters: [{ name: "Email message", extensions: ["eml"] }] }) : name;
      if (!path) return;
      await api.saveEml(row.account, row.folder, row.uid, path);
      s.toast("Message saved", "ok");
    } catch (e) {
      s.toast(errorText(e), "error");
    }
  };

  const addContact = async () => {
    try {
      await api.saveContact({ id: 0, name: row.from.name, email: row.from.email, note: "" });
      s.toast(`${displayName(row.from)} added to contacts`, "ok");
    } catch (e) {
      s.toast(errorText(e), "error");
    }
  };

  if (!expanded) {
    return (
      <button type="button" className={`letter-collapsed${row.seen ? "" : " is-unread"}`} onClick={onToggle}>
        <Avatar contact={row.from} size={28} />
        <strong>{displayName(row.from)}</strong>
        <span>{row.preview}</span>
        <time>{listDate(row.date)}</time>
      </button>
    );
  }

  const dark = document.documentElement.dataset.theme === "dark";
  const invert = dark && s.settings.darkMessages && !!detail?.isHtml && !original;
  const menu: MenuItem[] = [
    ...(alone ? [] : [
      { label: "Reply", icon: <CornerUpLeft size={14} />, onSelect: () => account && detail && s.compose(reply(account, detail, false)) },
      { label: "Reply all", icon: <ReplyAll size={14} />, onSelect: () => account && detail && s.compose(reply(account, detail, true)) },
      { label: "Forward", icon: <CornerUpRight size={14} />, onSelect: () => account && detail && s.compose(forward(account, detail)) },
    ]),
    { label: "Print or save as PDF", icon: <Printer size={14} />, divider: !alone, onSelect: print },
    { label: "Save as .eml file", icon: <FileDown size={14} />, onSelect: () => void saveEml() },
    { label: "View headers", icon: <Code2 size={14} />, onSelect: () => void api.headers(row.account, row.folder, row.uid).then(setHeaders).catch((e) => s.toast(errorText(e), "error")) },
    ...(dark && detail?.isHtml && s.settings.darkMessages
      ? [{ label: original ? "Use dark colours" : "Show original colours", icon: <Palette size={14} />, onSelect: () => setOriginal((v) => !v) }]
      : []),
    { label: "Add sender to contacts", icon: <UserPlus size={14} />, divider: true, onSelect: () => void addContact() },
    { label: `Block ${row.from.email}`, icon: <Ban size={14} />, danger: true, onSelect: () => void s.blockSender(row.from.email, row) },
  ];

  return (
    <article className={`letter-card${alone ? " is-alone" : ""}`}>
      <header className="letter-head">
        <Avatar contact={row.from} size={40} />
        <div className="letter-who">
          <div className="letter-from" onClick={alone ? undefined : onToggle} role={alone ? undefined : "button"}>
            <strong>{displayName(row.from)}</strong>
            {row.from.name && <span>{row.from.email}</span>}
          </div>
          <button type="button" className="letter-to" onClick={() => setShowPeople((v) => !v)} aria-expanded={showPeople}>
            to {row.to.length ? row.to.slice(0, 2).map((c) => displayName(c)).join(", ") : "undisclosed recipients"}
            {row.to.length > 2 && ` and ${row.to.length - 2} more`}
            <ChevronDown size={13} className={showPeople ? "flip" : ""} />
          </button>
        </div>
        <time className="letter-date">{fullDate(row.date)}</time>
        <Menu align="right" trigger={(open, toggle) => <IconButton label="Message options" active={open} quiet={open} onClick={toggle}><MoreHorizontal size={16} /></IconButton>} items={menu} />
      </header>

      {showPeople && detail && (
        <div className="letter-details">
          <People label="From" list={[detail.from]} />
          <People label="To" list={detail.to} />
          <People label="Cc" list={detail.cc} />
          <People label="Bcc" list={detail.bcc} />
          <People label="Reply to" list={detail.replyTo} />
        </div>
      )}

      {error ? (
        <div className="letter-error">
          <CircleAlert size={16} />
          <span>{error}</span>
          <button type="button" className="btn sm" onClick={() => setAttempt((n) => n + 1)}>Try again</button>
        </div>
      ) : !detail ? (
        <div className="skeleton in-letter"><i /><i /><i /></div>
      ) : (
        <>
          <div className="letter-strip">
            <PrivacyChip detail={detail} />
            <UnsubscribeButton detail={detail} />
          </div>

          {detail.invite && <InviteCard detail={detail} />}

          {fetchingPictures && detail.privacy.blockedImages > 0 && !detail.imagesLoaded && (
            <div className="notice">
              <ImageOff size={15} />
              <span>Loading pictures through the {s.vpn.connected ? "VPN" : "proxy"}...</span>
            </div>
          )}
          {fetchingPictures && detail.imagesLoaded && (detail.imagesPending ?? 0) > 0 && (
            <div className="notice">
              <ImageOff size={15} />
              <span>{plural(detail.imagesPending ?? 0, "more picture")} on the way through the {s.vpn.connected ? "VPN" : "proxy"}...</span>
            </div>
          )}
          {!fetchingPictures && detail.privacy.blockedImages > 0 && !detail.imagesLoaded && (
            <div className="notice">
              <ImageOff size={15} />
              <span>Remote images are hidden to protect your privacy.</span>
              <button type="button" onClick={() => setImages(true)}>{proxy ? (s.vpn?.connected ? "Show images through the VPN" : "Show images through the proxy") : "Show images"}</button>
              {!trusted && sender && (
                <button
                  type="button"
                  onClick={() => {
                    s.updateSettings({ trustedSenders: [...s.settings.trustedSenders, sender] });
                    setImages(true);
                  }}
                >
                  Always from {row.from.email}
                </button>
              )}
            </div>
          )}

          {slow && pics.left > 0 && (
            <div className="notice">
              <ImageOff size={15} />
              <span>{plural(pics.left, "more picture")} on the way through the {s.vpn.connected ? "VPN" : "proxy"}...</span>
            </div>
          )}
          {!!detail.pictureSources?.length && pics.failed > 0 && pics.left === 0 && (
            <div className="notice">
              <ImageOff size={15} />
              <span>
                {plural(pics.failed, "picture")} did not arrive through the {s.vpn.connected ? "VPN" : "proxy"}. Nothing was fetched any other way.
              </span>
              <button type="button" onClick={() => setAttempt((n) => n + 1)}>Try again</button>
            </div>
          )}

          {detail.imagesProxied && detail.imagesFailed > 0 && !(detail.imagesPending ?? 0) && (
            <div className="notice">
              <ImageOff size={15} />
              <span>
                {plural(detail.imagesFailed, "picture")} did not arrive through the {s.vpn.connected ? "VPN" : "proxy"}. Nothing was fetched any other way.
              </span>
              <button type="button" disabled={fetchingPictures} onClick={() => setAttempt((n) => n + 1)}>{fetchingPictures ? "Trying..." : "Try again"}</button>
            </div>
          )}

          <div className={`letter-body${detail.isHtml ? " is-html" : ""}${invert ? " is-inverted" : ""}`}>
            {/* Proxied pictures arrive embedded, so the frame stays cut off from the network. */}
            <MailFrame
              html={detail.html}
              themed={!detail.isHtml}
              allowRemote={detail.imagesLoaded && !detail.imagesProxied}
              invert={invert}
              onLink={(h) => void onLink(h)}
              pictureBase={detail.pictureSources?.length ? pictureBase() : null}
              onPictures={(left, failed) => setPics((was) => (was.left === left && was.failed === failed ? was : { left, failed }))}
              attempt={frameAttempt}
            />
          </div>

          {detail.attachments.length > 0 && (
            <footer className="attachments">
              <h3>{plural(detail.attachments.length, "attachment")} · {fileSize(detail.attachments.reduce((n, a) => n + a.size, 0))}</h3>
              <div className="attachment-grid">
                {detail.attachments.map((a) => <AttachmentChip key={a.index} a={a} detail={detail} />)}
              </div>
            </footer>
          )}
        </>
      )}

      {headers !== null && (
        <Modal title="Message headers" onClose={() => setHeaders(null)} width={720}>
          <pre className="headers">{headers}</pre>
        </Modal>
      )}
      {printing && detail && <PrintSheet detail={detail} />}
    </article>
  );
}

// ---------- the reading pane ----------

export function Reader({ standalone = false }: { standalone?: boolean }) {
  const s = useMail();
  const thread = s.thread;
  const [expanded, setExpanded] = useState<string[]>([]);

  // A newly opened conversation shows its last message and anything still unread.
  const last = thread[thread.length - 1];
  const lastKey = last ? rowKey(last) : null;
  useEffect(() => {
    const st = useMail.getState();
    setExpanded(st.thread.filter((r, i) => i === st.thread.length - 1 || !r.seen).map(rowKey));
    // Only when another conversation is opened, not when its messages change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s.openKey]);
  // A message that arrives in the open conversation becomes the one in focus.
  useEffect(() => {
    if (lastKey) setExpanded((cur) => (cur.includes(lastKey) ? cur : [...cur, lastKey]));
  }, [lastKey]);

  // The part of the conversation that is in the folder being looked at: what the toolbar acts on.
  const inView = useMemo(() => {
    const conv = visibleConversations(s).find((c) => c.key === s.openKey);
    return conv?.rows ?? [];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s.results, s.messages, s.filter, s.selected, s.openKey, s.settings.conversations]);

  const pool = s.results ?? s.messages;
  const picked = pool.filter((r) => s.selected.includes(rowKey(r)));
  const many = picked.length > 1 && picked.some((r) => !inView.includes(r));

  if (many && !standalone) {
    return (
      <section className="reader reader-empty">
        <div className="empty-art"><Mail size={30} strokeWidth={1.4} /></div>
        <h2>{picked.length} messages selected</h2>
        <p>Use the bar above the list to archive, delete or mark them, or drag them onto a folder.</p>
      </section>
    );
  }

  if (!last || s.openKey === null) {
    return (
      <section className="reader reader-empty">
        <div className="empty-art"><Inbox size={30} strokeWidth={1.4} /></div>
        <h2>Nothing open</h2>
        <p>Pick a message from the list, or press <kbd>C</kbd> to write one.</p>
      </section>
    );
  }

  const account = accountOf(s, last.account);
  const folders = s.foldersBy[last.account] ?? [];
  const acts = inView.length ? inView : [last];
  const here = folders.find((f) => f.path === acts[0].folder);
  const isDraft = here?.kind === "drafts";
  const detail = s.detail && s.detail.uid === last.uid && s.detail.folder === last.folder ? s.detail : null;
  const flagged = acts.some((r) => r.flagged);
  // The same order as the sidebar: the built-in folders first, then your own by name.
  const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
  const rank = (f: { kind: string }) => ["inbox", "archive", "spam", "trash"].indexOf(f.kind) + 1 || 9;
  const moveTargets = folders
    .filter((f) => f.path !== acts[0].folder && !["label", "starred", "all", "drafts", "sent", "other"].includes(f.kind))
    .sort((a, b) => rank(a) - rank(b) || byName(a, b));
  const labels = folders.filter((f) => f.kind === "label").sort(byName);
  const threadLabels = [...new Set(thread.flatMap((r) => r.labels))];
  const subject = thread[0].subject || last.subject || "(no subject)";

  return (
    <section className={`reader${standalone ? " is-standalone" : ""}`}>
      <div className="reader-bar">
        {!standalone && <span className="only-narrow"><IconButton label="Back to list" onClick={s.closeMessage}><ArrowLeft size={17} /></IconButton></span>}
        {isDraft ? (
          <button type="button" className="btn primary sm" disabled={!detail} onClick={() => account && detail && s.compose(editDraft(account, detail))}><PenLine size={14} />Continue writing</button>
        ) : (
          <>
            <IconButton label="Reply" hint="R" disabled={!detail} onClick={() => account && detail && s.compose(reply(account, detail, false))}><CornerUpLeft size={17} /></IconButton>
            <IconButton label="Reply all" hint="A" disabled={!detail} onClick={() => account && detail && s.compose(reply(account, detail, true))}><ReplyAll size={17} /></IconButton>
            <IconButton label="Forward" hint="F" disabled={!detail} onClick={() => account && detail && s.compose(forward(account, detail))}><CornerUpRight size={17} /></IconButton>
          </>
        )}
        <span className="bar-sep" />
        {here?.kind !== "archive" && !isDraft && <IconButton label="Archive" hint="E" onClick={() => void s.archive(acts)}><Archive size={17} /></IconButton>}
        <IconButton label={here?.kind === "label" ? "Remove this label" : here?.kind === "trash" || here?.kind === "spam" ? "Delete permanently" : "Delete"} hint="Del" onClick={() => void s.trash(acts)}><Trash2 size={17} /></IconButton>
        {!isDraft && here?.name !== "Snoozed" && <SnoozeButton rows={acts} />}
        <Menu
          searchable={moveTargets.length > 8}
          trigger={(open, toggle) => <IconButton label="Move to" active={open} quiet={open} onClick={toggle}><FolderInput size={17} /></IconButton>}
          items={moveTargets.map((f) => ({ label: f.name, onSelect: () => void s.moveRows(acts, { path: f.path, name: f.name }, `Moved to ${f.name}`) }))}
          empty="No other folders"
        />
        <Menu
          searchable={labels.length > 8}
          trigger={(open, toggle) => <IconButton label="Label" active={open} quiet={open} onClick={toggle}><Tag size={17} /></IconButton>}
          items={labels.map((f) => ({
            label: f.name,
            icon: threadLabels.includes(f.name) ? <span className="menu-check">✓</span> : <span />,
            onSelect: () => (threadLabels.includes(f.name) ? void Promise.all(thread.filter((r) => r.labels.includes(f.name)).map((r) => s.removeLabel(r, f.name))) : void s.applyLabel(acts, f)),
          }))}
          empty="Create a label in the sidebar first"
        />
        <div className="spacer" />
        {canPopOut && !standalone && (
          <IconButton label="Open in a new window" onClick={() => void popOutMessage(acts[0]).catch((e) => s.toast(errorText(e), "error"))}><ExternalLink size={16} /></IconButton>
        )}
        <IconButton label={flagged ? "Remove star" : "Star"} hint="S" active={flagged} onClick={() => void s.setFlag(flagged ? acts.filter((r) => r.flagged) : [acts[0]], "flagged", !flagged)}>
          <Star size={17} fill={flagged ? "currentColor" : "none"} />
        </IconButton>
        <Menu
          align="right"
          trigger={(open, toggle) => <IconButton label="More" active={open} quiet={open} onClick={toggle}><MoreHorizontal size={17} /></IconButton>}
          items={[
            { label: "Mark as unread", icon: <Mail size={14} />, hint: "U", onSelect: () => { void s.setFlag(acts, "seen", false); if (!standalone) s.closeMessage(); } },
            { label: here?.kind === "spam" ? "Not spam" : "Mark as spam", icon: <CircleAlert size={14} />, onSelect: () => void s.spam(acts) },
          ]}
        />
      </div>

      <div className="reader-scroll">
        <div className="letter">
          <h1 className="letter-subject">
            {subject}
            {thread.length > 1 && <span className="thread-count">{thread.length}</span>}
          </h1>
          {threadLabels.length > 0 && (
            <div className="letter-labels">
              {threadLabels.map((name) => (
                <LabelChip key={name} name={name} onRemove={() => void Promise.all(thread.filter((r) => r.labels.includes(name)).map((r) => s.removeLabel(r, name)))} />
              ))}
            </div>
          )}

          {thread.map((row) => {
            const key = rowKey(row);
            return (
              <Letter
                key={key}
                row={row}
                focus={key === lastKey}
                alone={thread.length === 1}
                expanded={thread.length === 1 || expanded.includes(key)}
                onToggle={() => setExpanded((cur) => (cur.includes(key) ? cur.filter((k) => k !== key) : [...cur, key]))}
              />
            );
          })}
        </div>
      </div>
    </section>
  );
}

/** Hide a conversation until later. It returns to the inbox as unread at the chosen time. */
function SnoozeButton({ rows }: { rows: Row[] }) {
  const snooze = useMail((s) => s.snooze);
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton label="Snooze" active={open} onClick={() => setOpen(true)}><AlarmClock size={17} /></IconButton>
      {open && (
        <WhenDialog
          title="Snooze until"
          verb="Snooze"
          note="Snoozed mail waits in the Snoozed folder and comes back as unread. Relay Inbox has to be running at that time; if it is not, the mail returns the next time it starts."
          onClose={() => setOpen(false)}
          onPick={(at) => {
            setOpen(false);
            void snooze(rows, at);
          }}
        />
      )}
    </>
  );
}
