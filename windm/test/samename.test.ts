// REVIEW 2: Site grabber Download with same-named links (fix 5 broke once in part B).
import { describe, expect, it } from "vitest";
import { sameNameRepeats } from "../src/samename";

const at = (name: string, folder = "D:/dl") => ({ folder, name });

describe("sameNameRepeats", () => {
  it("first of each name is left alone", () => expect(sameNameRepeats([at("a.png"), at("b.png")])).toEqual([]));
  it("the 2nd and 3rd photo.png stand for photo (1) and (2)", () =>
    expect(sameNameRepeats([at("photo.png"), at("x.zip"), at("photo.png"), at("photo.png")])).toEqual([[2, 1], [3, 2]]));
  it("links not in the folder yet don't count, and keep their places", () =>
    expect(sameNameRepeats([null, at("p.png"), undefined, at("p.png")])).toEqual([[3, 1]]));
  it("the same name in another folder is another file", () => expect(sameNameRepeats([at("p.png", "A"), at("p.png", "B")])).toEqual([]));
});
