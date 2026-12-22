import { useMemo } from "react";
import type { StatsEconomy, StatsSummary } from "../lib/tauri";
import { type WipeFlag, type WipeView, clampingWipe, wipesFor } from "../lib/wipes";
import {
    balanceLine,
    formatCredits,
    formatDistance,
    formatDuration,
    formatHullLost,
    formatSignedCredits,
    formatSpeed,
    formatUtcDateTime,
    hourlyRate,
} from "../lib/statsRange";
import { Bars, Section, TimeDonut, entryBars } from "./StatsParts";

const EMPTY = "Nothing recorded in this range.";

export function KV({ label, value, hint, tone }: { label: string; value: string; hint?: string; tone?: "good" | "bad" }) {
    const color = tone === "good" ? "text-green-400" : tone === "bad" ? "text-red-400" : "text-slate-100";
    return (
        <div className="flex items-baseline justify-between gap-3 text-xs" title={hint}>
            <span className="text-slate-500">{label}</span>
            <span className={`tabular-nums text-right ${color}`}>{value}</span>
        </div>
    );
}

export function Empty({ text = EMPTY }: { text?: string }) {
    return <p className="text-xs text-slate-600">{text}</p>;
}

export const th = "py-1 pr-2 font-normal";

/** Fuel in the game's units; the telemetry doesn't say which. */
const fuel = (n: number) => (n >= 100 ? Math.round(n) : Math.round(n * 10) / 10).toLocaleString("en-US");

/** "Since the wipe on …" when a wipe is leaving older data out of this view. */
export function WipeNote({ summary, backend, flag, view, showBackend = false }: {
    summary: StatsSummary;
    backend: string;
    flag: WipeFlag;
    view: WipeView;
    showBackend?: boolean;
}) {
    const wipe = clampingWipe(summary, wipesFor(summary, backend, flag, view), view);
    if (!wipe) return null;
    return (
        <span className="text-[11px] text-amber-400" title="Turn on “Include pre-wipe data” to see earlier history">
            {showBackend ? `${backend}: s` : "S"}ince the wipe on {formatUtcDateTime(wipe.at_ms)}
        </span>
    );
}

function EconomyBlock({ summary, e, backend, heading, view }: {
    summary: StatsSummary;
    e: StatsEconomy;
    backend: string;
    heading: boolean;
    view: WipeView;
}) {
    const line = useMemo(() => balanceLine(e.series, 600, 120), [e.series]);
    const rate = hourlyRate(e.net, summary.play.in_game_ms);
    const where = (loc: string | null) => (loc ? ` · ${loc}` : "");
    // Wipes inside the plotted span get a marker; older ones are already left out (or shown, when asked for).
    const first = e.series[0]?.at_ms ?? 0;
    const span = (e.series[e.series.length - 1]?.at_ms ?? 0) - first;
    const marks = view.includePreWipe && span > 0
        ? wipesFor(summary, backend, "auec", view).filter((w) => w.at_ms > first && w.at_ms < first + span)
        : [];
    return (
        <div className="space-y-2">
            {(heading || backend) && (
                <div className="flex items-baseline gap-2">
                    <h3 className="text-[11px] uppercase tracking-wider text-slate-600">{backend || "Unknown environment"}</h3>
                    {e.changes > 0 && <span className="text-xs text-slate-100 tabular-nums">{formatSignedCredits(e.net)} net</span>}
                    <WipeNote summary={summary} backend={backend} flag="auec" view={view} />
                </div>
            )}
            {e.changes === 0 || !line ? (
                <Empty text="No balance changes recorded in this range." />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Gained" value={formatSignedCredits(e.gained)} tone="good" />
                        <KV label="Spent" value={formatSignedCredits(-e.spent)} tone="bad" />
                        <KV
                            label="Per hour"
                            value={rate === null ? "—" : formatSignedCredits(rate)}
                            hint="Net change per hour of in-game time"
                        />
                        <KV label="Changes" value={String(e.changes)} />
                        {e.biggest_gain && (
                            <KV
                                label="Biggest gain"
                                value={formatSignedCredits(e.biggest_gain.delta)}
                                hint={`${formatUtcDateTime(e.biggest_gain.at_ms)}${where(e.biggest_gain.location)}`}
                                tone="good"
                            />
                        )}
                        {e.biggest_loss && (
                            <KV
                                label="Biggest loss"
                                value={formatSignedCredits(e.biggest_loss.delta)}
                                hint={`${formatUtcDateTime(e.biggest_loss.at_ms)}${where(e.biggest_loss.location)}`}
                                tone="bad"
                            />
                        )}
                    </div>
                    <div className="md:col-span-2 min-w-0 space-y-1">
                        <svg
                            viewBox="0 0 600 120"
                            preserveAspectRatio="none"
                            role="img"
                            aria-label={`aUEC balance from ${formatCredits(e.start_balance ?? 0)} to ${formatCredits(e.end_balance ?? 0)}`}
                            className="h-28 w-full rounded bg-surface-700/50"
                        >
                            <polyline
                                points={line.points}
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2"
                                vectorEffect="non-scaling-stroke"
                                className="text-gold"
                            />
                            {marks.map((w) => {
                                const x = ((w.at_ms - first) / span) * 600;
                                return (
                                    <line
                                        key={w.id}
                                        x1={x}
                                        x2={x}
                                        y1={0}
                                        y2={120}
                                        stroke="currentColor"
                                        strokeDasharray="4 3"
                                        strokeWidth="1.5"
                                        vectorEffect="non-scaling-stroke"
                                        className="text-amber-400"
                                    >
                                        <title>{`Wipe · ${w.player} · ${formatUtcDateTime(w.at_ms)}`}</title>
                                    </line>
                                );
                            })}
                        </svg>
                        <div className="flex justify-between text-[11px] text-slate-500 tabular-nums">
                            <span>Start {formatCredits(e.start_balance ?? 0)}</span>
                            <span>Low {formatCredits(line.min)} · High {formatCredits(line.max)}</span>
                            <span>End {formatCredits(e.end_balance ?? 0)}</span>
                        </div>
                        {marks.length > 0 && <p className="text-[11px] text-amber-400">Dashed line: wipe</p>}
                    </div>
                </div>
            )}
        </div>
    );
}

/** aUEC per backend: LIVE and PTU are separate accounts, so each gets its own numbers, chart and wipe markers. */
export function EconomySection({ summary, view }: { summary: StatsSummary; view: WipeView }) {
    const backends = summary.economy_backends ?? [];
    const multi = backends.length > 1;
    const single = backends.length === 1 ? backends[0] : null;
    return (
        <Section
            title="aUEC"
            value={single && single.changes > 0 ? `${formatSignedCredits(single.net)} net` : undefined}
            hint="Net flow from balance changes; the breakdown below says what they were"
        >
            {backends.length === 0 ? (
                <Empty text="No balance changes recorded in this range." />
            ) : (
                backends.map((b) => (
                    <EconomyBlock key={b.backend} summary={summary} e={b} backend={b.backend} heading={multi} view={view} />
                ))
            )}
        </Section>
    );
}

export function ShipSection({ summary }: { summary: StatsSummary }) {
    const s = summary.ship;
    const empty = s.distance_m === 0 && s.landed_ms + s.flying_ms === 0 && s.vehicles.length === 0;
    return (
        <Section
            title="Ship use"
            value={s.distance_m > 0 ? `${formatDistance(s.distance_m)} flown` : undefined}
            hint="Speed is assumed to be m/s; quantum travel is left out"
        >
            {empty ? (
                <Empty />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Flying" value={formatDuration(s.flying_ms)} />
                        <KV label="Landed" value={formatDuration(s.landed_ms)} />
                        <KV label="Top speed" value={formatSpeed(s.top_speed)} />
                        {s.avg_speed > 0 && <KV label="Average speed" value={formatSpeed(s.avg_speed)} hint="While moving" />}
                        <KV label="Max G" value={s.max_g.toFixed(1)} />
                        {s.max_altitude > 0 && <KV label="Max altitude" value={formatDistance(s.max_altitude)} />}
                        {s.hydrogen_used > 0 && <KV label="Hydrogen used" value={fuel(s.hydrogen_used)} hint="Game units; refuelling isn't subtracted" />}
                        {s.quantum_fuel_used > 0 && <KV label="Quantum fuel used" value={fuel(s.quantum_fuel_used)} hint="Game units; refuelling isn't subtracted" />}
                    </div>
                    <div className="md:col-span-2 min-w-0">
                        {s.vehicles.length > 0 && (
                            <table className="w-full text-xs">
                                <thead className="text-left text-slate-600">
                                    <tr>
                                        <th className={th}>Vehicle</th>
                                        <th className={th}>Distance</th>
                                        <th className={th}>Top / avg speed</th>
                                        <th className={th}>Max G</th>
                                        <th className={th}>Max alt.</th>
                                        <th className="py-1 font-normal">Fuel (H₂ / QT)</th>
                                    </tr>
                                </thead>
                                <tbody className="text-slate-300">
                                    {s.vehicles.slice(0, 8).map((v) => (
                                        <tr key={v.class} className="border-t border-surface-700">
                                            <td className="py-1 pr-2">{v.label}</td>
                                            <td className="py-1 pr-2 tabular-nums">{formatDistance(v.distance_m)}</td>
                                            <td className="py-1 pr-2 tabular-nums">
                                                {formatSpeed(v.top_speed)}{v.avg_speed > 0 ? ` / ${formatSpeed(v.avg_speed)}` : ""}
                                            </td>
                                            <td className="py-1 pr-2 tabular-nums">{v.max_g.toFixed(1)}</td>
                                            <td className="py-1 pr-2 tabular-nums">{v.max_altitude > 0 ? formatDistance(v.max_altitude) : "—"}</td>
                                            <td className="py-1 tabular-nums">
                                                {v.hydrogen_used > 0 || v.quantum_fuel_used > 0
                                                    ? `${fuel(v.hydrogen_used)} / ${fuel(v.quantum_fuel_used)}`
                                                    : "—"}
                                            </td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        )}
                    </div>
                </div>
            )}
        </Section>
    );
}

export function OnFootSection({ summary }: { summary: StatsSummary }) {
    const f = summary.foot;
    const empty = f.locomotion.length === 0 && f.game_modes.length === 0 && f.menu_ms === 0;
    return (
        <Section
            title="On foot and menus"
            value={f.menu_ms > 0 ? `${formatDuration(f.menu_ms)} in menus` : undefined}
        >
            {empty ? (
                <Empty />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-2">
                    {f.time_split.length > 0 && (
                        <div className="md:col-span-2">
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-2">
                                Time split: walking, EVA and vehicle type
                            </h3>
                            <TimeDonut entries={f.time_split} />
                        </div>
                    )}
                    <div>
                        <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Locomotion</h3>
                        <Bars bars={entryBars(f.locomotion)} />
                    </div>
                    <div>
                        <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Game mode</h3>
                        <Bars bars={entryBars(f.game_modes)} />
                    </div>
                </div>
            )}
        </Section>
    );
}

export function CrimeSection({ summary }: { summary: StatsSummary }) {
    const c = summary.crime;
    return (
        <Section
            title="Crime stat"
            value={c.wanted_ms > 0 ? `${formatDuration(c.wanted_ms)} wanted` : undefined}
        >
            {c.levels.length === 0 ? (
                <Empty text="No crime stat recorded in this range." />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Peak level" value={String(c.peak)} />
                        <KV label="Time wanted" value={formatDuration(c.wanted_ms)} />
                    </div>
                    <div className="md:col-span-2">
                        <Bars bars={entryBars(c.levels)} />
                    </div>
                </div>
            )}
        </Section>
    );
}

export function TravelSection({ summary }: { summary: StatsSummary }) {
    const t = summary.travel;
    return (
        <Section
            title="Quantum jumps"
            value={t.jumps > 0 ? `${t.jumps} ${t.jumps === 1 ? "jump" : "jumps"}` : undefined}
        >
            {t.jumps === 0 ? (
                <Empty />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Total distance" value={formatDistance(t.total_m)} />
                        <KV label="Average travel" value={t.avg_ms > 0 ? formatDuration(t.avg_ms) : "—"} />
                        <KV
                            label="Average jump"
                            value={formatDistance(t.total_m / t.jumps)}
                        />
                    </div>
                    <div className="md:col-span-2 min-w-0">
                        <table className="w-full text-xs">
                            <thead className="text-left text-slate-600">
                                <tr>
                                    <th className={th}>Destination</th>
                                    <th className={th}>Jumps</th>
                                    <th className="py-1 font-normal">Distance</th>
                                </tr>
                            </thead>
                            <tbody className="text-slate-300">
                                {t.destinations.slice(0, 8).map((d) => (
                                    <tr key={d.name} className="border-t border-surface-700">
                                        <td className="py-1 pr-2">{d.name}</td>
                                        <td className="py-1 pr-2 tabular-nums">{d.jumps}</td>
                                        <td className="py-1 tabular-nums">{formatDistance(d.distance_m)}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </div>
            )}
        </Section>
    );
}

export function CombatSection({ summary }: { summary: StatsSummary }) {
    const c = summary.combat;
    const empty = c.hull_lost_permille === 0 && c.shield_collapses === 0 && c.decoys_used === 0 && c.noise_used === 0;
    return (
        <Section
            title="Combat"
            hint="Derived from shield and hull levels; the game reports no kills or shots"
        >
            {empty ? (
                <Empty text="No damage, shield collapses or countermeasures recorded in this range." />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <div className="space-y-1.5">
                        <KV label="Shield collapses" value={String(c.shield_collapses)} hint="Shields reaching 0 in SCM mode" />
                        <KV label="Hull lost" value={formatHullLost(c.hull_lost_permille)} hint="Percent of one full hull, summed" />
                        <KV label="Decoys used" value={String(c.decoys_used)} />
                        <KV label="Noise used" value={String(c.noise_used)} />
                    </div>
                    <div className="md:col-span-2 min-w-0">
                        {c.vehicles.length > 0 && (
                            <table className="w-full text-xs">
                                <thead className="text-left text-slate-600">
                                    <tr>
                                        <th className={th}>Vehicle</th>
                                        <th className={th}>Hull lost</th>
                                        <th className="py-1 font-normal">Shield collapses</th>
                                    </tr>
                                </thead>
                                <tbody className="text-slate-300">
                                    {c.vehicles.slice(0, 8).map((v) => (
                                        <tr key={v.class} className="border-t border-surface-700">
                                            <td className="py-1 pr-2">{v.label}</td>
                                            <td className="py-1 pr-2 tabular-nums">{formatHullLost(v.hull_lost_permille)}</td>
                                            <td className="py-1 tabular-nums">{v.shield_collapses}</td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        )}
                    </div>
                </div>
            )}
        </Section>
    );
}

const dash = (v: number | null, digits = 0, unit = "") => (v === null ? "—" : `${v.toFixed(digits)}${unit}`);

export function NetworkSection({ summary }: { summary: StatsSummary }) {
    return (
        <Section title="Server performance" hint="Per shard">
            {summary.network.length === 0 ? (
                <Empty />
            ) : (
                <table className="w-full text-xs">
                    <thead className="text-left text-slate-600">
                        <tr>
                            <th className={th}>Shard ID</th>
                            <th className={th}>Shard</th>
                            <th className={th}>Server FPS (low)</th>
                            <th className={th}>Ping avg / max</th>
                            <th className={th}>Loss avg / max</th>
                            <th className="py-1 font-normal">Hitches</th>
                        </tr>
                    </thead>
                    <tbody className="text-slate-300">
                        {summary.network.map((n) => (
                            <tr key={n.id} className="border-t border-surface-700">
                                <td className="py-1 pr-2 font-mono">{n.id}</td>
                                <td className="py-1 pr-2">{n.name !== n.id ? n.name : "—"}</td>
                                <td className="py-1 pr-2 tabular-nums">{dash(n.fps_avg)} ({dash(n.fps_min)})</td>
                                <td className="py-1 pr-2 tabular-nums">{dash(n.ping_avg, 0, " ms")} / {n.ping_max.toFixed(0)} ms</td>
                                <td className="py-1 pr-2 tabular-nums">{n.loss_avg.toFixed(1)}% / {n.loss_max.toFixed(1)}%</td>
                                <td className="py-1 tabular-nums">{n.hitches}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            )}
        </Section>
    );
}
