// Torrents page (v2, phase 5; Figma "WinDM v2.2 – Torrents (dark, approved UI)" 175016-5261): the same card as the
// Downloader — toolbar, ui/Table, information panel (torrentpanel.tsx) — plus the Add torrent dialog and the
// right-click menu. The magnet / .torrent link field sits in the title bar (App.tsx). Values: docs/plans/phase-5.md.
import { useLiveTask, useLiveTasks } from "./taskstore";
import { useEffect, useMemo, useRef, useState } from "react";
import { makeStyles } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { writeText } from "./clipboard";
import { notify } from "./ui/Toast";
import { api, AppState, compareText, formatBytes, Task, timeLeft, TorrentInfo, windmPath } from "./api";
import { ExplorerMenu } from "./menu";
import { MenuDivider, MenuGroupHeader, MenuItem } from "./ui/Menu";
import { ColumnsButton, ColumnsContextMenu, useHiddenColumns, useSavedSort } from "./columns";
import { RemoveDialog } from "./pages";
import { ProgressCell } from "./home";
import { I } from "./icons";
import { SelectionPanel } from "./selection";
import { Highlight, useReveal } from "./search";
import { Button } from "./ui/Button";
import { CardToolbar, Grow, ToolbarSep } from "./ui/Card";
import { Dialog, DialogRow } from "./ui/Dialog";
import { DownloadLater } from "./startfooter";
import { Field } from "./ui/Field";
import { Column, CutText, nextSort, SortTitle, Table, usePageKeys } from "./ui/Table";
import { pressed } from "./shortcuts";
import { FileList, TorrentPanel } from "./torrentpanel";
import type { Prefill } from "./App";
import { c } from "./theme";

export type { SpeedSample } from "./speedgraph";

const useStyles = makeStyles({
  toolbar: { margin: "-8px -12px 0" },
  tableArea: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, margin: "0 -4px" },
  name: { display: "flex", alignItems: "center", gap: "6px", minWidth: 0 },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  row: { display: "flex", gap: "8px", alignItems: "center", minWidth: 0 },
  note: { color: c.text3, fontSize: "12px" },
  error: { color: c.critical, fontSize: "12px" },
});

export const torrentFilters: { id: string; label: string; test: (t: Task) => boolean }[] = [
  { id: "all", label: "All", test: () => true },
  { id: "downloading", label: "Downloading", test: (t) => t.status === "downloading" || t.status === "queued" },
  { id: "seeding", label: "Seeding", test: (t) => t.status === "seeding" },
  { id: "completed", label: "Completed", test: (t) => t.status === "completed" || t.status === "seeding" },
  { id: "running", label: "Running", test: (t) => t.status === "downloading" || t.status === "seeding" },
  { id: "stopped", label: "Stopped", test: (t) => t.status === "paused" || t.status === "completed" },
  { id: "active", label: "Active", test: (t) => t.speed > 0 || t.upSpeed > 0 },
  { id: "inactive", label: "Inactive", test: (t) => !(t.speed > 0 || t.upSpeed > 0) },
  { id: "checking", label: "Checking", test: (t) => t.stage === "Checking files" },
  { id: "errored", label: "Errored", test: (t) => t.status === "failed" },
];

// Figma status words: Downloading, Seeding, Completed, Stopped, Getting file list, Errored.
const statusText = (t: Task) =>
  t.status === "failed"
    ? "Errored"
    : t.stage === "Checking files"
      ? "Checking"
      : t.stage === "Finding peers" && t.status === "downloading"
        ? "Finding peers"
      : t.status === "paused"
        ? "Stopped"
        : t.status === "downloading" && !t.total
          ? "Getting file list"
          : t.status[0].toUpperCase() + t.status.slice(1);
const pct = (t: Task) => (t.status === "completed" || t.status === "seeding" ? 1 : t.total ? t.downloaded / t.total : 0);
const ratio = (t: Task) => (t.total ? t.uploaded / t.total : 0);

type SortKey = "name" | "size" | "progress" | "down" | "status" | "seeds" | "peers" | "up" | "ratio";
const sorters: Record<SortKey, (a: Task, b: Task) => number> = {
  name: (a, b) => compareText(a.fileName, b.fileName),
  size: (a, b) => (a.total ?? 0) - (b.total ?? 0),
  progress: (a, b) => pct(a) - pct(b),
  down: (a, b) => a.speed - b.speed,
  status: (a, b) => compareText(statusText(a), statusText(b)),
  seeds: (a, b) => (a.seeds ?? 0) - (b.seeds ?? 0),
  peers: (a, b) => (a.peers ?? 0) - (b.peers ?? 0),
  up: (a, b) => a.upSpeed - b.upSpeed,
  ratio: (a, b) => ratio(a) - ratio(b),
};

export function TorrentsPage({
  state,
  prefill,
  onPrefillUsed,
  filter,
  query,
  showPanel,
  onCount,
}: {
  /** How many rows show (the count in the search box). */
  onCount?: (n: number) => void;
  state: AppState;
  prefill: Prefill | null;
  onPrefillUsed: () => void;
  filter: string;
  query: string;
  showPanel: boolean;
  openSettings: () => void;
}) {
  const s = useStyles();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [active, setActive] = useState<string | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Task[] | null>(null);
  const [menu, setMenu] = useState<{ task: Task; x: number; y: number } | null>(null);
  const [sort, setSort] = useSavedSort("torrents", Object.keys(sorters) as SortKey[]);
  const [hidden, setHidden] = useHiddenColumns("torrents");

  // A link from the title bar or the copied-link offer opens the Add dialog once, then is used up.
  useEffect(() => {
    if (prefill?.url !== undefined) {
      setAdding(prefill.url);
      onPrefillUsed();
    }
  }, [prefill?.nonce]);

  // Sorted by a live value (progress, speeds, peers, ratio, size, status): follow the task store so the order keeps
  // up (M6 part 2). Size and the status text ("Checking", "Finding peers", "Getting file list") come from progress
  // values too (fix 2.03).
  const liveSort = !!sort && sort.key !== "name";
  const live = useLiveTasks(state.tasks, liveSort);
  const torrents = live.filter((t) => t.kind === "torrent");
  const shown = useMemo(() => {
    const f = torrentFilters.find((x) => x.id === filter) ?? torrentFilters[0];
    const q = query.trim().toLowerCase();
    const list = torrents.filter((t) => f.test(t) && (!q || t.fileName.toLowerCase().includes(q)));
    if (!sort) return list.sort((a, b) => b.addedAt - a.addedAt);
    return list.sort((a, b) => (sort.desc ? -1 : 1) * sorters[sort.key](a, b));
  }, [live, filter, query, sort]);
  const picked = shown.filter((t) => selected.has(t.id));
  useEffect(() => onCount?.(shown.length), [shown.length]);
  useReveal((id) => {
    if (!torrents.some((t) => t.id === id)) return false;
    setSelected(new Set([id]));
    setActive(id);
    return true;
  });
  const current = shown.find((t) => t.id === active) ?? (picked.length === 1 ? picked[0] : undefined);
  const startable = picked.filter((t) => t.status === "paused" || t.status === "failed" || t.status === "completed");
  const stoppable = picked.filter((t) => t.status === "downloading" || t.status === "seeding" || t.status === "queued");
  const allStarted = startable.length > 0 && startable.every((t) => t.status === "completed");
  const allSeeding = stoppable.length > 0 && stoppable.every((t) => t.status === "seeding");

  const openFile = async () => {
    const f = await openDialog({ multiple: false, filters: [{ name: "Torrent files", extensions: ["torrent"] }] });
    if (typeof f === "string") setAdding(f);
  };

  const head = (key: SortKey, title: string) => <SortTitle title={title} on={sort?.key === key} desc={sort?.desc} />;
  const sortBy = (key: SortKey) => () => setSort((o) => nextSort(o, key));
  const col = (id: SortKey, label: string, width: number, cell: (t: Task) => React.ReactNode, dim = false): Column<Task> & { label: string } => ({
    id,
    label,
    title: head(id, label),
    width,
    dim,
    onHeaderClick: sortBy(id),
    cell,
  });
  // Figma widths: Name free · Size 70 · Progress 118 · Down 76 · ETA 88 (owner: wider, FEEDBACK #37) · Status 112 · Seeds 50 · Peers 66 · Up 76 · Ratio 48.
  const allColumns: (Column<Task> & { label: string })[] = [
    {
      id: "name",
      label: "Name",
      title: head("name", "Name"),
      onHeaderClick: sortBy("name"),
      cell: (t) => (
        <span className={s.name}>
          <I.Magnet size={16} />
          <CutText full={t.fileName} className={s.ell}><Highlight text={t.fileName} q={query} /></CutText>
        </span>
      ),
    },
    col("size", "Size", 70, (t) => (t.total ? formatBytes(t.total) : ""), true),
    col("progress", "Progress", 118, (t) => <ProgressCell task={t} width="fill" />),
    col("down", "Down", 76, (t) => `${formatBytes(t.status === "downloading" ? t.speed : 0)}/s`),
    { id: "eta", label: "ETA", title: "ETA", width: 88, dim: true, cell: (t) => timeLeft(t).replace(" left", "") || "∞" },
    col("status", "Status", 112, statusText),
    col("seeds", "Seeds", 50, (t) => String(t.seeds ?? 0), true),
    col("peers", "Peers", 66, (t) => `${t.peers ?? 0} (${t.peersSeen ?? 0})`, true),
    col("up", "Up", 76, (t) => `${formatBytes(t.upSpeed)}/s`),
    col("ratio", "Ratio", 48, (t) => ratio(t).toFixed(2), true),
  ];
  const columnChoices = allColumns.filter((x) => x.id !== "name").map((x) => ({ id: x.id, label: x.label }));
  // Narrow window: every column stays; the table scrolls sideways (owner, FEEDBACK #105).
  const columns = allColumns.filter((x) => x.id === "name" || !hidden.includes(x.id));

  // Explorer-style shortcuts on the selected rows (shown in the right-click menu).
  const onKeys = (e: Parameters<Parameters<typeof usePageKeys>[0]>[0]) => {
    if ((e.target as HTMLElement).closest("input, textarea")) return;
    const list = picked.length ? picked : current ? [current] : [];
    if (!list.length) return;
    // Keys from Settings › Keyboard shortcuts (shortcuts.ts).
    if (pressed("delete", e)) setRemoving(list);
    // Enter, as the right-click menu shows it: like a double-click (fix 4.04).
    else if (pressed("open", e) && list.length === 1) openTorrent(list[0]);
    else if (pressed("copyLink", e) && !window.getSelection()?.toString()) copyMagnets(list);
    else if (pressed("pauseResume", e)) {
      // Space, as on the Downloader and like the right-click menu: anything running (or seeding) stops; otherwise the
      // stopped ones start (7.15: it did nothing here).
      const running = list.filter((t) => t.status === "downloading" || t.status === "seeding" || t.status === "queued");
      if (running.length) running.forEach((t) => api.pause(t.id));
      else list.filter((t) => t.status === "paused" || t.status === "failed" || t.status === "completed").forEach((t) => api.resume(t.id));
    } else return;
    e.preventDefault();
  };
  usePageKeys(onKeys);

  return (
    <>
      <CardToolbar
        className={s.toolbar}
        role="toolbar"
        aria-label="Torrent actions"
        // Empty space in the command bar / chip row clears the selection too (owner, v1.8 test #58).
        onMouseDown={(e) => {
          if (e.button === 0 && !(e.target as HTMLElement).closest("button, input, [role=radio], [role=tab], [role=menu]")) {
            setSelected(new Set());
            setActive(null);
          }
        }}
      >
        <Button look="icon" label="Open .torrent file" icon={<I.TorrentFile />} onClick={openFile} />
        <ToolbarSep />
        <Button look="icon" label={allStarted ? "Start seeding" : "Start"} icon={<I.Play />} onClick={() => startable.forEach((t) => api.resume(t.id))} disabled={!startable.length} />
        <Button look="icon" label={allSeeding ? "Stop seeding" : "Stop"} icon={<I.Pause />} onClick={() => stoppable.forEach((t) => api.pause(t.id))} disabled={!stoppable.length} />
        <ToolbarSep />
        <Button look="icon" label="Delete" icon={<I.Delete />} onClick={() => setRemoving(picked)} disabled={!picked.length} />
        <Grow />
        <ColumnsButton columns={columnChoices} hidden={hidden} setHidden={setHidden} table="Torrents" />
      </CardToolbar>

      <div className={s.tableArea}>
        <Table
          label="Torrents"
          sidewaysBar
          animateKey={query.trim().toLowerCase()}
          memoKey={query}
          live={useLiveTask}
          activeId={picked.length > 1 ? null : (current?.id ?? null)}
          columns={columns}
          rows={shown}
          rowId={(t) => t.id}
          wrapHeader={(h) => (
            <ColumnsContextMenu columns={columnChoices} hidden={hidden} setHidden={setHidden} table="Torrents">
              {h}
            </ColumnsContextMenu>
          )}
          selected={selected}
          onSelect={(sel, id) => {
            setSelected(sel);
            // Nothing selected any more: the info panel and the row's icons go too (owner, v1.8 test #58).
            // The panel and row buttons follow a selected row: a Ctrl+click that takes the clicked row out keeps the
            // last one still selected, or none (then a single selected row fills the panel) (fix 2.02).
            setActive((a) => (id && sel.has(id) ? id : a && sel.has(a) ? a : null));
          }}
          // Double-click: open a finished torrent, or the download window of one that isn't (owner, v1.9.2 #89).
          onOpen={openTorrent}
          onMenu={(t, e) => {
            setActive(t.id);
            setMenu({ task: t, x: e.clientX, y: e.clientY });
          }}
          empty={torrents.length ? "No torrents here" : "Add a magnet link or a .torrent file to start"}
        />
      </div>

      {showPanel && (picked.length > 1 ? <SelectionPanel tasks={picked} /> : <TorrentPanel task={current} />)}
      {adding !== null && <AddTorrentDialog state={state} initial={adding} onClose={() => setAdding(null)} />}
      <RemoveDialog tasks={removing} onClose={() => setRemoving(null)} />
      {menu && <TorrentMenu {...menu} tasks={selected.has(menu.task.id) && picked.length > 1 ? picked : [menu.task]} onDelete={setRemoving} onClose={() => setMenu(null)} />}
    </>
  );
}

/** Add torrent (Figma 175016-8545): link + Next, the file list, Save to; Cancel · Add stopped · Download. */
function AddTorrentDialog({ state, initial, onClose }: { state: AppState; initial: string; onClose: () => void }) {
  const s = useStyles();
  const [src, setSrc] = useState(initial);
  const [info, setInfo] = useState<TorrentInfo | null>(null);
  const [sel, setSel] = useState<Set<number>>(new Set());
  const [dir, setDir] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // Fix 13: the file list belongs to the link it was read from. Each read gets a number; a changed link or a newer
  // read makes an older answer count for nothing.
  const reading = useRef(0);
  const inspect = async (from = src) => {
    if (!from.trim()) return;
    const run = ++reading.current;
    setBusy(true);
    setError("");
    setInfo(null);
    try {
      const i = await api.torrentInspect(from.trim());
      if (run !== reading.current) return;
      setInfo(i);
      setSel(new Set(i.files.map((f) => f.index)));
    } catch (e) {
      // 4.09: no file list in 30 seconds: the engine's answer says the link isn't working; nothing is added.
      if (run === reading.current) setError(String(e));
    } finally {
      if (run === reading.current) setBusy(false);
    }
  };
  useEffect(() => {
    if (initial) inspect(initial);
  }, []);
  // Download later puts it in a queue like a file (owner, 2026-11-28, pop-ups plan part 2).
  const add = async (start: boolean, queue?: string) => {
    if (!info) return;
    try {
      // The pick is always sent, all files too: for a torrent already in the list it replaces the old pick (S-33).
      const t = await api.addTorrent({ src: src.trim(), name: info.name, onlyFiles: [...sel], directory: dir || undefined, start });
      if (!start && queue) await api.setTaskQueue([t.id], queue);
      // Like files: its download window opens when "Show the download window" is on (owner, v1.9.2 #89).
      if (start && state.settings.showDownloadWindow) api.openDownloadWindow(t.id).catch(() => {});
      onClose();
    } catch (e) {
      setError(String(e));
    }
  };
  const ready = !!info && sel.size > 0;
  return (
    <Dialog
      open
      onClose={onClose}
      title="Add torrent"
      width={620}
      footer={
        <>
          <Button look="subtle" style={{ color: c.text2 }} onClick={onClose}>
            Cancel
          </Button>
          <DownloadLater queues={state.queues} disabled={!ready} onLater={(q) => add(false, q)} />
          <Button look="primary" icon={<I.Download size={14} />} disabled={!ready} onClick={() => add(true)}>
            Download
          </Button>
        </>
      }
    >
      <div className={s.row}>
        <Field
          style={{ flex: 1, minWidth: 0 }}
          value={src}
          placeholder="magnet:?xt=urn:btih:…"
          contentBefore={<I.Magnet size={14} />}
          onChange={(_, d) => {
            setSrc(d.value);
            // another link: the old file list and name go (Next reads the new one)
            reading.current++;
            setInfo(null);
            setBusy(false);
            setError("");
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              inspect();
            }
          }}
          autoFocus
        />
        <Button disabled={!src.trim() || busy} icon={busy ? <Spinner size="extra-tiny" /> : undefined} onClick={() => inspect()}>
          {busy ? "Reading…" : "Next"}
        </Button>
      </div>
      {error && <span className={s.error}>{error}</span>}
      {busy && src.trim().toLowerCase().startsWith("magnet:") && <span className={s.note}>Getting the file list from other peers. This can take a minute.</span>}
      {info && <FileList files={info.files} selected={sel} setSelected={setSel} />}
      <DialogRow label="Save to">
        <div className={s.row}>
          <Field style={{ flex: 1, minWidth: 0 }} value={dir} placeholder={windmPath(state.settings.downloadDir, "Torrents", "<torrent name>")} contentBefore={<I.Folder size={14} />} onChange={(_, d) => setDir(d.value)} />
          <Button
            onClick={async () => {
              const d = await openDialog({ directory: true, defaultPath: dir || state.settings.downloadDir });
              if (typeof d === "string") setDir(d);
            }}
          >
            Browse
          </Button>
        </div>
      </DialogRow>
    </Dialog>
  );
}

/** Open a finished torrent, or the download window of one that isn't (double-click, Enter). */
function openTorrent(t: Task) {
  if (t.status === "completed" || t.status === "seeding") api.open(t.id, false);
  else api.openDownloadWindow(t.id).catch(() => {});
}

/** Copy magnet link (menu, Ctrl+C): a torrent's own link is a file path or web link when it came from a .torrent, so
 *  WinDM makes the magnet links (fix 25). */
function copyMagnets(tasks: Task[]) {
  api
    .torrentMagnets(tasks.map((t) => t.id))
    .then((links) => writeText(links.join("\n")))
    .catch((e) => notify.error("Couldn't copy", String(e)));
}

/** Right-click menu (Figma 175016-7805): Show in folder | Stop / Start | Copy magnet link | Delete…. */
function TorrentMenu({ task, tasks, x, y, onDelete, onClose }: { task: Task; tasks: Task[]; x: number; y: number; onDelete: (t: Task[]) => void; onClose: () => void }) {
  const many = tasks.length > 1;
  const done = task.status === "completed" || task.status === "seeding";
  const startable = tasks.filter((t) => t.status === "paused" || t.status === "failed" || t.status === "completed");
  const stoppable = tasks.filter((t) => t.status === "downloading" || t.status === "seeding" || t.status === "queued");
  const run = (f: () => unknown) => () => {
    f();
    onClose();
  };
  return (
    <ExplorerMenu x={x} y={y} onClose={onClose}>
      {many && <MenuGroupHeader>{tasks.length} torrents</MenuGroupHeader>}
      {!many && done && (
        <MenuItem icon={<I.Open />} secondaryContent="Enter" onClick={run(() => api.open(task.id, false))}>
          Open
        </MenuItem>
      )}
      {!many && (
        <MenuItem icon={<I.Folder />} onClick={run(() => api.open(task.id, true))}>
          Show in folder
        </MenuItem>
      )}
      {!many && !done && (
        <MenuItem icon={<I.Window />} secondaryContent="Enter" onClick={run(() => api.openDownloadWindow(task.id).catch(() => {}))}>
          Download window
        </MenuItem>
      )}
      {(startable.length > 0 || stoppable.length > 0) && <MenuDivider />}
      {startable.length > 0 && (
        <MenuItem icon={<I.Play />} secondaryContent={stoppable.length ? undefined : "Space"} onClick={run(() => startable.forEach((t) => api.resume(t.id)))}>
          {startable.every((t) => t.status === "completed") ? "Start seeding" : "Start"}
        </MenuItem>
      )}
      {stoppable.length > 0 && (
        <MenuItem icon={<I.Pause />} secondaryContent="Space" onClick={run(() => stoppable.forEach((t) => api.pause(t.id)))}>
          {stoppable.every((t) => t.status === "seeding") ? "Stop seeding" : "Stop"}
        </MenuItem>
      )}
      <MenuDivider />
      <MenuItem icon={<I.Copy />} secondaryContent="Ctrl+C" onClick={run(() => copyMagnets(tasks))}>
        {many ? "Copy magnet links" : "Copy magnet link"}
      </MenuItem>
      <MenuDivider />
      <MenuItem icon={<I.Delete />} secondaryContent="Delete" onClick={run(() => onDelete(tasks))}>
        Delete
      </MenuItem>
    </ExplorerMenu>
  );
}
