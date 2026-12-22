import { type ReactNode, useState } from "react";
import type { StatsEntry } from "../lib/tauri";
import { type Bar, formatDuration } from "../lib/statsRange";

export function Section({
    title,
    value,
    hint,
    actions,
    className = "",
    children,
}: {
    title: string;
    value?: string;
    hint?: string;
    /** Controls for the card (grouping, row count), shown on the right of the header. */
    actions?: ReactNode;
    className?: string;
    children: ReactNode;
}) {
    return (
        <section className={`rounded-lg border border-surface-600 bg-surface-800 p-4 space-y-3 ${className}`}>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <div className="flex items-baseline gap-2">
                    <h2 className="text-xs font-semibold uppercase tracking-wider text-slate-400">{title}</h2>
                    {value && <span className="text-xs font-semibold tracking-wider text-slate-100 tabular-nums">· {value}</span>}
                    {hint && <span className="text-[11px] text-slate-600">{hint}</span>}
                </div>
                {actions && <div className="ml-auto flex items-center gap-3">{actions}</div>}
            </div>
            {children}
        </section>
    );
}

/** Time bars, largest first. With `limit`, only the first `limit` are drawn; percentages stay shares of the whole. */
export function Bars({ bars, limit, empty = "Nothing recorded in this range." }: { bars: Bar[]; limit?: number; empty?: string }) {
    if (bars.length === 0) return <p className="text-xs text-slate-600">{empty}</p>;
    const total = bars.reduce((sum, b) => sum + b.ms, 0);
    const top = Math.max(...bars.map((b) => b.ms));
    const shown = limit != null ? bars.slice(0, limit) : bars;
    return (
        <ul className="space-y-1.5">
            {shown.map((b) => (
                <li key={b.key} className="text-xs">
                    <div className="flex justify-between gap-3">
                        <span className="text-slate-300 truncate capitalize" title={b.label}>{b.label}</span>
                        <span className="text-slate-400 tabular-nums shrink-0">
                            {formatDuration(b.ms)}
                            <span className="text-slate-600"> · {total > 0 ? Math.round((b.ms / total) * 100) : 0}%</span>
                        </span>
                    </div>
                    <div className="h-1.5 rounded bg-surface-700 overflow-hidden">
                        <div className="h-full bg-gold/70" style={{ width: `${top > 0 ? (b.ms / top) * 100 : 0}%` }} />
                    </div>
                </li>
            ))}
        </ul>
    );
}

const SPLIT_COLORS: Record<string, string> = {
    on_foot: "#f59e0b",
    eva: "#a78bfa",
    spaceship: "#38bdf8",
    ground: "#4ade80",
    gravlev: "#f472b6",
    boat: "#2dd4bf",
    other_seat: "#64748b",
};
const FALLBACK_COLOR = "#94a3b8";

/** A donut of how time was split, with a legend. Hovering a slice or a legend row shows its share in the centre. */
export function TimeDonut({ entries }: { entries: StatsEntry[] }) {
    const [hover, setHover] = useState<string | null>(null);
    const slices = entries.filter((e) => e.ms > 0);
    const total = slices.reduce((sum, e) => sum + e.ms, 0);
    if (total <= 0) return <p className="text-xs text-slate-600">Nothing recorded in this range.</p>;

    const R = 40;
    const C = 2 * Math.PI * R;
    let used = 0;
    const arcs = slices.map((e) => {
        const length = (e.ms / total) * C;
        const arc = { entry: e, length, offset: used };
        used += length;
        return arc;
    });
    const active = slices.find((e) => e.key === hover);
    const pct = (ms: number) => ((ms / total) * 100).toFixed(1);
    const label = slices.map((e) => `${e.label} ${pct(e.ms)}%`).join(", ");

    return (
        <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
            <div className="relative h-32 w-32 shrink-0" role="img" aria-label={`Time split: ${label}`}>
                <svg viewBox="0 0 100 100" className="h-full w-full -rotate-90">
                    <circle cx="50" cy="50" r={R} fill="none" strokeWidth="16" className="stroke-surface-700" />
                    {arcs.map(({ entry, length, offset }) => (
                        <circle
                            key={entry.key}
                            cx="50"
                            cy="50"
                            r={R}
                            fill="none"
                            stroke={SPLIT_COLORS[entry.key] ?? FALLBACK_COLOR}
                            strokeWidth={hover === entry.key ? 19 : 16}
                            strokeDasharray={`${length} ${C - length}`}
                            strokeDashoffset={-offset}
                            opacity={hover && hover !== entry.key ? 0.4 : 1}
                            onMouseEnter={() => setHover(entry.key)}
                            onMouseLeave={() => setHover(null)}
                        >
                            <title>{`${entry.label}: ${formatDuration(entry.ms)} (${pct(entry.ms)}%)`}</title>
                        </circle>
                    ))}
                </svg>
                <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center">
                    <span className="text-sm font-semibold text-slate-100 tabular-nums">
                        {active ? `${pct(active.ms)}%` : formatDuration(total)}
                    </span>
                    <span className="max-w-[4.5rem] truncate text-[10px] text-slate-500">{active ? active.label : "total"}</span>
                </div>
            </div>
            <ul className="min-w-0 flex-1 space-y-1 text-xs">
                {slices.map((e) => (
                    <li
                        key={e.key}
                        className={`flex items-center gap-2 ${hover && hover !== e.key ? "opacity-50" : ""}`}
                        onMouseEnter={() => setHover(e.key)}
                        onMouseLeave={() => setHover(null)}
                    >
                        <span className="h-2.5 w-2.5 shrink-0 rounded-sm" style={{ background: SPLIT_COLORS[e.key] ?? FALLBACK_COLOR }} />
                        <span className="flex-1 truncate text-slate-300">{e.label}</span>
                        <span className="tabular-nums text-slate-400">{formatDuration(e.ms)}</span>
                        <span className="w-12 text-right tabular-nums text-slate-600">{pct(e.ms)}%</span>
                    </li>
                ))}
            </ul>
        </div>
    );
}

export const entryBars =(entries: StatsEntry[]): Bar[] => entries.map((e) => ({ key: e.key, label: e.label, ms: e.ms }));

export function Stat({ label, value, hint }: { label: string; value: string; hint?: string }) {
    return (
        <div className="rounded bg-surface-700/60 px-3 py-2">
            <div className="text-[11px] uppercase tracking-wider text-slate-500">{label}</div>
            <div className="text-lg font-semibold text-slate-100 tabular-nums">{value}</div>
            {hint && <div className="text-[11px] text-slate-600">{hint}</div>}
        </div>
    );
}
