// REVIEW "Places most worth an automatic test" 3: the screen's copies of engine rules, checked with the same table
// the Rust tests read (test/twins.json). The proxy check and the engine's words are no longer copied (A-3).
import { describe, expect, it } from "vitest";
import twins from "./twins.json";
import { siteNames } from "../src/sitesskip";
import { isHidden, type HiddenFile } from "../src/sitegrabber";
import { pageFolder } from "../src/api";

describe("Sites to skip: siteNames = control.rs clean_sites", () => {
  for (const [input, want] of twins.siteNames as [string, string[]][]) it(JSON.stringify(input), () => expect(siteNames(input)).toEqual(want));
});

describe("Site grabber: isHidden = site.rs hidden_count", () => {
  for (const c of twins.hidden) it(JSON.stringify(c), () => expect(isHidden(c.hidden as HiddenFile[], c.file)).toBe(c.off));
});

describe("Site grabber: pageFolder = site.rs page_folder (T-4)", () => {
  for (const [url, want] of twins.pageFolder as [string, string][]) it(url.slice(0, 60), () => expect(pageFolder(url)).toBe(want));
});
