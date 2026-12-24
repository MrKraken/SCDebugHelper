import { useState } from "react";
import { api, type StatsClientBuild, type StatsContract, type StatsContractGiver, type StatsSummary, type StatsTrack } from "../lib/tauri";
import { formatDuration, formatSignedCredits, formatDateTime } from "../lib/statsRange";
import { Empty, KV } from "./StatsExtras";
import { Bars, Section, entryBars } from "./StatsParts";
import { LocalTable, PagedTable, selectClass, usePersisted } from "./StatsTable";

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
    failed: "Failed",
    expired: "Expired",
    abandoned: "Abandoned",
    withdrawn: "Withdrawn",
    lost: "Lost",
    dropped: "Dropped / untracked",
};

const CAUSE_LABEL: Record<string, string> = {
    logout: "Logged out",
    shard_change: "Changed shard",
    not_carried_over: "Not restored on rejoin",
    no_rejoin: "Not back in 15 min",
    kicked_inactive: "AFK Kick",
};

const CAUSE_HINT: Record<string, string> = {
    logout: "Logging out ends every open mission; the game writes nothing to Game.log for it",
    shard_change: "Rejoined on a different shard, and the game did not bring the mission back",
    not_carried_over: "Rejoined in time, but the game did not bring the mission back",
    no_rejoin: "The game keeps open missions for 15 minutes after a crash or disconnect; you were not back in time",
    kicked_inactive: "The server removed you for inactivity, which abandons open missions",
};

const TRACK_LINK_LABEL: Record<string, string> = {
    ambiguous: "Several missions fit",
    none: "No mission in Game.log",
    legacy: "Recorded before missions",
};

function outcomeTone(outcome: string | null): string {
    if (outcome === "completed") return "text-green-400";
    if (outcome === "failed" || outcome === "expired" || outcome === "lost" || outcome === "abandoned") return "text-red-400";
    return "";
}

/** The outcome, with what explains it (the cause, or until when an open mission can still be recovered) underneath. */
function OutcomeCell({ c }: { c: StatsContract }) {
    const note = (text: string) => <span className="block text-[11px] text-slate-500">{text}</span>;
    if (!c.outcome) {
        return (
            <span title={c.at_risk_until_ms != null ? "You left the game. The mission is lost unless you are back in time and the game brings it back" : undefined}>
                Open
                {c.at_risk_until_ms != null && <span className="block text-[11px] text-amber-400">At risk until {formatDateTime(c.at_risk_until_ms)}</span>}
            </span>
        );
    }
    const cause = c.cause ? CAUSE_LABEL[c.cause] ?? c.cause : null;
    const inferred = c.source === "inferred";
    const title = [
        c.ended_ms != null ? `Ended ${formatDateTime(c.ended_ms)}` : null,
        c.cause ? CAUSE_HINT[c.cause] : null,
        inferred ? "Worked out from when you left the game; Game.log has no result line for it" : null,
        c.source === "telemetry" ? "From contract tracking, before missions were read from Game.log" : null,
    ]
        .filter(Boolean)
        .join(". ");
    return (
        <span className={outcomeTone(c.outcome)} title={title || undefined}>
            {OUTCOME_LABEL[c.outcome] ?? c.outcome}
            {(cause || inferred) && note([cause, inferred ? "inferred" : null].filter(Boolean).join(" · "))}
        </span>
    );
}

function trackedCell(c: StatsContract) {
    if (c.tracked_ms == null) {
        return c.tracked_merged ? <span className="text-slate-600" title="Only tracked in an older recording that merged several missions">?</span> : <span className="text-slate-600">—</span>;
    }
    return (
        <span title={c.tracked_merged ? "Leaves out tracking from an older recording that merged several missions" : undefined}>
            {formatDuration(c.tracked_ms)}
            {c.tracked_merged && "*"}
        </span>
    );
}

export function ContractsSection({ summary }: { summary: StatsSummary }) {
    const { contract_stats: s, contract_givers: givers } = summary;
    const total = s.completed + s.expired + s.dropped + s.abandoned + s.failed + s.withdrawn + s.lost + s.open;
    const [giver, setGiver] = useState<string | null>(null);
    const selected = giver !== null && givers.some((g) => g.giver_name === giver) ? giver : null;
    const toggle = (name: string) => setGiver(selected === name ? null : name);
    const tone = (n: number, color: string) => (n > 0 ? color : "");
    const lostHint =
        s.lost_causes.length > 0
            ? s.lost_causes.map((c) => `${c.count} ${CAUSE_LABEL[c.key] ?? (c.key || "unknown")}`).join(", ")
            : "The game drops open missions when you log out, change shard, or are not back within 15 minutes of a crash";
    return (
        <Section
            title="Contracts"
            hint="Every mission accepted, from Game.log. Lost means the game dropped it when you left; giver, progress and tracked time come from contract tracking when the mission was tracked"
        >
            {total === 0 ? (
                <p className="text-xs text-slate-600">No missions in this range. They are read from Game.log while the game runs and recording is on.</p>
            ) : (
                <>
                    <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
                        <div className="space-y-1.5">
                            <KV label="Completed" value={String(s.completed)} tone={s.completed > 0 ? "good" : undefined} />
                            <KV label="Failed" value={String(s.failed)} tone={s.failed > 0 ? "bad" : undefined} />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Lost" value={String(s.lost)} tone={s.lost > 0 ? "bad" : undefined} hint={lostHint} />
                            <KV label="Expired" value={String(s.expired)} tone={s.expired > 0 ? "bad" : undefined} hint="The contract's own time ran out" />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Abandoned" value={String(s.abandoned)} />
                            <KV label="Withdrawn" value={String(s.withdrawn)} hint="The giver withdrew the contract" />
                        </div>
                        <div className="space-y-1.5">
                            <KV label="Open" value={String(s.open)} hint="No result yet" />
                            <KV label="Avg time to complete" value={s.completed > 0 ? formatDuration(s.completed_avg_ms) : "—"} hint="From acceptance to completion" />
                        </div>
                    </div>
                    {s.dropped > 0 && (
                        <p className="text-xs text-slate-500">{s.dropped} tracked contracts were dropped without a known result (recorded before missions were read from Game.log).</p>
                    )}
                    <p className="text-xs text-slate-500">Contract tracking: {formatDuration(s.tracked_ms)} in this range.</p>
                    <LocalTable<StatsContractGiver>
                        id="contract-givers"
                        title="By mission giver"
                        items={givers}
                        rowKey={(g) => g.giver_name}
                        onRowClick={(g) => toggle(g.giver_name)}
                        rowTitle={(g) => (selected === g.giver_name ? "Show every giver" : "Show only this giver's missions")}
                        rowClass={(g) => (selected === g.giver_name ? "!bg-surface-600/50" : "")}
                        columns={[
                            { header: "Giver", cell: (g) => g.giver_name || <span className="text-slate-500" title="Givers are only known for missions the telemetry tracked">Not tracked</span> },
                            { header: "Missions", cell: (g) => g.total, className: "tabular-nums" },
                            { header: "Completed", cell: (g) => <span className={tone(g.completed, "text-green-400")}>{g.completed}</span>, className: "tabular-nums" },
                            { header: "Failed", cell: (g) => <span className={tone(g.failed, "text-red-400")}>{g.failed}</span>, className: "tabular-nums" },
                            { header: "Lost", cell: (g) => <span className={tone(g.lost, "text-red-400")}>{g.lost}</span>, className: "tabular-nums" },
                            { header: "Expired", cell: (g) => <span className={tone(g.expired, "text-red-400")}>{g.expired}</span>, className: "tabular-nums" },
                            { header: "Abandoned", cell: (g) => g.abandoned, className: "tabular-nums" },
                            { header: "Withdrawn", cell: (g) => g.withdrawn, className: "tabular-nums" },
                            { header: "Open", cell: (g) => g.open, className: "tabular-nums" },
                            { header: "Avg to complete", cell: (g) => (g.completed > 0 ? formatDuration(g.completed_avg_ms) : "—"), className: "tabular-nums" },
                            {
                                header: "Payout",
                                cell: (g) => (g.payout != null ? formatSignedCredits(g.payout) : <span className="text-slate-600">—</span>),
                                className: "tabular-nums text-green-400",
                            },
                        ]}
                    />
                    {selected !== null && (
                        <p className="text-xs text-slate-500">
                            Only missions from {selected || "givers that were not tracked"}.{" "}
                            <button type="button" className="text-sky-400 hover:underline" onClick={() => setGiver(null)}>
                                Show all
                            </button>
                        </p>
                    )}
                    <PagedTable<StatsContract>
                        id="contracts"
                        load={(q, limit) => api.getStatsTable<StatsContract>(q, { table: "contracts", giver: selected }, limit)}
                        deps={[selected]}
                        rowKey={(c, i) => c.mission_id ?? `${c.title}-${c.accepted_ms}-${i}`}
                        columns={[
                            { header: "Title", cell: (c) => <span title={c.mission_id ?? undefined}>{c.title || "—"}</span>, className: "min-w-[16rem]" },
                            {
                                header: "Giver",
                                cell: (c) =>
                                    c.giver_name ? (
                                        <button
                                            type="button"
                                            className="text-left hover:text-sky-400"
                                            title="Show only this giver's missions"
                                            onClick={() => toggle(c.giver_name ?? "")}
                                        >
                                            {c.giver_name}
                                        </button>
                                    ) : (
                                        <span className="text-slate-600">—</span>
                                    ),
                            },
                            { header: "Outcome", cell: (c) => <OutcomeCell c={c} />, className: "whitespace-nowrap" },
                            { header: "Objectives", cell: (c) => (c.objectives_total ? `${c.objectives_completed ?? 0} / ${c.objectives_total}` : "—"), className: "tabular-nums whitespace-nowrap" },
                            {
                                header: "Payout",
                                cell: (c) => (c.payout != null ? formatSignedCredits(c.payout) : <span className="text-slate-600">—</span>),
                                className: "tabular-nums text-green-400",
                            },
                            { header: "Tracked for", cell: trackedCell, className: "tabular-nums whitespace-nowrap" },
                            { header: "Accepted", cell: (c) => formatDateTime(c.accepted_ms), className: "whitespace-nowrap" },
                        ]}
                    />
                </>
            )}
            {s.unmatched_tracks > 0 && (
                <details className="space-y-2">
                    <summary className="cursor-pointer text-xs text-slate-500 hover:text-slate-300">
                        {s.unmatched_tracks} tracked contracts not matched to a mission
                    </summary>
                    <p className="text-xs text-slate-600">
                        Contract tracking that could not be tied to exactly one Game.log mission. Two missions with the same title at the same time are left
                        unmatched rather than guessed.
                    </p>
                    <PagedTable<StatsTrack>
                        id="unmatched-tracks"
                        load={(q, limit) => api.getStatsTable<StatsTrack>(q, { table: "unmatched_tracks" }, limit)}
                        rowKey={(t, i) => `${t.contract_id}-${t.start_ms}-${i}`}
                        columns={[
                            { header: "Title", cell: (t) => <span title={t.contract_id}>{t.title || "—"}</span>, className: "min-w-[16rem]" },
                            { header: "Giver", cell: (t) => t.giver_name || "—" },
                            {
                                header: "Why",
                                cell: (t) =>
                                    t.legacy === "merged" ? (
                                        <span title="An older recording merged every sighting of this contract id, across sessions">Merged by an older recording</span>
                                    ) : (
                                        TRACK_LINK_LABEL[t.link ?? ""] ?? "Not checked yet"
                                    ),
                            },
                            { header: "Objectives", cell: (t) => (t.objectives_total ? `${t.objectives_completed ?? 0} / ${t.objectives_total}` : "—"), className: "tabular-nums whitespace-nowrap" },
                            {
                                header: "Tracked for",
                                cell: (t) => (t.legacy === "merged" ? <span className="text-slate-600">?</span> : formatDuration(t.end_ms - t.start_ms)),
                                className: "tabular-nums whitespace-nowrap",
                            },
                            { header: "Started", cell: (t) => formatDateTime(t.start_ms), className: "whitespace-nowrap" },
                        ]}
                    />
                </details>
            )}
        </Section>
    );
}

const ms = (v: number) => `${v.toFixed(1)} ms`;
const buildLabel = (b: StatsClientBuild) =>
    [b.channel, b.branch, b.p4_change ? `CL ${b.p4_change}` : null].filter(Boolean).join(" · ") || "Unknown build";

/** Each must be the start of a recorded band (`FPS_BANDS` in sc-stats). */
const FPS_THRESHOLDS = [30, 60, 120] as const;
type FpsThreshold = (typeof FPS_THRESHOLDS)[number];
const isFpsThreshold = (v: unknown): v is FpsThreshold => FPS_THRESHOLDS.includes(v as FpsThreshold);

/** In-game time on one side of a frame rate, as a share of the time measured. */
function fpsTime(b: StatsClientBuild, inRange: (fromFps: number) => boolean) {
    const total = b.fps_bands.reduce((sum, f) => sum + f.ms, 0);
    if (total === 0) return "—";
    const spent = b.fps_bands.reduce((sum, f) => (inRange(f.from_fps) ? sum + f.ms : sum), 0);
    return `${((spent / total) * 100).toFixed(1)}% (${formatDuration(spent)})`;
}

export function ClientSection({ summary }: { summary: StatsSummary }) {
    const [threshold, setThreshold] = usePersisted<FpsThreshold>("client-builds:fps", 60, isFpsThreshold);
    return (
        <Section title="Game client performance" hint="Per build and channel; compare builds to spot regressions">
            {summary.client.length === 0 ? (
                <Empty />
            ) : (
                <div className="space-y-2">
                    <label
                        className="flex items-center gap-1.5 text-xs text-slate-500"
                        title="In-game time only, from periodic readings, so very short hitches can be missed. Builds last played before this was recorded show a dash."
                    >
                        Time below / above
                        <select value={threshold} onChange={(e) => setThreshold(Number(e.target.value) as FpsThreshold)} className={selectClass}>
                            {FPS_THRESHOLDS.map((n) => <option key={n} value={n}>{n} FPS</option>)}
                        </select>
                    </label>
                    <LocalTable<StatsClientBuild>
                        id="client-builds"
                        items={summary.client}
                        rowKey={(b) => `${b.channel}-${b.branch}-${b.p4_change}`}
                        columns={[
                            { header: "Build", cell: buildLabel },
                            { header: "FPS avg (low)", cell: (b) => `${b.fps_avg.toFixed(0)} (${b.fps_min === null ? "—" : b.fps_min.toFixed(0)})`, className: "tabular-nums" },
                            { header: `Below ${threshold} FPS`, cell: (b) => fpsTime(b, (from) => from < threshold), className: "tabular-nums whitespace-nowrap" },
                            { header: `${threshold} FPS and up`, cell: (b) => fpsTime(b, (from) => from >= threshold), className: "tabular-nums whitespace-nowrap" },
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
                </div>
            )}
        </Section>
    );
}
