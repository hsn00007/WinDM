// Downloader + Torrents sidebar lists, and the progress cell shared by the tables (Downloader, Torrents, Scheduler).
// The Downloader page itself is downloader.tsx (v2).
import { tokens } from "@fluentui/react-components";
import { formatBytes, Queue, Task } from "./api";
import { torrentFilters } from "./torrents";
import { SideGroup, SideItem, SideNav } from "./sidebar";
import { I } from "./icons";
import { ProgressCell as Bar } from "./ui/Table";
import { useLiveTask } from "./taskstore";

export type Mode = "downloader" | "torrents";

/** Sidebar value: "all", "downloading" (not finished yet: running, waiting or paused), "finished", "failed", or
 *  "queues/<queue id>". */
export function downloaderFilter(value: string): (t: Task) => boolean {
  const [g, c] = value.split("/");
  const notTorrent = (t: Task) => t.kind !== "torrent";
  if (g === "queues") return (t) => notTorrent(t) && (c ? t.queue === c : t.queue != null);
  if (g === "downloading") return (t) => notTorrent(t) && t.status !== "completed" && t.status !== "failed";
  if (g === "finished") return (t) => notTorrent(t) && t.status === "completed";
  if (g === "failed") return (t) => notTorrent(t) && t.status === "failed";
  return notTorrent;
}

// ---------------------------------------------------------------- sidebar lists

export function DownloaderLists({ tasks, queues, value, onSelect }: { tasks: Task[]; queues: Queue[]; value: string; onSelect: (v: string) => void }) {
  const count = (v: string) => tasks.filter(downloaderFilter(v)).length;
  return (
    <SideNav label="Downloads" value={value} onSelect={onSelect}>
      <SideGroup id="downloads" label="Downloads">
        <SideItem value="all" icon={<I.All />} label="All downloads" count={count("all")} />
        <SideItem value="downloading" icon={<I.Downloading />} label="Downloading" count={count("downloading")} />
        <SideItem value="finished" icon={<I.Done />} label="Finished" count={count("finished")} />
        <SideItem value="failed" icon={<I.Failed />} label="Failed" count={count("failed")} />
      </SideGroup>
      <SideGroup id="queues" label="Queues">
        {queues.map((q) => (
          <SideItem key={q.id} value={`queues/${q.id}`} icon={q.running ? <I.Play /> : <I.QueueList />} label={q.running ? `${q.name} (running)` : q.name} count={count(`queues/${q.id}`)} />
        ))}
        <SideItem value="new-queue" icon={<I.Add />} label="New queue" />
      </SideGroup>
    </SideNav>
  );
}

/** Torrents sidebar: the 7 statuses (owner: Running, Inactive and Checking dropped). */
const torrentIcons: Record<string, JSX.Element> = {
  all: <I.Magnet />,
  downloading: <I.Download />,
  seeding: <I.Seeding />,
  completed: <I.Done />,
  stopped: <I.Stopped />,
  active: <I.Active />,
  errored: <I.Errored />,
};

export function TorrentLists({ tasks, value, onSelect }: { tasks: Task[]; value: string; onSelect: (v: string) => void }) {
  const torrents = tasks.filter((t) => t.kind === "torrent");
  return (
    <SideNav label="Torrents" value={value} onSelect={onSelect}>
      <SideGroup id="torrent-status" label="Status">
        {torrentFilters
          .filter((f) => torrentIcons[f.id])
          .map((f) => (
            <SideItem key={f.id} value={f.id} icon={torrentIcons[f.id]} label={f.label} count={torrents.filter(f.test).length} />
          ))}
      </SideGroup>
    </SideNav>
  );
}

export function progressOf(t: Task) {
  const p = t.status === "completed" || t.status === "seeding" ? 1 : t.total ? Math.min(1, t.downloaded / t.total) : 0;
  const pctText = `${(p * 100).toFixed(1)}%`;
  switch (t.status) {
    case "completed":
      return { p, label: "Complete", fill: tokens.colorStatusSuccessBackground3, on: tokens.colorNeutralForegroundStaticInverted };
    case "seeding":
      return { p, label: "Seeding", fill: tokens.colorStatusSuccessBackground3, on: tokens.colorNeutralForegroundStaticInverted };
    case "failed":
      // Just "Failed" (owner, v1.9.8 test); what is kept shows in the Size column.
      return { p: Math.max(p, 1), label: "Failed", fill: tokens.colorStatusDangerBackground3, on: tokens.colorNeutralForegroundStaticInverted };
    case "paused":
      return { p, label: `Paused · ${pctText}`, fill: tokens.colorStatusWarningBackground3, on: tokens.colorNeutralForegroundStaticInverted };
    case "queued":
      return { p: 0, label: "Queued", fill: "transparent", on: tokens.colorNeutralForeground1 };
    default:
      return { p, label: t.total ? pctText : formatBytes(t.downloaded), fill: tokens.colorBrandBackground, on: tokens.colorNeutralForegroundOnBrand };
  }
}

/** Progress bar of a download (label centered; colors by status). */
/** `width: "fill"`: as wide as its table column (owner, FEEDBACK #86). */
// Progress comes from the task store, which gets every step; the app's state gets only status changes (M6 part 2), so a
// bar fed from it stood still (S-31: the Scheduler's "Files in the queue").
export function ProgressCell({ task, width }: { task: Task; width?: number | "fill" }) {
  const { p, label, fill, on } = progressOf(useLiveTask(task));
  return <Bar p={p} label={label} fill={fill} on={on} width={width} />;
}

/** A download's progress and size in one line (the search's results), live like `ProgressCell`. */
export function ProgressLine({ task }: { task: Task }) {
  const t = useLiveTask(task);
  return <>{progressOf(t).label + (t.total ? ` · ${formatBytes(t.total)}` : "")}</>;
}
