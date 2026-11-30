// v2 Button (Figma "Button — 28 px, 8 px corners": Primary / Secondary / Subtle / Icon). Fluent Button underneath;
// colors come from the WinUI style hooks in controls.ts and the theme's brand tokens.
import { Button as FluentButton, makeStyles, mergeClasses, tokens, Tooltip } from "@fluentui/react-components";
import type { ButtonProps } from "@fluentui/react-components";
import { forwardRef } from "react";
import { size } from "../theme";

const useStyles = makeStyles({
  base: {
    height: size.control,
    minHeight: size.control,
    minWidth: 0,
    paddingInline: "10px",
    gap: "6px",
    borderRadius: size.radius,
    fontWeight: tokens.fontWeightRegular,
    // Figma: the icon sits 6 px from the label (Fluent keeps a 20 px box around a 14 / 16 px icon).
    "& .fui-Button__icon": { width: "auto", height: "auto", marginInline: 0 },
  },
  icon: { width: size.control, maxWidth: size.control, paddingInline: 0 },
  // A disabled main button keeps Windows' own disabled accent look instead of Fluent's flat gray (owner, 2026-11-28:
  // "Start download" looked wrong before a link was entered). WinUI AccentFillColorDisabled /
  // TextOnAccentFillColorDisabled (theme.ts winui.*.accentDisabled).
  primaryOff: {
    backgroundColor: "var(--windm-accent-disabled)",
    color: "var(--windm-text-on-accent-disabled)",
    borderTopColor: "transparent",
    borderRightColor: "transparent",
    borderBottomColor: "transparent",
    borderLeftColor: "transparent",
    ":hover": { backgroundColor: "var(--windm-accent-disabled)", color: "var(--windm-text-on-accent-disabled)" },
    "& .fui-Button__icon": { color: "var(--windm-text-on-accent-disabled)" },
  },
});

export type ButtonLook = "primary" | "secondary" | "subtle" | "icon";

/** `look="icon"` needs a `label` (tooltip + screen readers). */
// forwardRef: a Flyout / Menu trigger needs the button's element to place its pop-up next to it.
export const Button = forwardRef<HTMLButtonElement, ButtonProps & { look?: ButtonLook; label?: string }>(function Button({ look = "secondary", label, className, ...p }, ref) {
  const s = useStyles();
  const b = (
    <FluentButton
      {...p}
      ref={ref}
      aria-label={label ?? p["aria-label"]}
      appearance={look === "icon" ? "subtle" : look}
      className={mergeClasses(s.base, look === "icon" && s.icon, look === "primary" && (p.disabled || p.disabledFocusable) && s.primaryOff, className)}
    />
  );
  return look === "icon" && label ? (
    <Tooltip content={label} relationship="label" withArrow>
      {b}
    </Tooltip>
  ) : (
    b
  );
});
