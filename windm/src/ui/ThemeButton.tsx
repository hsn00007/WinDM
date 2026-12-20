// Theme button: Animate UI's theme toggler button (owner, v1.9.2 phase 3: in Settings → General and in the title bar
// next to the sound button). The component is theirs (src/components/animate-ui/buttons/theme-toggler.tsx,
// https://animate-ui.com/docs/primitives/animate-ui/theme-toggler-button), ghost style, Hugeicons sun / moon / computer
// like their demo. Owner, 2026-12-20: two states only, Light ↔ "my dark" — the last of Dark / Custom picked
// in Settings › Theme (settings.darkTheme). On System a click flips what Windows shows now (owner's pick): Windows dark
// → Light, Windows light → my dark. The icon still shows the Settings choice (moon, sun or computer) as before.
import { Tooltip } from "@fluentui/react-components";
import { ThemeTogglerButton, ThemeTogglerButtonIcon, type ThemeSelection } from "@/components/animate-ui/buttons/theme-toggler";
import type { Settings } from "../api";
import { I } from "../icons";

type Theme = Settings["theme"];
type Dark = "dark" | "custom";
const names: Record<Theme, string> = { light: "Light", dark: "Dark", system: "System", custom: "Custom" };

/** The dark the button goes back to: the remembered one, else the current theme if it is a dark, else Dark. */
export function myDark(theme: Theme, darkTheme: Settings["darkTheme"] | undefined): Dark {
  if (darkTheme) return darkTheme;
  return theme === "custom" ? theme : "dark";
}

/** What one click sets: Light ↔ my dark; on System the opposite of what Windows shows now. */
export function nextTheme(theme: Theme, resolved: "light" | "dark", dark: Dark): Theme {
  if (theme === "system") return resolved === "dark" ? "light" : dark;
  return theme === "light" ? dark : "light";
}

export function ThemeButton({ theme, darkTheme, resolved, onChange }: { theme: Theme; darkTheme: Settings["darkTheme"] | undefined; resolved: "light" | "dark"; onChange: (t: Theme) => void }) {
  const selection: ThemeSelection = theme === "light" ? "light" : theme === "system" ? "system" : "dark";
  const dark = myDark(theme, darkTheme);
  const next = nextTheme(theme, resolved, dark);
  const nextSel: ThemeSelection = next === "light" ? "light" : "dark";
  // The toggler moves to the item after the current one: list the current one, then the one a click should set.
  const modes: ThemeSelection[] = [selection, nextSel, ...(["dark", "light", "system"] as const).filter((m) => m !== selection && m !== nextSel)];
  return (
    <Tooltip content={`Theme: ${names[theme]} (next: ${names[next]})`} relationship="label" withArrow>
      <ThemeTogglerButton
        theme={selection}
        resolvedTheme={resolved}
        modes={modes}
        variant="ghost"
        size="sm"
        aria-label="Change theme"
        data-cuelume-toggle=""
        setTheme={(t) => onChange(t === "light" ? "light" : t === "dark" ? dark : "system")}
      >
        <ThemeTogglerButtonIcon
          light={<I.ThemeLight />}
          dark={<I.ThemeDark />}
          system={<I.ThemeSystem />}
        />
      </ThemeTogglerButton>
    </Tooltip>
  );
}
