// T-3 (owner, 2026-12-29): nothing from the Site grabber on the Downloader page; its files' progress and Retry are on
// the Site grabber page.
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { calls } from "./setup";
import { downloaderTasks, type Task } from "../src/api";
import { GrabProgress, grabRun } from "../src/grabprogress";

const task = (id: string, o: Partial<Task>): Task =>
  ({ id, kind: "file", url: `https://example.com/${id}`, fileName: `${id}.png`, path: "", category: "images", status: "queued", downloaded: 0, total: 100, speed: 0, error: null, connections: 1, addedAt: 1000, completedAt: null, queue: null, ...o }) as Task;

describe("Site grabber files", () => {
  it("never reach the Downloader's list", () => {
    const list = [task("a", {}), task("b", { grabber: true }), task("c", { grabber: false })];
    expect(downloaderTasks(list).map((t) => t.id)).toEqual(["a", "c"]);
  });

  it("the run counts what was finished since the oldest unfinished file was added", () => {
    const list = [
      task("old", { grabber: true, status: "completed", completedAt: 500 }),
      task("done", { grabber: true, status: "completed", completedAt: 1500 }),
      task("going", { grabber: true, status: "downloading", addedAt: 1000 }),
      task("bad", { grabber: true, status: "failed", addedAt: 1100 }),
      task("downloader", { status: "downloading" }),
    ];
    const run = grabRun(list);
    expect(run.files.map((t) => t.id)).toEqual(["done", "going", "bad"]);
    expect([run.done, run.running.length, run.failed.length]).toEqual([1, 1, 1]);
    expect(grabRun([task("x", { grabber: true, status: "completed", completedAt: 9 })]).files).toEqual([]);
  });

  it("shows a progress line while they download, and nothing once all are done", () => {
    const { rerender, container } = render(<GrabProgress tasks={[task("a", { grabber: true, status: "downloading", downloaded: 50, speed: 2048 }), task("b", { grabber: true, status: "completed", completedAt: 2000 })]} />);
    expect(screen.getByRole("status").textContent).toContain("Downloading files · 1 of 2 done · 2.0 KB/s");
    expect(screen.queryByText("Retry")).toBeNull();
    rerender(<GrabProgress tasks={[task("b", { grabber: true, status: "completed", completedAt: 2000 }), task("d", { status: "downloading" })]} />);
    expect(container.textContent).toBe("");
  });

  it("a failed file can be retried, and Clear takes it off without deleting it", () => {
    calls.length = 0;
    render(<GrabProgress tasks={[task("a", { grabber: true, status: "completed", completedAt: 2000 }), task("bad", { grabber: true, status: "failed" })]} />);
    expect(screen.getByRole("status").textContent).toContain("1 of 2 files downloaded · 1 file failed");
    fireEvent.click(screen.getByText("Retry"));
    expect(calls.at(-1)).toEqual({ cmd: "resume_task", args: { id: "bad" } });
    fireEvent.click(screen.getByText("Clear"));
    expect(calls.at(-1)).toEqual({ cmd: "remove_task", args: { id: "bad", deleteFile: false } });
  });
});
