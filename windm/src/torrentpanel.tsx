// Torrents information panel (v2, Figma "WinDM v2.2 – Torrents": General 175016-5898, Peers 175016-6503,
// Content 175016-7117): magnet + name + status pill, the tabs General / Trackers / Peers / Content / Speed as a
// segmented switcher, "Show in folder". Values in docs/plans/phase-5.md.
import { useLiveTask } from "./taskstore";
import { useEffect, useRef, useState } from "react";
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { Checkbox } from "./ui/Toggles";
import { api, compareText, formatBytes, Task, timeLeft, TorrentDetails, TorrentFile } from "./api";
import { I } from "./icons";
import { Button } from "./ui/Button";
import { InfoPanel } from "./ui/InfoPanel";
import { Switcher } from "./ui/Switcher";
import { nextSort, sideways, Sort, SortTitle, StatusLabel, Tone } from "./ui/Table";
import { c } from "./theme";
import { SpeedGraph } from "./speedgraph";

const useStyles = makeStyles({
  pieces: { display: "flex", alignItems: "center", gap: "10px", fontSize: "12px", lineHeight: "16px", color: c.text3 },
  pieceMap: { flex: 1, minWidth: 0, height: "8px", borderRadius: "3px", overflow: "hidden", display: "flex", gap: "1px" },
  piece: { flex: 1, minWidth: 0, height: "8px" },
  // Fills the panel's height and scrolls inside it (fix 4.11: 190 px at most showed 5 rows, with empty space under).
  table: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, overflowY: "auto", ...sideways },
  tHead: { display: "flex", alignItems: "center", height: "26px", fontSize: "12px", lineHeight: "16px", color: c.text3, flexShrink: 0 },
  tRow: { display: "flex", alignItems: "center", height: "32px", fontSize: "13px", lineHeight: "18px", color: c.text2, flexShrink: 0 },
  cell: { padding: "0 8px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", flexShrink: 0 },
  first: { flex: 1, minWidth: 0, color: c.text },
  sortable: { cursor: "pointer", userSelect: "none", display: "flex", alignItems: "center", height: "26px" },
  empty: { color: c.text2 },
  // file checklist (Content tab, Add torrent dialog)
  files: { display: "flex", flexDirection: "column", padding: "4px", borderRadius: "10px", backgroundColor: c.field },
  fileScroll: { maxHeight: "220px", overflowY: "auto", display: "flex", flexDirection: "column" },
  file: { display: "flex", alignItems: "center", gap: "10px", height: "30px", padding: "0 8px", fontSize: "13px", lineHeight: "18px", flexShrink: 0 },
  check: { flexShrink: 0 },
  checkIndicator: { margin: 0 },
  fileName: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  fileBar: { width: "120px", height: "4px", borderRadius: "2px", backgroundColor: c.divider, overflow: "hidden", flexShrink: 0 },
  fileFill: { height: "4px", backgroundColor: "var(--colorBrandBackground)" },
  fileSize: { width: "64px", textAlign: "right", color: c.text3, flexShrink: 0 },
});

/** The torrent's state as a pill (Figma "Status pill": "Downloading · 39%"). */

export function torrentStatus(t: Task): [Tone, string] {
  const p = t.total ? Math.floor((t.downloaded / t.total) * 100) : 0;
  if (t.status === "failed") return ["critical", "Errored"];
  if (t.status === "seeding") return ["success", "Seeding"];
  if (t.status === "completed") return ["success", "Completed"];
  if (t.status === "paused") return ["neutral", `Stopped · ${p}%`];
  if (t.stage === "Checking files") return ["caution", "Checking"];
  if (!t.total) return ["accent", "Getting file list"];
  // Owner (v1.8 test #69): after Resume, until a peer connects.
  if (t.stage === "Finding peers") return ["accent", `Finding peers · ${p}%`];
  return ["accent", `Downloading · ${p}%`];
}

/** Ticked files with their size (and progress in the Content tab). Figma: white 4 % box, 30 px rows. */
export function FileList({ files, selected, setSelected, showProgress }: { files: TorrentFile[]; selected: Set<number>; setSelected: (s: Set<number>) => void; showProgress?: boolean }) {
  const s = useStyles();
  const all = selected.size === files.length;
  const size = files.filter((f) => selected.has(f.index)).reduce((a, f) => a + f.length, 0);
  const box = (checked: boolean | "mixed", onChange: () => void, label: string) => (
    <Checkbox className={s.check} indicator={{ className: s.checkIndicator }} checked={checked} onChange={onChange} aria-label={label} />
  );
  return (
    <div className={s.files}>
      <div className={s.file}>
        {box(all ? true : selected.size ? "mixed" : false, () => setSelected(all ? new Set() : new Set(files.map((f) => f.index))), "Select all")}
        <span className={s.fileName} style={{ fontWeight: 600, color: c.text }}>
          {`${selected.size} of ${files.length} ${files.length === 1 ? "file" : "files"} · ${formatBytes(size)} selected`}
        </span>
      </div>
      <div className={s.fileScroll}>
        {files.map((f) => {
          const on = selected.has(f.index);
          return (
            <div key={f.index} className={s.file}>
              {box(
                on,
                () => {
                  const n = new Set(selected);
                  on ? n.delete(f.index) : n.add(f.index);
                  setSelected(n);
                },
                f.name,
              )}
              <span className={s.fileName} style={{ color: on ? c.text : c.text3 }} title={f.name}>
                {f.name}
              </span>
              {showProgress && (
                <span className={s.fileBar}>
                  <span className={s.fileFill} style={{ display: "block", width: `${(f.length ? f.progress / f.length : 1) * 100}%` }} />
                </span>
              )}
              <span className={s.fileSize}>{formatBytes(f.length)}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** A row of a small table: what it shows, and the value each column sorts by (numbers for sizes and speeds). */
type MiniRow = { id: string; cells: React.ReactNode[]; sort: (string | number)[] };

/** A small table inside the panel (Figma Peers tab: header 26 px, rows 32 px). A click on a column title sorts by it,
 *  like the Torrents list (§19 E, owner 2026-12-19): big to small, small to big, then the torrent's own order. */
function MiniTable({ cols, rows }: { cols: [string, number?][]; rows: MiniRow[] }) {
  const s = useStyles();
  const [sort, setSort] = useState<Sort<number>>(null);
  const cell = (i: number) => mergeClasses(s.cell, i === 0 && s.first);
  const width = (i: number) => (cols[i][1] ? { width: cols[i][1] } : undefined);
  // Narrow window: the columns keep their widths (the first at least 120 px) and the table scrolls sideways (#105).
  const minWidth = cols.reduce((a, [, w]) => a + (w ?? 120) + 16, 0);
  const shown = !sort
    ? rows
    : [...rows].sort((a, b) => {
        const [x, y] = [a.sort[sort.key], b.sort[sort.key]];
        const by = typeof x === "number" && typeof y === "number" ? x - y : compareText(String(x), String(y), { numeric: true, sensitivity: "base" });
        return (sort.desc ? -1 : 1) * by;
      });
  return (
    <div className={s.table}>
      <div className={s.tHead} style={{ minWidth }}>
        {cols.map(([name], i) => (
          <span
            key={name}
            className={mergeClasses(s.cell, s.sortable, i === 0 && s.first)}
            style={{ ...width(i), color: c.text3 }}
            aria-sort={sort?.key === i ? (sort.desc ? "descending" : "ascending") : undefined}
            onClick={() => setSort((o) => nextSort(o, i))}
          >
            <SortTitle title={name} on={sort?.key === i} desc={sort?.desc} />
          </span>
        ))}
      </div>
      {shown.map((r) => (
        <div key={r.id} className={s.tRow} style={{ minWidth }}>
          {r.cells.map((v, i) => (
            <span key={i} className={cell(i)} style={width(i)} title={typeof v === "string" ? v : undefined}>
              {v}
            </span>
          ))}
        </div>
      ))}
    </div>
  );
}

function Content({ task, d }: { task: Task; d: TorrentDetails }) {
  const [sel, setSel] = useState<Set<number>>(() => new Set(d.files.filter((f) => f.included).map((f) => f.index)));
  const [msg, setMsg] = useState("");
  const changed = d.files.some((f) => f.included !== sel.has(f.index));
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 8, alignItems: "flex-start" }}>
      <div style={{ alignSelf: "stretch" }}>
        <FileList files={d.files} selected={sel} setSelected={setSel} showProgress />
      </div>
      <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
        <Button
          look="primary"
          disabled={!changed || sel.size === 0}
          onClick={() =>
            api
              .torrentSetFiles(task.id, [...sel])
              .then(() => setMsg("Saved"))
              .catch((e) => setMsg(String(e)))
          }
        >
          Save selection
        </Button>
        <span style={{ color: c.text3, fontSize: 12 }}>{msg}</span>
      </span>
    </div>
  );
}

type Tab = "general" | "trackers" | "peers" | "content" | "speed";

export function TorrentPanel({ task: given }: { task: Task | undefined }) {
  const task = useLiveTask(given); // progress from the task store (M6 part 2)
  const s = useStyles();
  const [tab, setTab] = useState<Tab>("general");
  const [d, setD] = useState<TorrentDetails | null>(null);
  const [err, setErr] = useState("");
  const prevPeers = useRef<Map<string, { down: number; up: number; t: number }>>(new Map());
  const [peerSpeed, setPeerSpeed] = useState<Map<string, { down: number; up: number }>>(new Map());

  useEffect(() => {
    setD(null);
    setErr("");
    prevPeers.current = new Map();
    if (!task) return;
    const load = () =>
      api
        .torrentDetails(task.id)
        .then((x) => {
          if (!x) return; // deleted: the panel goes with it (fix 4.10)
          // Peer speeds from the bytes moved since the last second.
          const now = Date.now();
          const speeds = new Map<string, { down: number; up: number }>();
          const next = new Map<string, { down: number; up: number; t: number }>();
          for (const p of x.peerList) {
            const prev = prevPeers.current.get(p.addr);
            if (prev) {
              const dt = (now - prev.t) / 1000;
              speeds.set(p.addr, { down: Math.max(0, (p.downloaded - prev.down) / dt), up: Math.max(0, (p.uploaded - prev.up) / dt) });
            }
            next.set(p.addr, { down: p.downloaded, up: p.uploaded, t: now });
          }
          prevPeers.current = next;
          setPeerSpeed(speeds);
          setD(x);
          setErr("");
        })
        .catch((e) => setErr(String(e)));
    load();
    const timer = setInterval(load, 1000);
    return () => clearInterval(timer);
  }, [task?.id]);

  if (!task) return <InfoPanel empty="Click a torrent to see its details." />;
  const [tone, label] = torrentStatus(task);
  const tabs = (
    <Switcher<Tab>
      label="Details"
      items={[
        { value: "general", label: "General" },
        { value: "trackers", label: "Trackers" },
        { value: "peers", label: "Peers" },
        { value: "content", label: "Content" },
        { value: "speed", label: "Speed" },
      ]}
      value={tab}
      onChange={setTab}
    />
  );
  let body: React.ReactNode = null;
  let groups;
  if (tab === "speed") body = <SpeedGraph />;
  else if (err) body = <span style={{ color: c.critical }}>{err}</span>;
  else if (!d) body = <Spinner size="extra-tiny" style={{ justifyContent: "flex-start" }} />;
  else if (tab === "general") {
    const done = d.total ? (d.downloaded / d.total) * 100 : 0;
    body = (
      <>
        <div className={s.pieces}>
          <span style={{ width: 96, flexShrink: 0 }}>Pieces</span>
          <span className={s.pieceMap} role="img" aria-label={`${done.toFixed(1)}% of pieces downloaded`}>
            {(d.pieceMap.length ? d.pieceMap : [0]).map((f, i) => (
              <span key={i} className={s.piece} style={{ backgroundColor: f > 0 ? "var(--colorBrandBackground)" : c.divider, opacity: f > 0 ? Math.max(0.4, f) : 1 }} />
            ))}
          </span>
          <span>{done.toFixed(1)}%</span>
        </div>
        {d.error && <span style={{ color: c.critical }}>{d.error}</span>}
      </>
    );
    groups = [
      {
        title: "Transfer",
        rows: [
          ["Downloaded", formatBytes(d.downloaded)],
          // WinDM's count, as the table's Ratio (S-42): the torrent library's starts at 0 each time it runs and is 0 when
          // it's stopped.
          ["Uploaded", formatBytes(task.uploaded)],
          ["Share ratio", task.total ? (task.uploaded / task.total).toFixed(2) : "0.00"],
          ["ETA", timeLeft(task).replace(" left", "") || "∞"],
        ] as [string, React.ReactNode][],
      },
      {
        title: "Peers",
        rows: [
          ["Seeds", String(d.seeds)],
          ["Peers", `${d.peers} (${d.peersSeen} seen)`],
          ["Connections", `${d.seeds + d.peers} (${d.connecting} connecting)`],
          ["Speed", `↓ ${formatBytes(d.downBps)}/s · ↑ ${formatBytes(d.upBps)}/s`],
        ] as [string, React.ReactNode][],
      },
      {
        title: "Torrent",
        rows: [
          ["Total size", formatBytes(d.total)],
          ["Pieces", d.pieces ? `${d.pieces.toLocaleString()} × ${formatBytes(d.pieceSize)} (have ${d.havePieces.toLocaleString()})` : "Getting file list"],
          ["Info hash", d.infoHash],
          ["Save path", d.savePath],
        ] as [string, React.ReactNode][],
      },
    ];
  } else if (tab === "trackers") {
    body = d.trackers.length ? (
      <MiniTable
        key="trackers"
        cols={[["URL"], ["From", 160]]}
        rows={d.trackers.map((t) => {
          const from = t.public ? "Public tracker list" : "Torrent";
          return { id: t.url, cells: [t.url, from], sort: [t.url, from] };
        })}
      />
    ) : (
      <span className={s.empty}>No trackers</span>
    );
  } else if (tab === "peers") {
    body = d.peerList.length ? (
      <MiniTable
        key="peers"
        cols={[["Address"], ["Client", 150], ["Connection", 90], ["Down speed", 96], ["Up speed", 96], ["Downloaded", 96], ["Uploaded", 96]]}
        rows={d.peerList.map((p) => {
          const kind = p.kind === "utp" ? "uTP" : p.kind === "tcp" ? "TCP" : p.kind ?? "";
          const [down, up] = [peerSpeed.get(p.addr)?.down ?? 0, peerSpeed.get(p.addr)?.up ?? 0];
          return {
            id: p.addr,
            cells: [p.addr, p.client ?? "", kind, `${formatBytes(down)}/s`, `${formatBytes(up)}/s`, formatBytes(p.downloaded), formatBytes(p.uploaded)],
            sort: [p.addr, p.client ?? "", kind, down, up, p.downloaded, p.uploaded],
          };
        })}
      />
    ) : (
      <span className={s.empty}>Not connected to any peers</span>
    );
  } else body = <Content key={task.id} task={task} d={d} />;
  return (
    <InfoPanel
      motionKey={task.id}
      icon={<I.Magnet size={18} />}
      title={task.fileName}
      status={<StatusLabel tone={tone}>{label}</StatusLabel>}
      actions={
        <>
          {tabs}
          <Button icon={<I.Folder size={14} />} onClick={() => api.open(task.id, true)}>
            Show in folder
          </Button>
        </>
      }
      body={body}
      groups={groups}
      labelWidth={96}
    />
  );
}
