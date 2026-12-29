// Q-8 (owner, 2026-12-28): a cut-off file name shows its full name in a tooltip; a name that fits shows none.
import { describe, expect, it } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { FluentProvider, webDarkTheme } from "@fluentui/react-components";
import { CutText } from "../src/ui/Table";

function hover(cut: boolean) {
  render(
    <FluentProvider theme={webDarkTheme}>
      <CutText full="a-very-long-file-name-that-does-not-fit.zip" />
    </FluentProvider>,
  );
  const el = screen.getAllByText("a-very-long-file-name-that-does-not-fit.zip")[0];
  Object.defineProperty(el, "scrollWidth", { value: cut ? 300 : 100, configurable: true });
  Object.defineProperty(el, "clientWidth", { value: 100, configurable: true });
  fireEvent.pointerEnter(el);
  fireEvent.mouseEnter(el);
  return act(() => new Promise((r) => setTimeout(r, 400)));
}

describe("CutText", () => {
  it("a cut-off name shows a tooltip with the full name", async () => {
    await hover(true);
    expect(screen.getByRole("tooltip").textContent).toBe("a-very-long-file-name-that-does-not-fit.zip");
  });
  it("a name that fits shows none", async () => {
    await hover(false);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });
});
