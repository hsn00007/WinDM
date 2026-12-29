// Phase B (2026-12-28): Site grabber "Download N" gave one pop-up and one sound per file; must be one of each.
import { beforeEach, describe, expect, it, vi } from "vitest";

const cues: string[] = [];
const toasts: string[] = [];
const pages: string[] = [];
vi.mock("../src/sound", () => ({ cue: (n: string) => cues.push(n) }));
// `keyed` keeps one pop-up per id: a call for an id still showing replaces its text (closing it ends the group).
const shown = new Map<string, { i: number; close: () => void }>();
vi.mock("../src/ui/Toast", () => ({
  notify: {
    success: (title: string, d?: string) => toasts.push(`${title} · ${d}`),
    keyed: (id: string, title: string, d: string, _a: unknown, onClose: () => void) => {
      const old = shown.get(id);
      if (old) toasts[old.i] = `${title} · ${d}`;
      else shown.set(id, { i: toasts.push(`${title} · ${d}`) - 1, close: () => (shown.delete(id), onClose()) });
    },
  },
}));
vi.mock("../src/api", () => ({ api: {}, rememberPage: (p: string) => pages.push(p) }));

const { openBatch, taskFinished, rememberOnSuccess, batchDone } = await import("../src/grabbatch");
type T = Parameters<typeof taskFinished>[0];
const task = (id: string, status = "completed") => ({ id, status, fileName: `${id}.txt` }) as unknown as T;

beforeEach(() => {
  for (const p of [...shown.values()]) p.close();
  cues.length = 0;
  toasts.length = 0;
  pages.length = 0;
});

describe("grabber batch", () => {
  it("files that end before their id reaches the grabber give no pop-up or sound of their own", () => {
    const b = openBatch("D:/dl");
    for (let k = 0; k < 10; k++) {
      taskFinished(task(`a${k}`)); // ended before addTask returned
      b.add(`a${k}`);
      rememberOnSuccess(`a${k}`, "http://h/site/index.html");
    }
    expect(cues).toEqual([]);
    expect(toasts).toEqual([]);
    const ended = b.seal();
    expect(ended).toEqual({ count: 10, dir: "D:/dl" });
    batchDone(ended!);
    expect(cues).toEqual(["success"]);
    expect(toasts).toEqual(["Download complete · 10 files downloaded"]);
    expect(pages.at(-1)).toBe("http://h/site/index.html"); // 5.02: the page the files came from
  });

  it("files that end after they are added end the batch once", () => {
    const b = openBatch("D:/dl");
    b.add("b1");
    b.add("b2");
    expect(b.seal()).toBeNull();
    taskFinished(task("b1"));
    taskFinished(task("b2", "failed"));
    expect(cues).toEqual(["success"]);
    expect(toasts).toEqual(["Download complete · 1 file downloaded"]);
  });

  it("another download ending while a batch is being added still gets its own pop-up", () => {
    const b = openBatch("D:/dl");
    taskFinished(task("other"));
    expect(toasts).toEqual([]);
    b.add("c1");
    b.seal();
    expect(toasts).toEqual(["Download complete · other.txt"]);
    taskFinished(task("c1"));
    expect(toasts.at(-1)).toBe("Download complete · 1 file downloaded");
  });

  it("a single download outside a batch: its own pop-up and sound; a failed one only the error sound", () => {
    taskFinished(task("d1"));
    taskFinished(task("d2", "failed"));
    expect(cues).toEqual(["success", "error"]);
    expect(toasts).toEqual(["Download complete · d1.txt"]);
  });

  it("5.02: a failed download's page isn't kept", () => {
    rememberOnSuccess("e1", "http://h/empty.html");
    taskFinished(task("e1", "failed"));
    taskFinished(task("e2", "failed"));
    rememberOnSuccess("e2", "http://h/empty2.html");
    expect(pages).toEqual([]);
  });
});

describe("toast limit", async () => {
  vi.doUnmock("../src/ui/Toast");
  const { toastLimit } = await vi.importActual<typeof import("../src/ui/Toast")>("../src/ui/Toast");
  it("at least 3, more in a taller window", () => {
    expect(toastLimit(300)).toBe(3);
    expect(toastLimit(700)).toBe(5);
    expect(toastLimit(1080)).toBe(9);
  });

  it("downloads finishing while the pop-up is up join it: one pop-up, the count goes up (owner, after phase C)", () => {
    taskFinished(task("g1"));
    expect(toasts).toEqual(["Download complete · g1.txt"]);
    taskFinished(task("g2"));
    taskFinished(task("g3", "failed")); // a failure has its own error pop-up and doesn't count
    taskFinished(task("g4"));
    expect(toasts).toEqual(["Download complete · 3 files downloaded"]);
    expect(cues).toEqual(["success", "error"]); // one sound for the group (owner); a failure keeps its own
    shown.get("windm-done-group")!.close(); // its time ran out
    taskFinished(task("g5"));
    expect(toasts).toEqual(["Download complete · 3 files downloaded", "Download complete · g5.txt"]);
    expect(cues).toEqual(["success", "error", "success"]); // a new pop-up, a new sound
  });
});
