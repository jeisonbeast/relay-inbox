// Website icons used as sender pictures. Off unless switched on in settings.

import { create } from "zustand";
import { api } from "../api";
import { activeProxy, useMail } from "../store";

interface IconState {
  /** domain -> picture as a data URL. A domain that was asked and has none maps to "". */
  icons: Record<string, string>;
}

export const useIcons = create<IconState>(() => ({ icons: {} }));

const waiting = new Set<string>();
let timer: number | undefined;

export function domainOf(email: string): string {
  return email.slice(email.lastIndexOf("@") + 1).trim().toLowerCase();
}

async function flush() {
  timer = undefined;
  const batch = [...waiting].slice(0, 12);
  batch.forEach((d) => waiting.delete(d));
  if (!batch.length) return;
  // Mark them as asked first, so a slow answer does not cause the same question twice.
  useIcons.setState((s) => ({ icons: { ...Object.fromEntries(batch.map((d) => [d, ""])), ...s.icons } }));
  try {
    const found = await api.senderIcons(batch, activeProxy() || null);
    useIcons.setState((s) => ({ icons: { ...s.icons, ...found } }));
  } catch {
    // No icon is a fine outcome; initials are shown instead.
  }
  if (waiting.size) timer = window.setTimeout(() => void flush(), 150);
}

/** Ask for a domain's icon. Requests are gathered and sent a few at a time. */
export function wantIcon(domain: string) {
  if (!domain || !domain.includes(".") || domain in useIcons.getState().icons || waiting.has(domain)) return;
  waiting.add(domain);
  timer ??= window.setTimeout(() => void flush(), 150);
}

/** The picture for an address, or "" for initials. Asks for it the first time it is needed. */
export function useSenderIcon(email: string): string {
  const on = useMail((s) => s.settings.senderIcons);
  const domain = on ? domainOf(email) : "";
  const icon = useIcons((s) => (domain ? s.icons[domain] : undefined));
  if (on && domain && icon === undefined) wantIcon(domain);
  return on ? (icon ?? "") : "";
}

export function forgetIcons() {
  waiting.clear();
  useIcons.setState({ icons: {} });
  return api.clearSenderIcons();
}
