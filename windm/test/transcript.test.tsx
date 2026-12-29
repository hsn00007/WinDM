// NEXT_CHANGES 22: the Download video window's "Also download the transcript" (YouTube only, off unless ticked,
// remembered in Settings; owner, 2026-12-27 / 28).
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { answers, calls } from "./setup";
import { VideoConfirmDialog, type PendingVideo } from "../src/fileinfo";
import type { Settings } from "../src/api";

// jsdom has no SVGGeometryElement; the ticked box's drawn check mark asks for it.
(globalThis as Record<string, unknown>).SVGGeometryElement ??= class extends SVGElement {};

const yt = "https://www.youtube.com/watch?v=abc123def45";
const pending = (over: Partial<PendingVideo> = {}): PendingVideo => ({ id: "w1", url: yt, quality: "best", title: "A video", thumbnail: null, site: "YouTube", label: null, size: null, ...over });
const settings = (over: Partial<Settings> = {}) => ({ downloadDir: "C:/dl", musicFormat: "mp3", ...over }) as Settings;

async function open(p: PendingVideo, s: Settings = settings()) {
  answers.set("analyze_video", () => ({ title: "A video", thumbnail: null, duration: 60, uploader: null, site: "YouTube", qualities: [{ id: "720", label: "720p", size: 1000 }], audios: [], subtitles: [] }));
  answers.set("add_media", () => ({ id: "t9" }));
  answers.set("answer_prestarted", () => ({ id: p.taskId }));
  const onDone = vi.fn();
  render(<VideoConfirmDialog pending={p} settings={s} onDone={onDone} />);
  await act(async () => {});
  return onDone;
}
const tick = () => screen.queryByRole("checkbox", { name: "Also download the transcript" });
const startClick = async () => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Start download" })));
  await act(async () => {});
};

describe("Also download the transcript", () => {
  it("a YouTube video: offered, off unless ticked; ticking is remembered and the download asks for it", async () => {
    await open(pending());
    const box = tick()!;
    expect(box).not.toBeNull();
    expect(box.getAttribute("aria-checked") ?? String((box as HTMLInputElement).checked)).not.toBe("true");
    await act(async () => fireEvent.click(box));
    expect(calls.find((c) => c.cmd === "set_settings")?.args).toMatchObject({ settings: { videoTranscript: true } });
    await startClick();
    expect(calls.find((c) => c.cmd === "add_media")?.args).toMatchObject({ extras: { transcript: true } });
  });
  it("unticked: the download doesn't ask for it", async () => {
    await open(pending());
    await startClick();
    const extras = calls.find((c) => c.cmd === "add_media")?.args?.extras as { transcript?: boolean };
    expect(extras.transcript).toBeFalsy();
  });
  it("remembered from Settings: ticked when the window opens", async () => {
    await open(pending(), settings({ videoTranscript: true }));
    const box = tick()!;
    expect(box.getAttribute("aria-checked") ?? String((box as HTMLInputElement).checked)).toBe("true");
  });
  it("another site: not offered", async () => {
    await open(pending({ url: "https://vimeo.com/12345" }), settings({ videoTranscript: true }));
    expect(tick()).toBeNull();
  });
  it("a video that already started at the page's pick gets the transcript before it's let through", async () => {
    await open(pending({ taskId: "pre1", quality: "720" }), settings({ videoTranscript: true }));
    await startClick();
    const i = calls.findIndex((c) => c.cmd === "set_task_transcript");
    expect(calls[i]?.args).toEqual({ id: "pre1", on: true });
    expect(i).toBeLessThan(calls.findIndex((c) => c.cmd === "answer_prestarted"));
  });
});
