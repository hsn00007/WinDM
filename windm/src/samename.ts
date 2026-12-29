/** Fix 5 (Site grabber Download): links with the same name are all kept (photo.png, photo (1).png). For each link
 *  whose name (in its folder) came before in the list, its index and how many came before it (1 = the second one,
 *  which stands for "photo (1).png"). Links that aren't there yet (null) don't count. */
export function sameNameRepeats(found: ({ folder: string; name: string } | null | undefined)[]): [index: number, n: number][] {
  const nth = new Map<string, number>();
  const out: [number, number][] = [];
  for (const [k, f] of found.entries()) {
    if (!f) continue;
    const key = `${f.folder}/${f.name}`;
    const n = nth.get(key) ?? 0;
    nth.set(key, n + 1);
    if (n > 0) out.push([k, n]);
  }
  return out;
}
