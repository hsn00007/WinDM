// SVG grabber tools (owner, v1.3): change colors, size, stroke width and
// padding; optimize with SVGO (MIT, https://github.com/svg/svgo); export as
// SVG / PNG / WebP; copy the code, a data URI or a React component.
// Original code; SVGO does the optimizing.
import { optimize } from "svgo/browser";

export interface SvgEdit {
  /** original color (lowercase as written, or "currentColor") -> new hex */
  colors: Record<string, string>;
  width?: number;
  height?: number;
  strokeWidth?: number;
  /** extra space around the drawing, in px of the output size */
  padding?: number;
  optimize?: boolean;
}

const COLOR_ATTRS = ["fill", "stroke", "stop-color", "flood-color", "lighting-color", "color"];
const SKIP = /^(none|transparent|inherit|initial|unset|url\(.*)$/i;

function parse(svg: string): SVGSVGElement | null {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc.documentElement;
  if (!root || root.nodeName.toLowerCase() !== "svg" || doc.querySelector("parsererror")) return null;
  return root as unknown as SVGSVGElement;
}

function styleColors(el: Element): [string, string][] {
  const out: [string, string][] = [];
  const style = el.getAttribute("style");
  if (!style) return out;
  for (const part of style.split(";")) {
    const [k, v] = part.split(":").map((x) => x?.trim());
    if (k && v && COLOR_ATTRS.includes(k.toLowerCase())) out.push([k.toLowerCase(), v]);
  }
  return out;
}

/** Every color the SVG uses (fills, strokes, gradient stops, currentColor). */
export function colorsOf(svg: string): string[] {
  const root = parse(svg);
  if (!root) return [];
  const seen = new Set<string>();
  const all = [root, ...Array.from(root.querySelectorAll("*"))];
  for (const el of all) {
    for (const a of COLOR_ATTRS) {
      if (el === root && a === "color") continue; // the root's color is what currentColor draws: shown as currentColor
      const v = el.getAttribute(a)?.trim();
      if (v && !SKIP.test(v)) seen.add(v.toLowerCase() === "currentcolor" ? "currentColor" : v.toLowerCase());
    }
    for (const [k, v] of styleColors(el)) if (!(el === root && k === "color") && !SKIP.test(v)) seen.add(v.toLowerCase() === "currentcolor" ? "currentColor" : v.toLowerCase());
  }
  // Shapes with no fill at all are drawn black.
  if (!seen.size && root.querySelector("path,circle,rect,polygon,ellipse,polyline")) seen.add("#000000");
  return [...seen];
}

/** The color currentColor draws (the root's color attribute, else black). */
export function currentColorOf(svg: string): string {
  const c = parse(svg)?.getAttribute("color");
  return c ? toHex(c) : "#000000";
}

/** Any CSS color as #rrggbb (via a canvas). */
export function toHex(color: string, fallback = "#000000"): string {
  if (color === "currentColor") return fallback;
  const ctx = document.createElement("canvas").getContext("2d");
  if (!ctx) return fallback;
  ctx.fillStyle = "#010203";
  ctx.fillStyle = color;
  const v = String(ctx.fillStyle);
  return v.startsWith("#") ? v : fallback;
}

function viewBoxOf(root: SVGSVGElement): [number, number, number, number] {
  const vb = root.getAttribute("viewBox")?.trim().split(/[\s,]+/).map(Number);
  if (vb && vb.length === 4 && vb.every((n) => Number.isFinite(n))) return vb as [number, number, number, number];
  const w = parseFloat(root.getAttribute("width") ?? "") || 24;
  const h = parseFloat(root.getAttribute("height") ?? "") || 24;
  return [0, 0, w, h];
}

/** The size the SVG says it has (width/height, else its viewBox). */
export function sizeOf(svg: string): { width: number; height: number } {
  const root = parse(svg);
  if (!root) return { width: 24, height: 24 };
  const [, , vw, vh] = viewBoxOf(root);
  const w = parseFloat(root.getAttribute("width") ?? "");
  const h = parseFloat(root.getAttribute("height") ?? "");
  return { width: Math.round(w || vw) || 24, height: Math.round(h || vh) || 24 };
}

/** Apply the edits and return the new SVG text. */
export function applyEdit(svg: string, e: SvgEdit): string {
  const root = parse(svg);
  if (!root) return svg;
  root.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  const map = new Map(Object.entries(e.colors).map(([k, v]) => [k.toLowerCase(), v]));
  const all = [root, ...Array.from(root.querySelectorAll("*"))];
  // currentColor: give the root a color so it draws the picked color everywhere.
  if (map.has("currentcolor")) root.setAttribute("color", map.get("currentcolor")!);
  // no colors written at all: shapes are black by default
  if (map.has("#000000") && !colorsOf(svg).some((c) => c !== "#000000")) root.setAttribute("fill", map.get("#000000")!);
  for (const el of all) {
    for (const a of COLOR_ATTRS) {
      const v = el.getAttribute(a)?.trim().toLowerCase();
      if (v && map.has(v) && v !== "currentcolor") el.setAttribute(a, map.get(v)!);
    }
    const style = el.getAttribute("style");
    if (style) {
      el.setAttribute(
        "style",
        style
          .split(";")
          .map((part) => {
            const [k, v] = part.split(":");
            if (!k || !v) return part;
            const key = k.trim().toLowerCase();
            const val = v.trim().toLowerCase();
            // the root's own "color" is what currentColor draws
            if (el === root && key === "color" && map.has("currentcolor")) return `${k}:${map.get("currentcolor")}`;
            return COLOR_ATTRS.includes(key) && map.has(val) && val !== "currentcolor" ? `${k}:${map.get(val)}` : part;
          })
          .join(";"),
      );
    }
    if (e.strokeWidth != null && el !== root) {
      const stroke = el.getAttribute("stroke") ?? styleColors(el).find(([k]) => k === "stroke")?.[1];
      if ((stroke && stroke !== "none") || el.hasAttribute("stroke-width")) el.setAttribute("stroke-width", String(e.strokeWidth));
    }
  }
  if (e.strokeWidth != null && root.getAttribute("stroke") && root.getAttribute("stroke") !== "none") root.setAttribute("stroke-width", String(e.strokeWidth));

  let [x, y, w, h] = viewBoxOf(root);
  const outW = e.width ?? sizeOf(svg).width;
  const outH = e.height ?? sizeOf(svg).height;
  if (e.padding) {
    const px = (e.padding * w) / outW;
    const py = (e.padding * h) / outH;
    x -= px;
    y -= py;
    w += 2 * px;
    h += 2 * py;
  }
  root.setAttribute("viewBox", `${round(x)} ${round(y)} ${round(w)} ${round(h)}`);
  root.setAttribute("width", String(outW));
  root.setAttribute("height", String(outH));
  let out = new XMLSerializer().serializeToString(root);
  if (e.optimize) out = optimizeSvg(out);
  return out;
}

const round = (n: number) => Math.round(n * 1000) / 1000;

/** SVGO 4 with its default preset (it keeps the viewBox, so the SVG still scales). */
export function optimizeSvg(svg: string): string {
  try {
    return optimize(svg, { multipass: true, plugins: ["preset-default"] }).data;
  } catch {
    return svg;
  }
}

/** A small "data:image/svg+xml," URI for CSS (only the characters that must be escaped). */
export function dataUri(svg: string): string {
  const min = optimizeSvg(svg).replace(/"/g, "'").replace(/\s+/g, " ").trim();
  return (
    "data:image/svg+xml," +
    encodeURIComponent(min)
      .replace(/%20/g, " ")
      .replace(/%3D/g, "=")
      .replace(/%3A/g, ":")
      .replace(/%2F/g, "/")
      .replace(/%27/g, "'")
      .replace(/%2C/g, ",")
      .replace(/%3B/g, ";")
  );
}

/** A React component: JSX attribute names, a style object, and {...props}. */
export function reactComponent(svg: string, name: string): string {
  const comp =
    name
      .replace(/\.[a-z0-9]+$/i, "")
      .replace(/[^a-z0-9]+(.)?/gi, (_, c: string | undefined) => (c ? c.toUpperCase() : ""))
      .replace(/^[^a-z]+/i, "")
      .replace(/^./, (c) => c.toUpperCase()) || "Icon";
  let jsx = optimizeSvg(svg)
    .replace(/\sclass=/g, " className=")
    .replace(/\sxlink:href=/g, " xlinkHref=")
    .replace(/\sxmlns:xlink=/g, " xmlnsXlink=")
    .replace(/\s(?!data-|aria-)([a-z]+(?:-[a-z]+)+)=/g, (_, a: string) => " " + a.replace(/-([a-z])/g, (_m, c: string) => c.toUpperCase()) + "=")
    .replace(/\sstyle="([^"]*)"/g, (_, css: string) => {
      const pairs = css
        .split(";")
        .map((p) => p.split(":").map((x) => x.trim()))
        .filter(([k, v]) => k && v)
        .map(([k, v]) => `${k.replace(/-([a-z])/g, (_m, c: string) => c.toUpperCase())}: ${JSON.stringify(v)}`);
      return ` style={{ ${pairs.join(", ")} }}`;
    });
  jsx = jsx.replace(/^<svg([^>]*?)(\/?)>/, (_, attrs: string, self: string) => `<svg${attrs} {...props}${self}>`);
  return `export default function ${comp}(props) {\n  return (\n    ${jsx}\n  );\n}\n`;
}

/** Draw the SVG on a canvas and return PNG/WebP bytes as base64. */
export async function rasterize(svg: string, width: number, height: number, type: "image/png" | "image/webp"): Promise<string> {
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  try {
    const img = new Image();
    img.decoding = "async";
    await new Promise<void>((ok, fail) => {
      img.onload = () => ok();
      img.onerror = () => fail(new Error("This SVG can't be drawn as a picture."));
      img.src = url;
    });
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(width));
    canvas.height = Math.max(1, Math.round(height));
    canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
    const blob: Blob = await new Promise((ok, fail) => canvas.toBlob((b) => (b ? ok(b) : fail(new Error("Couldn't make the picture."))), type, 0.95));
    // Fix 28: a browser that can't make the asked type gives a PNG without an error (WebKitGTK on Linux has no WebP
    // encoder): never save that under a .webp name.
    if (blob.type !== type) throw new Error("This system can't make WebP pictures. Save as PNG instead.");
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let bin = "";
    for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(bin);
  } finally {
    URL.revokeObjectURL(url);
  }
}

/** The SVG as an <img> source. */
export const svgSrc = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;

// ---- color math for Fluent's ColorPicker (HSV, h 0-360, s/v 0-1)

export function hexToHsv(hex: string): { h: number; s: number; v: number } {
  const n = parseInt(hex.replace("#", "").padEnd(6, "0").slice(0, 6), 16);
  const r = ((n >> 16) & 255) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  let h = 0;
  if (d) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
  }
  return { h: (h * 60 + 360) % 360, s: max ? d / max : 0, v: max };
}

export function hsvToHex({ h, s, v }: { h: number; s: number; v: number }): string {
  const f = (n: number) => {
    const k = (n + h / 60) % 6;
    return Math.round((v - v * s * Math.max(0, Math.min(k, 4 - k, 1))) * 255);
  };
  return "#" + [f(5), f(3), f(1)].map((x) => x.toString(16).padStart(2, "0")).join("");
}
