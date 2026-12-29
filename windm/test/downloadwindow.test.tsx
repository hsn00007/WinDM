// REVIEW 1: the end of a download in its window (DownloadWindow, useCloseWhenDone, endChoice; I-4 fixed twice).
// Each test has its own download id: the module keeps the flyout's last word per download (one window per download).
// Also 8.01: "Already downloaded" in a start window when the file finished while it asked.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { calls, fire } from "./setup";
import { DownloadWindow } from "../src/downloadwindow";
import { AlreadyDownloaded, closeAsKeep } from "../src/fileinfo";
import type { Settings, Task } from "../src/api";

const task = (over: Partial<Task> = {}) =>
  ({ id: "t1", kind: "file", status: "downloading", fileName: "big.zip", url: "https://example.test/big.zip", path: "C:/dl/big.zip", total: 1000, downloaded: 400, speed: 100, connections: 4, category: "compressed", ...over }) as Task;
const settings = (over: Partial<Settings> = {}) => ({ showCompleteWindow: true, speedLimitKbps: 0, ...over }) as Settings;

function open(t: Task, s: Settings = settings()) {
  const onClose = vi.fn();
  const r = render(<DownloadWindow task={t} settings={s} onClose={onClose} />);
  const update = (t2: Task, s2: Settings = s) => r.rerender(<DownloadWindow task={t2} settings={s2} onClose={onClose} />);
  return { onClose, update };
}
const complete = () => screen.queryByText(/Download complete/);

describe("Download window at the end", () => {
  it("seen running, it shows Download complete", () => {
    const w = open(task());
    expect(complete()).toBeNull();
    w.update(task({ status: "completed", downloaded: 1000 }));
    expect(complete()).not.toBeNull();
    expect(w.onClose).not.toHaveBeenCalled();
  });
  it("When done › Close this window said while the flyout is still open closes it (I-4 part B)", async () => {
    const w = open(task());
    await act(async () => fire("windm-close-when-done", { id: "t1", on: true }));
    w.update(task({ status: "completed" }));
    expect(w.onClose).toHaveBeenCalled();
    expect(complete()).toBeNull();
  });
  it("another download's word doesn't count", async () => {
    const w = open(task({ id: "t7" }));
    await act(async () => fire("windm-close-when-done", { id: "other", on: true }));
    w.update(task({ id: "t7", status: "completed" }));
    expect(w.onClose).not.toHaveBeenCalled();
    expect(complete()).not.toBeNull();
  });
  it("the flyout's saved choice (localStorage) closes it too", () => {
    localStorage.setItem("windm-close-when-done-t2", "1");
    const w = open(task({ id: "t2" }));
    w.update(task({ id: "t2", status: "completed" }));
    expect(w.onClose).toHaveBeenCalled();
  });
  it("Show Download complete off in Settings closes it", () => {
    const w = open(task({ id: "t3" }), settings({ showCompleteWindow: false }));
    w.update(task({ id: "t3", status: "completed" }));
    expect(w.onClose).toHaveBeenCalled();
  });
  it("a finished torrent (seeding) ends the same way", () => {
    const w = open(task({ id: "t4", kind: "torrent", status: "downloading" }));
    w.update(task({ id: "t4", kind: "torrent", status: "seeding" }));
    expect(complete()).not.toBeNull();
  });
  it("opened on a finished download, it always shows Download complete", () => {
    localStorage.setItem("windm-close-when-done-t5", "1");
    const w = open(task({ id: "t5", status: "completed" }), settings({ showCompleteWindow: false }));
    expect(complete()).not.toBeNull();
    expect(w.onClose).not.toHaveBeenCalled();
  });
  it("decided once: turning Download complete off after it shows doesn't close it", () => {
    const w = open(task({ id: "t6" }));
    w.update(task({ id: "t6", status: "completed" }));
    w.update(task({ id: "t6", status: "completed" }), settings({ showCompleteWindow: false }));
    expect(complete()).not.toBeNull();
    expect(w.onClose).not.toHaveBeenCalled();
  });
});

describe("8.01 Already downloaded", () => {
  const done = task({ status: "completed", downloaded: 1000 });
  function show() {
    const keep = vi.fn(async () => {});
    const remove = vi.fn(async () => {});
    const r = render(<AlreadyDownloaded windowId="w1" task={done} keep={keep} remove={remove} />);
    return { keep, remove, ...r };
  }
  it("says Already downloaded with Open, Show in folder, Keep and Delete file; no Cancel", () => {
    show();
    expect(screen.getByText(/Already downloaded/)).not.toBeNull();
    for (const name of ["Open", "Show in folder", "Keep", "Delete file"]) expect(screen.getByRole("button", { name })).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  });
  it("the window's X / Esc = Keep while it shows, and not after", () => {
    const { keep, unmount } = show();
    expect(closeAsKeep.get("w1")).toBe(keep);
    unmount();
    expect(closeAsKeep.has("w1")).toBe(false);
  });
  it("Keep keeps, Delete file removes", async () => {
    const a = show();
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "Keep" })));
    expect(a.keep).toHaveBeenCalledTimes(1);
    expect(a.remove).not.toHaveBeenCalled();
    a.unmount();
    const b = show();
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "Delete file" })));
    expect(b.remove).toHaveBeenCalledTimes(1);
    expect(b.keep).not.toHaveBeenCalled();
  });
});

// 3.10 (owner's mouse check, 2026-12-28): in Change address, Enter saves like the Save button (Esc goes back).
describe("Change address", () => {
  it("Enter saves the new address", async () => {
    open(task({ id: "t9", status: "failed" }));
    fireEvent.click(screen.getByText("Change"));
    const box = screen.getByDisplayValue("https://example.test/big.zip");
    fireEvent.change(box, { target: { value: "https://example.test/new.zip" } });
    await act(async () => void fireEvent.keyDown(box, { key: "Enter" }));
    const set = calls.find((c) => c.cmd === "set_task_url");
    expect(set?.args).toMatchObject({ id: "t9", url: "https://example.test/new.zip" });
  });
});
