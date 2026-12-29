// 3.03: the Speed flyout's KB/s / MB/s list never stayed open. The flyout window grows for the list, and Radix Select
// closes on any window "resize": the window's own growth closed it at once. holdOwnResize (ownresize.ts) keeps the
// window's own resize events from the page while it resizes itself.
import { afterEach, describe, expect, it } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { SpeedField } from "../src/settings";
import { holdOwnResize } from "../src/ownresize";

function openUnit() {
  render(<SpeedField id="t-flyout" kbps={512} min={8} onChange={() => {}} />);
  const trigger = screen.getByRole("combobox", { name: "Unit" });
  fireEvent.keyDown(trigger, { key: "ArrowDown" });
  return trigger;
}

// jsdom has no SVGGeometryElement (Animate UI's item indicator checks for it).
const g = globalThis as { SVGGeometryElement?: unknown };
g.SVGGeometryElement ??= class extends SVGElement {};
// jsdom has no scrollIntoView (Radix Select calls it).
Element.prototype.scrollIntoView ??= () => {};

let hold: ReturnType<typeof holdOwnResize> | null = null;
afterEach(() => {
  hold?.stop();
  hold = null;
});

describe("Speed unit list in a window that resizes itself (3.03)", () => {
  it("without the hold, the window's resize closes the list (the bug)", () => {
    const trigger = openUnit();
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    act(() => void window.dispatchEvent(new Event("resize")));
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
  });
  it("the window's own resize keeps it open", () => {
    hold = holdOwnResize();
    const trigger = openUnit();
    hold.mark();
    act(() => void window.dispatchEvent(new Event("resize")));
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
  });
  it("a resize the window didn't ask for still closes it", () => {
    hold = holdOwnResize();
    const trigger = openUnit();
    act(() => void window.dispatchEvent(new Event("resize")));
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
  });
});
