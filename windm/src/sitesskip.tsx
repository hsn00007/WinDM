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
    // 6.09: no user name or port (links are matched by host name only), the same as WinDM's clean_sites.
    .map((x) => x.trim().toLowerCase().replace(/^[a-z]+:\/\//, "").split(/[/?#]/)[0].replace(/^.*@/, "").replace(/^(\[[^\]]*\]|[^:]*).*$/, "$1").replace(/^\*?\./, ""))
    .filter(Boolean);
}

/** A cleaned name that can be a site: a host with a dot ("example.com", "bücher.de"), localhost, an IPv4 address or an
 *  [IPv6] one. Full test N-5: "!!!" and "hello" were added as sites. */
export function isSiteName(n: string) {
  return /^(localhost|\[[0-9a-f:.]+\]|\d{1,3}(\.\d{1,3}){3}|([\p{L}\p{N}]([\p{L}\p{N}-]{0,61}[\p{L}\p{N}])?\.)+[\p{L}\p{N}-]{2,63})$/u.test(n);
}

/** The typed text split into sites WinDM takes and words it leaves in the box (not a site). */
export function splitSites(text: string) {
  const words = text.split(/[\s,;]+/).filter(Boolean);
  const ok: string[] = [];
  const left: string[] = [];
  for (const w of words) {
    const n = siteNames(w)[0];
    if (n && isSiteName(n)) ok.push(n);
    else left.push(w);
  }
  return { ok, left };
}

export function SitesToSkip({ sites, onChange }: { sites: string[]; onChange: (sites: string[]) => void }) {
  return <SiteList id="skipSites" note="Downloads from these sites stay in the browser" label="Sites to skip" sites={sites} onChange={onChange} />;
}

/** A list of sites in the Sites to skip look (also General › Copied links to ignore, Round H). */
export function SiteList({ id, note, label, sites, onChange }: { id: string; note: string; label: string; sites: string[]; onChange: (sites: string[]) => void }) {
  const s = useStyles();
  const [text, setText] = useState("");
  const add = () => {
    const { ok, left } = splitSites(text);
    const next = [...sites];
    for (const n of ok) if (!next.includes(n)) next.push(n);
    onChange(next);
    // What isn't a site stays in the box, so it can be corrected (N-5).
    setText(left.join(" "));
  };
  return (
    <Group>
      <div className={s.box} data-setting={id}>
        <span className={s.note}>{note}</span>
        <div className={s.add}>
          <Field className={s.grow} placeholder="Type a site, or paste many" aria-label={label} value={text} onChange={(_, d) => setText(d.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
          <Button disabled={!splitSites(text).ok.length} onClick={add}>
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

/** A remembered limit as text: whole MB/s from 1 MB/s up (one decimal when needed), else KB/s. */
export function limitText(kbps: number) {
  if (kbps < 1024) return `${kbps} KB/s`;
  const mb = kbps / 1024;
  return `${Number.isInteger(mb) ? mb : mb.toFixed(1)} MB/s`;
}

/** Q-2 (owner, 2026-12-28): Settings › Speed lists the speed limits remembered for sites (a download's Speed menu,
 *  "Remember for <site>"), so they can be seen and removed. New downloads from a site start with its limit; one
 *  already running keeps its own. */
export function SiteLimits({ limits, onChange }: { limits: Record<string, number>; onChange: (limits: Record<string, number>) => void }) {
  const s = useStyles();
  const sites = Object.keys(limits).sort();
  const without = (x: string) => Object.fromEntries(Object.entries(limits).filter(([k]) => k !== x));
  return (
    <Group>
      <div className={s.box} data-setting="siteLimits">
        <span className={s.note}>New downloads from these sites start with this limit. Set one in a download's Speed menu with "Remember for".</span>
        {sites.length > 0 && (
          <div className={s.list} role="list" aria-label="Sites with their own speed limit">
            {sites.map((x) => (
              <div key={x} className={s.item} role="listitem">
                <span className={s.name}>{x}</span>
                <span style={{ color: c.text2, fontSize: 12 }}>{limitText(limits[x])}</span>
                <Button look="icon" label={`Remove ${x}`} icon={<I.Close size={14} />} onClick={() => onChange(without(x))} />
              </div>
            ))}
          </div>
        )}
        <div className={s.foot}>
          <span>{sites.length === 0 ? "No sites yet" : sites.length === 1 ? "1 site" : `${sites.length} sites`}</span>
          {sites.length > 0 && <Button onClick={() => onChange({})}>Remove all</Button>}
        </div>
      </div>
    </Group>
  );
}
