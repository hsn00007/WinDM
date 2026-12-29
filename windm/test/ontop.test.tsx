// Q-5 (owner, 2026-12-28): "Countdown cancelled" isn't covered by a "Download complete" that comes right after it.
import { describe, expect, it } from "vitest";
import { act, render, screen } from "@testing-library/react";
import { notify, Toaster } from "../src/ui/Toast";

const g = globalThis as { SVGGeometryElement?: unknown };
g.SVGGeometryElement ??= class extends SVGElement {};
Element.prototype.animate ??= (() => ({ finished: Promise.resolve(), cancel() {}, onfinish: null })) as unknown as Element["animate"];
const titles = () => [...document.querySelectorAll("[data-slot=toast-title], .toast-title, [class*=Title]")].map((x) => x.textContent);
const order = () => [...document.querySelectorAll("[data-windm-toast]")].map((e) => (e.textContent ?? "").replace(/(A download started\.|small\.bin)$/, ""));
const wait = () => act(() => new Promise((r) => setTimeout(r, 50)));

describe("a pop-up kept in front", () => {
  it("plain pop-ups: the newest is first (run first: the pop-ups are shared)", async () => {
    render(<Toaster />);
    await act(async () => void notify.info("First"));
    await wait();
    await act(async () => void notify.success("Second"));
    await wait();
    expect(order().slice(0, 2)).toEqual(["Second", "First"]);
  });
  it("stays the newest pop-up when another comes after it, and both stay", async () => {
    render(<Toaster />);
    await act(async () => notify.onTop("info", "Countdown cancelled", "A download started."));
    await wait();
    await act(async () => void notify.success("Download complete", "small.bin"));
    await wait();
    expect(screen.getByText("Countdown cancelled")).toBeTruthy();
    expect(screen.getByText("Download complete")).toBeTruthy();
    // The pile lists the newest (front) pop-up first: see the plain case below.
    expect(order()).toEqual(["Countdown cancelled", "Download complete"]);
  });
});
