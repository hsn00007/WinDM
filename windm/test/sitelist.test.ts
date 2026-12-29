// Full test N-5 (2026-12-28): Settings › Copied links to ignore took "!!!" and "hello" as sites.
import { describe, expect, it } from "vitest";
import { isSiteName, splitSites } from "../src/sitesskip";

describe("site list input (N-5)", () => {
  it("takes real site names", () => {
    for (const n of ["example.com", "www.example.com", "bücher.de", "localhost", "127.0.0.1", "[::1]", "a-test.co.uk"]) expect(isSiteName(n), n).toBe(true);
  });
  it("refuses words that aren't sites", () => {
    for (const n of ["!!!", "hello", "???", "a..b", "-x.com", ""]) expect(isSiteName(n), n).toBe(false);
  });
  it("adds the sites and leaves the rest in the box", () => {
    expect(splitSites("!!! ??? example.com, https://Foo.org/x hello")).toEqual({ ok: ["example.com", "foo.org"], left: ["!!!", "???", "hello"] });
  });
});
