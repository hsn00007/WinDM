// Settings › Appearance › Font (final design frame 02a, owner 2026-11-29): a big search box, "Reset to default" at the
// top right, then every font family installed on this PC, each name in its own font (13 px names, 36 px rows).
// Cost rules from the owner's senior-developer table: the list is read from Windows only when this page opens
// (api.listFonts), only the rows on screen are drawn (so only their fonts load), and nothing is kept after it closes.
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { I } from "./icons";
import { c } from "./theme";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { PageTitle, ScrollGroup } from "./ui/Pane";
import { Spinner } from "./ui/Spinner";
import { bySystem } from "./platform";

const ROW = 36;
const DEFAULT = bySystem("Segoe UI (default)", "System font (default)");

const useStyles = makeStyles({
  search: { width: "100%", height: "36px", flexShrink: 0 },
  row: {
    position: "absolute",
    left: 0,
    right: 0,
    height: `${ROW}px`,
    display: "flex",
    alignItems: "center",
    gap: "8px",
    padding: 0,
    border: "none",
    borderBottom: `1px solid ${c.divider}`,
    background: "transparent",
    color: c.text,
    fontSize: "13px",
    textAlign: "left",
    cursor: "default",
    ":hover": { color: c.text },
  },
  last: { borderBottomStyle: "none" },
  name: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  note: { color: c.text2, fontSize: "13px", padding: "12px 0" },
});

export function FontPage({ value, onPick, onBack }: { value: string; onPick: (family: string) => void; onBack: () => void }) {
  const s = useStyles();
  const [fonts, setFonts] = useState<string[] | null>(null);
  const [query, setQuery] = useState("");
  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(400);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let alive = true;
    api.listFonts().then((f) => alive && setFonts(f), () => alive && setFonts([]));
    return () => {
      alive = false;
    };
  }, []);

  const q = query.trim().toLowerCase();
  // "" = Segoe UI, Windows' own font, always first.
  const all = ["", ...(fonts ?? []).filter((f) => !/^segoe ui$/i.test(f))];
  const shown = q ? all.filter((f) => (f || DEFAULT).toLowerCase().includes(q)) : all;
  const first = Math.max(0, Math.floor(top / ROW) - 4);
  const last = Math.min(shown.length, Math.ceil((top + height) / ROW) + 4);
  const picked = value.trim().toLowerCase();
  // Watch the list's height again whenever it comes back (an empty search removes it).
  useEffect(() => {
    const el = list.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setHeight(el.clientHeight));
    ro.observe(el);
    return () => ro.disconnect();
  }, [fonts !== null, q === "" || shown.length > 0]);

  return (
    <>
      <PageTitle back={onBack} action={<Button onClick={() => onPick("")}>Reset to default</Button>}>
        Font
      </PageTitle>
      <Field
        search
        className={s.search}
        placeholder="Search fonts"
        aria-label="Search fonts"
        value={query}
        onChange={(_, d) => {
          setQuery(d.value);
          list.current?.scrollTo({ top: 0 });
          setTop(0);
        }}
      />
      {fonts === null ? (
        <Spinner size="tiny" label="Reading the fonts on this PC…" />
      ) : shown.length === 0 ? (
        <span className={s.note}>No font found</span>
      ) : (
        <ScrollGroup ref={list} label="Fonts" onScroll={() => setTop(list.current?.scrollTop ?? 0)}>
          <div style={{ height: shown.length * ROW, position: "relative" }}>
            {shown.slice(first, last).map((f, i) => {
              const n = first + i;
              const on = f.toLowerCase() === picked;
              return (
                <button
                  key={f || "default"}
                  type="button"
                  role="option"
                  aria-selected={on}
                  className={mergeClasses(s.row, n === shown.length - 1 && s.last)}
                  style={{ top: n * ROW, fontFamily: f ? `"${f}", system-ui` : undefined }}
                  onClick={() => onPick(f)}
                >
                  <span className={s.name}>{f || DEFAULT}</span>
                  {on && <I.Check size={16} />}
                </button>
              );
            })}
          </div>
        </ScrollGroup>
      )}
    </>
  );
}
