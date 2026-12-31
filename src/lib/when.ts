// Times offered for "snooze" and "send later".

export interface WhenOption {
  label: string;
  hint: string;
  at: number;
}

const at = (base: Date, addDays: number, hour: number) => {
  const d = new Date(base);
  d.setDate(d.getDate() + addDays);
  d.setHours(hour, 0, 0, 0);
  return d;
};

const clock = (d: Date) => d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const day = (d: Date) => d.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });

export function whenLabel(seconds: number): string {
  const d = new Date(seconds * 1000);
  const today = new Date();
  const tomorrow = at(today, 1, 0);
  if (d.toDateString() === today.toDateString()) return `today at ${clock(d)}`;
  if (d.toDateString() === tomorrow.toDateString()) return `tomorrow at ${clock(d)}`;
  return `${day(d)} at ${clock(d)}`;
}

export function whenOptions(now = new Date()): WhenOption[] {
  const out: { label: string; date: Date }[] = [];
  const hour = now.getHours();
  if (hour < 21) out.push({ label: "In 3 hours", date: new Date(now.getTime() + 3 * 3600_000) });
  if (hour < 16) out.push({ label: "This evening", date: at(now, 0, 18) });
  out.push({ label: "Tomorrow morning", date: at(now, 1, 8) });
  // Saturday, unless that is today or tomorrow already.
  const toSaturday = (6 - now.getDay() + 7) % 7;
  if (toSaturday > 1) out.push({ label: "This weekend", date: at(now, toSaturday, 9) });
  const toMonday = (1 - now.getDay() + 7) % 7 || 7;
  if (toMonday > 1) out.push({ label: "Next week", date: at(now, toMonday, 8) });
  return out.map((o) => ({ label: o.label, hint: `${day(o.date)}, ${clock(o.date)}`, at: Math.floor(o.date.getTime() / 1000) }));
}

/** Value for a datetime-local input, in local time. */
export function inputValue(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
