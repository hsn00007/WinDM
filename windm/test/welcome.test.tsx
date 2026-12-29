// Q-9 (owner, 2026-12-28): the first-start card shows the video tools' progress, says when they couldn't be fetched
// (Try again), ticks a connected browser and says when everything is ready.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { answers, calls, fire } from "./setup";
import { leftText, WelcomeCard } from "../src/welcome";

const g = globalThis as { SVGGeometryElement?: unknown };
g.SVGGeometryElement ??= class extends SVGElement {};
const none = { ytDlp: false, ffmpeg: false, deno: false, folder: "" };
const all = { ytDlp: true, ffmpeg: true, deno: true, folder: "" };
const tick = () => act(() => new Promise((r) => setTimeout(r, 30)));

describe("leftText", () => {
  it("says minutes, or less than a minute; nothing while the speed isn't known", () => {
    expect(leftText(120 * 1048576, 1048576)).toBe("about 2 min left");
    expect(leftText(10 * 1048576, 1048576)).toBe("less than a minute left");
    expect(leftText(10, 0)).toBeNull();
  });
});

describe("WelcomeCard", () => {
  it("shows a tool being fetched, then it's done", async () => {
    render(<WelcomeCard tools={none} onReady={() => {}} onHide={() => {}} />);
    await tick();
    await act(async () => fire("tools-progress", ["yt-dlp", 5 * 1048576, 22 * 1048576]));
    expect(screen.getByText("5.0 MB of 22.0 MB")).toBeTruthy();
    await act(async () => fire("tools-progress", ["deno", 0, 42 * 1048576]));
    expect(screen.getByText("Videos and music")).toBeTruthy(); // yt-dlp ticked once the next tool began
  });
  it("a failed fetch says so; Try again asks for the tools", async () => {
    answers.set("install_tools", () => all);
    render(<WelcomeCard tools={none} onReady={() => {}} onHide={() => {}} />);
    await tick();
    await act(async () => fire("tools-progress", ["failed", 0, null]));
    expect(screen.getByText("Couldn't get the video tools")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByText("Try again")));
    await tick();
    expect(calls.some((c) => c.cmd === "install_tools")).toBe(true);
    expect(screen.getByText("Video tools installed")).toBeTruthy();
  });
  it("a connected browser and the tools ready: it says so once", async () => {
    answers.set("addon_status", () => ["Edge", 5]);
    const onReady = vi.fn();
    render(<WelcomeCard tools={all} onReady={onReady} onHide={() => {}} />);
    await tick();
    expect(screen.getByText("Connected in Edge")).toBeTruthy();
    expect(screen.getByText("You're ready. Paste a link or download from your browser.")).toBeTruthy();
    expect(onReady).toHaveBeenCalledTimes(1);
  });
  it("Add opens the add-on's folder; Don't show this again hides it", async () => {
    const onHide = vi.fn();
    render(<WelcomeCard tools={all} onReady={() => {}} onHide={onHide} />);
    await tick();
    await act(async () => fireEvent.click(screen.getAllByText("Add")[0]));
    expect(calls.some((c) => c.cmd === "open_extension_folder")).toBe(true);
    fireEvent.click(screen.getByText("Don't show this again"));
    expect(onHide).toHaveBeenCalled();
  });
});
