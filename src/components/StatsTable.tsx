import { type DependencyList, type ReactNode, createContext, useContext, useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import type { StatsPage, StatsQuery } from "../lib/statsTypes";

/** The filters every table on the stats page is fetched with. A new object on each load, so tables refresh with it. */
export const StatsQueryContext = createContext<StatsQuery | null>(null);

export const ROW_LIMITS = [10, 25, 50, 100] as const;
export type RowLimit = (typeof ROW_LIMITS)[number];
const DEFAULT_LIMIT: RowLimit = 10;

export const selectClass =
    "rounded bg-surface-700 border border-surface-600 px-1.5 py-0.5 text-xs text-slate-100 focus:outline-none focus:border-gold";

/** State kept in localStorage per table. Storage can be blocked or empty, so every access is guarded. */
export function usePersisted<T>(key: string, initial: T, valid: (v: unknown) => v is T): [T, (v: T) => void] {
    const storageKey = `stats-table:${key}`;
    const [value, setValue] = useState<T>(() => {
        try {
            const raw = localStorage.getItem(storageKey);
            if (raw !== null) {
                const parsed: unknown = JSON.parse(raw);
                if (valid(parsed)) return parsed;
            }
        } catch {
            // fall through to the default
        }
        return initial;
    });
    const set = (v: T) => {
        setValue(v);
        try {
            localStorage.setItem(storageKey, JSON.stringify(v));
        } catch {
            // not persisted, still works for this session
        }
    };
    return [value, set];
}

const isRowLimit = (v: unknown): v is RowLimit => ROW_LIMITS.includes(v as RowLimit);

export const useRowLimit = (tableId: string) => usePersisted<RowLimit>(`${tableId}:limit`, DEFAULT_LIMIT, isRowLimit);

/**
 * Fetches one table's page whenever the page's filters change, the page refreshes, or `deps` change. The last rows
 * stay on screen while the next ones load, and a response that arrives late is dropped.
 */
export function useStatsPage<T>(load: (query: StatsQuery) => Promise<StatsPage<T>>, deps: DependencyList) {
    const query = useContext(StatsQueryContext);
    const [page, setPage] = useState<StatsPage<T> | null>(null);
    const [error, setError] = useState<string | null>(null);
    const latest = useRef(0);
    useEffect(() => {
        if (!query) return;
        const id = ++latest.current;
        load(query)
            .then((p) => {
                if (id !== latest.current) return;
                setPage(p);
                setError(null);
            })
            .catch((e) => {
                if (id === latest.current) setError(String(e));
            });
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [query, ...deps]);
    return { page, error };
}

/** Every table: even rows are a shade darker than the section behind them, so rows read without rules between them. */
export const tableClass =
    "w-full text-xs [&_th]:px-2 [&_td]:px-2 [&_tbody_tr:nth-child(even)]:bg-surface-900/60";

export function LimitSelect({ value, onChange }: { value: RowLimit; onChange: (v: RowLimit) => void }) {
    return (
        <label className="flex items-center gap-1.5 text-xs text-slate-500">
            Show
            <select value={value} onChange={(e) => onChange(Number(e.target.value) as RowLimit)} className={selectClass}>
                {ROW_LIMITS.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
        </label>
    );
}

/** "Showing x of y" with the row-count selector, which only appears once there is more than the smallest size. */
export function TableFooter({ shown, total, limit, onLimit }: {
    shown: number;
    total: number;
    limit: RowLimit;
    onLimit: (v: RowLimit) => void;
}) {
    return (
        <div className="flex items-center justify-between gap-3 text-[11px] text-slate-600">
            <span>Showing {shown.toLocaleString("en-US")} of {total.toLocaleString("en-US")}</span>
            {(total > ROW_LIMITS[0] || limit !== DEFAULT_LIMIT) && <LimitSelect value={limit} onChange={onLimit} />}
        </div>
    );
}

export function TableError({ error }: { error: string | null }) {
    return error ? <p role="alert" className="text-xs text-red-400">{error}</p> : null;
}

export interface Column<T> {
    header: ReactNode;
    cell: (row: T) => ReactNode;
    /** Classes for the cells, e.g. `tabular-nums whitespace-nowrap`. */
    className?: string;
    /** Set on the column the table is sorted by. */
    sort?: "ascending" | "descending";
}

export function DataTable<T>({ columns, rows, rowKey, rowClass, onRowClick, rowTitle }: {
    columns: Column<T>[];
    rows: T[];
    rowKey: (row: T, index: number) => string;
    rowClass?: (row: T) => string;
    onRowClick?: (row: T) => void;
    rowTitle?: (row: T) => string;
}) {
    return (
        <table className={tableClass}>
            <thead className="text-left text-slate-600">
                <tr>
                    {columns.map((c, i) => (
                        <th key={i} className="py-1 font-normal whitespace-nowrap" aria-sort={c.sort ?? "none"}>{c.header}</th>
                    ))}
                </tr>
            </thead>
            <tbody className="text-slate-300">
                {rows.map((row, i) => (
                    <tr
                        key={rowKey(row, i)}
                        className={`${rowClass?.(row) ?? ""} ${onRowClick ? "cursor-pointer hover:bg-surface-700/60" : ""}`}
                        onClick={onRowClick && (() => onRowClick(row))}
                        title={rowTitle?.(row)}
                    >
                        {columns.map((c, j) => <td key={j} className={`py-1 ${c.className ?? ""}`}>{c.cell(row)}</td>)}
                    </tr>
                ))}
            </tbody>
        </table>
    );
}

/** Click to sort by the column, click again to flip between top and bottom. */
export function SortButton<S extends string>({ label, column, order, onSort }: {
    label: string;
    column: S;
    order: { sort: S; desc: boolean };
    onSort: (column: S) => void;
}) {
    const active = order.sort === column;
    return (
        <button
            type="button"
            onClick={() => onSort(column)}
            className={`inline-flex items-center gap-0.5 hover:text-slate-300 ${active ? "text-gold" : ""}`}
            title={active ? (order.desc ? "Highest first; click for lowest first" : "Lowest first; click for highest first") : "Sort by this column"}
        >
            {label}
            {active && (order.desc ? <ArrowDown size={11} /> : <ArrowUp size={11} />)}
        </button>
    );
}

/** A table whose rows come from the database a page at a time; changing the size refetches only this table. */
export function PagedTable<T>({ id, title, load, deps = [], columns, rowKey, rowClass, empty }: {
    /** Names the table in storage, so its row count is remembered. */
    id: string;
    title?: string;
    load: (query: StatsQuery, limit: number) => Promise<StatsPage<T>>;
    /** What else the rows depend on (a sort, a filter). */
    deps?: DependencyList;
    columns: Column<T>[];
    rowKey: (row: T, index: number) => string;
    rowClass?: (row: T) => string;
    /** Shown when there are no rows; without it the table is just left out. */
    empty?: string;
}) {
    const [limit, setLimit] = useRowLimit(id);
    const { page, error } = useStatsPage((q) => load(q, limit), [limit, ...deps]);
    if (!page && !error) return null;
    return (
        <div className="space-y-2">
            {title && <h3 className="text-[11px] uppercase tracking-wider text-slate-600">{title}</h3>}
            <TableError error={error} />
            {empty && page?.rows.length === 0 && <p className="text-xs text-slate-600">{empty}</p>}
            {page && page.rows.length > 0 && (
                <>
                    <DataTable columns={columns} rows={page.rows} rowKey={rowKey} rowClass={rowClass} />
                    <TableFooter shown={page.rows.length} total={page.total} limit={limit} onLimit={setLimit} />
                </>
            )}
        </div>
    );
}

/** A table over rows the summary already holds (small, aggregated lists), trimmed to the chosen size. */
export function LocalTable<T>({ id, title, items, columns, rowKey, rowClass, onRowClick, rowTitle }: {
    id: string;
    title?: string;
    items: T[];
    columns: Column<T>[];
    rowKey: (row: T, index: number) => string;
    rowClass?: (row: T) => string;
    onRowClick?: (row: T) => void;
    rowTitle?: (row: T) => string;
}) {
    const [limit, setLimit] = useRowLimit(id);
    if (items.length === 0) return null;
    const rows = items.slice(0, limit);
    return (
        <div className="space-y-2">
            {title && <h3 className="text-[11px] uppercase tracking-wider text-slate-600">{title}</h3>}
            <DataTable columns={columns} rows={rows} rowKey={rowKey} rowClass={rowClass} onRowClick={onRowClick} rowTitle={rowTitle} />
            <TableFooter shown={rows.length} total={items.length} limit={limit} onLimit={setLimit} />
        </div>
    );
}
