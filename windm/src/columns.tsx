// Show / hide table columns (owner, v1.4 plan B5): a "Columns" button in the toolbar and the same
// list on a right-click of the column headers. Ticks are remembered per table. The name column stays.
// Animate UI's dropdown / context menu with tick items (ui/Menu). The button's icon is the animated one every other
// toolbar button uses (FEEDBACK #88).
import { forwardRef, useState } from "react";
import { Button, ButtonProps, Tooltip, TableColumnDefinition, TableColumnId } from "@fluentui/react-components";
import { I } from "./icons";
import { Menu, MenuDivider, MenuItem, MenuItemCheckbox, MenuList, MenuPopover, MenuTrigger } from "./ui/Menu";
import { columnFitter } from "./ui/Table";
import type { Sort } from "./ui/Table";

export interface ColumnChoice {
  id: string;
  label: string;
}

/** Hidden column ids for one table, remembered in localStorage. */
export function useHiddenColumns(table: string) {
  const key = `windm.hidden-columns.${table}`;
  const [hidden, setHiddenState] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? "[]");
    } catch {
      return [];
    }
  });
  const setHidden = (next: string[]) => {
    setHiddenState(next);
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {
      /* only a convenience */
    }
  };
  return [hidden, setHidden] as const;
}

/** A table's sort (column and direction), remembered in localStorage like the hidden columns, so it stays after
 *  another page or a restart (fix 2.04). A saved column that no longer exists means no sort. */
export function useSavedSort<K extends string>(table: string, keys: readonly K[]) {
  const key = `windm.sort.${table}`;
  const [sort, setState] = useState<Sort<K>>(() => {
    try {
      const v = JSON.parse(localStorage.getItem(key) ?? "null");
      return v && keys.includes(v.key) && typeof v.desc === "boolean" ? { key: v.key, desc: v.desc } : null;
    } catch {
      return null;
    }
  });
  const setSort = (next: Sort<K> | ((old: Sort<K>) => Sort<K>)) =>
    setState((old) => {
      const v = typeof next === "function" ? next(old) : next;
      try {
        localStorage.setItem(key, JSON.stringify(v));
      } catch {
        /* only a convenience */
      }
      return v;
    });
  return [sort, setSort] as const;
}

export function visibleColumns<T>(columns: TableColumnDefinition<T>[], hidden: string[]) {
  return columns.filter((c) => !hidden.includes(String(c.columnId)));
}

/** The list of columns with ticks (the name column can't be hidden). */
function ColumnList({ columns, table }: { columns: ColumnChoice[]; table: string }) {
  // "Size all columns to fit" (owner, FEEDBACK #157): greyed out, saying why, when the window is too narrow.
  const fitter = columnFitter(table);
  const fits = fitter?.canFit() ?? false;
  return (
    <MenuList>
      <MenuItem icon={<I.Columns />} secondaryContent={fits ? undefined : "Window too narrow"} disabled={!fits} onClick={() => fitter?.fit()}>
        Size all columns to fit
      </MenuItem>
      <MenuDivider />
      {columns.map((c) => (
        <MenuItemCheckbox key={c.id} name="columns" value={c.id} disabled={c.id === "name"}>
          {c.label}
        </MenuItemCheckbox>
      ))}
    </MenuList>
  );
}

function menuProps(columns: ColumnChoice[], hidden: string[], setHidden: (h: string[]) => void) {
  return {
    checkedValues: { columns: columns.map((c) => c.id).filter((id) => !hidden.includes(id)) },
    onCheckedValueChange: (_: null, d: { checkedItems: string[] }) => {
      const shown = d.checkedItems;
      setHidden(columns.map((c) => c.id).filter((id) => id !== "name" && !shown.includes(id)));
    },
  };
}

/** The menu's trigger hands its click and ref to its child (Radix `asChild`). Fluent's Tooltip doesn't pass those on,
 * so with the Tooltip as the child the menu never opened (launch review B1, #116). This button takes them itself and
 * keeps the Tooltip inside. */
const ColumnsTrigger = forwardRef<HTMLButtonElement, ButtonProps>(function ColumnsTrigger(props, ref) {
  return (
    <Tooltip content="Show or hide columns" relationship="label" withArrow>
      <Button {...props} ref={ref} appearance="subtle" aria-label="Show or hide columns" icon={<I.Columns />} />
    </Tooltip>
  );
});

export function ColumnsButton({ columns, hidden, setHidden, table }: { columns: ColumnChoice[]; hidden: string[]; setHidden: (h: string[]) => void; table: string }) {
  return (
    <Menu {...menuProps(columns, hidden, setHidden)}>
      <MenuTrigger disableButtonEnhancement>
        <ColumnsTrigger />
      </MenuTrigger>
      <MenuPopover>
        <ColumnList columns={columns} table={table} />
      </MenuPopover>
    </Menu>
  );
}

/** Right-click on the column headers opens the same list. */
export function ColumnsContextMenu({ columns, hidden, setHidden, table, children }: { columns: ColumnChoice[]; hidden: string[]; setHidden: (h: string[]) => void; table: string; children: JSX.Element }) {
  return (
    <Menu openOnContext {...menuProps(columns, hidden, setHidden)}>
      <MenuTrigger disableButtonEnhancement>{children}</MenuTrigger>
      <MenuPopover>
        <ColumnList columns={columns} table={table} />
      </MenuPopover>
    </Menu>
  );
}

/** Column names for the list, taken from the table's own header text. */
export function choicesOf<T>(columns: TableColumnDefinition<T>[], labels: Record<string, string>): ColumnChoice[] {
  return columns.map((c) => ({ id: String(c.columnId as TableColumnId), label: labels[String(c.columnId)] ?? String(c.columnId) }));
}
