// Owner, 2026-12-28 (after phase A): a refused link is said in a pop-up at the bottom (the toasts' place, amber edge,
// "Open in …" inside), not a banner that pushes the page down; and the link box keeps the focus.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { Toaster, useLinkNoteToast, type LinkNote } from "../src/ui/Toast";

// jsdom has no Web Animations (Animate UI's toast swaps a replaced toast's text with one).
Element.prototype.animate ??= (() => ({ finished: Promise.resolve(), cancel() {}, onfinish: null })) as unknown as Element["animate"];

function Box({ run }: { run: () => void }) {
  const [note, setNote] = useState<LinkNote>(null);
  useLinkNoteToast(note, setNote, () => setTimeout(() => document.querySelector<HTMLInputElement>("input")?.focus(), 0));
  return (
    <>
      <input placeholder="Paste any link" onChange={() => setNote(null)} />
      <button onClick={() => setNote({ text: "This is a web page, not a download.", label: "Open in Site grabber", run })}>refuse</button>
      <button onClick={() => setNote({ text: "That isn't a web address." })}>refuse2</button>
      <span data-testid="state">{note ? note.text : "none"}</span>
    </>
  );
}

const setup = () => {
  const run = vi.fn();
  render(
    <>
      <Toaster />
      <Box run={run} />
    </>,
  );
  return run;
};
const toastEl = () => document.querySelector("[data-windm-toast]");

describe("Refused-link pop-up", () => {
  it("shows as a warning pop-up with its button, and the box keeps the focus", async () => {
    vi.useFakeTimers();
    const run = setup();
    await act(async () => fireEvent.click(screen.getByText("refuse")));
    await act(async () => void vi.advanceTimersByTime(10));
    expect(toastEl()?.textContent).toContain("This is a web page, not a download.");
    expect(toastEl()?.className).toContain("border-l-4");
    expect(document.activeElement).toBe(screen.getByPlaceholderText("Paste any link"));
    await act(async () => fireEvent.click(screen.getByText("Open in Site grabber")));
    expect(run).toHaveBeenCalled();
    vi.useRealTimers();
  });
  it("one at a time: a second refusal replaces the first; typing closes it", async () => {
    setup();
    await act(async () => fireEvent.click(screen.getByText("refuse")));
    await act(async () => fireEvent.click(screen.getByText("refuse2")));
    expect(screen.getByTestId("state").textContent).toBe("That isn't a web address.");
    const shown = [...document.querySelectorAll("[data-windm-toast]")];
    expect(shown.length).toBe(1);
    expect(shown[0].textContent).toContain("That isn't a web address.");
    await act(async () => fireEvent.change(screen.getByPlaceholderText("Paste any link"), { target: { value: "x" } }));
    expect(screen.getByTestId("state").textContent).toBe("none");
  });
});
