import { CircleAlert, CircleCheck, Info, Loader2, X } from "lucide-react";
import { useMail } from "../store";

export function Toasts() {
  const toasts = useMail((s) => s.toasts);
  const dismiss = useMail((s) => s.dismissToast);
  // With a message being written, notices keep clear of its Send button and toolbar.
  const writing = useMail((s) => !!s.draft);
  return (
    <div className={`toasts${writing ? " is-beside" : ""}`} aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={`toast is-${t.kind}`}>
          {t.busy ? <Loader2 size={15} className="spin" /> : t.kind === "ok" ? <CircleCheck size={15} /> : t.kind === "error" ? <CircleAlert size={15} /> : <Info size={15} />}
          <span>{t.text}</span>
          {t.action && (
            <button type="button" className="toast-action" onClick={() => { t.action!.run(); dismiss(t.id); }}>{t.action.label}</button>
          )}
          {t.kind === "error" && <button type="button" className="toast-x" aria-label="Dismiss" onClick={() => dismiss(t.id)}><X size={13} /></button>}
        </div>
      ))}
    </div>
  );
}
