// Settings › Keyboard shortcuts (owner, 2026-11-28 late; design reference: Claude's Settings › Keyboard shortcuts):
// Each group's shortcuts with their key caps and a pencil (search and "Changed" went to Settings search, final design
// 2026-11-29: tighter top, no hint line). The pencil
// turns the keys into "Press a shortcut" with "Esc to cancel, Backspace to remove" beside it; the next key press is
// the new shortcut (refused when another shortcut uses it). Changed ones get a small reset button. Minimal text.
import { useEffect, useState } from "react";
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { I } from "./icons";
import { Button } from "./ui/Button";
import { Keys } from "./ui/Keys";
import { Group, PageTitle, Row, Sub } from "./ui/Pane";
import { c } from "./theme";
import { isChanged, keysFromEvent, keysOf, setKeys, SHORTCUTS, ShortcutId, usedBy, useShortcuts } from "./shortcuts";

const useStyles = makeStyles({
  right: { display: "inline-flex", alignItems: "center", gap: "8px" },
  hint: { fontSize: "12px", lineHeight: "16px", color: c.text3, whiteSpace: "nowrap" },
  clash: { color: c.critical },
  // "Press a shortcut": the accent's soft fill, like the reference's blue pill.
  press: {
    height: "28px",
    padding: "0 8px 0 10px",
    display: "inline-flex",
    alignItems: "center",
    gap: "8px",
    borderRadius: "8px",
    fontSize: "13px",
    lineHeight: "18px",
    color: "var(--windm-accent)",
    backgroundColor: "color-mix(in srgb, var(--windm-accent) 15%, transparent)",
    whiteSpace: "nowrap",
  },
  none: { fontSize: "12px", color: c.text3 },
});

export function ShortcutsPage() {
  const s = useStyles();
  useShortcuts();
  const [editing, setEditing] = useState<ShortcutId | null>(null);
  const [clash, setClash] = useState<string | null>(null);

  // While editing, the next key press is the new shortcut; Esc cancels, Backspace removes. Caught before everything
  // else, so Esc doesn't close Settings and the key doesn't run its old shortcut.
  useEffect(() => {
    if (!editing) return;
    const down = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return stop();
      if (e.key === "Backspace") return setKeys(editing, ""), stop();
      const keys = keysFromEvent(e);
      if (!keys) return; // a lone Ctrl / Shift / Alt: wait for the rest
      const other = usedBy(editing, keys);
      if (other) return setClash(`${keys} is used by ${other.title}`);
      setKeys(editing, keys);
      stop();
    };
    const stop = () => {
      setEditing(null);
      setClash(null);
    };
    window.addEventListener("keydown", down, { capture: true });
    return () => window.removeEventListener("keydown", down, { capture: true });
  }, [editing]);

  const shown = SHORTCUTS;
  const groups = [...new Set(shown.map((x) => x.group))];

  return (
    <>
      <PageTitle>Keyboard shortcuts</PageTitle>
      {groups.map((g) => (
        <div key={g} style={{ display: "contents" }}>
          <Sub card>{g}</Sub>
          <Group>
            {shown
              .filter((x) => x.group === g)
              .map((x) => {
                const keys = keysOf(x.id);
                return (
                  <Row key={x.id} id={`shortcut-${x.id}`} title={x.title}>
                    {editing === x.id ? (
                      <span className={s.right}>
                        <span className={mergeClasses(s.hint, !!clash && s.clash)}>{clash ?? "Esc to cancel, Backspace to remove"}</span>
                        <span className={s.press}>
                          Press a shortcut
                          <I.Rename size={16} />
                        </span>
                      </span>
                    ) : (
                      <span className={s.right}>
                        {keys ? <Keys keys={keys} /> : <span className={s.none}>None</span>}
                        {isChanged(x.id) && <Button look="icon" label={`Reset to ${x.keys}`} icon={<I.Refresh size={16} />} onClick={() => setKeys(x.id, undefined)} />}
                        {!x.fixed && <Button look="icon" label={`Change ${x.title}`} icon={<I.Rename size={16} />} onClick={() => (setClash(null), setEditing(x.id))} />}
                      </span>
                    )}
                  </Row>
                );
              })}
          </Group>
        </div>
      ))}
    </>
  );
}
