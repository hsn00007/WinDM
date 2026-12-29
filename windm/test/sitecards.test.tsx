// T-2 (owner, 2026-12-29): a saved site's file cards fill the row: a new column as soon as one more 160 px card fits,
// and the cards only share what's left over (no fixed 160 px cards with an empty band on the right).
import { describe, expect, it } from "vitest";
import { act, render, screen } from "@testing-library/react";
import { answers } from "./setup";
import { SiteGrabber } from "../src/sitegrabber";
import type { AppState } from "../src/api";

const state = { tasks: [], queues: [], settings: { downloadDir: "C:/dl", onFileExists: "ask" } } as unknown as AppState;
const flush = () => act(() => new Promise((r) => setTimeout(r, 60)));
const noop = () => {};

describe("Saved site cards", () => {
  it("sit in a grid that adds columns of at least 160 px", async () => {
    answers.set("site_files", () => [
      { path: "C:/dl/example.com/a.zip", name: "a.zip", size: 10, at: 2, kind: "Link Grabber" },
      { path: "C:/dl/example.com/b.zip", name: "b.zip", size: 10, at: 1, kind: "Link Grabber" },
    ]);
    render(<SiteGrabber view="example.com" titleSlot={null} state={state} handed={null} svgGrab={null} onStarted={noop} onOpenSite={noop} onOpenDownloader={noop} onOpenTorrent={noop} onSvgs={noop} onBack={noop} onClearSvgs={noop} />);
    await flush();
    const grid = screen.getByTitle("a.zip").parentElement!;
    const css = getComputedStyle(grid);
    expect(css.display).toBe("grid");
    expect(css.gridTemplateColumns).toBe("repeat(auto-fill, minmax(160px, 1fr))");
    expect(getComputedStyle(screen.getByTitle("a.zip")).width).not.toBe("160px");
  });
});
