// REVIEW 4: Table keys (ui/Table.tsx arrows, Shift, Home / End; usePageKeys' guards). Regressions here are silent.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render } from "@testing-library/react";
import { useState } from "react";
import { nextSelection, Table, usePageKeys, type Column } from "../src/ui/Table";

type Row = { id: string };
const rows: Row[] = ["a", "b", "c", "d"].map((id) => ({ id }));
const columns: Column<Row>[] = [{ id: "name", title: "Name", cell: (r) => r.id }];

function setup() {
  const seen: string[][] = [];
  function Harness() {
    const [sel, setSel] = useState(new Set<string>());
    return <Table columns={columns} rows={rows} rowId={(r) => r.id} selected={sel} onSelect={(s) => (setSel(s), seen.push([...s].sort()))} label="Test table" />;
  }
  const { container } = render(<Harness />);
  const wrap = container.firstElementChild as HTMLElement;
  const key = (key: string, mod: { shiftKey?: boolean; ctrlKey?: boolean } = {}) => act(() => void fireEvent.keyDown(wrap, { key, ...mod }));
  return { seen, key, last: () => seen.at(-1) };
}

describe("nextSelection", () => {
  const ids = ["a", "b", "c", "d"];
  it("a click selects only that row", () => expect([...nextSelection(ids, new Set(["a", "b"]), "a", "c", { ctrl: false, shift: false })]).toEqual(["c"]));
  it("Ctrl adds and removes", () => {
    expect([...nextSelection(ids, new Set(["a"]), "a", "c", { ctrl: true, shift: false })].sort()).toEqual(["a", "c"]);
    expect([...nextSelection(ids, new Set(["a", "c"]), "a", "c", { ctrl: true, shift: false })]).toEqual(["a"]);
  });
  it("Shift takes the range from the anchor, either way", () => {
    expect([...nextSelection(ids, new Set(), "b", "d", { ctrl: false, shift: true })]).toEqual(["b", "c", "d"]);
    expect([...nextSelection(ids, new Set(), "d", "b", { ctrl: false, shift: true })]).toEqual(["b", "c", "d"]);
  });
  it("Ctrl+Shift keeps what was selected", () => expect([...nextSelection(ids, new Set(["a"]), "c", "d", { ctrl: true, shift: true })].sort()).toEqual(["a", "c", "d"]));
  it("Shift without a known anchor selects one row", () => expect([...nextSelection(ids, new Set(), "x", "b", { ctrl: false, shift: true })]).toEqual(["b"]));
});

describe("Table arrow keys (fix 2.05)", () => {
  it("Down from nothing picks the first row, then moves; it stops at the end", () => {
    const t = setup();
    t.key("ArrowDown");
    expect(t.last()).toEqual(["a"]);
    t.key("ArrowDown");
    expect(t.last()).toEqual(["b"]);
    t.key("End");
    t.key("ArrowDown");
    expect(t.last()).toEqual(["d"]);
  });
  it("Up from nothing picks the last row; Home goes to the first", () => {
    const t = setup();
    t.key("ArrowUp");
    expect(t.last()).toEqual(["d"]);
    t.key("Home");
    expect(t.last()).toEqual(["a"]);
  });
  it("Shift grows the range from the anchor row and shrinks back", () => {
    const t = setup();
    t.key("ArrowDown");
    t.key("ArrowDown");
    t.key("ArrowDown", { shiftKey: true });
    expect(t.last()).toEqual(["b", "c"]);
    t.key("End", { shiftKey: true });
    expect(t.last()).toEqual(["b", "c", "d"]);
    t.key("Home", { shiftKey: true });
    expect(t.last()).toEqual(["a", "b"]);
  });
  it("Ctrl+arrow and other keys do nothing", () => {
    const t = setup();
    t.key("ArrowDown", { ctrlKey: true });
    t.key("x");
    expect(t.seen).toEqual([]);
  });
});

describe("usePageKeys guards", () => {
  function setupKeys() {
    const got = vi.fn();
    function Page() {
      usePageKeys((e) => got(e.key));
      return (
        <div>
          <button>More</button>
          <input aria-label="search" />
        </div>
      );
    }
    const r = render(<Page />);
    return { got, ...r };
  }
  it("a key on the page reaches the shortcut", () => {
    const { got } = setupKeys();
    fireEvent.keyDown(document.body, { key: "Delete" });
    expect(got).toHaveBeenCalledWith("Delete");
  });
  it("Enter / Space on a focused button press the button, not the shortcut (7.02)", () => {
    const { got, getByText } = setupKeys();
    fireEvent.keyDown(getByText("More"), { key: "Enter" });
    fireEvent.keyDown(getByText("More"), { key: " " });
    expect(got).not.toHaveBeenCalled();
    fireEvent.keyDown(getByText("More"), { key: "Delete" });
    expect(got).toHaveBeenCalledWith("Delete");
  });
  it("typing in a text field is never a shortcut", () => {
    const { got, getByLabelText } = setupKeys();
    fireEvent.keyDown(getByLabelText("search"), { key: "a", ctrlKey: true });
    expect(got).not.toHaveBeenCalled();
  });
  it("an open dialog or menu blocks them, a toast doesn't (fix 27)", () => {
    const { got } = setupKeys();
    const d = document.body.appendChild(Object.assign(document.createElement("div"), { role: "dialog" }));
    d.setAttribute("role", "dialog");
    fireEvent.keyDown(document.body, { key: "Delete" });
    expect(got).not.toHaveBeenCalled();
    d.setAttribute("data-windm-toast", "");
    fireEvent.keyDown(document.body, { key: "Delete" });
    expect(got).toHaveBeenCalledTimes(1);
    d.remove();
  });
  it("a key handled already is skipped, unless it was only blocked as a browser key", () => {
    const { got } = setupKeys();
    const handled = new KeyboardEvent("keydown", { key: "f", ctrlKey: true, cancelable: true });
    handled.preventDefault();
    window.dispatchEvent(handled);
    expect(got).not.toHaveBeenCalled();
    const browser = new KeyboardEvent("keydown", { key: "f", ctrlKey: true, cancelable: true });
    browser.preventDefault();
    (browser as KeyboardEvent & { windmBrowserKey?: boolean }).windmBrowserKey = true;
    window.dispatchEvent(browser);
    expect(got).toHaveBeenCalledWith("f");
  });
});

describe("Table row buttons without hover (full test N-1)", () => {
  it("a press right on a hidden row button selects the row and presses the button", async () => {
    const pressed = vi.fn();
    function Harness() {
      const [sel, setSel] = useState(new Set<string>());
      return (
        <Table
          columns={columns}
          rows={rows}
          rowId={(r) => r.id}
          selected={sel}
          onSelect={(s) => setSel(s)}
          label="Test table"
          rowEnd={(r) => (
            <button aria-label="More" onClick={() => pressed(r.id)}>
              ...
            </button>
          )}
        />
      );
    }
    const { getAllByLabelText } = render(<Harness />);
    const more = getAllByLabelText("More")[1];
    more.getBoundingClientRect = () => ({ left: 100, right: 120, top: 10, bottom: 30, width: 20, height: 20, x: 100, y: 10, toJSON: () => ({}) });
    const row = more.closest("[data-row-id]") as HTMLElement;
    await act(async () => {
      fireEvent.mouseDown(row, { button: 0, clientX: 110, clientY: 20 });
      await new Promise((r) => requestAnimationFrame(() => r(null)));
    });
    expect(pressed).toHaveBeenCalledWith("b");
  });
});

describe("Column title press (Q-6)", () => {
  function title() {
    const sort = vi.fn();
    const cols: Column<Row>[] = [{ id: "name", title: "Name", cell: (r) => r.id, onHeaderClick: sort }];
    const r = render(<Table columns={cols} rows={rows} rowId={(x) => x.id} selected={new Set()} onSelect={() => {}} label="Sort table" />);
    return { sort, cell: r.getByText("Name") };
  }
  it("a click sorts", () => {
    const t = title();
    fireEvent.mouseDown(t.cell, { clientX: 20, clientY: 10 });
    fireEvent.click(t.cell, { clientX: 21, clientY: 10 });
    expect(t.sort).toHaveBeenCalledTimes(1);
  });
  it("a drag that starts on the title doesn't sort", () => {
    const t = title();
    fireEvent.mouseDown(t.cell, { clientX: 20, clientY: 10 });
    fireEvent.click(t.cell, { clientX: 90, clientY: 14 });
    expect(t.sort).not.toHaveBeenCalled();
  });
});
