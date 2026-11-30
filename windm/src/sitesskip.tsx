// Settings › Browser › Sites to skip (final design frame 10, owner 2026-11-29): downloads from these sites stay in the
// browser. Type one site or paste many (spaces, commas or new lines between them), Add; × removes one; Remove all.
// WinDM keeps the list (Settings.skipSites) and the add-on copies it (background.js syncPrefs).
import { makeStyles } from "@fluentui/react-components";
import { useState } from "react";
import { I } from "./icons";
import { c } from "./theme";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Group } from "./ui/Pane";

const useStyles = makeStyles({
  box: { display: "flex", flexDirection: "column", gap: "8px", padding: "12px 0" },
  note: { fontSize: "12px", lineHeight: "16px", color: c.text2 },
  add: { display: "flex", gap: "8px" },
  grow: { flex: 1, minWidth: 0 },
  list: { display: "flex", flexDirection: "column", borderRadius: "8px", backgroundColor: c.field, overflow: "hidden" },
  item: { display: "flex", alignItems: "center", gap: "8px", minHeight: "32px", padding: "0 4px 0 10px", fontSize: "13px", color: c.text, borderBottom: `1px solid ${c.divider}`, ":last-child": { borderBottomStyle: "none" } },
  name: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  foot: { display: "flex", alignItems: "center", justifyContent: "space-between", fontSize: "12px", color: c.text2 },
});

/** Plain host names: no scheme, path or "*." in front, lower case. The backend cleans them again (control.rs). */
export function siteNames(text: string) {
  return text
    .split(/[\s,;]+/)
    .map((x) => x.trim().toLowerCase().replace(/^[a-z]+:\/\//, "").split(/[/?#]/)[0].replace(/^\*?\./, ""))
    .filter(Boolean);
}

export function SitesToSkip({ sites, onChange }: { sites: string[]; onChange: (sites: string[]) => void }) {
  return <SiteList id="skipSites" note="Downloads from these sites stay in the browser" label="Sites to skip" sites={sites} onChange={onChange} />;
}

/** A list of sites in the Sites to skip look (also General › Copied links to ignore, Round H). */
export function SiteList({ id, note, label, sites, onChange }: { id: string; note: string; label: string; sites: string[]; onChange: (sites: string[]) => void }) {
  const s = useStyles();
  const [text, setText] = useState("");
  const add = () => {
    const next = [...sites];
    for (const n of siteNames(text)) if (!next.includes(n)) next.push(n);
    onChange(next);
    setText("");
  };
  return (
    <Group>
      <div className={s.box} data-setting={id}>
        <span className={s.note}>{note}</span>
        <div className={s.add}>
          <Field className={s.grow} placeholder="Type a site, or paste many" aria-label={label} value={text} onChange={(_, d) => setText(d.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
          <Button disabled={!siteNames(text).length} onClick={add}>
            Add
          </Button>
        </div>
        {sites.length > 0 && (
          <div className={s.list} role="list" aria-label={label}>
            {sites.map((x) => (
              <div key={x} className={s.item} role="listitem">
                <span className={s.name}>{x}</span>
                <Button look="icon" label={`Remove ${x}`} icon={<I.Close size={14} />} onClick={() => onChange(sites.filter((y) => y !== x))} />
              </div>
            ))}
          </div>
        )}
        <div className={s.foot}>
          <span>{sites.length === 1 ? "1 site" : `${sites.length} sites`}</span>
          {sites.length > 0 && <Button onClick={() => onChange([])}>Remove all</Button>}
        </div>
      </div>
    </Group>
  );
}
