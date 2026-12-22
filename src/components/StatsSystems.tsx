import { useState } from "react";
import { api, type StatsClientBuild, type StatsContract, type StatsContractGiver, type StatsSummary } from "../lib/tauri";
import { formatDuration, formatSignedCredits, formatUtcDateTime } from "../lib/statsRange";
import { Empty, KV } from "./StatsExtras";
import { Bars, Section, entryBars } from "./StatsParts";
import { LocalTable, PagedTable } from "./StatsTable";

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
    const { contract_stats: s, contract_givers: givers } = summary;
    const total = s.completed + s.expired + s.dropped + s.abandoned + s.failed + s.open;
    const [giver, setGiver] = useState<string | null>(null);
    const selected = giver !== null && givers.some((g) => g.giver_name === giver) ? giver : null;
    const toggle = (name: string) => setGiver(selected === name ? null : name);
    const tone = (n: number, color: string) => (n > 0 ? color : "");
    return (
        <Section
            title="Contracts"
            hint="Completed, abandoned and failed are confirmed by Game.log when it was read; otherwise completed means every objective was done when tracking ended"
        >
            {total === 0 ? (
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
                    <LocalTable<StatsContractGiver>
                        id="contract-givers"
                        title="By mission giver"
                        items={givers}
                        rowKey={(g) => g.giver_name}
                        onRowClick={(g) => toggle(g.giver_name)}
                        rowTitle={(g) => (selected === g.giver_name ? "Show every giver" : "Show only this giver's contracts")}
                        rowClass={(g) => (selected === g.giver_name ? "!bg-surface-600/50" : "")}
                        columns={[
                            { header: "Giver", cell: (g) => g.giver_name || "—" },
                            { header: "Contracts", cell: (g) => g.total, className: "tabular-nums" },
                            { header: "Completed", cell: (g) => <span className={tone(g.completed, "text-green-400")}>{g.completed}</span>, className: "tabular-nums" },
                            { header: "Expired", cell: (g) => <span className={tone(g.expired, "text-red-400")}>{g.expired}</span>, className: "tabular-nums" },
                            { header: "Failed", cell: (g) => <span className={tone(g.failed, "text-red-400")}>{g.failed}</span>, className: "tabular-nums" },
                            { header: "Abandoned", cell: (g) => g.abandoned, className: "tabular-nums" },
                            { header: "Dropped", cell: (g) => g.dropped, className: "tabular-nums" },
                            { header: "Open", cell: (g) => g.open, className: "tabular-nums" },
                            { header: "Avg to finish", cell: (g) => (g.completed > 0 ? formatDuration(g.completed_avg_ms) : "—"), className: "tabular-nums" },
                            {
                                header: "Payout",
                                cell: (g) => (g.payout != null ? formatSignedCredits(g.payout) : <span className="text-slate-600">—</span>),
                                className: "tabular-nums text-green-400",
                            },
                        ]}
                    />
                    {selected !== null && (
                        <p className="text-xs text-slate-500">
                            Only contracts from {selected || "an unnamed giver"}.{" "}
                            <button type="button" className="text-sky-400 hover:underline" onClick={() => setGiver(null)}>
                                Show all
                            </button>
                        </p>
                    )}
                    <PagedTable<StatsContract>
                        id="contracts"
                        load={(q, limit) => api.getStatsTable<StatsContract>(q, { table: "contracts", giver: selected }, limit)}
                        deps={[selected]}
                        rowKey={(c) => `${c.contract_id}-${c.player ?? ""}-${c.first_seen_ms}`}
                        columns={[
                            { header: "Title", cell: (c) => <span title={c.contract_id}>{c.title || "—"}</span> },
                            {
                                header: "Giver",
                                cell: (c) => (
                                    <button
                                        type="button"
                                        className="text-left hover:text-sky-400"
                                        title="Show only this giver's contracts"
                                        onClick={() => toggle(c.giver_name)}
                                    >
                                        {c.giver_name || "—"}
                                    </button>
                                ),
                            },
                            {
                                header: "Outcome",
                                cell: (c) => (
                                    <span className={c.outcome === "completed" ? "text-green-400" : c.outcome === "expired" || c.outcome === "failed" ? "text-red-400" : ""}>
                                        {outcomeLabel(c)}
                                    </span>
                                ),
                                className: "whitespace-nowrap",
                            },
                            { header: "Objectives", cell: (c) => (c.objectives_total ? `${c.objectives_completed ?? 0} / ${c.objectives_total}` : "—"), className: "tabular-nums whitespace-nowrap" },
                            {
                                header: "Payout",
                                cell: (c) => (c.payout != null ? formatSignedCredits(c.payout) : <span className="text-slate-600">—</span>),
                                className: "tabular-nums text-green-400",
                            },
                            { header: "Tracked for", cell: (c) => formatDuration(c.last_seen_ms - c.first_seen_ms), className: "tabular-nums whitespace-nowrap" },
                            { header: "First tracked", cell: (c) => formatUtcDateTime(c.first_seen_ms), className: "whitespace-nowrap" },
                        ]}
                    />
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
                <LocalTable<StatsClientBuild>
                    id="client-builds"
                    items={summary.client}
                    rowKey={(b) => `${b.channel}-${b.branch}-${b.p4_change}`}
                    columns={[
                        { header: "Build", cell: buildLabel },
                        { header: "FPS avg (low)", cell: (b) => `${b.fps_avg.toFixed(0)} (${b.fps_min === null ? "—" : b.fps_min.toFixed(0)})`, className: "tabular-nums" },
                        { header: "Frame avg / worst", cell: (b) => `${ms(b.frame_ms_avg)} / ${ms(b.frame_ms_max)}`, className: "tabular-nums" },
                        {
                            header: "Main / render / GPU",
                            cell: (b) => `${b.main_ms_avg.toFixed(1)} / ${b.render_ms_avg.toFixed(1)} / ${b.gpu_ms_avg.toFixed(1)} ms`,
                            className: "tabular-nums",
                        },
                        {
                            header: "VRAM peak",
                            cell: (b) => `${b.vram_max_mb.toFixed(0)}${b.vram_budget_mb > 0 ? ` / ${b.vram_budget_mb.toFixed(0)}` : ""} MB`,
                            className: "tabular-nums",
                        },
                    ]}
                />
            )}
        </Section>
    );
}
