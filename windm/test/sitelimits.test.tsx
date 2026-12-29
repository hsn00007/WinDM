// Q-2 (owner, 2026-12-28): Settings › Speed lists the remembered site speed limits; Remove and Remove all take them off.
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { limitText, SiteLimits } from "../src/sitesskip";

describe("Sites with their own limit", () => {
  it("writes limits in KB/s or MB/s", () => {
    expect(limitText(500)).toBe("500 KB/s");
    expect(limitText(1024)).toBe("1 MB/s");
    expect(limitText(1536)).toBe("1.5 MB/s");
  });
  it("lists each site with its limit, sorted", () => {
    render(<SiteLimits limits={{ "files.example.com": 2048, "cdn.test": 300 }} onChange={() => {}} />);
    const items = screen.getAllByRole("listitem").map((x) => x.textContent);
    expect(items).toEqual(["cdn.test300 KB/s", "files.example.com2 MB/s"]);
    expect(screen.getByText("2 sites")).toBeTruthy();
  });
  it("Remove takes one site off, Remove all every site", () => {
    const onChange = vi.fn();
    render(<SiteLimits limits={{ "a.test": 100, "b.test": 200 }} onChange={onChange} />);
    fireEvent.click(screen.getByLabelText("Remove a.test"));
    expect(onChange).toHaveBeenLastCalledWith({ "b.test": 200 });
    fireEvent.click(screen.getByText("Remove all"));
    expect(onChange).toHaveBeenLastCalledWith({});
  });
  it("says so when there are none", () => {
    render(<SiteLimits limits={{}} onChange={() => {}} />);
    expect(screen.getByText("No sites yet")).toBeTruthy();
    expect(screen.queryByRole("list")).toBeNull();
  });
});
