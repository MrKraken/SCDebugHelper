import { useMemo } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { api, type StatsEconomy, type StatsShipSort, type StatsShipVehicle, type StatsSummary } from "../lib/tauri";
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
import { type Column, LocalTable, PagedTable, usePersisted } from "./StatsTable";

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

const SHIP_SORTS: StatsShipSort[] = ["label", "seated", "distance", "top_speed", "avg_speed", "max_g", "max_altitude", "fuel"];
const isShipSort = (v: unknown): v is StatsShipSort => SHIP_SORTS.includes(v as StatsShipSort);
const isShipOrder = (v: unknown): v is ShipOrder =>
    typeof v === "object" && v !== null && isShipSort((v as { sort: unknown }).sort) && typeof (v as { desc: unknown }).desc === "boolean";

type ShipOrder = { sort: StatsShipSort; desc: boolean };

/** Click to sort by the column, click again to flip between top and bottom. */
function SortButton({ label, column, order, onSort }: {
    label: string;
    column: StatsShipSort;
    order: ShipOrder;
    onSort: (column: StatsShipSort) => void;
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

function ShipTable() {
    const [order, setOrder] = usePersisted<ShipOrder>("ship:order", { sort: "seated", desc: true }, isShipOrder);
    // A new column starts at its top (names at A to Z); the same column flips.
    const sortBy = (column: StatsShipSort) =>
        setOrder(order.sort === column ? { sort: column, desc: !order.desc } : { sort: column, desc: column !== "label" });
    const sorted = (column: StatsShipSort): Column<StatsShipVehicle>["sort"] =>
        order.sort === column ? (order.desc ? "descending" : "ascending") : undefined;
    const button = (label: string, column: StatsShipSort) => <SortButton label={label} column={column} order={order} onSort={sortBy} />;
    const columns: Column<StatsShipVehicle>[] = [
        { header: button("Vehicle", "label"), cell: (v) => v.label, sort: sorted("label"), className: "whitespace-nowrap" },
        { header: button("Seated", "seated"), cell: (v) => formatDuration(v.seated_ms), sort: sorted("seated"), className: "tabular-nums whitespace-nowrap" },
        { header: button("Distance", "distance"), cell: (v) => formatDistance(v.distance_m), sort: sorted("distance"), className: "tabular-nums whitespace-nowrap" },
        {
            header: <>{button("Top", "top_speed")} / {button("avg speed", "avg_speed")}</>,
            cell: (v) => `${formatSpeed(v.top_speed)}${v.avg_speed > 0 ? ` / ${formatSpeed(v.avg_speed)}` : ""}`,
            sort: sorted("top_speed") ?? sorted("avg_speed"),
            className: "tabular-nums whitespace-nowrap",
        },
        { header: button("Max G", "max_g"), cell: (v) => v.max_g.toFixed(1), sort: sorted("max_g"), className: "tabular-nums whitespace-nowrap" },
        { header: button("Max alt.", "max_altitude"), cell: (v) => (v.max_altitude > 0 ? formatDistance(v.max_altitude) : "—"), sort: sorted("max_altitude"), className: "tabular-nums whitespace-nowrap" },
        {
            header: button("Fuel (H₂ / QT)", "fuel"),
            cell: (v) => (v.hydrogen_used > 0 || v.quantum_fuel_used > 0 ? `${fuel(v.hydrogen_used)} / ${fuel(v.quantum_fuel_used)}` : "—"),
            sort: sorted("fuel"),
            className: "tabular-nums whitespace-nowrap",
        },
    ];
    return (
        <PagedTable
            id="ship"
            load={(q, limit) => api.getStatsShipVehicles(q, order.sort, order.desc, limit)}
            deps={[order.sort, order.desc]}
            columns={columns}
            rowKey={(v) => v.class}
        />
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
                <div className="grid gap-x-6 gap-y-4 md:grid-cols-[13rem_minmax(0,1fr)]">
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
                    <div className="min-w-0">
                        {s.vehicles.length > 0 && <ShipTable />}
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
                        <LocalTable
                            id="travel-destinations"
                            items={t.destinations}
                            rowKey={(d) => d.name}
                            columns={[
                                { header: "Destination", cell: (d) => d.name },
                                { header: "Jumps", cell: (d) => d.jumps, className: "tabular-nums" },
                                { header: "Distance", cell: (d) => formatDistance(d.distance_m), className: "tabular-nums" },
                            ]}
                        />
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
                        <LocalTable
                            id="combat-vehicles"
                            items={c.vehicles}
                            rowKey={(v) => v.class}
                            columns={[
                                { header: "Vehicle", cell: (v) => v.label },
                                { header: "Hull lost", cell: (v) => formatHullLost(v.hull_lost_permille), className: "tabular-nums" },
                                { header: "Shield collapses", cell: (v) => v.shield_collapses, className: "tabular-nums" },
                            ]}
                        />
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
                <LocalTable
                    id="network-shards"
                    items={summary.network}
                    rowKey={(n) => n.id}
                    columns={[
                        { header: "Shard ID", cell: (n) => n.id, className: "font-mono" },
                        { header: "Shard", cell: (n) => (n.name !== n.id ? n.name : "—") },
                        { header: "Server FPS (low)", cell: (n) => `${dash(n.fps_avg)} (${dash(n.fps_min)})`, className: "tabular-nums" },
                        { header: "Ping avg / max", cell: (n) => `${dash(n.ping_avg, 0, " ms")} / ${n.ping_max.toFixed(0)} ms`, className: "tabular-nums" },
                        { header: "Loss avg / max", cell: (n) => `${n.loss_avg.toFixed(1)}% / ${n.loss_max.toFixed(1)}%`, className: "tabular-nums" },
                        { header: "Hitches", cell: (n) => n.hitches, className: "tabular-nums" },
                    ]}
                />
            )}
        </Section>
    );
}
