// Writes the Firefox copy of the browser add-on (docs/plans/firefox-addon.md). The code is the same as Edge / Chrome
// (extension-chrome/); only the manifest differs:
//  - background "scripts" instead of a service worker (Firefox has none):
//    https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/manifest.json/background
//  - browser_specific_settings.gecko: the add-on id (owner, 2026-12-05: hussain@windm), Firefox 128+ (page scripts in
//    the page's own world), data_collection_permissions "none" (required for new add-ons since 2025-11-03), and where
//    Firefox looks for updates (signed unlisted copies from GitHub, owner 2026-12-05):
//    https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/manifest.json/browser_specific_settings
//  - no "key", no minimum_chrome_version, no "downloads.ui" (Chrome-only).
// Leaves out what must never ship: keys/, extension_id.txt, pubkey_b64.txt.
//
// Run from the repo root:  node windm/tools/firefox-addon.mjs           → target/extension-firefox/
//                          node windm/tools/firefox-addon.mjs --sign    → also a signed .xpi in target/firefox-signed/
// Signing uses Mozilla's web-ext with the owner's addons.mozilla.org API key in WEB_EXT_API_KEY / WEB_EXT_API_SECRET
// (unlisted: Mozilla signs it after automatic checks; it isn't shown on the store).
// https://extensionworkshop.com/documentation/develop/web-ext-command-reference/#web-ext-sign
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const GECKO_ID = "hussain@windm";
export const UPDATE_URL = "https://github.com/hsn00007/WinDM/releases/latest/download/firefox-updates.json";
// The signed file on the same release (firefox-addon-fetch.mjs writes it into firefox-updates.json).
export const XPI_URL = "https://github.com/hsn00007/WinDM/releases/latest/download/windm-firefox.xpi";
const SKIP = new Set(["keys", "extension_id.txt", "pubkey_b64.txt", "manifest.json"]);

export function firefoxManifest(chrome) {
  const m = structuredClone(chrome);
  delete m.key;
  delete m.minimum_chrome_version;
  m.background = { scripts: [m.background.service_worker] };
  m.permissions = m.permissions.filter((p) => p !== "downloads.ui");
  m.browser_specific_settings = {
    gecko: {
      id: GECKO_ID,
      strict_min_version: "128.0",
      update_url: UPDATE_URL,
      data_collection_permissions: { required: ["none"] },
    },
  };
  return m;
}

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const src = join(root, "extension-chrome");
  const out = join(root, "target", "extension-firefox");
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  cpSync(src, out, { recursive: true, filter: (p) => !SKIP.has(p.slice(src.length + 1).split(/[\\/]/)[0]) });
  const manifest = firefoxManifest(JSON.parse(readFileSync(join(src, "manifest.json"), "utf8")));
  writeFileSync(join(out, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
  console.log(out);
  if (process.argv.includes("--sign")) {
    if (!process.env.WEB_EXT_API_KEY || !process.env.WEB_EXT_API_SECRET) throw new Error("WEB_EXT_API_KEY / WEB_EXT_API_SECRET not set");
    const signed = join(root, "target", "firefox-signed");
    execFileSync("npx", ["--yes", "web-ext", "sign", "--channel", "unlisted", "--source-dir", out, "--artifacts-dir", signed], { stdio: "inherit", shell: process.platform === "win32" });
    console.log(signed);
  }
}
