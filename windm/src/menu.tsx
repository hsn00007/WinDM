// Right-click menu (v1.5): the list from Windows 11 File Explorer's menu, without the icon row on top (owner:
// "remove the top row"). Every item has an icon, the keyboard shortcut on the right, subtle dividers and submenus.
// v1.9.2: Animate UI's dropdown menu opened at the pointer (ui/Menu `MenuAt`).
import { MenuAt } from "./ui/Menu";

export function ExplorerMenu({ x, y, onClose, children }: { x: number; y: number; onClose: () => void; children: React.ReactNode }) {
  return (
    <MenuAt x={x} y={y} onClose={onClose}>
      {children}
    </MenuAt>
  );
}
