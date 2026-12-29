// T-9 (owner, 2026-12-29): every Speed box (download window / start window flyouts, row menu's Speed limit) shows
// KB/s | MB/s as two buttons side by side, no drop-down list (the flyout is a small window, a list hung out of it).
// T-8: the row menu's Speed limit box uses the dialog's own edge (no extra padding of its own).
import { describe, expect, it } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { SpeedField } from "../src/settings";
import { PreSpeedFlyout, RowSpeed } from "../src/downloadwindow";
import type { Task } from "../src/api";

describe("KB/s | MB/s buttons (T-9)", () => {
  it("no drop-down, two buttons; the picked unit is remembered", () => {
    let kb = 0;
    render(<SpeedField id="flyout" kbps={2048} min={8} onChange={(v) => (kb = v)} unitButtons />);
    expect(screen.queryByRole("combobox")).toBeNull();
    const mbBtn = screen.getByRole("tab", { name: "MB/s" });
    expect(screen.getByRole("tab", { name: "KB/s" }).getAttribute("aria-selected")).toBe("true");
    fireEvent.click(mbBtn);
    expect(mbBtn.getAttribute("aria-selected")).toBe("true");
    expect(localStorage.getItem("windm-speed-unit-flyout")).toBe("mb");
    // the number now reads in MB/s: 2048 KB/s = 2 MB/s
    const box = screen.getByRole("spinbutton", { name: "MB/s" }) as HTMLInputElement;
    expect(Number(box.value)).toBe(2);
    fireEvent.change(box, { target: { value: "3" } });
    fireEvent.blur(box);
    expect(kb).toBe(3072);
  });
  it("opens in the unit picked last time", () => {
    localStorage.setItem("windm-speed-unit-flyout", "mb");
    render(<SpeedField id="flyout" kbps={1024} min={8} onChange={() => {}} unitButtons />);
    expect(screen.getByRole("tab", { name: "MB/s" }).getAttribute("aria-selected")).toBe("true");
  });
  it("Settings › Speed keeps its drop-down", () => {
    render(<SpeedField id="down" kbps={0} min={0} onChange={() => {}} />);
    expect(screen.getByRole("combobox", { name: "Unit" })).toBeTruthy();
  });
  it("the start window's Speed flyout has the buttons and nothing grows under the box", () => {
    const { container } = render(<PreSpeedFlyout id="w1" appLimitKbps={0} />);
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(screen.getByRole("tab", { name: "KB/s" })).toBeTruthy();
    expect((container.firstChild as HTMLElement).style.paddingBottom).toBe("");
  });
});

describe("Row menu's Speed limit box (T-8)", () => {
  it("has the buttons and a plain Remember checkbox", async () => {
    const t = { id: "r1", kind: "file", status: "paused", fileName: "a.zip", url: "https://example.test/a.zip", speedLimitKbps: 0, category: "compressed" } as Task;
    await act(async () => void render(<RowSpeed tasks={[t]} />));
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(screen.getByRole("tab", { name: "MB/s" })).toBeTruthy();
    expect(screen.getByText("Remember for example.test")).toBeTruthy();
  });
});
