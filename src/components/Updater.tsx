import { create } from "zustand";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import type { Update } from "@tauri-apps/plugin-updater";
import { ArrowDownToLine, Sparkles } from "lucide-react";
import { errorText, isTauri } from "../api";
import { notesFor, releases } from "../lib/changelog";
import { useMail } from "../store";
import { Modal, Notes } from "./ui";

type Status = "idle" | "checking" | "current" | "available" | "downloading" | "installed" | "error";

interface UpdaterState {
  status: Status;
  appVersion: string;
  version: string;
  notes: string;
  progress: number;
  error: string;
  dialog: boolean;
  setDialog: (open: boolean) => void;
  loadVersion: () => Promise<string>;
  check: (quiet: boolean) => Promise<void>;
  install: () => Promise<void>;
}

// The handle from the updater plugin is not serialisable, so it lives outside the store.
let pending: Update | null = null;

export const useUpdater = create<UpdaterState>((set, get) => ({
  status: "idle",
  appVersion: "",
  version: "",
  notes: "",
  progress: 0,
  error: "",
  dialog: false,

  setDialog(dialog) {
    set({ dialog });
  },

  async loadVersion() {
    const appVersion = isTauri ? await getVersion() : (releases[0]?.version ?? "0.0.0");
    set({ appVersion });
    return appVersion;
  },

  async check(quiet) {
    if (!isTauri || get().status === "downloading") return;
    set({ status: "checking", error: "" });
    try {
      const update = await check();
      if (!update) return set({ status: "current" });
      pending = update;
      set({ status: "available", version: update.version, notes: update.body?.trim() || notesFor(update.version)?.body || "" });
      if (!quiet) set({ dialog: true });
    } catch (e) {
      // A failed background check is not worth interrupting anyone for.
      set(quiet ? { status: "idle" } : { status: "error", error: errorText(e) });
    }
  },

  async install() {
    if (!pending) return;
    set({ status: "downloading", progress: 0 });
    try {
      let total = 0;
      let got = 0;
      await pending.downloadAndInstall((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? 0;
        if (event.event === "Progress") {
          got += event.data.chunkLength;
          if (total) set({ progress: Math.min(100, Math.round((got / total) * 100)) });
        }
      });
      set({ status: "installed", progress: 100 });
      await relaunch();
    } catch (e) {
      set({ status: "error", error: errorText(e) });
    }
  },
}));

/** Quiet card at the bottom of the sidebar when a new version is waiting. */
export function UpdateCard() {
  const status = useUpdater((s) => s.status);
  const version = useUpdater((s) => s.version);
  const progress = useUpdater((s) => s.progress);
  const setDialog = useUpdater((s) => s.setDialog);
  if (status !== "available" && status !== "downloading" && status !== "installed") return null;
  return (
    <button type="button" className="update-card" onClick={() => setDialog(true)}>
      <ArrowDownToLine size={15} />
      <span>
        <strong>{status === "available" ? `Version ${version} is ready` : status === "installed" ? "Restarting..." : `Downloading ${progress}%`}</strong>
        <small>{status === "available" ? "See what's new and update" : "Relay Inbox restarts when it is done"}</small>
      </span>
    </button>
  );
}

export function UpdateDialog() {
  const u = useUpdater();
  if (!u.dialog) return null;
  const working = u.status === "downloading" || u.status === "installed";

  return (
    <Modal
      title={u.status === "error" ? "Update problem" : `Relay Inbox ${u.version} is available`}
      onClose={() => u.setDialog(false)}
      width={500}
      footer={
        u.status === "error" ? (
          <button type="button" className="btn" onClick={() => u.setDialog(false)}>Close</button>
        ) : (
          <>
            <button type="button" className="btn" onClick={() => u.setDialog(false)} disabled={working}>Later</button>
            <button type="button" className="btn primary" onClick={() => void u.install()} disabled={working} data-autofocus>
              {working ? `Downloading ${u.progress}%` : "Update and restart"}
            </button>
          </>
        )
      }
    >
      {u.status === "error" ? (
        <p className="muted">{u.error}</p>
      ) : (
        <>
          <p className="muted">You have {u.appVersion}. Updating takes a few seconds and your mail stays where it is.</p>
          {u.notes ? <Notes text={u.notes} /> : <p className="muted">Bug fixes and small improvements.</p>}
          {working && <div className="progress"><i style={{ width: `${u.progress}%` }} /></div>}
        </>
      )}
    </Modal>
  );
}

/** Shown once after the app has updated itself, and from Settings > About. */
export function WhatsNew() {
  const appVersion = useUpdater((s) => s.appVersion);
  const setPanel = useMail((s) => s.setPanel);
  const current = notesFor(appVersion);
  const older = releases.filter((r) => r.version !== appVersion).slice(0, 4);

  return (
    <Modal
      onClose={() => setPanel(null)}
      width={520}
      className="whats-new"
      footer={<button type="button" className="btn primary" onClick={() => setPanel(null)} data-autofocus>Got it</button>}
    >
      <div className="whats-new-head">
        <span><Sparkles size={18} /></span>
        <div>
          <h2>What's new in {appVersion}</h2>
          {current?.date && <small>{current.date}</small>}
        </div>
      </div>
      {current ? <Notes text={current.body} /> : <p className="muted">Bug fixes and small improvements.</p>}
      {older.length > 0 && (
        <details className="older">
          <summary>Earlier versions</summary>
          {older.map((r) => (
            <section key={r.version}>
              <h3>{r.version} <small>{r.date}</small></h3>
              <Notes text={r.body} />
            </section>
          ))}
        </details>
      )}
    </Modal>
  );
}
