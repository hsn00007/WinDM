// T-6 (owner, 2026-12-29): clicking Site grabber or Grab a new page opens an empty Grab a new page (the last grab
// stayed on it).
import { describe, expect, it } from "vitest";
import { act, render, screen } from "@testing-library/react";
import { answers } from "./setup";
import { GrabberPage } from "../src/grabber";
import type { AppState } from "../src/api";

const state = { tasks: [], queues: [], settings: { downloadDir: "C:/dl", onFileExists: "ask" } } as unknown as AppState;
const flush = () => act(() => new Promise((r) => setTimeout(r, 60)));

describe("Grab a new page", () => {
  it("starts empty again when it's opened from the sidebar", async () => {
    answers.set("grab_page", () => ({ links: [{ url: "https://example.com/a.zip", name: "a.zip", ext: "zip", category: "compressed", size: 10 }], pages: 1 }));
    const props = { titleSlot: null, state, handed: null, onStarted: () => {}, onSvgs: () => {}, onSaved: () => {} };
    const { rerender } = render(<GrabberPage {...props} auto={{ url: "https://example.com/page", nonce: 1 }} />);
    await flush();
    expect(screen.getByText("a.zip")).toBeTruthy();
    expect(screen.queryByText("Grab files from a page")).toBeNull();
    // Back on the page another way (no click on the sidebar): the grab is still there.
    rerender(<GrabberPage {...props} auto={{ url: "https://example.com/page", nonce: 1 }} fresh={0} />);
    expect(screen.getByText("a.zip")).toBeTruthy();
    rerender(<GrabberPage {...props} auto={{ url: "https://example.com/page", nonce: 1 }} fresh={5} />);
    await flush();
    expect(screen.getByText("Grab files from a page")).toBeTruthy();
    expect(screen.queryByText("a.zip")).toBeNull();
  });
});
