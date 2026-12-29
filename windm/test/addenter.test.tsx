// Q-1 (owner, 2026-12-28): Enter in the Add download window starts the download, like the Start download button.
import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { answers, calls } from "./setup";
import { AddWindow } from "../src/fileinfo";
import type { Settings } from "../src/api";

const settings = { downloadDir: "C:/dl", connections: 8, onFileExists: "ask", showDownloadWindow: true } as unknown as Settings;
const info = { url: "https://example.test/a.zip", fileName: "a.zip", size: 1000, resumable: true, category: "compressed" };

function open(url = "") {
  answers.set("analyze_url", () => info);
  answers.set("add_task", () => ({ id: "t1", fileName: "a.zip" }));
  const onDone = vi.fn();
  render(<AddWindow pending={{ id: "w1", url }} settings={settings} tasks={[]} onDone={onDone} />);
  return onDone;
}
const added = () => calls.filter((c) => c.cmd === "add_task");
const flush = () => act(() => new Promise((r) => setTimeout(r, 60)));

describe("Enter in Add download", () => {
  it("in the address box, with the link read, starts the download", async () => {
    const onDone = open("https://example.test/a.zip");
    await flush();
    fireEvent.keyDown(screen.getByPlaceholderText("https://"), { key: "Enter" });
    await flush();
    expect(added()).toHaveLength(1);
    expect(added()[0].args).toMatchObject({ start: true });
    expect(onDone).toHaveBeenCalled();
  });
  it("a typed link not read yet is read first, then started", async () => {
    open();
    const box = screen.getByPlaceholderText("https://");
    fireEvent.change(box, { target: { value: "https://example.test/a.zip" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await flush();
    expect(calls.some((c) => c.cmd === "analyze_url")).toBe(true);
    expect(added()).toHaveLength(1);
  });
  it("in the File name box too", async () => {
    open("https://example.test/a.zip");
    await flush();
    const name = screen.getByDisplayValue("a.zip");
    fireEvent.keyDown(name, { key: "Enter" });
    await flush();
    expect(added()).toHaveLength(1);
  });
  it("does nothing with no link (Start download is greyed)", async () => {
    open();
    fireEvent.keyDown(screen.getByPlaceholderText("https://"), { key: "Enter" });
    await flush();
    expect(added()).toHaveLength(0);
  });
  it("a link that can't be read isn't started", async () => {
    open();
    answers.set("analyze_url", () => { throw "Couldn't reach the server"; });
    const box = screen.getByPlaceholderText("https://");
    fireEvent.change(box, { target: { value: "https://example.test/gone.zip" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await flush();
    expect(added()).toHaveLength(0);
  });
});
