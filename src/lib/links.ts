import { api, isTauri } from "../api";
import { useMail } from "../store";
import { openPrivately } from "./windows";

/** True when links should open in the private window that goes through the proxy. */
export function linksUseProxy(): boolean {
  const { linksThroughProxy, imageProxy } = useMail.getState().settings;
  return isTauri && linksThroughProxy && !!imageProxy.trim();
}

/** Open a link the way the person chose: through the proxy, or in their own browser. */
export async function openLink(url: string, forceProxy = false) {
  const proxy = useMail.getState().settings.imageProxy.trim();
  if (isTauri && proxy && (forceProxy || linksUseProxy()) && /^https?:\/\//i.test(url)) return openPrivately(url, proxy);
  return api.openExternal(url);
}
