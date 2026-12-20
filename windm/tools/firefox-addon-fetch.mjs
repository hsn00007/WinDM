// Checks the signed Firefox add-on on addons.mozilla.org and downloads it when Mozilla has signed it (web-ext sign
// stops waiting after a while; the version stays submitted). Uses the owner's AMO API key from WEB_EXT_API_KEY /
// WEB_EXT_API_SECRET (never printed). AMO API v5 with a JWT per request:
// https://mozilla.github.io/addons-server/topics/api/auth.html, https://mozilla.github.io/addons-server/topics/api/addons.html#version-list
// Run from the repo root:  node windm/tools/firefox-addon-fetch.mjs [version]  → target/firefox-signed/
// It also copies the file to extension-firefox/windm-firefox.xpi (shipped in the installer) and writes
// extension-firefox/firefox-updates.json; both go on every GitHub Release, where the add-on's update_url looks:
// https://extensionworkshop.com/documentation/manage/updating-your-extension/
import { createHash, createHmac, randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { GECKO_ID, XPI_URL } from "./firefox-addon.mjs";

const key = process.env.WEB_EXT_API_KEY;
const secret = process.env.WEB_EXT_API_SECRET;
if (!key || !secret) throw new Error("WEB_EXT_API_KEY / WEB_EXT_API_SECRET not set");

function jwt() {
  const b64 = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
  const now = Math.floor(Date.now() / 1000);
  const body = `${b64({ alg: "HS256", typ: "JWT" })}.${b64({ iss: key, jti: randomUUID(), iat: now, exp: now + 60 })}`;
  return `${body}.${createHmac("sha256", secret).update(body).digest("base64url")}`;
}
const get = (url) => fetch(url, { headers: { Authorization: `JWT ${jwt()}` } });

const api = `https://addons.mozilla.org/api/v5/addons/addon/${encodeURIComponent(GECKO_ID)}/versions/?filter=all_with_unlisted`;
const res = await get(api);
if (!res.ok) throw new Error(`AMO answered ${res.status}`);
const { results } = await res.json();
const wanted = process.argv[2];
const v = wanted ? results.find((r) => r.version === wanted) : results[0];
if (!v) throw new Error(`no version ${wanted || ""} on AMO`);
console.log(`version ${v.version}: ${v.file.status}${v.channel ? ` (${v.channel})` : ""}`);
if (v.file.status !== "public") process.exit(2);
const file = await get(v.file.url);
if (!file.ok) throw new Error(`download answered ${file.status}`);
const out = join(resolve(dirname(fileURLToPath(import.meta.url)), "..", ".."), "target", "firefox-signed");
mkdirSync(out, { recursive: true });
const path = join(out, `windm-firefox-${v.version}.xpi`);
const bytes = Buffer.from(await file.arrayBuffer());
writeFileSync(path, bytes);
console.log(path);
const ship = join(out, "..", "..", "extension-firefox");
mkdirSync(ship, { recursive: true });
writeFileSync(join(ship, "windm-firefox.xpi"), bytes);
const update = { version: v.version, update_link: XPI_URL, update_hash: `sha256:${createHash("sha256").update(bytes).digest("hex")}` };
writeFileSync(join(ship, "firefox-updates.json"), JSON.stringify({ addons: { [GECKO_ID]: { updates: [update] } } }, null, 2) + "\n");
console.log(ship);
