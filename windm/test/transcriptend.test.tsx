// T-10 (owner, 2026-12-29): the add-on's "Download transcript" has no progress window; when it ends WinDM opens the
// download window straight at its end (engine/runners.rs). Opened on a finished transcript it shows "Download
// complete" with Open / Open folder; opened on a failed one, the same window with the error.
import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { DownloadWindow } from "../src/downloadwindow";
import type { Settings, Task } from "../src/api";

const t = (over: Partial<Task> = {}) =>
  ({ id: "tr1", kind: "video", quality: "transcript", status: "completed", fileName: "A video.txt", url: "https://www.youtube.com/watch?v=abc123def45", path: "C:/dl/Video/A video.txt", total: 40000, downloaded: 40000, speed: 0, connections: 1, category: "documents", ...over }) as Task;
const settings = { showCompleteWindow: true, speedLimitKbps: 0 } as Settings;

describe("Transcript end window (T-10)", () => {
  it("opened on a finished transcript: Download complete with Open and Open folder", () => {
    render(<DownloadWindow task={t()} settings={settings} onClose={vi.fn()} />);
    expect(screen.getByText(/Download complete/)).toBeTruthy();
    expect(screen.getAllByText("Open folder").length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: /^Open$/ })).toBeTruthy();
  });
  it("opened on a failed transcript: the error shows", () => {
    render(<DownloadWindow task={t({ status: "failed", error: "This video has no English transcript", downloaded: 0, total: undefined })} settings={settings} onClose={vi.fn()} />);
    expect(screen.queryByText(/Download complete/)).toBeNull();
    expect(screen.getAllByText(/no English transcript/).length).toBeGreaterThan(0);
    // T-17: nothing to limit or schedule for a transcript; Retry stays.
    expect(screen.queryByRole("button", { name: /^Speed/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /^When done/ })).toBeNull();
    expect(screen.getByRole("button", { name: /Retry/ })).toBeTruthy();
  });
  it("a normal video's failed window keeps Speed and When done (T-17)", () => {
    render(<DownloadWindow task={t({ quality: "best", status: "failed", error: "The connection kept failing.", fileName: "A video" })} settings={settings} onClose={vi.fn()} />);
    expect(screen.getByRole("button", { name: /^Speed/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^When done/ })).toBeTruthy();
  });
});
