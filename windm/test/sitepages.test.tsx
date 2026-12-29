// T-4 (owner, 2026-12-29): one folder per grabbed page; a saved site shows its pages under it in the Site grabber
// sidebar, each with its own files. Files saved before (in the site's own folder) still show on the site.
import { describe, expect, it } from "vitest";
import { act, render, screen } from "@testing-library/react";
import { answers, calls } from "./setup";
import { SiteGrabber, SiteGrabberLists } from "../src/sitegrabber";
import type { AppState } from "../src/api";

const state = { tasks: [], queues: [], settings: { downloadDir: "C:/dl", onFileExists: "ask" } } as unknown as AppState;
const flush = () => act(() => new Promise((r) => setTimeout(r, 60)));
const noop = () => {};
const files = [
  { path: "C:/dl/WinDM/Site grabber/example.com/old.zip", name: "old.zip", size: 10, at: 1, kind: "Link Grabber" },
  { path: "C:/dl/WinDM/Site grabber/example.com/home/a.zip", name: "a.zip", size: 10, at: 3, kind: "Link Grabber", page: "home" },
  { path: "C:/dl/WinDM/Site grabber/example.com/blog-my-post/b.zip", name: "b.zip", size: 10, at: 2, kind: "Link Grabber", page: "blog-my-post" },
];
const sites = [
  { site: "example.com", count: 3, size: 30, at: 3, pages: [{ page: "home", count: 1, at: 3 }, { page: "blog-my-post", count: 1, at: 2 }] },
  { site: "example.org", count: 1, size: 5, at: 1, pages: [{ page: "docs", count: 1, at: 1 }] },
];

describe("A saved site's pages", () => {
  it("show under the site while it (or one of its pages) is open", async () => {
    answers.set("saved_sites", () => sites);
    answers.set("list_gifs", () => []);
    const { rerender } = render(<SiteGrabberLists value="example.com" query="" onSelect={noop} />);
    await flush();
    expect(screen.getByText("home")).toBeTruthy();
    expect(screen.getByText("blog-my-post")).toBeTruthy();
    expect(screen.queryByText("docs")).toBeNull();
    rerender(<SiteGrabberLists value="example.com/home" query="" onSelect={noop} />);
    expect(screen.getByText("blog-my-post")).toBeTruthy();
    rerender(<SiteGrabberLists value="links" query="" onSelect={noop} />);
    expect(screen.queryByText("home")).toBeNull();
  });

  it("a page shows only its own files; the site shows all of them, the older ones too", async () => {
    answers.set("site_files", () => files);
    const props = { titleSlot: null, state, handed: null, svgGrab: null, onStarted: noop, onOpenSite: noop, onOpenDownloader: noop, onOpenTorrent: noop, onSvgs: noop, onBack: noop, onClearSvgs: noop };
    const { unmount } = render(<SiteGrabber {...props} view="example.com/blog-my-post" />);
    await flush();
    expect(screen.queryByTitle("b.zip")).toBeTruthy();
    expect(screen.queryByTitle("a.zip")).toBeNull();
    expect(screen.queryByTitle("old.zip")).toBeNull();
    // Open folder: that page's folder.
    calls.length = 0;
    act(() => screen.getByText("Open folder").click());
    await flush();
    expect(calls.find((c) => c.cmd === "grab_folder")?.args).toEqual({ kind: "Link Grabber", site: "example.com", page: "blog-my-post" });
    unmount();
    render(<SiteGrabber {...props} view="example.com" />);
    await flush();
    for (const name of ["a.zip", "b.zip", "old.zip"]) expect(screen.queryByTitle(name)).toBeTruthy();
  });
});
