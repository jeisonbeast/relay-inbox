import { useEffect, useState } from "react";
import { ShieldCheck, ShieldOff } from "lucide-react";
import { api, errorText } from "../api";
import { activeProxy, useMail } from "../store";
import { Toggle } from "./ui";
import type { SpeedReport } from "../types";

/** The WireGuard tunnel that runs inside the app: paste a config, connect, done. */
export function BuiltInVpn() {
  const vpn = useMail((s) => s.vpn);
  const auto = useMail((s) => s.settings.vpnAutoConnect);
  const update = useMail((s) => s.updateSettings);
  const refresh = useMail((s) => s.refreshVpn);
  const connect = useMail((s) => s.connectVpn);
  const disconnect = useMail((s) => s.disconnectVpn);
  const [text, setText] = useState("");
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [seenAs, setSeenAs] = useState("");

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Once connected, show the address the outside world sees, which is the proof it works.
  useEffect(() => {
    setSeenAs("");
    if (!vpn.connected) return;
    let live = true;
    void api.proxyTest(activeProxy()).then((ip) => live && setSeenAs(ip)).catch(() => {});
    return () => {
      live = false;
    };
  }, [vpn.connected, vpn.port]);

  const run = async (config?: string) => {
    setBusy(true);
    setError("");
    try {
      await connect(config);
      setText("");
      setEditing(false);
      // A tunnel someone set up is one they expect to find on next time too.
      if (config) update({ vpnAutoConnect: true });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const stop = async (forget = false) => {
    setBusy(true);
    setError("");
    try {
      await disconnect(forget);
      if (forget) update({ vpnAutoConnect: false });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const [speed, setSpeed] = useState<SpeedReport | null>(null);
  const [testing, setTesting] = useState(false);
  const [speedError, setSpeedError] = useState("");
  const measure = async () => {
    setTesting(true);
    setSpeedError("");
    try {
      setSpeed(await api.proxySpeed(`socks5://127.0.0.1:${vpn.port}`));
    } catch (e) {
      setSpeed(null);
      setSpeedError(errorText(e));
    } finally {
      setTesting(false);
    }
  };

  const showForm = editing || !vpn.hasConfig;
  return (
    <div className="vpn-box">
      <div className={`vpn-state${vpn.connected ? " is-on" : ""}`}>
        {vpn.connected ? <ShieldCheck size={18} /> : <ShieldOff size={18} />}
        <div>
          <strong>{vpn.connected ? "Connected" : busy ? "Connecting..." : vpn.hasConfig ? "Not connected" : "Not set up"}</strong>
          <small>
            {vpn.connected
              ? `Pictures, sender icons and private link windows go through ${vpn.server}${seenAs ? `. Websites see ${seenAs}.` : "."}`
              : auto && vpn.hasConfig
                ? "Pictures and private link windows are held back until the VPN is connected, so nothing goes out without it."
                : "Runs inside Relay Inbox. No Docker, no administrator rights, and the rest of your computer is not affected."}
          </small>
        </div>
        {vpn.hasConfig && (
          <button type="button" className={`btn${vpn.connected ? "" : " primary"}`} disabled={busy} onClick={() => void (vpn.connected ? stop() : run())}>
            {vpn.connected ? "Disconnect" : "Connect"}
          </button>
        )}
      </div>

      {vpn.connected && (
        <div className="vpn-speed">
          <button type="button" className="btn ghost" disabled={testing} onClick={() => void measure()}>{testing ? "Measuring..." : "Test speed"}</button>
          {speed && (
            <span>
              First connection to a site {(speed.firstMs / 1000).toFixed(2)} s · round trip {speed.roundTripMs} ms · download {speed.mbps.toFixed(1)} Mbit/s
            </span>
          )}
          {speedError && <span className="form-error">{speedError}</span>}
        </div>
      )}

      {showForm && (
        <div className="vpn-form">
          <p>
            Download a WireGuard configuration from your VPN and paste the whole file here. For Proton VPN: sign in at account.protonvpn.com, open Downloads, and create one under WireGuard configuration. The config holds a private key, so it is kept in your system keychain, not in a file.
          </p>
          <textarea className="field wg-text" rows={9} value={text} onChange={(e) => { setText(e.target.value); setError(""); }} placeholder={"[Interface]\nPrivateKey = ...\nAddress = 10.2.0.2/32\nDNS = 10.2.0.1\n\n[Peer]\nPublicKey = ...\nAllowedIPs = 0.0.0.0/0\nEndpoint = 203.0.113.10:51820"} spellCheck={false} autoComplete="off" />
          <div className="row-actions">
            <button type="button" className="btn primary" disabled={busy || !text.trim()} onClick={() => void run(text)}>{busy ? "Connecting..." : "Save and connect"}</button>
            {vpn.hasConfig && <button type="button" className="btn ghost" onClick={() => { setEditing(false); setText(""); setError(""); }}>Cancel</button>}
          </div>
        </div>
      )}
      {error && <p className="form-error">{error}</p>}

      {vpn.hasConfig && !showForm && (
        <>
          <div className="setting">
            <div>
              <strong>Connect when Relay Inbox starts</strong>
              <p>While this is on and the VPN is down, pictures and private link windows wait instead of going out directly.</p>
            </div>
            <div className="setting-control"><Toggle label="Connect the VPN at start" checked={auto} onChange={(vpnAutoConnect) => update({ vpnAutoConnect })} /></div>
          </div>
          <div className="row-actions">
            <button type="button" className="btn ghost" disabled={busy} onClick={() => setEditing(true)}>Use a different config</button>
            <button type="button" className="btn ghost" disabled={busy} onClick={() => void stop(true)}>Remove the config</button>
          </div>
        </>
      )}
    </div>
  );
}

/** Whether Docker is there for the container route, and a button that runs the setup in a terminal. */
export function DockerRunner({ env, ready }: { env: [string, string][]; ready: boolean }) {
  const toast = useMail((s) => s.toast);
  const [status, setStatus] = useState<"missing" | "stopped" | "ready" | "">("");
  const check = () => void api.dockerStatus().then(setStatus).catch(() => setStatus(""));
  useEffect(check, []);

  const run = async () => {
    try {
      await api.vpnTerminal(env);
      toast("A terminal window is open. Follow what it asks, then come back and press Use this proxy.", "info", { ttl: 9000 });
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  return (
    <div className="docker-run">
      <p className={status === "ready" ? "form-ok" : "docker-note"}>
        {status === "ready" && "Docker is installed and running."}
        {status === "stopped" && "Docker is installed but not running. Start Docker Desktop first, or press the button and the terminal will wait for it."}
        {status === "missing" && "Docker is not installed on this computer. That is why a pasted command says \"docker was not found\". The terminal will offer to install it, or use the built-in WireGuard VPN above, which needs no Docker."}
      </p>
      <div className="row-actions">
        <button type="button" className="btn primary" disabled={!ready} onClick={() => void run()}>Run in a terminal</button>
        <button type="button" className="btn ghost" onClick={check}>Check Docker again</button>
      </div>
    </div>
  );
}
