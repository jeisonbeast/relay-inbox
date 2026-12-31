import raw from "../../CHANGELOG.md?raw";

export interface Release {
  version: string;
  date: string;
  body: string;
}

/** CHANGELOG.md is the single source for release notes: the app, the updater and GitHub all read it. */
export const releases: Release[] = raw
  .split(/^## /m)
  .slice(1)
  .map((block) => {
    const [heading, ...rest] = block.split("\n");
    const [version, date = ""] = heading.split(/\s+[-\u2013\u2014]\s+/);
    return { version: version.trim().replace(/^v/, ""), date: date.trim(), body: rest.join("\n").trim() };
  });

export function notesFor(version: string): Release | undefined {
  return releases.find((r) => r.version === version.replace(/^v/, ""));
}
