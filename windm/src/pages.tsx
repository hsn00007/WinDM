import { useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { makeStyles, tokens } from "@fluentui/react-components";
import { Checkbox } from "./ui/Toggles";
import { api, formatBytes, hostOf, Kind, statusLabel, Task, timeLeft } from "./api";
import { Dialog as V2Dialog } from "./ui/Dialog";
import { Button as V2Button } from "./ui/Button";
import { FileIcon } from "./fileicon";
import { ScrollFade } from "@animate-ui/react/primitives/effects/scroll-fade";
import { c, size } from "./theme";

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

// The names to delete: one line each in a small box that scrolls, so every name can be seen (owner, 2026-12-20:
// bold names wrapping to two lines were hard to tell apart, and "and 26 more" couldn't be opened).
const useRemoveStyles = makeStyles({
  // Subtle like the downloads table: no box, no lines between rows (owner, 2026-12-20).
  list: { maxHeight: "200px", overflowY: "auto", overflowX: "hidden", margin: "0 -8px" },
  row: {
    display: "flex", alignItems: "center", gap: "10px", minHeight: size.row, padding: "0 8px", color: c.text,
    // Same text as the downloads table's rows: 13 px, regular (owner, 2026-12-20: "font is too bold").
    fontSize: "13px", lineHeight: "18px", fontWeight: tokens.fontWeightRegular,
  },
  name: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", overflowWrap: "normal" },
});

/** Asks before deleting one or more downloads; can also delete the files (v2 dialog: frost top, darker footer). */
export function RemoveDialog({ task, tasks, onClose }: { task?: Task | null; tasks?: Task[] | null; onClose: () => void }) {
  const [deleteFile, setDeleteFile] = useState(false);
  const list = tasks ?? (task ? [task] : []);
  // The dialog stays mounted between deletes: start every new delete unticked (fix 4).
  const open = list.length > 0;
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setDeleteFile(false);
  }
  const torrents = list.every((t) => t.kind === "torrent");
  // Every kind can delete its file: videos too (owner, 2026-11-28: deleted videos stayed on the drive, the box only
  // showed for files and torrents). A download with nothing on disk yet just gets its parts removed.
  const canDeleteFiles = list.length > 0;
  const s = useRemoveStyles();
  return (
    <V2Dialog
      open={open}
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
      {/* Fades out at the edge it scrolls past, like the app's long lists: Animate UI's scroll fade, same values
          (https://animate-ui.com/docs/primitives/animate-ui/scroll-fade; owner, 2026-12-20, to try). */}
      <ScrollFade className={s.list} role="list" aria-label="Downloads to delete" size={40} shrink={0.03} blur={0}>
        {list.map((t) => (
          <div key={t.id} className={s.row} role="listitem" title={t.fileName}>
            <FileIcon task={t} size={16} />
            <span className={s.name}>{t.fileName}</span>
          </div>
        ))}
      </ScrollFade>
      {canDeleteFiles && (
        <Checkbox label={list.length > 1 || torrents ? "Also delete the downloaded files" : "Also delete the downloaded file"} checked={deleteFile} onChange={(_, d) => setDeleteFile(!!d.checked)} />
      )}
    </V2Dialog>
  );
}

// ---------------------------------------------------------------- Speed & schedule

// ---------------------------------------------------------------- Torrents

export type { Kind };
