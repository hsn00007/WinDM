// Copy to the clipboard and say so with a toast (owner, v1.9.2: "Copied / saved" toasts). Same name as the Tauri
// plugin's function, so pages only change the import.
import { writeText as tauriWriteText } from "@tauri-apps/plugin-clipboard-manager";
import { notify } from "./ui/Toast";

export async function writeText(text: string) {
  await tauriWriteText(text);
  const lines = text.split("\n").filter(Boolean).length;
  notify.success("Copied", lines > 1 ? `${lines} lines on the clipboard` : undefined);
}

/** After files were put on the clipboard (api.copyFiles). */
export function copiedFiles(n: number) {
  notify.success("Copied", n === 1 ? "1 file on the clipboard" : `${n} files on the clipboard`);
}
