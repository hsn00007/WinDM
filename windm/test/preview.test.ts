// 5.22 (phase B): the saved site's preview said "1 of 10" and Next did nothing (no other file had a preview).
import { describe, expect, it } from "vitest";
import { previewOrder } from "../src/grabber";

const files = ["doc.pdf", "pack.zip", "a.txt", "pic.png", "empty.png", "b.gif"].map((n) => ({ ext: n.split(".").pop()! }));

describe("previewOrder", () => {
  it("steps only through files with a preview", () => expect(previewOrder(files, 0)).toEqual([0, 3, 4, 5]));
  it("leaves out files the page can't show (an empty file)", () => expect(previewOrder(files, 0, (i) => i !== 4)).toEqual([0, 3, 5]));
  it("only one file with a preview: 1 of 1, nothing to step to", () => expect(previewOrder(files.slice(0, 3), 0)).toEqual([0]));
});
