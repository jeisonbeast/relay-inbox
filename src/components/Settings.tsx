import { useEffect, useState } from "react";
import { FileStack, Info, Palette, ShieldCheck, Trash2, Users, Workflow, X, ChevronRight } from "lucide-react";
import { forgetLetters } from "../lib/letters";
import { api, errorText, isTauri } from "../api";
import logo from "../assets/logo.svg";
import { activeProxy, useMail } from "../store";
import type { Account, PrivacyTotals, Settings as SettingsType } from "../types";
import { fileSize } from "../lib/format";
import { AccountForm } from "./AccountForm";
import { AccountMark } from "./AccountMark";
import { BuiltInVpn, DockerRunner } from "./Vpn";
import { forgetIcons } from "../lib/icons";
import { Automation } from "./Automation";
import { Modal, Toggle } from "./ui";
import { useUpdater } from "./Updater";

type Tab = "general" | "privacy" | "automation" | "templates" | "accounts" | "about";

let startTab: Tab = "general";
/** Make the settings window open on a given tab the next time it is shown. */
export function openSettingsAt(tab: Tab) {
  startTab = tab;
}

const TABS: { id: Tab; label: string; icon: typeof Info }[] = [
  { id: "general", label: "General", icon: Palette },
  { id: "privacy", label: "Privacy", icon: ShieldCheck },
  { id: "automation", label: "Rules & away", icon: Workflow },
  { id: "templates", label: "Templates", icon: FileStack },
  { id: "accounts", label: "Accounts", icon: Users },
  { id: "about", label: "About", icon: Info },
];

const REPO = "https://github.com/jeisonbeast/relay-inbox";

function Item({ title, text, children }: { title: string; text?: string; children: React.ReactNode }) {
  return (
    <div className="setting">
      <div>
        <strong>{title}</strong>
        {text && <p>{text}</p>}
      </div>
      <div className="setting-control">{children}</div>
    </div>
  );
}

function Segmented<T extends string>({ value, options, onChange }: { value: T; options: { id: T; label: string }[]; onChange: (v: T) => void }) {
  return (
    <div className="segmented" role="radiogroup">
      {options.map((o) => (
        <button key={o.id} type="button" role="radio" aria-checked={value === o.id} className={value === o.id ? "is-on" : ""} onClick={() => onChange(o.id)}>{o.label}</button>
      ))}
    </div>
  );
}

/** "Start when I sign in" lives in the operating system, not in our settings file. */
function useAutostart() {
  const toast = useMail((s) => s.toast);
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (!isTauri) return;
    void import("@tauri-apps/plugin-autostart").then((m) => m.isEnabled()).then(setOn).catch(() => {});
  }, []);
  const change = async (value: boolean) => {
    if (!isTauri) return;
    try {
      const m = await import("@tauri-apps/plugin-autostart");
      await (value ? m.enable() : m.disable());
      setOn(value);
    } catch (e) {
      toast(errorText(e), "error");
    }
  };
  return [on, change] as const;
}

function General() {
  const settings = useMail((s) => s.settings);
  const update = useMail((s) => s.updateSettings);
  const [autostart, setAutostart] = useAutostart();
  return (
    <>
      <h3>Appearance</h3>
      <Item title="Theme">
        <Segmented<SettingsType["theme"]> value={settings.theme} onChange={(theme) => update({ theme })} options={[{ id: "system", label: "System" }, { id: "light", label: "Light" }, { id: "dark", label: "Dark" }]} />
      </Item>
      <Item title="Accent colour">
        <div className="swatches" role="radiogroup" aria-label="Accent colour">
          {([["ember", "Orange", "#c8451c"], ["blue", "Blue", "#2c6bed"]] as const).map(([id, label, color]) => (
            <button key={id} type="button" role="radio" aria-checked={settings.accent === id} className={settings.accent === id ? "is-on" : ""} onClick={() => update({ accent: id })}>
              <i style={{ background: color }} />{label}
            </button>
          ))}
        </div>
      </Item>
      <Item title="List density">
        <Segmented<SettingsType["density"]> value={settings.density} onChange={(density) => update({ density })} options={[{ id: "comfortable", label: "Comfortable" }, { id: "compact", label: "Compact" }]} />
      </Item>

      <Item title="Dark mode for messages" text="Recolour light emails to match the dark theme. You can switch a single message back from its menu.">
        <Toggle label="Dark mode for messages" checked={settings.darkMessages} onChange={(darkMessages) => update({ darkMessages })} />
      </Item>

      <h3>Mail</h3>
      <Item title="Group replies into conversations" text="Show a message and its replies as one row, including the replies you sent.">
        <Toggle label="Conversations" checked={settings.conversations} onChange={(conversations) => update({ conversations })} />
      </Item>
      <Item title="Mark messages as read when opened">
        <Toggle label="Mark as read when opened" checked={settings.markReadOnOpen} onChange={(markReadOnOpen) => update({ markReadOnOpen })} />
      </Item>
      <Item title="Check for new mail" text="New mail in your inbox arrives straight away. This is how often everything else is refreshed.">
        <select className="field sm" value={settings.pollSeconds} onChange={(e) => update({ pollSeconds: Number(e.target.value) })}>
          <option value={30}>Every 30 seconds</option>
          <option value={60}>Every minute</option>
          <option value={300}>Every 5 minutes</option>
          <option value={900}>Every 15 minutes</option>
          <option value={0}>Only when I refresh</option>
        </select>
      </Item>
      <Item title="Desktop notifications" text="Show a notification when new mail arrives in an inbox.">
        <Toggle label="Desktop notifications" checked={settings.notifications} onChange={(notifications) => update({ notifications })} />
      </Item>
      <Item title="Undo send" text="How long a message waits before it actually leaves.">
        <select className="field sm" value={settings.undoSeconds} onChange={(e) => update({ undoSeconds: Number(e.target.value) })}>
          <option value={0}>Off</option>
          <option value={5}>5 seconds</option>
          <option value={10}>10 seconds</option>
          <option value={20}>20 seconds</option>
        </select>
      </Item>

      <h3>Background</h3>
      <Item title="Keep running when the window is closed" text="Relay Inbox stays in the system tray so new mail still reaches you. Quit from the tray icon.">
        <Toggle label="Keep running in the background" checked={settings.closeToTray} onChange={(closeToTray) => update({ closeToTray })} />
      </Item>
      <Item title="Start Relay Inbox when I sign in" text={settings.closeToTray ? "It starts quietly in the tray." : "Turn on the option above to have it start in the tray instead of opening a window."}>
        <Toggle label="Start when I sign in" checked={autostart} onChange={(v) => void setAutostart(v)} />
      </Item>
    </>
  );
}

function Stat({ value, label }: { value: number; label: string }) {
  return (
    <div className="stat">
      <strong>{value.toLocaleString()}</strong>
      <span>{label}</span>
    </div>
  );
}

function Templates() {
  const templates = useMail((s) => s.settings.templates);
  const update = useMail((s) => s.updateSettings);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [name, setName] = useState("");

  const rename = (id: string) => {
    const clean = name.trim().slice(0, 60);
    if (clean) update({ templates: templates.map((t) => (t.id === id ? { ...t, name: clean } : t)) });
    setRenaming(null);
  };

  return (
    <>
      <h3>Templates</h3>
      <p className="muted">Messages you write often. Save one from the composer's template button, then drop it into any new message.</p>
      {templates.length ? (
        <ul className="template-list">
          {templates.map((t) => (
            <li key={t.id}>
              {renaming === t.id ? (
                <input className="field" value={name} autoFocus onChange={(e) => setName(e.target.value)} onBlur={() => rename(t.id)} onKeyDown={(e) => e.key === "Enter" && rename(t.id)} />
              ) : (
                <div>
                  <strong>{t.name}</strong>
                  <small>{t.subject || "No subject"}</small>
                </div>
              )}
              <button type="button" className="btn sm ghost" onClick={() => { setRenaming(t.id); setName(t.name); }}>Rename</button>
              <button type="button" className="btn sm ghost" aria-label={`Delete ${t.name}`} onClick={() => update({ templates: templates.filter((x) => x.id !== t.id) })}><Trash2 size={14} /></button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted empty-note">No templates yet.</p>
      )}
    </>
  );
}

/** Pull what the tunnel needs out of a WireGuard configuration file. */
export function parseWireGuard(text: string) {
  const get = (key: string) => text.match(new RegExp(`^\\s*${key}\\s*=\\s*(.+?)\\s*$`, "im"))?.[1] ?? "";
  const endpoint = get("Endpoint");
  const cut = endpoint.lastIndexOf(":");
  const host = (cut > 0 ? endpoint.slice(0, cut) : endpoint).replace(/^\[|\]$/g, "");
  const port = cut > 0 ? endpoint.slice(cut + 1) : "";
  // The container handles IPv4 addresses; an IPv6 one next to it is left out.
  const addresses = get("Address").split(",").map((a) => a.trim()).filter((a) => a && !a.includes(":")).join(",");
  const out = { privateKey: get("PrivateKey"), publicKey: get("PublicKey"), presharedKey: get("PresharedKey"), addresses, host, port, problem: "" };
  if (!out.privateKey || !out.publicKey) out.problem = "This does not look like a WireGuard configuration: PrivateKey or PublicKey is missing.";
  else if (!addresses) out.problem = "The Address line is missing or has no IPv4 address.";
  else if (!host || !port) out.problem = "The Endpoint line is missing.";
  else if (!/^[0-9.]+$/.test(host) && !host.includes(":")) out.problem = `The server is given by name (${host}). The container needs its IP address: look it up and replace the name in the Endpoint line.`;
  return out;
}

function Privacy() {
  const settings = useMail((s) => s.settings);
  const update = useMail((s) => s.updateSettings);
  const [stats, setStats] = useState<{ allTime: PrivacyTotals; last30: PrivacyTotals } | null>(null);
  const [range, setRange] = useState<"last30" | "allTime">("last30");
  const [proxyText, setProxyText] = useState(settings.imageProxy);
  const proxyOn = useMail((st) => activeProxy(st));
  const [proxyNote, setProxyNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [testing, setTesting] = useState(false);
  const [vpnOpen, setVpnOpen] = useState(false);
  const [vpnUser, setVpnUser] = useState("");
  const [vpnPass, setVpnPass] = useState("");
  const [vpnCountry, setVpnCountry] = useState("Netherlands");
  const [copied, setCopied] = useState(false);
  const [vpnKind, setVpnKind] = useState<"openvpn" | "wireguard">("openvpn");
  const [wgText, setWgText] = useState("");
  const wg = parseWireGuard(wgText);
  // Typed here only to build the command. Nothing in this box is saved or sent anywhere.
  const quoted = (v: string, fallback: string) => `'${(v.trim() || fallback).replace(/'/g, "'\\''")}'`;
  const head = ["docker run -d --name relay-inbox-vpn --restart unless-stopped", "--cap-add=NET_ADMIN --device /dev/net/tun"];
  const tail = ["-e HTTPPROXY=on -p 127.0.0.1:8888:8888", "qmcgaw/gluetun"];
  const secret = vpnKind === "wireguard" ? wg.privateKey : vpnPass.trim();
  const vpnCommand = (vpnKind === "wireguard"
    ? [
        ...head,
        "-e VPN_SERVICE_PROVIDER=custom -e VPN_TYPE=wireguard",
        `-e WIREGUARD_PRIVATE_KEY=${quoted(wg.privateKey, "PRIVATE-KEY")}`,
        `-e WIREGUARD_ADDRESSES=${quoted(wg.addresses, "10.2.0.2/32")}`,
        `-e WIREGUARD_PUBLIC_KEY=${quoted(wg.publicKey, "SERVER-PUBLIC-KEY")}`,
        `-e WIREGUARD_ENDPOINT_IP=${quoted(wg.host, "SERVER-IP")}`,
        `-e WIREGUARD_ENDPOINT_PORT=${quoted(wg.port, "51820")}`,
        ...(wg.presharedKey ? [`-e WIREGUARD_PRESHARED_KEY=${quoted(wg.presharedKey, "")}`] : []),
        ...tail,
      ]
    : [
        ...head,
        "-e VPN_SERVICE_PROVIDER=protonvpn",
        `-e OPENVPN_USER=${quoted(vpnUser, "OPENVPN-USERNAME")}`,
        `-e OPENVPN_PASSWORD=${quoted(vpnPass, "OPENVPN-PASSWORD")}`,
        `-e SERVER_COUNTRIES=${quoted(vpnCountry, "Netherlands")}`,
        ...tail,
      ]
  ).join(" ");
  const vpnEnv: [string, string][] = vpnKind === "wireguard"
    ? [
        ["VPN_SERVICE_PROVIDER", "custom"], ["VPN_TYPE", "wireguard"], ["WIREGUARD_PRIVATE_KEY", wg.privateKey], ["WIREGUARD_ADDRESSES", wg.addresses],
        ["WIREGUARD_PUBLIC_KEY", wg.publicKey], ["WIREGUARD_ENDPOINT_IP", wg.host], ["WIREGUARD_ENDPOINT_PORT", wg.port],
        ...(wg.presharedKey ? [["WIREGUARD_PRESHARED_KEY", wg.presharedKey] as [string, string]] : []),
      ]
    : [["VPN_SERVICE_PROVIDER", "protonvpn"], ["OPENVPN_USER", vpnUser.trim()], ["OPENVPN_PASSWORD", vpnPass.trim()], ["SERVER_COUNTRIES", vpnCountry.trim() || "Netherlands"]];
  const shownCommand = secret ? vpnCommand.replace(quoted(secret, ""), "'••••••••'") : vpnCommand;
  const useVpnProxy = () => {
    setProxyText("http://127.0.0.1:8888");
    setProxyNote(null);
    update({ imageProxy: "http://127.0.0.1:8888" });
  };

  const testProxy = async () => {
    setTesting(true);
    setProxyNote(null);
    update({ imageProxy: proxyText.trim() });
    try {
      const ip = await api.proxyTest(proxyText.trim());
      setProxyNote({ ok: true, text: `Working. Through this proxy the outside world sees ${ip}.` });
    } catch (e) {
      setProxyNote({ ok: false, text: errorText(e) });
    } finally {
      setTesting(false);
    }
  };

  useEffect(() => {
    void api.privacyStats().then(setStats).catch(() => {});
  }, []);
  const totals = stats?.[range];

  return (
    <>
      <div className="stats-head">
        <h3>What Relay Inbox has kept out</h3>
        <Segmented<"last30" | "allTime"> value={range} onChange={setRange} options={[{ id: "last30", label: "Last 30 days" }, { id: "allTime", label: "All time" }]} />
      </div>
      <div className="stats">
        <Stat value={totals?.trackers ?? 0} label="trackers blocked" />
        <Stat value={totals?.links ?? 0} label="links cleaned" />
        <Stat value={totals?.images ?? 0} label="remote images held back" />
        <Stat value={totals?.unsubscribes ?? 0} label="unsubscribes sent" />
      </div>
      <p className="muted stats-note">Counted once per message, the first time you open it{totals ? `, across ${totals.messages.toLocaleString()} messages` : ""}.</p>

      <h3>Tracking protection</h3>
      <Item title="Block tracking pixels" text="Invisible images that report when you open a message are always removed.">
        <span className="always">Always on</span>
      </Item>
      <Item title="Hide remote images until I ask" text="Loading images from the internet reveals your IP address to the sender.">
        <Toggle label="Hide remote images" checked={settings.blockImages} onChange={(blockImages) => update({ blockImages })} />
      </Item>
      <Item title="Clean links" text="Strip tracking tags like utm_source and fbclid, and skip known redirect wrappers.">
        <Toggle label="Clean links" checked={settings.cleanLinks} onChange={(cleanLinks) => update({ cleanLinks })} />
      </Item>
      <Item title="Show where a link goes before opening it" text="Click-tracking and suspicious links are always shown first, whatever this is set to.">
        <Toggle label="Confirm links" checked={settings.confirmLinks} onChange={(confirmLinks) => update({ confirmLinks })} />
      </Item>

      <h3>VPN</h3>
      <BuiltInVpn />

      <h3>Sender pictures</h3>
      <Item title="Show website icons for senders" text="Uses the icon of the sender's website as their picture: a shop's logo instead of initials. Off by default, because fetching an icon tells that website someone looked. It goes through the VPN or proxy when one is on, each site is asked at most once a month, and personal mailboxes such as Gmail are never looked up.">
        <Toggle label="Show website icons for senders" checked={settings.senderIcons} onChange={(senderIcons) => { update({ senderIcons }); if (!senderIcons) void forgetIcons(); }} />
      </Item>

      <h3>Proxy</h3>
      <p className="muted">Instead of the built-in VPN, pictures and private link windows can go through a proxy of your own. Works with HTTP and SOCKS5 proxies. While the built-in VPN is connected, it is used and this is ignored.</p>
      <div className="proxy-row">
        <input
          className="field"
          value={proxyText}
          onChange={(e) => { setProxyText(e.target.value); setProxyNote(null); }}
          onBlur={() => update({ imageProxy: proxyText.trim() })}
          placeholder="socks5://127.0.0.1:1080 or http://user:password@host:3128"
          spellCheck={false}
          autoComplete="off"
        />
        <button type="button" className="btn" disabled={!proxyText.trim() || testing} onClick={() => void testProxy()}>{testing ? "Testing..." : "Test"}</button>
      </div>
      {proxyNote && <p className={proxyNote.ok ? "form-ok" : "form-error"}>{proxyNote.text}</p>}
      <button type="button" className={`disclosure${vpnOpen ? " is-open" : ""}`} onClick={() => setVpnOpen((v) => !v)}>
        <ChevronRight size={14} />Use a Proton VPN OpenVPN login instead (needs Docker)
      </button>
      {vpnOpen && (
        <div className="vpn-help">
          <p>The built-in VPN above takes a WireGuard config and is the easier route. If you only have an OpenVPN username and password, a small Docker container can hold that connection and offer it to Relay Inbox as a proxy. Only pictures in mail and links you open through the proxy use it.</p>
          <Segmented value={vpnKind} onChange={setVpnKind} options={[{ id: "openvpn", label: "Proton VPN login (OpenVPN)" }, { id: "wireguard", label: "WireGuard config" }]} />
          <ol>
            {vpnKind === "openvpn" ? (
              <>
                <li>Sign in at account.protonvpn.com and find the section named OpenVPN / IKEv2 username. That username and password are not your Proton sign-in.</li>
                <li>
                  Fill them in to build the command. They stay in this box and are not saved.
                  <div className="form-pair" style={{ marginTop: 8 }}>
                    <input className="field" value={vpnUser} onChange={(e) => setVpnUser(e.target.value)} placeholder="OpenVPN username" spellCheck={false} autoComplete="off" />
                    <input className="field" type="password" value={vpnPass} onChange={(e) => setVpnPass(e.target.value)} placeholder="OpenVPN password" autoComplete="off" />
                  </div>
                  <input className="field" style={{ marginTop: 8 }} value={vpnCountry} onChange={(e) => setVpnCountry(e.target.value)} placeholder="Country to exit from" spellCheck={false} />
                </li>
              </>
            ) : (
              <>
                <li>Download a WireGuard configuration from your VPN (Proton VPN: account.protonvpn.com, Downloads, WireGuard configuration) or use one from your own server.</li>
                <li>
                  Paste the whole file. It stays in this box and is not saved.
                  <textarea className="field wg-text" rows={6} value={wgText} onChange={(e) => setWgText(e.target.value)} placeholder={"[Interface]\nPrivateKey = ...\nAddress = 10.2.0.2/32\n\n[Peer]\nPublicKey = ...\nEndpoint = 203.0.113.10:51820"} spellCheck={false} autoComplete="off" />
                  {wgText.trim() && wg.problem && <p className="form-error">{wg.problem}</p>}
                  {wgText.trim() && !wg.problem && <p className="form-ok">Read the keys, the address {wg.addresses} and the server {wg.host}:{wg.port}.</p>}
                </li>
              </>
            )}
            <li>
              Start it. Relay Inbox can open a terminal and run it for you, asking before it installs anything. Docker starts the container again by itself after a restart.
              {isTauri && <DockerRunner env={vpnEnv} ready={vpnKind === "wireguard" ? !!wgText.trim() && !wg.problem : !!vpnUser.trim() && !!vpnPass.trim()} />}
              <p className="docker-note">Or run this yourself:</p>
              <pre>{shownCommand}</pre>
              <button type="button" className="btn" disabled={vpnKind === "wireguard" && (!wgText.trim() || !!wg.problem)} onClick={() => void navigator.clipboard.writeText(vpnCommand).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1800); })}>{copied ? "Copied" : "Copy command"}</button>
              <button type="button" className="btn" onClick={useVpnProxy}>Use this proxy</button>
            </li>
            <li>Press Test above. The address it reports should be the VPN's, not yours.</li>
          </ol>
        </div>
      )}
      <Item title="Open links through the VPN or proxy" text="Links open in a private window inside Relay Inbox that goes through the VPN or proxy and keeps no cookies or history, instead of in your browser. The link check offers both either way.">
        <Toggle label="Open links through the proxy" checked={settings.linksThroughProxy && !!proxyOn} onChange={(linksThroughProxy) => update({ linksThroughProxy })} />
      </Item>
      <Item title="Show images automatically when the VPN or proxy is on" text="Senders can still tell that a picture was fetched, just not from where.">
        <Toggle label="Show images automatically through the proxy" checked={settings.proxyAutoLoad && !!proxyOn} onChange={(proxyAutoLoad) => update({ proxyAutoLoad })} />
      </Item>

      <Item
        title="Get pictures ready before you open a message"
        text="Fetches the pictures of the newest messages through the VPN or proxy ahead of time, so they are already there when you open one. A sender can then see that a picture was fetched when the message arrived, but no longer whether or when you read it. Needs the setting above."
      >
        <Toggle
          label="Get pictures ready ahead"
          checked={settings.preloadPictures && settings.proxyAutoLoad && !!proxyOn}
          onChange={(preloadPictures) => update(preloadPictures ? { preloadPictures, proxyAutoLoad: true } : { preloadPictures })}
        />
      </Item>

      <h3>Senders allowed to load images</h3>
      {settings.trustedSenders.length ? (
        <ul className="plain-list">
          {settings.trustedSenders.map((email) => (
            <li key={email}>
              <span>{email}</span>
              <button type="button" aria-label={`Remove ${email}`} onClick={() => update({ trustedSenders: settings.trustedSenders.filter((e) => e !== email) })}><X size={14} /></button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">Nobody yet. Choose "Always from..." on a message to add its sender.</p>
      )}

      <h3>Blocked senders</h3>
      {settings.blockedSenders.length ? (
        <ul className="plain-list">
          {settings.blockedSenders.map((email) => (
            <li key={email}>
              <span>{email}</span>
              <button type="button" aria-label={`Unblock ${email}`} onClick={() => update({ blockedSenders: settings.blockedSenders.filter((e) => e !== email) })}><X size={14} /></button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">Nobody is blocked. Use "Block" in a message's menu.</p>
      )}
      <p className="fineprint">Blocking happens in Relay Inbox: mail from these addresses is moved to Spam when it arrives while the app is running. It does not change the block list in your Proton account.</p>
    </>
  );
}

function Accounts() {
  const accounts = useMail((s) => s.accounts);
  const reloadAccounts = useMail((s) => s.reloadAccounts);
  const toast = useMail((s) => s.toast);
  const [editing, setEditing] = useState<Account | "new" | null>(null);
  const [removing, setRemoving] = useState<Account | null>(null);

  if (editing) {
    return (
      <>
        <h3>{editing === "new" ? "Add account" : `Edit ${editing.name}`}</h3>
        <AccountForm
          account={editing === "new" ? undefined : editing}
          onCancel={() => setEditing(null)}
          onSaved={(a) => {
            setEditing(null);
            void reloadAccounts(a.id);
          }}
        />
      </>
    );
  }

  const remove = async () => {
    if (!removing) return;
    try {
      await api.deleteAccount(removing.id);
      setRemoving(null);
      await reloadAccounts();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  return (
    <>
      <h3>Accounts</h3>
      <ul className="account-list">
        {accounts.map((a) => (
          <li key={a.id}>
            <AccountMark account={a} />
            <div>
              <strong>{a.name}</strong>
              <small>{a.addresses.join(", ")}</small>
            </div>
            <button type="button" className="btn sm" onClick={() => setEditing(a)}>Edit</button>
            <button type="button" className="btn sm ghost" aria-label={`Remove ${a.name}`} onClick={() => setRemoving(a)}><Trash2 size={14} /></button>
          </li>
        ))}
      </ul>
      <button type="button" className="btn" onClick={() => setEditing("new")}>Add another account</button>

      {removing && (
        <Modal
          title={`Remove ${removing.name}?`}
          onClose={() => setRemoving(null)}
          width={420}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setRemoving(null)}>Cancel</button>
              <button type="button" className="btn danger" onClick={() => void remove()}>Remove account</button>
            </>
          }
        >
          <p className="muted">This removes the account and its downloaded mail from Relay Inbox on this computer. Nothing is deleted from Proton.</p>
        </Modal>
      )}
    </>
  );
}

function About() {
  const u = useUpdater();
  const settings = useMail((s) => s.settings);
  const update = useMail((s) => s.updateSettings);
  const setPanel = useMail((s) => s.setPanel);
  const toast = useMail((s) => s.toast);
  const [stats, setStats] = useState<{ messages: number; bytes: number } | null>(null);

  useEffect(() => {
    void api.cacheStats().then(setStats).catch(() => {});
  }, []);

  const status =
    u.status === "checking" ? "Checking..."
    : u.status === "current" ? "You are on the latest version."
    : u.status === "available" ? `Version ${u.version} is available.`
    : u.status === "error" ? u.error
    : "";

  const clear = async () => {
    try {
      await api.clearCache();
      forgetLetters();
      setStats({ messages: 0, bytes: 0 });
      toast("Downloaded mail cleared. It will be fetched again from the server.", "ok");
      void useMail.getState().sync();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  return (
    <>
      <div className="about">
        <img className="brand-mark lg" src={logo} alt="" />
        <div>
          <strong>Relay Inbox</strong>
          <small>Version {u.appVersion}</small>
        </div>
      </div>

      <h3>Updates</h3>
      <Item title="Check for updates automatically" text="Relay Inbox looks for a new release on GitHub when it starts.">
        <Toggle label="Automatic update checks" checked={settings.autoCheckUpdates} onChange={(autoCheckUpdates) => update({ autoCheckUpdates })} />
      </Item>
      <div className="button-row">
        <button type="button" className="btn" disabled={u.status === "checking"} onClick={() => (u.status === "available" ? u.setDialog(true) : void u.check(false))}>
          {u.status === "available" ? "Update now" : "Check for updates"}
        </button>
        <button type="button" className="btn ghost" onClick={() => setPanel("whats-new")}>What's new</button>
        {status && <span className="muted">{status}</span>}
      </div>

      <h3>Storage</h3>
      <Item
        title="Downloaded mail"
        text={stats ? `${stats.messages.toLocaleString()} messages listed, ${fileSize(stats.bytes)} of message content kept on this computer for quick opening.` : "Calculating..."}
      >
        <button type="button" className="btn sm" onClick={() => void clear()}>Clear</button>
      </Item>

      <h3>Project</h3>
      <div className="button-row">
        <button type="button" className="btn ghost" onClick={() => void api.openExternal(REPO)}>Source code</button>
        <button type="button" className="btn ghost" onClick={() => void api.openExternal(`${REPO}/issues`)}>Report a problem</button>
        <button type="button" className="btn ghost" onClick={() => setPanel("shortcuts")}>Keyboard shortcuts</button>
      </div>
      <p className="fineprint">Relay Inbox is an independent project and is not affiliated with Proton AG. Proton Mail and Proton Mail Bridge are trademarks of Proton AG.</p>
    </>
  );
}

export function Settings() {
  const setPanel = useMail((s) => s.setPanel);
  const [tab, setTab] = useState<Tab>(() => {
    const first = startTab;
    startTab = "general";
    return first;
  });
  return (
    <Modal onClose={() => setPanel(null)} width={760} className="settings">
      <nav className="settings-nav">
        <h2>Settings</h2>
        {TABS.map((t) => (
          <button key={t.id} type="button" className={tab === t.id ? "is-on" : ""} onClick={() => setTab(t.id)}>
            <t.icon size={15} />{t.label}
          </button>
        ))}
      </nav>
      <div className="settings-page">
        <button type="button" className="icon-btn settings-close" aria-label="Close" onClick={() => setPanel(null)}><X size={16} /></button>
        {tab === "general" && <General />}
        {tab === "privacy" && <Privacy />}
        {tab === "automation" && <Automation />}
        {tab === "templates" && <Templates />}
        {tab === "accounts" && <Accounts />}
        {tab === "about" && <About />}
      </div>
    </Modal>
  );
}

const SHORTCUTS: [string, string][] = [
  ["C", "New message"], ["R", "Reply"], ["A", "Reply all"], ["F", "Forward"],
  ["J / ↓", "Next message"], ["K / ↑", "Previous message"], ["E", "Archive"], ["Del", "Delete"],
  ["S", "Star"], ["U", "Mark as unread"], ["/", "Search"], ["F5", "Refresh"],
  ["Shift + click", "Select a range"], ["Ctrl + click", "Add to selection"],
  ["Ctrl + Enter", "Send"], ["Esc", "Close message or dialog"], ["Ctrl + ,", "Settings"], ["?", "This list"],
];

export function Shortcuts() {
  const setPanel = useMail((s) => s.setPanel);
  return (
    <Modal title="Keyboard shortcuts" onClose={() => setPanel(null)} width={520}>
      <dl className="shortcuts">
        {SHORTCUTS.map(([key, what]) => (
          <div key={key}><dt><kbd>{key}</kbd></dt><dd>{what}</dd></div>
        ))}
      </dl>
    </Modal>
  );
}
