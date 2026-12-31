// Finishes a release once every installer has been uploaded to its draft:
// writes latest.json (what the in-app updater reads) and makes the release public.
//
//   node scripts/publish-release.mjs <release id> <version> <notes file>
//
// Needs the gh CLI with a token in GH_TOKEN, and GITHUB_REPOSITORY set (both are there in Actions).
// Set DRY_RUN=1 to print latest.json without changing anything.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const [releaseId, version, notesFile] = process.argv.slice(2);
const repo = process.env.GITHUB_REPOSITORY;
const dryRun = process.env.DRY_RUN === "1";
if (!releaseId || !version || !repo) {
  console.error("Usage: GITHUB_REPOSITORY=owner/repo node scripts/publish-release.mjs <release id> <version> [notes file]");
  process.exit(1);
}

const gh = (args, options = {}) => execFileSync("gh", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, ...options });
const api = (path, extra = []) => JSON.parse(gh(["api", path, ...extra]));

const assets = api(`repos/${repo}/releases/${releaseId}/assets?per_page=100`);
const named = (test) => assets.find((a) => test(a.name));
const download = (asset) => gh(["api", "-H", "Accept: application/octet-stream", `repos/${repo}/releases/assets/${asset.id}`]).trim();
// Public download address. GitHub swaps spaces in file names for dots when a file is uploaded.
const url = (asset) => `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(asset.name)}`;

/** One updater entry: the file, plus the signature stored next to it as <file>.sig. */
function entry(test) {
  const file = named(test);
  const sig = file && named((n) => n === `${file.name}.sig`);
  return file && sig ? { signature: download(sig), url: url(file) } : null;
}

const windows = entry((n) => n.endsWith("-setup.exe"));
const mac = entry((n) => n.endsWith(".app.tar.gz"));
const appImage = entry((n) => n.endsWith(".AppImage"));
const deb = entry((n) => n.endsWith(".deb"));

// Windows is the platform this project is built for first. No Windows installer, no release.
if (!windows) {
  console.error("The Windows installer or its signature is missing. The release stays a draft.");
  process.exit(1);
}

// The updater looks for "<os>-<arch>-<installer>" first and falls back to "<os>-<arch>".
const platforms = {};
const add = (keys, value) => value && keys.forEach((k) => (platforms[k] = value));
add(["windows-x86_64", "windows-x86_64-nsis"], windows);
add(["darwin-aarch64", "darwin-x86_64", "darwin-aarch64-app", "darwin-x86_64-app"], mac);
add(["linux-x86_64", "linux-x86_64-appimage"], appImage);
add(["linux-x86_64-deb"], deb);
if (!appImage) add(["linux-x86_64"], deb);

const latest = {
  version,
  notes: notesFile ? readFileSync(notesFile, "utf8").trim() : "",
  pub_date: new Date().toISOString(),
  platforms,
};
const json = JSON.stringify(latest, null, 2);
console.log(`latest.json covers: ${Object.keys(platforms).join(", ")}`);
for (const [name, missing] of [["macOS", !mac], ["Linux", !appImage && !deb]]) {
  if (missing) console.warn(`::warning::No ${name} build in this release. ${name} users will not be offered this update.`);
}

if (dryRun) {
  console.log(json);
  process.exit(0);
}

writeFileSync("latest.json", json);
const old = named((n) => n === "latest.json");
if (old) gh(["api", "-X", "DELETE", `repos/${repo}/releases/assets/${old.id}`]);
gh(["api", "-X", "POST", "-H", "Content-Type: application/json", `https://uploads.github.com/repos/${repo}/releases/${releaseId}/assets?name=latest.json`, "--input", "latest.json"]);

// Publishing is what creates the v<version> tag and puts the release at /releases/latest.
// The tag name is sent again on purpose: editing a draft without it can leave the release untagged.
gh(["api", "-X", "PATCH", `repos/${repo}/releases/${releaseId}`, "-f", `tag_name=v${version}`, "-F", "draft=false", "-f", "make_latest=true"]);
console.log(`Published v${version}.`);
