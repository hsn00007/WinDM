// Full test N-3 (2026-12-28): the Add download window's Speed flyout showed "Limit off · Remember unticked" although a
// limit was saved for the link's site, and the download then ran at that saved limit.
import { describe, expect, it } from "vitest";
import { firstPreSpeed } from "../src/startfooter";

describe("firstPreSpeed (N-3)", () => {
  it("shows the limit saved for the site, ticked", () => {
    expect(firstPreSpeed(null, "127.0.0.1", { "127.0.0.1": 64 })).toEqual({ on: true, limit: 64, remember: true, host: "127.0.0.1" });
  });
  it("matches the site whatever its capitals", () => {
    expect(firstPreSpeed(null, "Example.COM", { "example.com": 200 }).limit).toBe(200);
  });
  it("is off when nothing is saved for the site", () => {
    expect(firstPreSpeed(null, "other.org", { "127.0.0.1": 64 })).toEqual({ on: false, limit: 512, remember: false, host: "other.org" });
  });
  it("keeps what was already picked in this window", () => {
    const prev = { on: false, limit: 300, remember: false, host: "127.0.0.1" };
    expect(firstPreSpeed(prev, "127.0.0.1", { "127.0.0.1": 64 })).toEqual(prev);
  });
});
