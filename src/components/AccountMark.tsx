import { AtSign, Cloud, Mail, Server, ShieldCheck, Zap } from "lucide-react";
import type { Account } from "../types";

/**
 * Provider badges are our own: a plain symbol on a colour, so accounts are easy to tell
 * apart at a glance. They are not the providers' logos. Anyone who wants a real logo or a
 * photo can pick a picture of their own for the account.
 */
const BADGES: Record<string, { icon: typeof Mail; color: string }> = {
  proton: { icon: ShieldCheck, color: "#6d4aff" },
  gmail: { icon: Mail, color: "#d93025" },
  icloud: { icon: Cloud, color: "#2a8cf0" },
  yahoo: { icon: AtSign, color: "#6001d2" },
  fastmail: { icon: Zap, color: "#0f3c6e" },
  other: { icon: Server, color: "#5f6368" },
};

type Marked = Pick<Account, "name" | "provider" | "avatar">;

export function AccountMark({ account, size = 30 }: { account?: Marked; size?: number }) {
  const style = { width: size, height: size, borderRadius: Math.round(size * 0.27), fontSize: Math.round(size * 0.47) };
  const avatar = account?.avatar ?? "";
  if (avatar.startsWith("data:image/")) {
    return <img className="account-mark is-picture" style={style} src={avatar} alt="" draggable={false} />;
  }
  if (avatar === "badge") {
    const badge = BADGES[account?.provider || "proton"] ?? BADGES.other;
    return (
      <span className="account-mark is-badge" style={{ ...style, background: badge.color }}>
        <badge.icon size={Math.round(size * 0.56)} strokeWidth={2} />
      </span>
    );
  }
  return <span className="account-mark" style={style}>{(account?.name || "R")[0].toUpperCase()}</span>;
}

/** Shrink a chosen picture to a small square so it is cheap to store with the account. */
export function pictureFromFile(file: File, edge = 128): Promise<string> {
  return new Promise((resolve, reject) => {
    if (!file.type.startsWith("image/")) return reject(new Error("Pick a picture file (PNG, JPG, WebP or SVG)."));
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const side = Math.min(img.naturalWidth, img.naturalHeight) || edge;
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = edge;
      const ctx = canvas.getContext("2d");
      URL.revokeObjectURL(url);
      if (!ctx) return reject(new Error("The picture could not be read."));
      // Centre crop to a square.
      ctx.drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, edge, edge);
      resolve(canvas.toDataURL("image/png"));
    };
    img.onerror = () => {
      URL.revokeObjectURL(url);
      reject(new Error("The picture could not be read."));
    };
    img.src = url;
  });
}
