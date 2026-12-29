// Q-7 (owner, 2026-12-28): the time boxes can be typed into; a finished part moves on to the next one.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { TimeField } from "../src/ui/Field";

function setup(start = "08:00") {
  const seen = vi.fn();
  function Box() {
    const [v, setV] = useState(start);
    return <TimeField label="Start time" value={v} onChange={(x) => (setV(x), seen(x))} />;
  }
  render(<Box />);
  return { seen, hours: screen.getByLabelText("Start time hours") as HTMLInputElement, minutes: screen.getByLabelText("Start time minutes") as HTMLInputElement, ap: screen.getByLabelText("Start time AM or PM") as HTMLInputElement };
}

describe("TimeField typing", () => {
  it("two digits of hours save and move to the minutes", () => {
    const t = setup();
    t.hours.focus();
    fireEvent.change(t.hours, { target: { value: "1" } });
    expect(t.seen).not.toHaveBeenCalled();
    fireEvent.change(t.hours, { target: { value: "11" } });
    expect(t.seen).toHaveBeenLastCalledWith("11:00");
    expect(document.activeElement).toBe(t.minutes);
  });
  it("one hour digit that nothing can follow saves at once", () => {
    const t = setup();
    t.hours.focus();
    fireEvent.change(t.hours, { target: { value: "7" } });
    expect(t.seen).toHaveBeenLastCalledWith("07:00");
    expect(document.activeElement).toBe(t.minutes);
  });
  it("minutes, then AM / PM", () => {
    const t = setup("19:00");
    t.minutes.focus();
    fireEvent.change(t.minutes, { target: { value: "45" } });
    expect(t.seen).toHaveBeenLastCalledWith("19:45");
    expect(document.activeElement).toBe(t.ap);
    fireEvent.keyDown(t.ap, { key: "a" });
    expect(t.seen).toHaveBeenLastCalledWith("07:45");
  });
  it("a click beside the digits puts the cursor in the hours", () => {
    const t = setup();
    fireEvent.click(screen.getByRole("group", { name: "Start time" }));
    expect(document.activeElement).toBe(t.hours);
  });
  it("the picker stays open while typing moves from part to part", async () => {
    const t = setup();
    fireEvent.click(screen.getByRole("group", { name: "Start time" }));
    await act(async () => {});
    expect(screen.getByRole("listbox", { name: "Minute" })).toBeTruthy();
    fireEvent.change(t.hours, { target: { value: "9" } });
    await act(async () => {});
    expect(document.activeElement).toBe(t.minutes);
    expect(screen.queryByRole("listbox", { name: "Minute" })).toBeTruthy();
  });
});
