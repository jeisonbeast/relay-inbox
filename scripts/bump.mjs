// Sets a new version everywhere it is written down and opens a changelog section for it.
//   npm run bump 0.2.0

import { readFileSync, writeFileSync } from "node:fs";

const version = (process.argv[2] ?? "").replace(/^v/, "");
if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version)) {
  console.error("Usage: npm run bump <version>   e.g. npm run bump 0.2.0");
  process.exit(1);
}

const file = (name) => new URL(`../${name}`, import.meta.url);
const edit = (name, fn) => writeFileSync(file(name), fn(readFileSync(file(name), "utf8")));

edit("package.json", (s) => s.replace(/"version": "[^"]+"/, `"version": "${version}"`));
edit("package-lock.json", (s) => s.replace(/("name": "relay-inbox",\s+"version": )"[^"]+"/g, `$1"${version}"`));
edit("src-tauri/Cargo.toml", (s) => s.replace(/^version = "[^"]+"/m, `version = "${version}"`));
edit("CHANGELOG.md", (s) => {
  if (s.includes(`## ${version}`)) return s;
  const today = new Date().toISOString().slice(0, 10);
  return s.replace(/^## /m, `## ${version} \u2014 ${today}\n\n### New\n- \n\n### Fixed\n- \n\n## `);
});

console.log(`Version is now ${version}. Fill in the new section in CHANGELOG.md, then commit and push.`);
