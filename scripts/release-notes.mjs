// Prints the CHANGELOG.md section for one version. Used by the release workflow.
//   node scripts/release-notes.mjs          -> notes for the version in package.json
//   node scripts/release-notes.mjs 0.2.0    -> notes for 0.2.0

import { readFileSync } from "node:fs";

const root = new URL("..", import.meta.url);
const version = (process.argv[2] ?? JSON.parse(readFileSync(new URL("package.json", root), "utf8")).version).replace(/^v/, "");
const changelog = readFileSync(new URL("CHANGELOG.md", root), "utf8");

const section = changelog
  .split(/^## /m)
  .slice(1)
  .find((block) => block.split("\n")[0].trim().replace(/^v/, "").split(/\s/)[0] === version);

const body = section?.split("\n").slice(1).join("\n").trim();

if (!body) {
  console.error(`CHANGELOG.md has no notes for ${version}. Add a "## ${version}" section before releasing.`);
  process.exit(1);
}

console.log(body);
