// Theme button: Animate UI's theme toggler button (owner, v1.9.2 phase 3: in Settings → General and in the title bar
// next to the sound button). The component is theirs (src/components/animate-ui/buttons/theme-toggler.tsx,
// https://animate-ui.com/docs/primitives/animate-ui/theme-toggler-button), ghost style, Hugeicons sun / moon / computer
// like their demo. Each click moves Dark → Light → System (final Settings design, owner 2026-11-29); Frosted and Custom
// are picked only in Settings › Appearance, and from either one the button goes to Light.
import { Tooltip } from "@fluentui/react-components";
import { ThemeTogglerButton, ThemeTogglerButtonIcon, type ThemeSelection } from "@/components/animate-ui/buttons/theme-toggler";
import type { Settings } from "../api";
import { I } from "../icons";

type Theme = Settings["theme"];
const names: Record<ThemeSelection, string> = { light: "Light", dark: "Dark", system: "System" };

export function ThemeButton({ theme, resolved, onChange }: { theme: Theme; resolved: "light" | "dark"; onChange: (t: Theme) => void }) {
  const selection: ThemeSelection = theme === "light" ? "light" : theme === "system" ? "system" : "dark";
  const next = selection === "dark" ? "light" : selection === "light" ? "system" : "dark";
  return (
    <Tooltip content={`Theme: ${theme === "glass" ? "Frosted" : theme === "custom" ? "Custom" : names[selection]} (next: ${names[next]})`} relationship="label" withArrow>
      <ThemeTogglerButton
        theme={selection}
        resolvedTheme={resolved}
        modes={["dark", "light", "system"]}
        variant="ghost"
        size="sm"
        aria-label="Change theme"
        data-cuelume-toggle=""
        setTheme={(t) => onChange(t)}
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
