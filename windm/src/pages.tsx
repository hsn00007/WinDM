import { useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Body1 } from "@fluentui/react-components";
import { Checkbox } from "./ui/Toggles";
import { api, formatBytes, hostOf, Kind, statusLabel, Task, timeLeft } from "./api";
import { Dialog as V2Dialog } from "./ui/Dialog";
import { Button as V2Button } from "./ui/Button";

export async function pickFolder(current: string) {
  const dir = await openDialog({ directory: true, defaultPath: current || undefined });
  return typeof dir === "string" ? dir : null;
}

function pct(t: Task) {
  if (t.status === "completed") return 1;
  return t.total ? Math.min(1, t.downloaded / t.total) : undefined;
}

function torrentLine(t: Task) {
  const ratio = t.total ? (t.uploaded / t.total).toFixed(2) : "0.00";
  const peers = `${t.peers ?? 0} ${t.peers === 1 ? "peer" : "peers"}`;
  if (t.status === "seeding") return ["Seeding", `Up ${formatBytes(t.upSpeed)}/s`, `Ratio ${ratio}`, peers].join("  |  ");
  if (t.status === "downloading")
    return [t.stage, t.total ? `${formatBytes(t.downloaded)} of ${formatBytes(t.total)}` : "Getting file list", `Down ${formatBytes(t.speed)}/s`, `Up ${formatBytes(t.upSpeed)}/s`, peers, timeLeft(t) || null]
      .filter(Boolean)
      .join("  |  ");
  return null;
}

function metaLine(t: Task) {
  if (t.kind === "torrent") {
    const live = torrentLine(t);
    if (live) return live;
  }
  const date = new Date(t.completedAt ?? t.addedAt).toLocaleDateString();
  if (t.status === "downloading") {
    const parts = [t.stage && t.kind !== "file" ? t.stage : null];
    if (t.kind === "social") parts.push(`${t.items ?? 0} ${t.items === 1 ? "file" : "files"}`);
    else parts.push(t.total ? `${formatBytes(t.downloaded)} of ${formatBytes(t.total)}` : formatBytes(t.downloaded));
    if (t.speed > 0) parts.push(`${formatBytes(t.speed)}/s`);
    parts.push(timeLeft(t) || null);
    return parts.filter(Boolean).join("  |  ");
  }
  const size = t.status === "completed" ? null : t.kind === "social" ? (t.items ? `${t.items} ${t.items === 1 ? "file" : "files"}` : null) : t.total ? formatBytes(t.total) : null;
  return [statusLabel[t.status], size, t.source ?? hostOf(t.url), date].filter(Boolean).join("  |  ");
}

// ---------------------------------------------------------------- rows

/** Asks before deleting one or more downloads; can also delete the files (v2 dialog: frost top, darker footer). */
export function RemoveDialog({ task, tasks, onClose }: { task?: Task | null; tasks?: Task[] | null; onClose: () => void }) {
  const [deleteFile, setDeleteFile] = useState(false);
  const list = tasks ?? (task ? [task] : []);
  const torrents = list.every((t) => t.kind === "torrent");
  // Every kind can delete its file: videos too (owner, 2026-11-28: deleted videos stayed on the drive, the box only
  // showed for files and torrents). A download with nothing on disk yet just gets its parts removed.
  const canDeleteFiles = list.length > 0;
  return (
    <V2Dialog
      open={list.length > 0}
      onClose={onClose}
      width={480}
      title={list.length > 1 ? `Delete ${list.length} ${torrents ? "torrents" : "downloads"}?` : "Delete this download?"}
      footer={
        <>
          <V2Button onClick={onClose}>Cancel</V2Button>
          <V2Button
            look="primary"
            onClick={() => {
              list.forEach((t) => api.remove(t.id, deleteFile));
              onClose();
            }}
          >
            Delete
          </V2Button>
        </>
      }
    >
      <div>
        {list.slice(0, 5).map((t) => (
          <Body1 key={t.id} block style={{ fontWeight: 600 }}>
            {t.fileName}
          </Body1>
        ))}
        {list.length > 5 && <Body1 block>and {list.length - 5} more</Body1>}
      </div>
      {canDeleteFiles && (
        <Checkbox label={list.length > 1 || torrents ? "Also delete the downloaded files" : "Also delete the downloaded file"} checked={deleteFile} onChange={(_, d) => setDeleteFile(!!d.checked)} />
      )}
    </V2Dialog>
  );
}

// ---------------------------------------------------------------- Speed & schedule

// ---------------------------------------------------------------- Torrents

export type { Kind };
