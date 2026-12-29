// Information panel when several rows are picked (owner, FEEDBACK #91): no file's details, no file buttons, no fold
// arrow — a summary instead: how many, total size and how much is downloaded, how many of each type and each status.
// Owner's choice (2026-11-26): count + size, by type, by status; no actions.
import { useLiveTasks } from "./taskstore";
import { formatBytes, Task } from "./api";
import { I } from "./icons";
import { InfoPanel, type InfoGroup } from "./ui/InfoPanel";

const TYPE: Record<string, string> = {
  video: "Video",
  music: "Music",
  documents: "Documents",
  compressed: "Compressed",
  programs: "Programs",
  images: "Images",
  torrent: "Torrents", // fix 4.14: they counted as "Other"
};
const STATUS: Record<Task["status"], string> = {
  downloading: "Downloading",
  queued: "Queued",
  paused: "Paused",
  failed: "Failed",
  completed: "Complete",
  seeding: "Seeding",
};

/** Counts per key, biggest first, as panel rows. */
function counts(tasks: Task[], key: (t: Task) => string): [string, string][] {
  const m = new Map<string, number>();
  for (const t of tasks) m.set(key(t), (m.get(key(t)) ?? 0) + 1);
  return [...m].sort((a, b) => b[1] - a[1]).map(([k, n]) => [k, String(n)]);
}

export function SelectionPanel({ tasks: picked }: { tasks: Task[] }) {
  const tasks = useLiveTasks(picked); // progress from the task store (M6 part 2)
  const known = tasks.filter((t) => t.total);
  const total = known.reduce((n, t) => n + (t.total ?? 0), 0);
  const got = tasks.reduce((n, t) => n + (t.status === "completed" ? (t.total ?? t.downloaded) : t.downloaded), 0);
  const unknown = tasks.length - known.length;
  const groups: InfoGroup[] = [
    {
      title: "Size",
      rows: [
        ["Total", unknown ? `${formatBytes(total)} (${unknown} not known yet)` : formatBytes(total)],
        ["Downloaded", formatBytes(got)],
      ],
    },
    { title: "Type", rows: counts(tasks, (t) => TYPE[t.category] ?? "Other") },
    { title: "Status", rows: counts(tasks, (t) => STATUS[t.status] ?? t.status) },
  ];
  return <InfoPanel motionKey="selection" icon={<I.All size={20} />} title={`${tasks.length} items selected`} groups={groups} noFold />;
}
