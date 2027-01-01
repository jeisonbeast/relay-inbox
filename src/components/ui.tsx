import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { X } from "lucide-react";
import type { Contact } from "../types";
import { avatarHue, initials } from "../lib/format";
import { useSenderIcon } from "../lib/icons";

export function Avatar({ contact, size = 36 }: { contact: Contact; size?: number }) {
  const icon = useSenderIcon(contact.email);
  const [broken, setBroken] = useState(false);
  if (icon && !broken) {
    return <img className="avatar is-icon" style={{ width: size, height: size }} src={icon} alt="" aria-hidden draggable={false} onError={() => setBroken(true)} />;
  }
  return (
    <span
      className="avatar"
      style={{ width: size, height: size, fontSize: Math.round(size * 0.38), ["--hue" as string]: avatarHue(contact) }}
      aria-hidden
    >
      {initials(contact)}
    </span>
  );
}

interface IconButtonProps {
  label: string;
  onClick?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  children: ReactNode;
  active?: boolean;
  disabled?: boolean;
  hint?: string;
  /** No tooltip for now. */
  quiet?: boolean;
}

export function IconButton({ label, onClick, children, active, disabled, hint, quiet }: IconButtonProps) {
  return (
    <button
      type="button"
      className={`icon-btn${active ? " is-active" : ""}`}
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      // While its menu is open the label would only sit on top of it.
      data-tip={quiet ? undefined : hint ? `${label} (${hint})` : label}
    >
      {children}
    </button>
  );
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label} className={`toggle${checked ? " is-on" : ""}`} onClick={() => onChange(!checked)}>
      <span />
    </button>
  );
}

interface ModalProps {
  title?: string;
  onClose: () => void;
  children: ReactNode;
  width?: number;
  footer?: ReactNode;
  className?: string;
}

export function Modal({ title, onClose, children, width = 480, footer, className = "" }: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    // Move focus into the dialog so keyboard users are not left behind it.
    ref.current?.querySelector<HTMLElement>("[data-autofocus], input, button.primary")?.focus();
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={`modal ${className}`} style={{ width }} role="dialog" aria-modal aria-label={title} ref={ref}>
        {title && (
          <header className="modal-head">
            <h2>{title}</h2>
            <IconButton label="Close" onClick={onClose}><X size={16} /></IconButton>
          </header>
        )}
        <div className="modal-body">{children}</div>
        {footer && <footer className="modal-foot">{footer}</footer>}
      </div>
    </div>
  );
}

export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  danger?: boolean;
  divider?: boolean;
  hint?: string;
}

interface MenuProps {
  trigger: (open: boolean, toggle: (e: React.MouseEvent) => void) => ReactNode;
  items: MenuItem[];
  align?: "left" | "right";
  searchable?: boolean;
  empty?: string;
}

/** Small dropdown. Flips upwards when there is no room below. */
export function Menu({ trigger, items, align = "left", searchable, empty }: MenuProps) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const [up, setUp] = useState(false);
  // The item the keyboard is on. -1 until an arrow key or the filter puts it somewhere.
  const [cursor, setCursor] = useState(-1);
  const wrap = useRef<HTMLSpanElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      } else {
        keys.current(e);
      }
    };
    document.addEventListener("mousedown", away);
    window.addEventListener("keydown", esc, true);
    return () => {
      document.removeEventListener("mousedown", away);
      window.removeEventListener("keydown", esc, true);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (!open || !list.current) return;
    const box = list.current.getBoundingClientRect();
    setUp(box.bottom > window.innerHeight - 8 && box.top > box.height);
  }, [open]);

  const shown = filter ? items.filter((i) => i.label.toLowerCase().includes(filter.toLowerCase())) : items;

  // Arrow keys walk the list and Enter picks: with the filter, typing a few letters and
  // pressing Enter is the quick way to a folder.
  keys.current = (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!shown.length) return;
      e.preventDefault();
      e.stopPropagation();
      setCursor((c) => (e.key === "ArrowDown" ? (c + 1) % shown.length : (c <= 0 ? shown.length : c) - 1));
    } else if (e.key === "Enter") {
      const item = shown[cursor >= 0 ? cursor : filter && shown.length ? 0 : -1];
      if (!item) return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      item.onSelect();
    }
  };

  useEffect(() => {
    if (cursor >= 0) list.current?.querySelector(".menu-item.is-on")?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  return (
    <span className="menu-wrap" ref={wrap}>
      {trigger(open, (e) => {
        e.stopPropagation();
        setFilter("");
        setCursor(-1);
        setUp(false);
        setOpen((o) => !o);
      })}
      {open && (
        <div className={`menu menu-${align}${up ? " menu-up" : ""}`} role="menu" ref={list}>
          {searchable && (
            <input className="menu-filter" placeholder="Filter" value={filter} onChange={(e) => { setFilter(e.target.value); setCursor(e.target.value ? 0 : -1); }} autoFocus />
          )}
          <div className="menu-scroll">
            {shown.map((item, i) => (
              <div key={`${item.label}-${i}`}>
                {item.divider && <div className="menu-divider" />}
                <button
                  type="button"
                  role="menuitem"
                  className={`menu-item${item.danger ? " is-danger" : ""}${i === cursor ? " is-on" : ""}`}
                  onClick={() => {
                    setOpen(false);
                    item.onSelect();
                  }}
                >
                  {item.icon && <span className="menu-icon">{item.icon}</span>}
                  <span className="menu-label">{item.label}</span>
                  {item.hint && <kbd>{item.hint}</kbd>}
                </button>
              </div>
            ))}
            {!shown.length && <div className="menu-empty">{empty ?? "Nothing here"}</div>}
          </div>
        </div>
      )}
    </span>
  );
}

/** Just enough Markdown for release notes: headings, bullets, bold and inline code. */
export function Notes({ text }: { text: string }) {
  const inline = (s: string, key: number) => {
    const parts = s.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean);
    return (
      <span key={key}>
        {parts.map((p, i) =>
          p.startsWith("**") ? <strong key={i}>{p.slice(2, -2)}</strong> : p.startsWith("`") ? <code key={i}>{p.slice(1, -1)}</code> : p,
        )}
      </span>
    );
  };
  const blocks: ReactNode[] = [];
  let bullets: string[] = [];
  const flush = () => {
    if (bullets.length) {
      const items = bullets;
      blocks.push(<ul key={blocks.length}>{items.map((b, i) => <li key={i}>{inline(b, i)}</li>)}</ul>);
      bullets = [];
    }
  };
  for (const line of text.split("\n")) {
    const t = line.trim();
    if (/^[-*] /.test(t)) {
      bullets.push(t.slice(2));
      continue;
    }
    flush();
    if (!t) continue;
    if (t.startsWith("#")) blocks.push(<h4 key={blocks.length}>{t.replace(/^#+\s*/, "")}</h4>);
    else blocks.push(<p key={blocks.length}>{inline(t, 0)}</p>);
  }
  flush();
  return <div className="notes">{blocks}</div>;
}
