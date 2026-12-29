// T-5 (owner, 2026-12-29): the Site grabber's files have no download limit and don't count toward "Downloads at the
// same time" (the engine's `busy_outside_queues` / `next_to_start` do the same).
import { describe, expect, it } from "vitest";
import type { AppState, Task } from "../src/api";
import { placeFreed, runningOutsideQueues } from "../src/limit";

const task = (id: string, status: Task["status"], grabber?: boolean) => ({ id, status, queue: null, grabber }) as Task;
const state = (tasks: Task[], maxConcurrent = 2) => ({ tasks, queues: [], settings: { maxConcurrent } }) as unknown as AppState;

describe("Downloads at the same time", () => {
  it("doesn't count the Site grabber's files", () => {
    const s = state([task("a", "downloading"), task("g1", "downloading", true), task("g2", "downloading", true), task("w", "queued")]);
    expect(runningOutsideQueues(s).map((t) => t.id)).toEqual(["a"]);
    expect(placeFreed(s, "w")).toBe(true);
  });
});
