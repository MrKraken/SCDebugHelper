import { useState } from "react";
import type { StatsClientBuild, StatsContract, StatsSummary } from "../lib/tauri";
import { formatDuration, formatSignedCredits, formatUtcDateTime } from "../lib/statsRange";
import { Empty, KV, th } from "./StatsExtras";
import { Bars, Section, entryBars } from "./StatsParts";

const CONDITION_LABELS: Record<string, string> = {
    hungry: "Hungry",
    thirsty: "Thirsty",
    intoxicated: "Intoxicated",
    low_oxygen: "Low oxygen",
    no_atmosphere: "No breathable atmosphere",
};

export function SurvivalSection({ summary }: { summary: StatsSummary }) {
    const s = summary.survival;
    const empty = s.conditions.length === 0 && s.max_heart_rate === 0;
    const conditions = s.conditions.map((c) => ({ ...c, label: CONDITION_LABELS[c.key] ?? c.label }));
    return (
        <Section
            title="Survival"
            hint="Hunger, thirst and oxygen count as a condition below 25% of the gauge"
        >
            {empty ? (
                <Empty />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Peak heart rate" value={s.max_heart_rate > 0 ? `${Math.round(s.max_heart_rate)} bpm` : "—"} />
                        <KV label="Average heart rate" value={s.avg_heart_rate > 0 ? `${Math.round(s.avg_heart_rate)} bpm` : "—"} />
                    </div>
                    <div className="md:col-span-2 min-w-0">
                        <Bars bars={entryBars(conditions)} empty="No survival conditions recorded." />
                    </div>
                </div>
            )}
        </Section>
    );
}

export function SystemsSection({ summary }: { summary: StatsSummary }) {
    const s = summary.systems;
    const empty =
        s.weapons_powered_ms + s.shields_powered_ms + s.boost_ms + s.gimbals_locked_ms + s.staggered_fire_ms === 0 &&
        s.presets.length === 0 &&
        s.ifcs.length === 0 &&
        s.power_offs + s.shield_offs + s.weapon_offs === 0;
    return (
        <Section title="Weapons and ship systems" hint="Weapons and shields are unpowered in NAV, so switch-offs only count in SCM">
            {empty ? (
                <Empty />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Weapons powered" value={formatDuration(s.weapons_powered_ms)} />
                        <KV label="Shields powered" value={formatDuration(s.shields_powered_ms)} />
                        <KV label="Boosting" value={formatDuration(s.boost_ms)} />
                        <KV label="Gimbals locked" value={formatDuration(s.gimbals_locked_ms)} />
                        <KV label="Staggered fire" value={formatDuration(s.staggered_fire_ms)} />
                        <KV label="Power switched off" value={String(s.power_offs)} hint="Powerplants turned off while seated" />
                        <KV label="Shields switched off" value={String(s.shield_offs)} />
                        <KV label="Weapons switched off" value={String(s.weapon_offs)} />
                    </div>
                    <div className="min-w-0">
                        <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Weapon preset</h3>
                        <Bars bars={entryBars(s.presets)} empty="No weapon preset recorded." />
                    </div>
                    <div className="min-w-0">
                        <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Flight settings on</h3>
                        <Bars bars={entryBars(s.ifcs)} empty="No flight settings recorded." />
                    </div>
                </div>
            )}
        </Section>
    );
}

const OUTCOME_LABEL: Record<string, string> = {
    completed: "Completed",
    expired: "Expired",
    dropped: "Dropped / untracked",
    abandoned: "Abandoned",
    failed: "Failed",
};

function outcomeLabel(c: StatsContract): string {
    return c.outcome ? OUTCOME_LABEL[c.outcome] : "Open";
}

export function ContractsSection({ summary }: { summary: StatsSummary }) {
    const { contracts, contract_stats: s, contract_givers: givers } = summary;
    const [giver, setGiver] = useState<string | null>(null);
    const selected = giver !== null && givers.some((g) => g.giver_name === giver) ? giver : null;
    const shown = selected === null ? contracts : contracts.filter((c) => c.giver_name === selected);
    const toggle = (name: string) => setGiver(selected === name ? null : name);
    return (
        <Section
            title="Contracts"
            hint="Completed, abandoned and failed are confirmed by Game.log when it was read; otherwise completed means every objective was done when tracking ended"
        >
            {contracts.length === 0 ? (
                <p className="text-xs text-slate-600">No contracts were tracked in this range.</p>
            ) : (
                <>
                    <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
                        <div className="space-y-1.5">
                            <KV label="Completed" value={String(s.completed)} tone={s.completed > 0 ? "good" : undefined} />
                            <KV label="Expired" value={String(s.expired)} tone={s.expired > 0 ? "bad" : undefined} />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Abandoned" value={String(s.abandoned)} hint="Game.log said the mission was abandoned" />
                            <KV label="Failed" value={String(s.failed)} tone={s.failed > 0 ? "bad" : undefined} />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Dropped" value={String(s.dropped)} hint="Untracked or another contract was tracked, and Game.log has no result for it" />
                            <KV label="Open" value={String(s.open)} hint="Still tracked, or the recording ended first" />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Avg time to finish" value={s.completed > 0 ? formatDuration(s.completed_avg_ms) : "—"} hint="Tracked time of completed contracts" />
                            <KV label="Total tracked" value={formatDuration(s.tracked_ms)} />
                        </div>
                    </div>
                    {givers.length > 0 && (
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">By mission giver</h3>
                            <table className="w-full text-xs">
                                <thead className="text-left text-slate-600">
                                    <tr>
                                        <th className={th}>Giver</th>
                                        <th className={th}>Contracts</th>
                                        <th className={th}>Completed</th>
                                        <th className={th}>Expired</th>
                                        <th className={th}>Failed</th>
                                        <th className={th}>Abandoned</th>
                                        <th className={th}>Dropped</th>
                                        <th className={th}>Open</th>
                                        <th className={th}>Avg to finish</th>
                                        <th className="py-1 font-normal">Payout</th>
                                    </tr>
                                </thead>
                                <tbody className="text-slate-300">
                                    {givers.map((g) => (
                                        <tr
                                            key={g.giver_name}
                                            onClick={() => toggle(g.giver_name)}
                                            title={selected === g.giver_name ? "Show every giver" : "Show only this giver's contracts"}
                                            className={`border-t border-surface-700 cursor-pointer hover:bg-surface-800 ${selected === g.giver_name ? "bg-surface-800" : ""}`}
                                        >
                                            <td className="py-1 pr-2">{g.giver_name || "—"}</td>
                                            <td className="py-1 pr-2 tabular-nums">{g.total}</td>
                                            <td className={`py-1 pr-2 tabular-nums ${g.completed > 0 ? "text-green-400" : ""}`}>{g.completed}</td>
                                            <td className={`py-1 pr-2 tabular-nums ${g.expired > 0 ? "text-red-400" : ""}`}>{g.expired}</td>
                                            <td className={`py-1 pr-2 tabular-nums ${g.failed > 0 ? "text-red-400" : ""}`}>{g.failed}</td>
                                            <td className="py-1 pr-2 tabular-nums">{g.abandoned}</td>
                                            <td className="py-1 pr-2 tabular-nums">{g.dropped}</td>
                                            <td className="py-1 pr-2 tabular-nums">{g.open}</td>
                                            <td className="py-1 pr-2 tabular-nums">{g.completed > 0 ? formatDuration(g.completed_avg_ms) : "—"}</td>
                                            <td className="py-1 tabular-nums text-green-400">
                                                {g.payout != null ? formatSignedCredits(g.payout) : <span className="text-slate-600">—</span>}
                                            </td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    )}
                    {selected !== null && (
                        <p className="text-xs text-slate-500">
                            Showing {shown.length} contract{shown.length === 1 ? "" : "s"} from {selected || "an unnamed giver"}.{" "}
                            <button type="button" className="text-sky-400 hover:underline" onClick={() => setGiver(null)}>
                                Show all
                            </button>
                        </p>
                    )}
                    <table className="w-full text-xs">
                        <thead className="text-left text-slate-600">
                            <tr>
                                <th className={th}>Title</th>
                                <th className={th}>Giver</th>
                                <th className={th}>Outcome</th>
                                <th className={th}>Objectives</th>
                                <th className={th}>Payout</th>
                                <th className={th}>Tracked for</th>
                                <th className="py-1 font-normal">First tracked</th>
                            </tr>
                        </thead>
                        <tbody className="text-slate-300">
                            {shown.map((c) => (
                                <tr key={`${c.contract_id}-${c.player ?? ""}`} className="border-t border-surface-700">
                                    <td className="py-1 pr-2" title={c.contract_id}>{c.title || "—"}</td>
                                    <td className="py-1 pr-2">
                                        <button
                                            type="button"
                                            className="text-left hover:text-sky-400"
                                            title="Show only this giver's contracts"
                                            onClick={() => toggle(c.giver_name)}
                                        >
                                            {c.giver_name || "—"}
                                        </button>
                                    </td>
                                    <td
                                        className={`py-1 pr-2 whitespace-nowrap ${c.outcome === "completed" ? "text-green-400" : c.outcome === "expired" || c.outcome === "failed" ? "text-red-400" : ""}`}
                                    >
                                        {outcomeLabel(c)}
                                    </td>
                                    <td className="py-1 pr-2 tabular-nums">
                                        {c.objectives_total ? `${c.objectives_completed ?? 0} / ${c.objectives_total}` : "—"}
                                    </td>
                                    <td className="py-1 pr-2 tabular-nums text-green-400">
                                        {c.payout != null ? formatSignedCredits(c.payout) : <span className="text-slate-600">—</span>}
                                    </td>
                                    <td className="py-1 pr-2 tabular-nums">{formatDuration(c.last_seen_ms - c.first_seen_ms)}</td>
                                    <td className="py-1 whitespace-nowrap">{formatUtcDateTime(c.first_seen_ms)}</td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </>
            )}
        </Section>
    );
}

const ms = (v: number) => `${v.toFixed(1)} ms`;
const buildLabel = (b: StatsClientBuild) =>
    [b.channel, b.branch, b.p4_change ? `CL ${b.p4_change}` : null].filter(Boolean).join(" · ") || "Unknown build";

export function ClientSection({ summary }: { summary: StatsSummary }) {
    return (
        <Section title="Game client performance" hint="Per build and channel; compare builds to spot regressions">
            {summary.client.length === 0 ? (
                <Empty />
            ) : (
                <table className="w-full text-xs">
                    <thead className="text-left text-slate-600">
                        <tr>
                            <th className={th}>Build</th>
                            <th className={th}>FPS avg (low)</th>
                            <th className={th}>Frame avg / worst</th>
                            <th className={th}>Main / render / GPU</th>
                            <th className="py-1 font-normal">VRAM peak</th>
                        </tr>
                    </thead>
                    <tbody className="text-slate-300">
                        {summary.client.map((b) => (
                            <tr key={`${b.channel}-${b.branch}-${b.p4_change}`} className="border-t border-surface-700">
                                <td className="py-1 pr-2">{buildLabel(b)}</td>
                                <td className="py-1 pr-2 tabular-nums">
                                    {b.fps_avg.toFixed(0)} ({b.fps_min === null ? "—" : b.fps_min.toFixed(0)})
                                </td>
                                <td className="py-1 pr-2 tabular-nums">{ms(b.frame_ms_avg)} / {ms(b.frame_ms_max)}</td>
                                <td className="py-1 pr-2 tabular-nums">
                                    {b.main_ms_avg.toFixed(1)} / {b.render_ms_avg.toFixed(1)} / {b.gpu_ms_avg.toFixed(1)} ms
                                </td>
                                <td className="py-1 tabular-nums">
                                    {b.vram_max_mb.toFixed(0)}
                                    {b.vram_budget_mb > 0 ? ` / ${b.vram_budget_mb.toFixed(0)}` : ""} MB
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            )}
        </Section>
    );
}
