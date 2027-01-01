import { api, isTauri } from "../api";
import type { MessageDetail } from "../types";

/**
 * Pictures that come through the VPN or a proxy can be handed to the window one by one,
 * under an address only this app answers. That is the quick path: each picture shows the
 * moment it arrives. Which form of that address the system understands differs (and on a
 * system where none works, pictures are packed into the message as before), so the app
 * tries them once at start, inside a frame set up exactly like the ones mail is shown in.
 */

let found: string | null = null;
let probing: Promise<string | null> | null = null;

/** The address pictures can be asked for under, or null when that does not work here (yet). */
export const pictureBase = (): string | null => found;

/** What a frame's content policy has to allow for pictures under `base` to load. */
export const pictureSource = (base: string): string => (base.startsWith("relaypic:") ? "relaypic:" : base);

export function probePictures(): Promise<string | null> {
  if (!isTauri) return Promise.resolve(null);
  probing ??= api
    .pictureBases()
    .then(
      (candidates) =>
        new Promise<string | null>((resolve) => {
          const frame = document.createElement("iframe");
          frame.setAttribute("sandbox", "allow-same-origin allow-scripts");
          frame.style.cssText = "position:absolute;width:0;height:0;border:0;visibility:hidden";
          const allowed = candidates.map(pictureSource).join(" ");
          frame.srcdoc =
            `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; img-src data: ${allowed}"></head><body>` +
            candidates.map((c, i) => `<img data-at="${i}" src="${c}/probe">`).join("") +
            "</body></html>";
          const works = new Set<number>();
          let settled = false;
          const finish = () => {
            if (settled) return;
            settled = true;
            // The best one that loaded: the candidates come best first.
            const best = candidates.find((_, i) => works.has(i)) ?? null;
            found = best;
            frame.remove();
            resolve(best);
          };
          frame.addEventListener("load", () => {
            const images = Array.from(frame.contentDocument?.images ?? []);
            let left = images.length;
            if (!left) return finish();
            const check = (img: HTMLImageElement) => {
              if (img.naturalWidth > 0) works.add(Number(img.dataset.at));
              if (--left === 0) finish();
            };
            for (const img of images) {
              if (img.complete) check(img);
              else {
                img.addEventListener("load", () => check(img), { once: true });
                img.addEventListener("error", () => check(img), { once: true });
              }
            }
          });
          window.setTimeout(finish, 4000);
          document.body.appendChild(frame);
        }),
    )
    .catch(() => null);
  return probing;
}

/** A message's HTML with its real picture addresses back, for quoting or forwarding it. */
export function withRealPictures(detail: Pick<MessageDetail, "html" | "pictureSources">): string {
  let html = detail.html;
  for (const [ours, real] of detail.pictureSources ?? []) {
    html = html.split(ours).join(real.replace(/&/g, "&amp;"));
  }
  return html;
}
