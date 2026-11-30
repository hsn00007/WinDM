// WinUI look for Fluent UI React controls (owner: "on Windows these fields are
// transparent, follow that"). Fluent's outline fields and secondary buttons use a
// solid colorNeutralBackground1; WinUI 3 uses the see-through ControlFillColor*
// brushes with a subtle stroke and a stronger bottom line on text boxes
// (values from Common_themeresources_any.xaml, see theme.ts). Applied through
// FluentProvider's customStyleHooks_unstable, Fluent's own way to restyle every
// instance of a component.
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { frosted, PANEL_RADIUS, RADIUS } from "./theme";
import type { ButtonState, DropdownState, InputState, SpinButtonState } from "@fluentui/react-components";

const useStyles = makeStyles({
  // v1.5 (owner): 8 px corners on every control.
  round: { borderRadius: RADIUS },
  field: {
    backgroundColor: "var(--windm-control)",
    borderTopColor: "var(--windm-control-stroke)",
    borderLeftColor: "var(--windm-control-stroke)",
    borderRightColor: "var(--windm-control-stroke)",
    borderBottomColor: "var(--windm-control-strong)",
    ":hover": {
      backgroundColor: "var(--windm-control-hover)",
      borderTopColor: "var(--windm-control-stroke)",
      borderLeftColor: "var(--windm-control-stroke)",
      borderRightColor: "var(--windm-control-stroke)",
      borderBottomColor: "var(--windm-control-strong)",
    },
    ":focus-within": { backgroundColor: "var(--windm-input-active)" },
  },
  button: {
    backgroundColor: "var(--windm-control)",
    borderTopColor: "var(--windm-control-stroke)",
    borderLeftColor: "var(--windm-control-stroke)",
    borderRightColor: "var(--windm-control-stroke)",
    borderBottomColor: "var(--windm-control-stroke2)",
    ":hover": {
      backgroundColor: "var(--windm-control-hover)",
      borderTopColor: "var(--windm-control-stroke)",
      borderLeftColor: "var(--windm-control-stroke)",
      borderRightColor: "var(--windm-control-stroke)",
      borderBottomColor: "var(--windm-control-stroke2)",
    },
    ":hover:active": { backgroundColor: "var(--windm-control-pressed)" },
  },
  // Split button halves (`data-split="start" | "end"`, Figma 94:13907 "Download later | ▾"): one shape with a thin line
  // between (owner, 2026-11-28). Merged after `round` / `button`, which would otherwise round the inner corners again.
  splitStart: { borderRadius: `${RADIUS} 0 0 ${RADIUS}`, borderRightWidth: 0 },
  splitEnd: {
    borderRadius: `0 ${RADIUS} ${RADIUS} 0`,
    borderLeftColor: "var(--v2-divider)",
    ":hover": { borderLeftColor: "var(--v2-divider)" },
  },
  // Fluent Nav items on the see-through sidebar: transparent, WinUI subtle hover, 8 px corners, 34 px rows.
  navItem: {
    backgroundColor: "transparent",
    borderRadius: RADIUS,
    alignItems: "center",
    // v2 (Figma "Nav item"): 30 px rows, 13 px text, 10 px side padding, white 5 % hover / selected.
    position: "relative",
    isolation: "isolate",
    minHeight: "30px",
    paddingTop: "5px",
    paddingBottom: "5px",
    paddingInline: "10px",
    gap: "10px",
    fontSize: "13px",
    lineHeight: "18px",
    color: "var(--v2-navText)",
    ":hover": { backgroundColor: "var(--v2-hover)" },
    ":active": { backgroundColor: "var(--windm-subtle-pressed)" },
  },
  // Fluent's selected bar sits 16 px left of the item; the sidebar clips that, so it moves to the item's left edge.
  // picked: the highlight + accent bar are drawn by the sliding element in sidebar.tsx (Picked), not by Fluent
  navItemOn: { color: "var(--v2-text)", fontWeight: tokens.fontWeightSemibold, backgroundColor: "transparent", ":hover": { backgroundColor: "var(--v2-hover)" }, "::after": { display: "none" } },
  navIcon: { display: "flex", fontSize: "16px", alignItems: "center", "& > svg": { width: "16px", height: "16px" } },
  // Motion test build: list items in a group drawn like animate-ui.com's sidebar (a line, sliding bars, no fill).
  navTree: {
    backgroundColor: "transparent",
    paddingLeft: "24px", // the reference: the label sits about 28 px from the line's item edge
    fontWeight: tokens.fontWeightRegular,
    ":hover": { backgroundColor: "transparent" },
    ":active": { backgroundColor: "transparent" },
  },
  switchOff: { backgroundColor: "var(--windm-control-alt)" },
  // v1.5 (owner): pop-ups and menus are frosted (WinUI Acrylic), 12 px corners on panels, 8 px on menus.
  dialog: { padding: "20px", borderRadius: PANEL_RADIUS, ...frosted },
  menu: { borderRadius: RADIUS, padding: "4px", ...frosted },
  // Menu items: a little more room (owner: subtler dividers and more spacing)
  menuItem: { borderRadius: tokens.borderRadiusLarge, minHeight: "32px" },
  // WinUI disabled controls stay see-through (ControlFillColorDisabled) instead of a solid grey.
  disabled: {
    backgroundColor: "var(--windm-control-disabled)",
    borderTopColor: "var(--windm-control-stroke)",
    borderLeftColor: "var(--windm-control-stroke)",
    borderRightColor: "var(--windm-control-stroke)",
    borderBottomColor: "var(--windm-control-stroke)",
    ":hover": { backgroundColor: "var(--windm-control-disabled)" },
  },
});

function useField(state: { root: { className?: string }; appearance?: string; disabled?: boolean }, click = false) {
  const s = useStyles();
  // Text fields: the sidebar items' sound when clicked (FEEDBACK #85). On the wrapper, not the <input>: Cuelume plays
  // "select" on an <input>'s change, which would sound on every key.
  if (click && !state.disabled) sound(state.root as unknown as Slot, "select", true);
  if ((state.appearance ?? "outline") !== "outline") {
    state.root.className = mergeClasses(state.root.className, s.round);
    return;
  }
  state.root.className = mergeClasses(state.root.className, s.round, state.disabled ? s.disabled : s.field);
}

/** Cuelume (motion test build): the sound a control makes, set once here for every Fluent control. A value an element
 * already has (data-cuelume-*) wins. */
type Slot = Record<string, unknown> | undefined;
function sound(slot: Slot, kind: "tap" | "select" | "toggle", subtle: boolean) {
  if (!slot || Object.keys(slot).some((k) => k.startsWith("data-cuelume-"))) return;
  slot[`data-cuelume-${kind}`] = "";
  if (subtle) slot["data-cuelume-emphasis"] = "subtle";
}

export const winuiStyleHooks = {
  useInputStyles_unstable: (state: unknown) => useField(state as InputState, true),
  useSearchBoxStyles_unstable: (state: unknown) => useField(state as InputState, true),
  useSpinButtonStyles_unstable: (state: unknown) => useField(state as SpinButtonState, true),
  useDropdownStyles_unstable: (state: unknown) => useField(state as DropdownState),
  useComboboxStyles_unstable: (state: unknown) => useField(state as DropdownState),
  // WinUI ToggleSwitch "Off": ControlAltFillColorSecondary behind the strong stroke.
  useSwitchStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const sw = state as { indicator: { className?: string }; input: { checked?: boolean }; disabled?: boolean };
    if (!sw.input.checked && !sw.disabled) sw.indicator.className = mergeClasses(sw.indicator.className, s.switchOff);
    sound(sw.input as Slot, "toggle", false);
  },
  useCheckboxStyles_unstable: (state: unknown) => sound((state as { input: Slot }).input, "toggle", false),
  useRadioStyles_unstable: (state: unknown) => sound((state as { input: Slot }).input, "select", true),
  useDialogSurfaceStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const d = state as { root: { className?: string } };
    if (d.root.className?.includes("windm-v2")) return; // ui/Dialog styles itself
    d.root.className = mergeClasses(d.root.className, s.dialog);
  },
  useMenuPopoverStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const m = state as { root: { className?: string } };
    if (m.root.className?.includes("windm-v2")) return; // ui/Menu styles itself
    m.root.className = mergeClasses(m.root.className, s.menu);
  },
  useNavItemStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const n = state as { root: { className?: string }; icon?: { className?: string }; selected: boolean };
    const tree = "data-tree" in (n.root as object);
    n.root.className = mergeClasses(n.root.className, s.navItem, n.selected && s.navItemOn, tree && s.navTree);
    if (n.icon) n.icon.className = mergeClasses(n.icon.className, s.navIcon);
    sound(n.root as unknown as Slot, "select", true);
  },
  useMenuItemStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const m = state as { root: { className?: string } };
    m.root.className = mergeClasses(m.root.className, s.menuItem);
    sound(m.root as unknown as Slot, "select", true);
  },
  useButtonStyles_unstable: (state: unknown) => {
    const s = useStyles();
    const b = state as ButtonState;
    // Tabs, switcher options and fold-open headers: the sidebar items' sound (select, soft; FEEDBACK #85); primary
    // buttons: tap; every other button: a soft tap.
    const root = b.root as unknown as Slot;
    const foldHead = root?.["aria-expanded"] !== undefined && !root?.["aria-haspopup"]; // not menu buttons
    if (root?.role === "tab" || foldHead) sound(root, "select", true);
    else sound(root, "tap", b.appearance !== "primary");
    // round icon-only "circular" buttons stay round; everything else gets the 8 px corner
    if (b.shape === "circular") return;
    const split = (root as { "data-split"?: string })?.["data-split"];
    const half = split === "start" ? s.splitStart : split === "end" ? s.splitEnd : undefined;
    if ((b.appearance ?? "secondary") !== "secondary") {
      b.root.className = mergeClasses(b.root.className, s.round, half);
      return;
    }
    b.root.className = mergeClasses(b.root.className, s.round, b.disabled || b.disabledFocusable ? s.disabled : s.button, half);
  },
};
