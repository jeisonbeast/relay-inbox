import { useEffect, useMemo, useRef, useState } from "react";
import { pictureBase, pictureSource } from "../lib/pictures";

interface Props {
  html: string;
  /** Plain-text mail follows the app theme; HTML mail keeps the white page it was designed for. */
  themed: boolean;
  allowRemote: boolean;
  /** Recolour a light HTML message for the dark theme. */
  invert?: boolean;
  onLink: (href: string) => void;
  /** Pictures in this message are asked for under this address (see lib/pictures). */
  pictureBase?: string | null;
  /** How many of those pictures are still on their way, and how many did not arrive. */
  onPictures?: (left: number, failed: number) => void;
  /** Changes when the missing pictures should be asked for again. */
  attempt?: number;
}

function readVar(name: string) {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/**
 * Bring a message that is already on screen up to date without loading it again. Used when
 * pictures arrive after the words: only the addresses of pictures change, so they are swapped
 * in where they belong and nothing flickers or jumps. Returns false when the two versions
 * differ in more than that, and the caller then loads the new one the ordinary way.
 */
function patch(inner: Document, html: string): boolean {
  const next = new DOMParser().parseFromString(`<!doctype html><html><body>${html}</body></html>`, "text/html");
  const now = inner.body.querySelectorAll("*");
  const then = next.body.querySelectorAll("*");
  if (now.length !== then.length) return false;
  for (let i = 0; i < now.length; i++) {
    if (now[i].tagName !== then[i].tagName) return false;
  }
  for (let i = 0; i < now.length; i++) {
    const a = now[i];
    const b = then[i];
    if (b.tagName === "STYLE") {
      if (a.textContent !== b.textContent) a.textContent = b.textContent;
      continue;
    }
    for (const name of ["src", "style", "background"]) {
      const value = b.getAttribute(name);
      if (a.getAttribute(name) === value) continue;
      if (value === null) a.removeAttribute(name);
      else a.setAttribute(name, value);
    }
  }
  return true;
}

/**
 * Mail is rendered in a sandboxed frame with its own strict content
 * policy, so nothing a sender writes can run code or reach into the app.
 */
export function MailFrame({ html: incoming, themed, allowRemote, invert = false, onLink, pictureBase: base = null, onPictures, attempt = 0 }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(240);
  // `html` is what the frame was loaded with. Later versions of the same message are patched
  // into the live page where possible instead of loading the frame again.
  const [html, setHtml] = useState(incoming);
  const latest = useRef(incoming);
  latest.current = incoming;
  const loaded = useRef(false);
  const onLinkRef = useRef(onLink);
  onLinkRef.current = onLink;
  const picturesRef = useRef(onPictures);
  picturesRef.current = onPictures;
  const baseRef = useRef(base);
  baseRef.current = base;
  const reportRef = useRef<() => void>(() => {});

  // Ask again for the pictures that did not arrive.
  useEffect(() => {
    const inner = ref.current?.contentDocument;
    if (!attempt || !base || !inner) return;
    for (const img of Array.from(inner.images)) {
      if (img.src.startsWith(base) && img.complete && img.naturalWidth === 0) {
        img.src = `${img.src.split("?")[0]}?try=${attempt}`;
      }
    }
    reportRef.current();
  }, [attempt, base]);

  const theme = document.documentElement.dataset.theme;
  const accent = document.documentElement.dataset.accent;
  const doc = useMemo(() => {
    const fg = themed ? readVar("--text") : "#1d1d20";
    // Inverted, this light grey lands on the app's dark panel colour instead of pure black.
    const bg = themed ? "transparent" : invert ? "#e6e5e3" : "#ffffff";
    const link = themed ? readVar("--accent") : "#0b57d0";
    // Pictures handed over by the app are always allowed (it only answers for addresses it
    // issued), so a message can go from words to pictures in place, without loading again.
    const ours = pictureBase();
    const img = (allowRemote ? "data: https:" : "data:") + (ours ? ` ${pictureSource(ours)}` : "");
    // A see-through frame only stays see-through when it declares the same light or dark
    // scheme as the app around it; otherwise the browser paints a white sheet behind it.
    const scheme = themed && theme === "dark" ? "dark" : "light";
    return `<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="${scheme}">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; img-src ${img}; style-src 'unsafe-inline'; font-src data:">
<meta name="referrer" content="no-referrer">
<style>
  html { background: ${bg}; }
  body { margin: 0; padding: ${themed ? "0" : "20px 22px"}; color: ${fg}; font: 14.5px/1.6 "Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, "Helvetica Neue", Arial, sans-serif; overflow-wrap: anywhere; overflow: hidden; }
  a { color: ${link}; }
  img { max-width: 100%; height: auto; }
  /* Stand-ins for remote images that are being held back: keep them from stretching into big empty squares. */
  img[src^="data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw"] { height: revert; max-height: 72px; }
  table { max-width: 100%; }
  blockquote { margin: 8px 0; padding-left: 12px; border-left: 2px solid #c9c6bf; }
  pre { white-space: pre-wrap; }
  ${
    invert
      ? `html { filter: invert(1) hue-rotate(180deg); }
  /* Flip pictures back so photos and logos keep their real colours. */
  img, video, picture, svg, [style*="background-image"], [background] { filter: invert(1) hue-rotate(180deg); }`
      : ""
  }
</style></head><body>${html}</body></html>`;
    // theme is read so the frame re-renders when the app switches between light and dark
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [html, themed, allowRemote, invert, theme, accent]);

  useEffect(() => {
    if (incoming === html) return;
    const inner = ref.current?.contentDocument;
    if (loaded.current && inner?.body && patch(inner, incoming)) {
      reportRef.current();
      return;
    }
    setHtml(incoming);
    // `html` is left out on purpose: this runs when a new version arrives, not when the
    // frame itself is reloaded.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [incoming]);

  // A reload for any other reason (theme, picture permission) starts from the newest version.
  useEffect(() => {
    setHtml(latest.current);
  }, [themed, allowRemote, invert, theme, accent]);

  useEffect(() => {
    const frame = ref.current;
    if (!frame) return;
    let observer: ResizeObserver | undefined;
    loaded.current = false;

    const wire = () => {
      const inner = frame.contentDocument;
      if (!inner?.body) return;
      loaded.current = true;
      // Anything that arrived while the frame was loading.
      if (latest.current !== html && !patch(inner, latest.current)) {
        setHtml(latest.current);
        return;
      }
      // Measure the body, not the document: the document is never shorter than the frame itself.
      // Measured at most once a frame: a message whose pictures arrive together grows once,
      // not once per picture.
      let queued = 0;
      const measure = () => {
        queued = 0;
        setHeight(Math.max(60, Math.ceil(inner.body.offsetHeight)));
      };
      const fit = () => {
        if (!queued) queued = requestAnimationFrame(measure);
      };
      measure();
      observer = new ResizeObserver(fit);
      observer.observe(inner.body);
      inner.querySelectorAll("img").forEach((img) => img.addEventListener("load", fit, { once: true }));

      // Pictures handed over one by one: tell the reader how many are still to come. Counted
      // afresh each time, because the pictures may be swapped in after the page has loaded.
      const report = () => {
        const from = baseRef.current;
        let left = 0;
        let failed = 0;
        if (from) {
          for (const img of Array.from(inner.images)) {
            if (!img.src.startsWith(from)) continue;
            const missing = img.complete && img.naturalWidth === 0;
            // A picture that did not arrive leaves a gap, not a broken-image box.
            img.style.visibility = missing ? "hidden" : "";
            if (!img.complete) left++;
            else if (missing) failed++;
          }
        }
        picturesRef.current?.(left, failed);
      };
      reportRef.current = report;
      for (const img of Array.from(inner.images)) {
        img.addEventListener("load", report);
        img.addEventListener("error", report);
      }
      report();

      inner.addEventListener("click", (e) => {
        const a = (e.target as Element | null)?.closest?.("a[href]");
        if (!a) return;
        e.preventDefault();
        const href = a.getAttribute("href") ?? "";
        if (href && !href.startsWith("#")) onLinkRef.current(href);
      });
      // Keyboard shortcuts should keep working after clicking inside a message.
      inner.addEventListener("keydown", (e) => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey }));
      });
    };

    frame.addEventListener("load", wire);
    return () => {
      frame.removeEventListener("load", wire);
      observer?.disconnect();
    };
  }, [doc]);

  return <iframe ref={ref} className="mail-frame" title="Message" sandbox="allow-same-origin allow-scripts" srcDoc={doc} style={{ height }} />;
}
