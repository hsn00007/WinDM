// WinDM theme: Fluent UI React's own createDarkTheme/createLightTheme,
// built from the Windows accent color, with the colors WinUI 3 (the
// Settings app's UI framework) uses. Values are copied from Microsoft's
// source: microsoft-ui-xaml/controls/dev/CommonStyles/Common_themeresources_any.xaml
// https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/Common_themeresources_any.xaml
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { BrandVariants, createDarkTheme, createLightTheme, Theme, tokens } from "@fluentui/react-components";
// WCAG contrast from colorjs.io (https://colorjs.io/docs/contrast), its tree-shakable functions (owner, FEEDBACK #104).
import { ColorSpace, contrastWCAG21, sRGB, XYZ_D65 } from "colorjs.io/fn";

ColorSpace.register(XYZ_D65);
ColorSpace.register(sRGB);
/** WCAG 2.1 contrast ratio of two opaque colors (1 … 21). */
export const contrast = (a: string, b: string) => contrastWCAG21(a, b);

// v1.5 sizes (owner): corners 8 px on controls and 12 px on panels and pop-ups, from Fluent's own tokens.
export const RADIUS = tokens.borderRadiusXLarge;
export const PANEL_RADIUS = tokens.borderRadius2XLarge;
/** A frosted pop-up surface (WinUI Acrylic values, see winui.acrylic). */
export const frosted = {
  backgroundColor: "var(--windm-acrylic)",
  backdropFilter: "blur(30px) saturate(125%)",
  border: "1px solid var(--windm-flyout-stroke)",
  boxShadow: tokens.shadow28,
  // WinUI uses the brush's FallbackColor when the blur can't be drawn.
  "@supports not (backdrop-filter: blur(1px))": { backgroundColor: "var(--windm-acrylic-fallback)" },
};

export type Mode = "dark" | "light";

// Only used when Windows doesn't report an accent (development on Linux).
// On Windows the real palette always comes from UISettings (accent.rs).
const DEFAULT_PALETTE = ["#002642", "#004275", "#005a9e", "#0078d4", "#429ce3", "#76b9ed", "#a6d8ff"];

// XAML #AARRGGBB → CSS rgba()
function xaml(argb: string): string {
  const h = argb.replace("#", "");
  if (h.length === 6) return `#${h}`;
  const a = parseInt(h.slice(0, 2), 16) / 255;
  const [r, g, b] = [2, 4, 6].map((i) => parseInt(h.slice(i, i + 2), 16));
  return `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
}

export const winui = {
  dark: {
    layer: xaml("#4C3A3A3A"), // LayerFillColorDefault (content panel beside the sidebar)
    card: xaml("#0DFFFFFF"), // CardBackgroundFillColorDefault
    cardSecondary: xaml("#08FFFFFF"), // CardBackgroundFillColorSecondary
    cardStroke: xaml("#19000000"), // CardStrokeColorDefault
    controlHover: xaml("#15FFFFFF"), // ControlFillColorSecondary
    controlPressed: xaml("#08FFFFFF"), // ControlFillColorTertiary
    subtleHover: xaml("#0FFFFFFF"), // SubtleFillColorSecondary
    subtlePressed: xaml("#0AFFFFFF"), // SubtleFillColorTertiary
    textSecondary: xaml("#C5FFFFFF"), // TextFillColorSecondary
    textTertiary: xaml("#87FFFFFF"), // TextFillColorTertiary
    divider: xaml("#15FFFFFF"), // DividerStrokeColorDefault
    base: xaml("#202020"), // SolidBackgroundFillColorBase
    caution: xaml("#433519"), // SystemFillColorCautionBackground
    critical: xaml("#442726"), // SystemFillColorCriticalBackground
    success: xaml("#6CCB5F"), // SystemFillColorSuccess
    textOnAccent: "#000000", // TextOnAccentFillColorPrimary
    control: xaml("#0FFFFFFF"), // ControlFillColorDefault
    controlDisabled: xaml("#0BFFFFFF"), // ControlFillColorDisabled
    controlAlt: xaml("#19000000"), // ControlAltFillColorSecondary
    inputActive: xaml("#B31E1E1E"), // ControlFillColorInputActive
    controlStroke: xaml("#12FFFFFF"), // ControlStrokeColorDefault
    controlStroke2: xaml("#18FFFFFF"), // ControlStrokeColorSecondary
    controlStrong: xaml("#8BFFFFFF"), // ControlStrongStrokeColorDefault (text box bottom line, scrollbar thumb)
    // v1.5: pop-ups, menus and the frosted Settings / Scheduler / speed pop-ups.
    // AcrylicBackgroundFillColorDefaultBrush (AcrylicBrush_themeresources.xaml): TintColor #2C2C2C, luminosity 0.96.
    acrylic: "rgba(44, 44, 44, 0.96)",
    acrylicFallback: xaml("#2C2C2C"), // its FallbackColor (when the blur isn't available)
    flyoutStroke: xaml("#33000000"), // SurfaceStrokeColorFlyout
    smoke: xaml("#4D000000"), // SmokeFillColorDefault (behind a pop-up)
    layerAlt: xaml("#0DFFFFFF"), // LayerFillColorAlt (the floating sidebar)
    cardHover: xaml("#15FFFFFF"), // ControlFillColorSecondary (card hover)
    cautionFill: xaml("#FCE100"), // SystemFillColorCaution (paused)
    criticalFill: xaml("#FF99A4"), // SystemFillColorCritical (failed)
    cautionText: xaml("#FCE100"), // SystemFillColorCaution
    accentDisabled: xaml("#28FFFFFF"), // AccentFillColorDisabled
    textOnAccentDisabled: xaml("#87FFFFFF"), // TextOnAccentFillColorDisabled
  },
  light: {
    layer: xaml("#80FFFFFF"), // LayerFillColorDefault
    card: xaml("#B3FFFFFF"),
    cardSecondary: xaml("#80F6F6F6"),
    cardStroke: xaml("#0F000000"),
    controlHover: xaml("#80F9F9F9"),
    controlPressed: xaml("#4DF9F9F9"),
    subtleHover: xaml("#09000000"),
    subtlePressed: xaml("#06000000"),
    textSecondary: "#3C4149", // Linear light (owner, 2026-11-28), = v2.light.text2
    // WinUI's TextFillColorTertiary (#72000000) is only 3.3:1 on the light background, under WCAG AA (4.5:1); light
    // mode uses TextFillColorSecondary for it instead (6:1) (FEEDBACK #104).
    textTertiary: "#6F6E77", // Linear light, = v2.light.text3 (5:1 on white, 4.75:1 on the page)
    divider: xaml("#0F000000"),
    base: "#F9F8F9", // Linear light page color (owner, 2026-11-28)
    caution: xaml("#FFF4CE"),
    critical: xaml("#FDE7E9"),
    success: xaml("#0F7B0F"),
    textOnAccent: "#FFFFFF",
    control: xaml("#B3FFFFFF"),
    controlDisabled: xaml("#4DF9F9F9"), // ControlFillColorDisabled
    controlAlt: xaml("#06000000"), // ControlAltFillColorSecondary
    inputActive: xaml("#FFFFFF"),
    controlStroke: xaml("#0F000000"),
    controlStroke2: xaml("#29000000"),
    controlStrong: xaml("#72000000"),
    // AcrylicBackgroundFillColorDefaultBrush (light): TintColor #FCFCFC, luminosity 0.85.
    acrylic: "rgba(252, 252, 252, 0.85)",
    acrylicFallback: xaml("#F9F9F9"),
    flyoutStroke: xaml("#0F000000"),
    smoke: xaml("#4D000000"),
    layerAlt: xaml("#FFFFFF"),
    cardHover: xaml("#80F9F9F9"),
    cautionFill: xaml("#9D5D00"),
    criticalFill: xaml("#C42B1C"),
    cautionText: xaml("#9D5D00"),
    accentDisabled: xaml("#37000000"), // AccentFillColorDisabled
    textOnAccentDisabled: "#FFFFFF", // TextOnAccentFillColorDisabled
  },
};

// v2 colors: the 20 "WinDM colors" variables of the Figma components page (dark, owner-approved v2.2 values) and,
// for light mode, the WinUI light brush with the same role (owner, 2026-11-25). Accent comes from Windows (brand tokens).
// (design reference)
export const v2 = {
  dark: {
    base: "#202020", // SolidBackgroundFillColorBase
    layer: xaml("#4C3A3A3A"), // LayerFillColorDefault
    tableArea: xaml("#333A3A3A"), // owner: #3A3A3A at 20 %
    card: xaml("#0DFFFFFF"), // CardBackgroundFillColorDefault
    infoPanel: xaml("#08FFFFFF"), // owner: white 3 % (CardBackgroundFillColorSecondary)
    frost: xaml("#FA2C2C2C"), // owner: Acrylic tint #2C2C2C at 98 %
    smoke: xaml("#4D000000"), // SmokeFillColorDefault
    field: xaml("#0AFFFFFF"), // owner: white 4 %
    fieldLine: "transparent", // only light mode draws a line around fields
    button: xaml("#0FFFFFFF"), // ControlFillColorDefault (white 6 %)
    hover: xaml("#0DFFFFFF"), // owner: white 5 % (sidebar / row hover and selected)
    selected: xaml("#17FFFFFF"), // Figma "Table row": white 9 %
    segmentOn: xaml("#1AFFFFFF"), // Figma segmented switcher, picked option: white 10 %
    placeholder: "#A3A3A3", // Figma field placeholder
    navText: "#E6E6E6", // Figma sidebar item text
    strokeCard: xaml("#1A000000"), // CardStrokeColorDefault
    divider: xaml("#14FFFFFF"), // DividerStrokeColorDefault
    strokeFlyout: xaml("#33000000"), // SurfaceStrokeColorFlyout
    text: "#FFFFFF", // TextFillColorPrimary
    text2: xaml("#C4FFFFFF"), // TextFillColorSecondary
    text3: xaml("#87FFFFFF"), // TextFillColorTertiary
    success: "#6CCB5F", // SystemFillColorSuccess
    caution: "#FCE100", // SystemFillColorCaution
    critical: "#FF99A4", // SystemFillColorCritical
  },
  // Light (owner, 2026-11-28: picked the "Linear" mock-up, docs/plans/light-mode/light-linear.png). Colors read from
  // Linear's own stylesheet (https://linear.app, [data-theme="light"] --color-*), mapped in tools/palette-mock.js.
  light: {
    base: "#F9F8F9", // Linear: page / sidebar
    layer: xaml("#80FFFFFF"),
    tableArea: "#FFFFFF", // Linear: content area
    card: "#FFFFFF",
    infoPanel: "#FFFFFF", // the content area's white: #F9F8F9 merged into the sidebar (owner, 2026-11-29)
    frost: "#FFFFFF",
    smoke: xaml("#4D000000"),
    field: "#FFFFFF",
    fieldLine: "#DCDBDD", // Linear: field border (fields get a 1 px line so they don't vanish on white)
    button: "#FFFFFF",
    hover: "#F4F2F4",
    selected: "#E9E8EA",
    segmentOn: "#FFFFFF",
    placeholder: "#6F6E77", // = text3
    navText: "#282A30", // = text
    strokeCard: "#E9E8EA",
    divider: "#E9E8EA",
    strokeFlyout: "#E9E8EA",
    text: "#282A30",
    text2: "#3C4149",
    text3: "#6F6E77",
    success: "#0F7B0F",
    // WinUI's caution / critical (#9D5D00 / #C42B1C) made 10 % / 7 % darker, so the Paused / Failed pills pass AA
    // (4.5:1) on their 16 % tint over the panel (#F9F8F9): 3.99 → 4.65, 4.16 → 4.63 (owner, 2026-11-28 late).
    caution: "#8D5400",
    critical: "#B6281A",
  },
};
/** v2 color as a CSS variable, e.g. `c.frost` → `var(--v2-frost)`. */
export const c = Object.fromEntries(Object.keys(v2.dark).map((k) => [k, `var(--v2-${k})`])) as Record<keyof typeof v2.dark, string>;
/** v2 sizes (Figma components page): 28 px controls, 8 px corners, 32 px table rows. */
export const size = { control: "28px", row: "32px", radius: tokens.borderRadiusXLarge, panelRadius: tokens.borderRadius2XLarge };
/** v2 pop-up surface: frost + background blur 60 (Figma `surface/frost`). */
export const frost = {
  backgroundColor: c.frost,
  backdropFilter: "blur(60px)",
  border: `1px solid ${c.strokeFlyout}`,
  boxShadow: tokens.shadow28,
};

export const captionCloseHover = "#C42B1C"; // SystemFillColorCritical (light), the Windows close-button red

function hexToRgb(h: string) {
  const n = parseInt(h.replace("#", ""), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function mix(a: string, b: string, t: number) {
  const [x, y] = [hexToRgb(a), hexToRgb(b)];
  const c = x.map((v, i) => Math.round(v + (y[i] - v) * t));
  return `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

function alpha(hex: string, a: number) {
  const [r, g, b] = hexToRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

// Fluent's brand ramp needs 16 shades (10 dark … 160 light). Spread the 7
// Windows accent shades across it, from near-black to near-white.
function brandRamp(p: string[]): BrandVariants {
  const stops = ["#050505", ...p, "#f5f5f5"];
  const ramp: Record<number, string> = {};
  for (let i = 0; i < 16; i++) {
    const pos = (i / 15) * (stops.length - 1);
    const lo = Math.floor(pos);
    const hi = Math.min(lo + 1, stops.length - 1);
    ramp[(i + 1) * 10] = mix(stops[lo], stops[hi], pos - lo);
  }
  return ramp as BrandVariants;
}

/** The first shade that passes, else the darkest (Dark3). */
function lightAccent(shades: string[], ok: (x: string) => boolean) {
  return shades.find(ok) ?? shades[shades.length - 1];
}

export function buildTheme(mode: Mode, palette: string[] | null): Theme {
  const p = palette && palette.length === 7 ? palette : DEFAULT_PALETTE;
  const brand = brandRamp(p);
  const base = mode === "dark" ? createDarkTheme(brand) : createLightTheme(brand);
  const w = winui[mode];
  // AccentFillColorDefault: SystemAccentColorLight2 (dark) / Dark1 (light); hover 0.9, pressed 0.8 opacity.
  // AccentTextFillColorPrimary: Light3 (dark) / Dark2 (light).
  // Light mode (FEEDBACK #104): Windows' own dark shades, and when an accent is so light that a shade fails WCAG AA
  // (white text on the fill 4.5:1 and the fill 3:1 on the page; accent text 4.5:1 on the page and on cards), the next
  // darker Windows shade (Dark1 → Dark2 → Dark3) is used instead.
  const fill = mode === "dark" ? p[5] : lightAccent([p[2], p[1], p[0]], (x) => contrast(w.textOnAccent, x) >= 4.5 && contrast(x, w.base) >= 3);
  const text = mode === "dark" ? p[6] : lightAccent([p[1], p[0]], (x) => contrast(x, w.base) >= 4.5 && contrast(x, "#FFFFFF") >= 4.5);
  // Light: Linear's text color (owner, 2026-11-28); dark keeps Fluent's own.
  const fg1 = mode === "light" ? v2.light.text : base.colorNeutralForeground1;
  // Settings › Font sets --windm-font on the page root (applyText); Windows' own font when it isn't set.
  const font = `var(--windm-font, ${DEFAULT_FONT})`;
  return {
    ...base,
    fontFamilyBase: font,
    colorBrandBackground: fill,
    colorBrandBackgroundHover: alpha(fill, 0.9),
    colorBrandBackgroundPressed: alpha(fill, 0.8),
    colorBrandBackgroundSelected: fill,
    colorCompoundBrandBackground: fill,
    colorCompoundBrandBackgroundHover: alpha(fill, 0.9),
    colorCompoundBrandBackgroundPressed: alpha(fill, 0.8),
    colorCompoundBrandStroke: fill,
    colorCompoundBrandStrokeHover: alpha(fill, 0.9),
    colorCompoundBrandStrokePressed: alpha(fill, 0.8),
    colorNeutralForegroundOnBrand: w.textOnAccent,
    colorBrandForeground1: text,
    colorBrandForeground2: text,
    colorBrandForegroundLink: text,
    colorBrandForegroundLinkHover: alpha(text, 0.9),
    colorBrandForegroundLinkPressed: alpha(text, 0.8),
    colorBrandStroke1: fill,
    colorNeutralForeground1: fg1,
    colorNeutralForeground2: w.textSecondary,
    colorNeutralForeground3: w.textTertiary,
    // Fluent turns subtle / transparent buttons, menu items and tabs accent-colored on hover and press. The owner
    // wants no accent on any hover (v1.8 test #80) and no accent flash when a filter chip is clicked (#81): they get
    // the primary text color instead.
    colorNeutralForeground2BrandHover: fg1,
    colorNeutralForeground2BrandPressed: fg1,
    colorNeutralForeground3BrandHover: fg1,
    colorNeutralForeground3BrandPressed: fg1,
    // Menu item icons turn "BrandSelected" on hover (Fluent MenuItem styles): no accent there either (FEEDBACK #88).
    colorNeutralForeground2BrandSelected: fg1,
    colorNeutralForeground3BrandSelected: fg1,
    colorSubtleBackgroundHover: w.subtleHover,
    colorSubtleBackgroundPressed: w.subtlePressed,
    colorSubtleBackgroundSelected: w.subtleHover,
    colorTransparentBackgroundHover: w.subtleHover,
    colorTransparentBackgroundPressed: w.subtlePressed,
    // Paused progress bars carry white text: Fluent's light orange (#F7630C) gives 3.1:1, so light mode uses WinUI's
    // SystemFillColorCaution (#9D5D00, 5.3:1) (FEEDBACK #104).
    ...(mode === "light" ? { colorStatusWarningBackground3: w.cautionFill, colorPaletteDarkOrangeBackground3: w.cautionFill } : {}),
  };
}

/** WinUI colors as CSS variables (used by WinDM's own styles and the see-through controls). */
/** The theme's accent as page-root variables, for parts drawn outside Fluent's provider (Animate UI's pop-ups, see
 * tailwind.css). */
export function accentVars(theme: { colorBrandBackground: string; colorNeutralForegroundOnBrand: string }) {
  return { "--windm-accent": theme.colorBrandBackground, "--windm-accent-text": theme.colorNeutralForegroundOnBrand } as Record<string, string>;
}

export const DEFAULT_FONT = '"Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif';
// 0 = not applied yet in this page: WebView2 keeps its zoom across a reload, so the first apply always sets it.
let zoom = 0;
/** The Size setting as a factor (1, 1.12, 1.25): small windows size themselves with it (smallwindow.tsx). */
export const uiZoom = () => zoom || 1;

/** Settings › Appearance › Font and Size for this window: the font as a page-root variable (Fluent's fontFamilyBase
 *  and the body use it), the size as WebView2's own zoom (like Ctrl + plus), https://v2.tauri.app/reference/javascript/api/namespacewebview/#setzoom */
export function applyText(fontFamily: string | undefined, uiSize: number | undefined) {
  const name = (fontFamily ?? "").replace(/["\\;{}]/g, "").trim();
  document.documentElement.style.setProperty("--windm-font", name ? `"${name}", ${DEFAULT_FONT}` : DEFAULT_FONT);
  const z = [100, 112, 125].includes(uiSize ?? 100) ? (uiSize ?? 100) / 100 : 1;
  if (z === zoom) return Promise.resolve();
  zoom = z;
  try {
    return getCurrentWebview().setZoom(z).catch(() => {});
  } catch {
    return Promise.resolve(); // a plain browser (UI checks without Tauri)
  }
}

/** Page root: the variables above plus `dark` for Tailwind's dark: variant (Animate UI's components). */
export function applyRootTheme(vars: Record<string, string>, dark: boolean) {
  const root = document.documentElement;
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, String(v));
  root.classList.toggle("dark", dark);
}

export function winuiVars(mode: Mode) {
  const w = winui[mode];
  return {
    "--windm-card": w.card,
    "--windm-layer": w.layer,
    "--windm-base": w.base,
    "--windm-card-secondary": w.cardSecondary,
    "--windm-card-stroke": w.cardStroke,
    "--windm-control-hover": w.controlHover,
    "--windm-control-pressed": w.controlPressed,
    "--windm-subtle-hover": w.subtleHover,
    "--windm-subtle-pressed": w.subtlePressed,
    "--windm-text-secondary": w.textSecondary,
    "--windm-divider": w.divider,
    "--windm-success": w.success,
    "--windm-control": w.control,
    "--windm-control-disabled": w.controlDisabled,
    "--windm-control-alt": w.controlAlt,
    "--windm-input-active": w.inputActive,
    "--windm-control-stroke": w.controlStroke,
    "--windm-control-stroke2": w.controlStroke2,
    "--windm-control-strong": w.controlStrong,
    "--windm-scroll-thumb": w.controlStrong,
    "--windm-text-tertiary": w.textTertiary,
    "--windm-acrylic": w.acrylic,
    "--windm-acrylic-fallback": w.acrylicFallback,
    "--windm-flyout-stroke": w.flyoutStroke,
    "--windm-smoke": w.smoke,
    "--windm-layer-alt": w.layerAlt,
    "--windm-card-hover": w.cardHover,
    "--windm-caution": w.cautionFill,
    "--windm-critical": w.criticalFill,
    "--windm-accent-disabled": w.accentDisabled,
    "--windm-text-on-accent-disabled": w.textOnAccentDisabled,
    ...Object.fromEntries(Object.entries(v2[mode]).map(([k, v]) => [`--v2-${k}`, v])),
  } as Record<string, string>;
}

// --- Custom theme (owner, 2026-11-27: Appearance page, Linear-style: accent + background + contrast) --------------
// WinDM's own simple rules (not Linear's formulas): every grey is the background blended toward white (dark theme) or
// black (light theme) in small steps, and Contrast scales those steps and the text. Contrast 30 gives the Figma values
// (secondary text 77 %, tertiary 53 %, cards 5 %, lines 8 %). Status colors stay fixed.

function luminance(hex: string) {
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const [r, g, b] = hexToRgb(hex).map((v) => lin(v / 255));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const validHex = (h: string | undefined, fallback: string) => (h && /^#[0-9a-f]{6}$/i.test(h.trim()) ? h.trim() : fallback);

export interface CustomTheme {
  mode: Mode;
  palette: string[];
  winui: Partial<(typeof winui)["dark"]>;
  v2: Partial<(typeof v2)["dark"]>;
}

/** Light when the background is light (relative luminance above 0.4); same rule as `light_color` in main.rs. */
export function customTheme(accent: string, background: string, contrastPct: number): CustomTheme {
  const A = validHex(accent, "#575AC6");
  const B = validHex(background, "#191A22");
  const light = luminance(B) > 0.4;
  const mode: Mode = light ? "light" : "dark";
  const k = (0.5 + Math.min(100, Math.max(0, contrastPct)) / 100) / 0.8; // 1 at contrast 30
  const ink = light ? "#000000" : "#FFFFFF";
  const lift = (t: number) => mix(B, ink, Math.min(1, t * k));
  const over = (a: number) => alpha(ink, Math.min(1, a * k));
  const text2 = alpha(ink, Math.min(1, 0.77 * (0.85 + 0.15 * k)));
  const text3 = alpha(ink, Math.min(1, 0.53 * (0.8 + 0.2 * k)));
  // 7 accent shades, darkest first, like the Windows accent palette: the fill is the picked accent itself
  // (shade 5 in a dark theme, shade 2 in a light one — see buildTheme).
  const dk = (t: number) => mix(A, "#000000", t);
  const lt = (t: number) => mix(A, "#ffffff", t);
  const palette = light ? [dk(0.32), dk(0.16), A, lt(0.15), lt(0.3), lt(0.45), lt(0.6)] : [dk(0.6), dk(0.48), dk(0.36), dk(0.24), dk(0.12), A, lt(0.3)];
  const surface = lift(0.05);
  return {
    mode,
    palette,
    winui: {
      base: B,
      layer: lift(0.03),
      card: over(0.05),
      cardSecondary: over(0.03),
      subtleHover: over(0.06),
      subtlePressed: over(0.04),
      controlHover: over(0.08),
      textSecondary: text2,
      textTertiary: text3,
      divider: over(0.08),
      acrylic: alpha(surface, 0.9),
      acrylicFallback: surface,
    },
    v2: {
      base: B,
      tableArea: lift(0.04),
      card: over(0.05),
      infoPanel: over(0.03),
      frost: alpha(surface, 0.98),
      field: over(0.04),
      button: over(0.06),
      hover: over(0.05),
      selected: over(0.09),
      segmentOn: over(0.1),
      divider: over(0.08),
      navText: alpha(ink, 0.9),
      text: ink,
      text2,
      text3,
    },
  };
}

/** What every window shows for these settings: mode, accent palette and the colors to use. */
export function resolveTheme(s: { theme: string; customAccent?: string; customBackground?: string; customContrast?: number } | undefined, systemDark: boolean, accent: string[] | null) {
  if (s?.theme === "custom") {
    const t = customTheme(s.customAccent ?? "", s.customBackground ?? "", s.customContrast ?? 30);
    return { mode: t.mode, palette: t.palette, custom: t };
  }
  const mode: Mode = s?.theme === "light" ? "light" : s?.theme === "system" ? (systemDark ? "dark" : "light") : "dark";
  return { mode, palette: accent, custom: null as CustomTheme | null };
}

/** winuiVars with a Custom theme's colors on top. */
export function themeVars(mode: Mode, custom: CustomTheme | null) {
  const vars = winuiVars(mode);
  if (!custom) return vars;
  const w = { ...winui[mode], ...custom.winui };
  return {
    ...vars,
    "--windm-card": w.card,
    "--windm-layer": w.layer,
    "--windm-base": w.base,
    "--windm-card-secondary": w.cardSecondary,
    "--windm-control-hover": w.controlHover,
    "--windm-subtle-hover": w.subtleHover,
    "--windm-subtle-pressed": w.subtlePressed,
    "--windm-text-secondary": w.textSecondary,
    "--windm-text-tertiary": w.textTertiary,
    "--windm-divider": w.divider,
    "--windm-acrylic": w.acrylic,
    "--windm-acrylic-fallback": w.acrylicFallback,
    ...Object.fromEntries(Object.entries(custom.v2).map(([k, v]) => [`--v2-${k}`, v])),
  } as Record<string, string>;
}
