import { useState } from "react";
import { Copy, ExternalLink, Link2, Radar, ShieldCheck, ShieldEllipsis, TriangleAlert } from "lucide-react";
import { api, errorText } from "../api";
import { activeProxy, useMail } from "../store";
import { linksUseProxy, openLink } from "../lib/links";
import { isTauri } from "../api";
import { Modal } from "./ui";

/** Shown before a link from a message opens: where it really goes and what was stripped from it. */
export function LinkDialog() {
  const report = useMail((s) => s.linkPrompt);
  const setReport = useMail((s) => s.setLinkPrompt);
  const updateSettings = useMail((s) => s.updateSettings);
  const toast = useMail((s) => s.toast);
  const [resolving, setResolving] = useState(false);
  const [dontAsk, setDontAsk] = useState(false);
  const viaVpn = useMail((st) => !!st.vpn?.connected);
  if (!report) return null;

  const close = () => setReport(null);

  const proxy = activeProxy();
  const canProxy = isTauri && !!proxy && /^https?:/i.test(report.cleaned);
  const proxyFirst = canProxy && linksUseProxy();
  const changed = report.original !== report.cleaned;

  const open = async (how: "browser" | "proxy") => {
    try {
      if (how === "proxy") await openLink(report.cleaned, true);
      else await api.openExternal(report.cleaned);
      if (dontAsk) updateSettings({ confirmLinks: false });
      close();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  const copy = async () => {
    await navigator.clipboard.writeText(report.cleaned);
    toast("Link copied", "ok");
    close();
  };

  const resolve = async () => {
    setResolving(true);
    try {
      setReport(await api.resolveLink(report.cleaned, activeProxy() || null));
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      setResolving(false);
    }
  };

  // Show the domain strongly and the rest quietly, the way a careful reader scans a URL.
  const at = report.host ? report.cleaned.indexOf(report.host) : -1;
  const before = at >= 0 ? report.cleaned.slice(0, at) : "";
  const after = at >= 0 ? report.cleaned.slice(at + report.host.length) : report.cleaned;

  return (
    <Modal
      title="Open this link?"
      onClose={close}
      width={changed ? 600 : 520}
      footer={
        <>
          <button type="button" className="btn ghost" onClick={() => void copy()}><Copy size={14} />Copy link</button>
          <div className="spacer" />
          <button type="button" className="btn" onClick={close}>Cancel</button>
          {canProxy && !proxyFirst && <button type="button" className="btn" onClick={() => void open("proxy")}><ShieldEllipsis size={14} />{viaVpn ? "Open through VPN" : "Open through proxy"}</button>}
          {proxyFirst && <button type="button" className="btn" onClick={() => void open("browser")}><ExternalLink size={14} />Open in browser</button>}
          {proxyFirst
            ? <button type="button" className="btn primary" onClick={() => void open("proxy")} data-autofocus><ShieldEllipsis size={14} />{viaVpn ? "Open through VPN" : "Open through proxy"}</button>
            : <button type="button" className="btn primary" onClick={() => void open("browser")} data-autofocus><ExternalLink size={14} />Open in browser</button>}
        </>
      }
    >
      {changed && <p className="link-caption">Opens</p>}
      <div className="link-url">
        <Link2 size={15} />
        <p>{before}<strong>{report.host}</strong>{after}</p>
      </div>
      {changed && (
        <>
          <p className="link-caption">As written in the message</p>
          <div className="link-url is-original">
            <Link2 size={15} />
            <p>{report.original}</p>
          </div>
        </>
      )}

      {report.warning && <div className="callout warn"><TriangleAlert size={15} /><span>{report.warning}</span></div>}

      {(report.removedParams.length > 0 || report.unwrappedFrom) && (
        <div className="callout good">
          <ShieldCheck size={15} />
          <span>
            {report.unwrappedFrom && <>Skipped the redirect through <code>{report.unwrappedFrom}</code>. </>}
            {report.removedParams.length > 0 && (
              <>Removed {report.removedParams.length === 1 ? "a tracking tag" : `${report.removedParams.length} tracking tags`}: {report.removedParams.slice(0, 6).map((p) => <code key={p}>{p}</code>)}{report.removedParams.length > 6 && " and more"}</>
            )}
          </span>
        </div>
      )}

      {report.tracked && (
        <div className="callout warn">
          <Radar size={15} />
          <span>
            This is a click-tracking link. The real destination is hidden, and opening it tells the sender you clicked.
            <button type="button" className="inline-btn" disabled={resolving} onClick={() => void resolve()}>
              {resolving ? "Looking it up..." : "Find the real destination"}
            </button>
            <small>Looking it up contacts the tracker once, without cookies or your browser's details.</small>
          </span>
        </div>
      )}

      {!report.tracked && !report.warning && (
        <label className="check">
          <input type="checkbox" checked={dontAsk} onChange={(e) => setDontAsk(e.target.checked)} />
          Don't ask for ordinary links. Tracking and suspicious links will still be shown first.
        </label>
      )}
    </Modal>
  );
}
