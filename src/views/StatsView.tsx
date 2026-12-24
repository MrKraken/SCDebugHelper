import { useCallback, useEffect, useMemo, useState } from "react";
import { RefreshCw } from "lucide-react";
import { api, StatsEvent, StatsIdentities, StatsQuery, StatsSummary } from "../lib/tauri";
import {
    CustomRange,
    RangePreset,
    displayRange,
    environmentBreakdown,
    formatDuration,
    formatUtcDate,
    formatDateTime,
    groupLocations,
    groupRoles,
    groupVehicles,
    LAST_ITEM_DEPTH,
    maxDepth,
    rangeFor,
} from "../lib/statsRange";
import PlayTime from "../components/PlayTime";
import { Bars, Section, Stat, entryBars } from "../components/StatsParts";
import {
    CombatSection,
    CrimeSection,
    EconomySection,
    NetworkSection,
    OnFootSection,
    ShipSection,
    TravelSection,
} from "../components/StatsExtras";
import { ClientSection, ContractsSection, SurvivalSection, SystemsSection } from "../components/StatsSystems";
import { GameLogSection } from "../components/StatsGameLog";
import { GearSection } from "../components/StatsGear";
import { CockpitSection } from "../components/StatsCockpit";
import { MoneyBreakdownSection } from "../components/StatsMoney";
import { WipesSection } from "../components/StatsWipes";
import { useSettingsStore } from "../stores/settingsStore";
import { useStatsStore } from "../stores/statsStore";
import { LimitSelect, PagedTable, StatsQueryContext, useRowLimit } from "../components/StatsTable";
import { STREAMER_BLUR, useStreamerStore } from "../stores/streamerStore";

const PRESETS: { value: RangePreset; label: string }[] = [
    { value: "today", label: "Today" },
    { value: "7d", label: "7 days" },
    { value: "30d", label: "30 days" },
    { value: "month", label: "This month" },
    { value: "all", label: "All time" },
    { value: "custom", label: "Custom" },
];

const REFRESH_MS = 15_000;

const selectClass =
    "rounded bg-surface-700 border border-surface-600 px-2 py-1 text-xs text-slate-100 focus:outline-none focus:border-gold";
/** The smaller select used in a card's header, next to the row count. */
const headerSelectClass =
    "rounded bg-surface-700 border border-surface-600 px-1.5 py-0.5 text-xs text-slate-100 focus:outline-none focus:border-gold";

export default function StatsView() {
    const dbPath = useSettingsStore((s) => s.settings.stats_db_path);
    const statsEnabled = useSettingsStore((s) => s.settings.stats_enabled);
    const status = useStatsStore((s) => s.status);
    const streamer = useStreamerStore((s) => s.enabled);

    const [preset, setPreset] = useState<RangePreset>("7d");
    const today = formatUtcDate(Date.now());
    const [custom, setCustom] = useState<CustomRange>({ from: today, to: today });
    const [channel, setChannel] = useState("");
    const [branch, setBranch] = useState("");
    const [player, setPlayer] = useState("");
    const [includePreWipe, setIncludePreWipe] = useState(false);
    const [summary, setSummary] = useState<StatsSummary | null>(null);
    /** The filters of the last load. A new object each time, so the paged tables refresh along with the summary. */
    const [tableQuery, setTableQuery] = useState<StatsQuery | null>(null);
    const [identities, setIdentities] = useState<StatsIdentities | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [loading, setLoading] = useState(false);
    const [depth, setDepth] = useState(LAST_ITEM_DEPTH);
    const [vehicleBy, setVehicleBy] = useState<"class" | "instance">("class");
    const [locationRows, setLocationRows] = useRowLimit("locations");
    const [vehicleRows, setVehicleRows] = useRowLimit("vehicles");

    const rangeError = preset === "custom" && rangeFor("custom", Date.now(), custom) === null;

    const load = useCallback(async () => {
        const range = rangeFor(preset, Date.now(), custom);
        if (!range) return;
        setLoading(true);
        try {
            const query: StatsQuery = {
                ...range,
                channel: channel || null,
                branch: branch || null,
                player: player || null,
                include_pre_wipe: includePreWipe,
            };
            const [s, ids] = await Promise.all([api.getStatsSummary(query), api.getStatsIdentities()]);
            setTableQuery(query);
            setSummary(s);
            setIdentities(ids);
            setError(null);
        } catch (e) {
            setError(String(e));
        } finally {
            setLoading(false);
        }
    }, [preset, custom, channel, branch, player, includePreWipe, dbPath]);

    useEffect(() => {
        void load();
        const handle = setInterval(() => void load(), REFRESH_MS);
        return () => clearInterval(handle);
    }, [load]);

    const locationBars = useMemo(() => (summary ? groupLocations(summary.locations, depth) : []), [summary, depth]);
    const vehicleBars = useMemo(() => (summary ? groupVehicles(summary.vehicles, vehicleBy) : []), [summary, vehicleBy]);
    const roleBars = useMemo(() => (summary ? groupRoles(summary.vehicles) : []), [summary]);
    const levels = summary ? maxDepth(summary.locations) : 0;
    const vehicleTotal = vehicleBars.reduce((sum, b) => sum + b.ms, 0);
    const shownRange = summary ? displayRange(summary, identities?.first_ms ?? null) : null;
    const playTotal = useMemo(() => (summary ? environmentBreakdown(summary.environments).totalMs : 0), [summary]);

    const statusText = !statsEnabled
        ? null
        : status?.error
            ? `Recording failed: ${status.error}`
            : status?.state === "passive"
                ? "Another instance is recording into this database."
                : status?.state === "recording"
                    ? "Recording."
                    : "Starting…";

    return (
        <StatsQueryContext.Provider value={tableQuery}>
        <div className="h-full overflow-y-auto">
            <div className="max-w-4xl mx-auto px-6 py-5 space-y-4">
                <div className="flex flex-wrap items-center gap-2">
                    <nav className="flex items-center gap-0.5">
                        {PRESETS.map((p) => (
                            <button
                                key={p.value}
                                onClick={() => setPreset(p.value)}
                                className={`px-3 py-1 rounded text-xs font-medium transition-colors ${preset === p.value
                                    ? "bg-gold/10 text-gold border border-gold/30"
                                    : "text-slate-500 hover:text-slate-300 hover:bg-surface-700/50"
                                    }`}
                            >
                                {p.label}
                            </button>
                        ))}
                    </nav>
                    {preset === "custom" && (
                        <div className="flex items-center gap-1.5 text-xs text-slate-400">
                            <input
                                type="date"
                                aria-label="From (UTC)"
                                value={custom.from}
                                onChange={(e) => setCustom((c) => ({ ...c, from: e.target.value }))}
                                className={selectClass}
                            />
                            <span>to</span>
                            <input
                                type="date"
                                aria-label="To (UTC)"
                                value={custom.to}
                                onChange={(e) => setCustom((c) => ({ ...c, to: e.target.value }))}
                                className={selectClass}
                            />
                        </div>
                    )}
                    <div className="flex-1" />
                    {identities && identities.channels.length > 0 && (
                        <select aria-label="Channel" value={channel} onChange={(e) => setChannel(e.target.value)} className={selectClass}>
                            <option value="">All channels</option>
                            {identities.channels.map((c) => <option key={c} value={c}>{c}</option>)}
                        </select>
                    )}
                    {identities && identities.branches.length > 0 && (
                        <select aria-label="Branch" value={branch} onChange={(e) => setBranch(e.target.value)} className={selectClass}>
                            <option value="">All branches</option>
                            {identities.branches.map((b) => <option key={b} value={b}>{b}</option>)}
                        </select>
                    )}
                    {identities && identities.players.length > 0 && (
                        <select aria-label="Player" value={player} onChange={(e) => setPlayer(e.target.value)} className={selectClass}>
                            <option value="">All players</option>
                            {identities.players.map((p) => <option key={p} value={p}>{p}</option>)}
                        </select>
                    )}
                    {summary && summary.wipes.length > 0 && (
                        <label
                            className="flex items-center gap-1.5 text-xs text-slate-400"
                            title="By default each wiped category (aUEC, blueprints) starts at its latest wipe in the range"
                        >
                            <input type="checkbox" checked={includePreWipe} onChange={(e) => setIncludePreWipe(e.target.checked)} />
                            Include pre-wipe data
                        </label>
                    )}
                    <button
                        onClick={() => void load()}
                        disabled={loading}
                        className="p-1.5 rounded hover:bg-surface-700 text-slate-400 hover:text-slate-100 transition-colors disabled:opacity-50"
                        title="Refresh"
                    >
                        <RefreshCw size={14} className={loading ? "animate-spin" : ""} />
                    </button>
                </div>

                <p className="text-[11px] text-slate-600">
                    {statusText}
                    {shownRange && !rangeError && (
                        <span>{statusText ? " " : ""}Range: {formatUtcDate(shownRange.from_ms)} to {formatUtcDate(shownRange.to_ms - 1)} (UTC).</span>
                    )}
                </p>
                {rangeError && <p role="alert" className="text-xs text-red-400">Choose a valid range: the start date must not be after the end date.</p>}
                {error && <p role="alert" className="text-xs text-red-400">{error}</p>}

                {summary && !summary.recorded && (
                    <p className="text-sm text-slate-500">
                        No statistics recorded yet. Turn on recording in Settings, then play with telemetry enabled.
                    </p>
                )}

                {summary && summary.recorded && (
                    <>
                        <Section title="Play time" value={playTotal > 0 ? formatDuration(playTotal) : undefined}>
                            <PlayTime summary={summary} channel={channel} branch={branch} player={player} dbPath={dbPath} />
                        </Section>

                        <div className="grid gap-4 md:grid-cols-2">
                            <Section title="Operator modes"><Bars bars={entryBars(summary.operator_modes)} /></Section>
                            <Section title="Quantum travel"><Bars bars={entryBars(summary.quantum)} /></Section>
                            <Section title="Shards" className={streamer ? STREAMER_BLUR : ""}><Bars bars={entryBars(summary.shards)} /></Section>
                        </div>

                        <Section
                            title="Locations"
                            hint={locationBars.length > locationRows ? `Time by place · top ${locationRows} of ${locationBars.length}` : "Time by place"}
                            actions={
                                <>
                                    {levels > 1 && (
                                        <label className="flex items-center gap-1.5 text-xs text-slate-500">
                                            Group by
                                            <select value={depth} onChange={(e) => setDepth(Number(e.target.value))} className={headerSelectClass}>
                                                <option value={LAST_ITEM_DEPTH}>Last place only</option>
                                                <option value={0}>Full breadcrumb</option>
                                                {Array.from({ length: levels - 1 }, (_, i) => i + 1).map((n) => (
                                                    <option key={n} value={n}>Level {n}</option>
                                                ))}
                                            </select>
                                        </label>
                                    )}
                                    <LimitSelect value={locationRows} onChange={setLocationRows} />
                                </>
                            }
                        >
                            <Bars bars={locationBars} limit={locationRows} />
                        </Section>

                        <Section
                            title="Vehicles"
                            hint={[
                                vehicleTotal > 0 ? `${formatDuration(vehicleTotal)} seated` : "Time seated",
                                vehicleBars.length > vehicleRows ? `top ${vehicleRows} of ${vehicleBars.length}` : null,
                            ]
                                .filter(Boolean)
                                .join(" · ")}
                            actions={
                                <>
                                    <label className="flex items-center gap-1.5 text-xs text-slate-500">
                                        Group by
                                        <select
                                            value={vehicleBy}
                                            onChange={(e) => setVehicleBy(e.target.value as "class" | "instance")}
                                            className={headerSelectClass}
                                        >
                                            <option value="class">Vehicle type</option>
                                            <option value="instance">Each spawned vehicle</option>
                                        </select>
                                    </label>
                                    <LimitSelect value={vehicleRows} onChange={setVehicleRows} />
                                </>
                            }
                        >
                            <Bars bars={vehicleBars} limit={vehicleRows} />
                            {roleBars.length > 0 && (
                                <div>
                                    <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">By crew role</h3>
                                    <Bars bars={roleBars} />
                                </div>
                            )}
                        </Section>

                        <Section title="Downed and dead" hint="Each event stores where, in what, and on which shard">
                            <div className="grid grid-cols-3 gap-3">
                                <Stat label="Downed" value={String(summary.deaths.downed)} />
                                <Stat label="Dead" value={String(summary.deaths.dead)} />
                                <Stat label="Respawns" value={String(summary.deaths.respawn)} />
                            </div>
                            {summary.deaths.downed + summary.deaths.dead + summary.deaths.respawn > 0 && (
                                <PagedTable<StatsEvent>
                                    id="deaths"
                                    load={(q, limit) => api.getStatsTable<StatsEvent>(q, { table: "deaths" }, limit)}
                                    rowKey={(e, i) => `${e.at_ms}-${i}`}
                                    columns={[
                                        { header: "When", cell: (e) => formatDateTime(e.at_ms), className: "whitespace-nowrap" },
                                        { header: "Event", cell: (e) => e.kind, className: "capitalize" },
                                        { header: "Location", cell: (e) => e.location ?? "—" },
                                        { header: "Vehicle", cell: (e) => e.vehicle ?? "—" },
                                        { header: "Shard", cell: (e) => e.shard_name || e.shard_id || "—" },
                                    ]}
                                />
                            )}
                        </Section>

                        <ContractsSection summary={summary} />
                        <GameLogSection summary={summary} view={{ player, includePreWipe }} onImported={() => void load()} />

                        <WipesSection summary={summary} identities={identities} player={player} onChanged={() => void load()} />
                        <EconomySection summary={summary} view={{ player, includePreWipe }} />
                        <MoneyBreakdownSection summary={summary} />
                        <ShipSection summary={summary} />
                        <SystemsSection summary={summary} />
                        <CockpitSection summary={summary} />
                        <OnFootSection summary={summary} />
                        <GearSection />
                        <SurvivalSection summary={summary} />
                        <CrimeSection summary={summary} />
                        <TravelSection summary={summary} />
                        <CombatSection summary={summary} />
                        <NetworkSection summary={summary} />
                        <ClientSection summary={summary} />
                    </>
                )}
            </div>
        </div>
        </StatsQueryContext.Provider>
    );
}
