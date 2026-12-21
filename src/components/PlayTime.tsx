import { useEffect, useMemo, useState } from "react";
import { api, type StatsPlay, type StatsSummary } from "../lib/tauri";
import {
    ENV_CHANNELS,
    type EnvKey,
    type PlaySlice,
    environmentBreakdown,
    formatDuration,
    playBreakdown,
} from "../lib/statsRange";

const STATE_COLOR: Record<PlaySlice["key"], string> = {
    front_end: "bg-pink-500",
    loading: "bg-yellow-400",
    in_game: "bg-green-500",
    untracked: "bg-slate-600",
};

const ENV_COLOR: Record<EnvKey, string> = {
    LIVE: "bg-sky-500",
    "PTU/EPTU": "bg-orange-500",
    "TECH-PREVIEW": "bg-teal-500",
    OTHER: "bg-slate-500",
};

const ENV_TEXT: Record<EnvKey, string> = {
    LIVE: "text-sky-400",
    "PTU/EPTU": "text-orange-400",
    "TECH-PREVIEW": "text-teal-400",
    OTHER: "text-slate-400",
};

function MiniStat({ label, value }: { label: string; value: string }) {
    return (
        <div className="flex justify-between gap-2 text-xs">
            <span className="text-slate-500">{label}</span>
            <span className="text-slate-200 tabular-nums">{value}</span>
        </div>
    );
}

interface BarItem {
    key: string;
    label: string;
    ms: number;
    pct: number;
    color: string;
}

/** A stacked percentage bar with a legend underneath. */
function StackedBar({ items, name }: { items: BarItem[]; name: string }) {
    const summary = items.map((i) => `${i.label} ${i.pct.toFixed(0)}%`).join(", ");
    return (
        <div className="min-w-0 space-y-2">
            <div role="img" aria-label={`${name}: ${summary}`} className="flex h-9 w-full overflow-hidden rounded bg-surface-700">
                {items.filter((i) => i.pct > 0).map((i) => (
                    <div
                        key={i.key}
                        className={`flex items-center justify-center overflow-hidden text-[11px] font-medium text-slate-950 ${i.color}`}
                        style={{ width: `${i.pct}%` }}
                        title={`${i.label}: ${formatDuration(i.ms)} (${i.pct.toFixed(1)}%)`}
                    >
                        {i.pct >= 8 ? `${Math.round(i.pct)}%` : ""}
                    </div>
                ))}
            </div>
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-[11px] text-slate-500">
                {items.map((i) => (
                    <span key={i.key} className="flex items-center gap-1.5">
                        <span className={`h-2 w-2 rounded-sm ${i.color}`} />
                        {i.label} {i.pct.toFixed(1)}%
                    </span>
                ))}
            </div>
        </div>
    );
}

interface Props {
    summary: StatsSummary;
    /** The page's Channel filter; empty = all. */
    channel: string;
    /** The page's Branch filter; empty = all. */
    branch: string;
    player: string;
    dbPath: string;
}

/**
 * Three columns (environments, states, loads) with the charts underneath. Clicking an environment row filters the
 * states and loads to it; that is local to this section and separate from the page's Channel filter.
 */
export default function PlayTime({ summary, channel, branch, player, dbPath }: Props) {
    const [selected, setSelected] = useState<EnvKey | null>(null);
    const [selectedPlay, setSelectedPlay] = useState<{ env: EnvKey; play: StatsPlay } | null>(null);

    useEffect(() => {
        if (channel) setSelected(null);
    }, [channel]);

    useEffect(() => {
        if (!selected || channel) return;
        let cancelled = false;
        api.getStatsSummary(
            {
                from_ms: summary.from_ms,
                to_ms: summary.to_ms,
                player: player || null,
                branch: branch || null,
                channel: null,
                channels: selected === "OTHER" ? [] : ENV_CHANNELS[selected],
                channel_other: selected === "OTHER",
            },
        )
            .then((s) => !cancelled && setSelectedPlay({ env: selected, play: s.play }))
            .catch(() => !cancelled && setSelectedPlay(null));
        return () => {
            cancelled = true;
        };
    }, [selected, channel, summary, branch, player, dbPath]);

    const environments = useMemo(() => environmentBreakdown(summary.environments), [summary.environments]);
    const filtered = Boolean(channel) || selected !== null;
    const play = selected && selectedPlay?.env === selected ? selectedPlay.play : summary.play;
    const loading = selected !== null && selectedPlay?.env !== selected;
    const { totalMs, slices, loads } = useMemo(() => playBreakdown(play), [play]);

    if (environments.totalMs <= 0 && totalMs <= 0) {
        return <p className="text-xs text-slate-600">No play time recorded in this range.</p>;
    }

    // With the page filtered to one channel, only the rows that have time remain.
    const rows = environments.slices.filter((e) => !channel || e.ms > 0);
    const envItems: BarItem[] = environments.slices.map((e) => ({
        key: e.key, label: e.key, ms: e.ms, pct: e.pct, color: ENV_COLOR[e.key],
    }));
    const stateItems: BarItem[] = slices.map((s) => ({ ...s, color: STATE_COLOR[s.key] }));

    return (
        <div className="space-y-5">
            <div className="grid gap-x-8 gap-y-5 md:grid-cols-3">
                <div className="space-y-1.5">
                    <ul className="space-y-0.5">
                        {rows.map((e) => {
                            const active = selected === e.key;
                            return (
                                <li key={e.key}>
                                    <button
                                        type="button"
                                        disabled={Boolean(channel)}
                                        aria-pressed={active}
                                        title={channel ? undefined : active ? "Show all environments" : `Show states for ${e.key}`}
                                        onClick={() => setSelected(active ? null : e.key)}
                                        className={`flex w-full items-baseline gap-2 rounded px-1.5 py-0.5 text-left text-sm transition-colors ${active
                                            ? "bg-surface-700 ring-1 ring-surface-500"
                                            : channel ? "" : "hover:bg-surface-700/60"
                                            }`}
                                    >
                                        <span className={`h-2.5 w-2.5 self-center rounded-sm shrink-0 ${ENV_COLOR[e.key]}`} />
                                        <span className={`flex-1 font-medium ${ENV_TEXT[e.key]}`}>{e.key}</span>
                                        <span className={`tabular-nums ${e.ms > 0 ? "text-slate-100" : "text-slate-600"}`}>{formatDuration(e.ms)}</span>
                                    </button>
                                </li>
                            );
                        })}
                    </ul>
                </div>

                <ul className={`space-y-1.5 self-start ${loading ? "opacity-50" : ""}`}>
                    {slices.map((s) => (
                        <li key={s.key} className="flex items-center gap-2 text-sm">
                            <span className={`h-2.5 w-2.5 rounded-sm shrink-0 ${STATE_COLOR[s.key]}`} />
                            <span className="text-slate-300 flex-1">{s.label}</span>
                            <span className="text-slate-300 tabular-nums">{formatDuration(s.ms)}</span>
                            <span className="text-slate-600 tabular-nums w-10 text-right">{Math.round(s.pct)}%</span>
                        </li>
                    ))}
                </ul>

                <div className={`space-y-1.5 self-start ${loading ? "opacity-50" : ""}`}>
                    <MiniStat label="Loads" value={String(loads.count)} />
                    <MiniStat label="Avg load" value={loads.count > 0 ? formatDuration(loads.avgMs) : "—"} />
                    <MiniStat label="Longest load" value={loads.count > 0 ? formatDuration(loads.longestMs) : "—"} />
                </div>
            </div>

            <div className="grid gap-x-8 gap-y-5 md:grid-cols-3">
                {!filtered && (
                    <div className="md:col-span-1">
                        <StackedBar items={envItems} name="Share of game running time by environment" />
                    </div>
                )}
                <div className={filtered ? "md:col-span-3" : "md:col-span-2"}>
                    <StackedBar items={stateItems} name={`Share of play time${selected ? ` on ${selected}` : ""}`} />
                </div>
            </div>
        </div>
    );
}
