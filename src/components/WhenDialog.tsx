import { useState } from "react";
import { inputValue, whenOptions } from "../lib/when";
import { Modal } from "./ui";

interface Props {
  title: string;
  /** Word on the button for a hand-picked time: "Snooze" or "Schedule". */
  verb: string;
  note?: string;
  onPick: (at: number) => void;
  onClose: () => void;
}

/** Pick a moment: a few sensible presets, or any date and time. */
export function WhenDialog({ title, verb, note, onPick, onClose }: Props) {
  const [custom, setCustom] = useState(() => inputValue(new Date(Date.now() + 24 * 3600_000)));
  const chosen = new Date(custom).getTime();
  const valid = Number.isFinite(chosen) && chosen > Date.now() + 30_000;
  return (
    <Modal title={title} onClose={onClose} width={380}>
      <div className="when-list">
        {whenOptions().map((o) => (
          <button key={o.label} type="button" onClick={() => onPick(o.at)}>
            <span>{o.label}</span>
            <small>{o.hint}</small>
          </button>
        ))}
      </div>
      <div className="when-custom">
        <input className="field" type="datetime-local" value={custom} min={inputValue(new Date())} onChange={(e) => setCustom(e.target.value)} aria-label="Date and time" />
        <button type="button" className="btn primary" disabled={!valid} onClick={() => onPick(Math.floor(chosen / 1000))}>{verb}</button>
      </div>
      {note && <p className="when-note">{note}</p>}
    </Modal>
  );
}
