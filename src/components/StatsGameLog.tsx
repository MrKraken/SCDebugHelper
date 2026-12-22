import { useState } from "react";
import { api } from "../lib/tauri";
import { channelLabel } from "../lib/environment";
import type { StatsAcceptedContract, StatsBlueprint, StatsCount, StatsLogEvent, StatsLogSession, StatsSummary } from "../lib/tauri";
import { formatDateTime } from "../lib/statsRange";
import { Empty, KV, WipeNote } from "./StatsExtras";
import type { WipeView } from "../lib/wipes";
import { Section, Stat } from "./StatsParts";
import { PagedTable } from "./StatsTable";

/** NPC archetypes read `PU_Human_Enemy_GroundCombat_NPC_ASD_grunt`; show the part that tells them apart. */
const tidy = (name: string) =>
    name
        .replace(/^PU_Human[-_]Enemy[-_]GroundCombat[-_]NPC[-_]/i, "")
        .replace(/^NPC_Archetypes[-_]/i, "")
        .replace(/[-_]/g, " ");

function CountBars({ items, label = (k: string) => k }: { items: StatsCount[]; label?: (key: string) => string }) {
    if (items.length === 0) return <Empty />;
    const top = Math.max(...items.map((i) => i.count));
    return (
        <ul className="space-y-1.5">
            {items.map((i) => (
                <li key={i.key} className="text-xs">
                    <div className="flex justify-between gap-3">
                        <span className="text-slate-300 truncate" title={i.key}>{label(i.key)}</span>
                        <span className="text-slate-400 tabular-nums shrink-0">{i.count}</span>
                    </div>
                    <div className="h-1.5 rounded bg-surface-700 overflow-hidden">
                        <div className="h-full bg-gold/70" style={{ width: `${top > 0 ? (i.count / top) * 100 : 0}%` }} />
                    </div>
                </li>
            ))}
        </ul>
    );
}

function describe(e: StatsLogEvent): { what: string; detail: string } {
    switch (e.kind) {
        case "kill":
            return {
                what: "Kill",
                detail: `${tidy(e.subject ?? "?")} ← ${tidy(e.target ?? "?")}${e.item ? ` (${e.item})` : ""}${e.state ? ` · ${e.state}` : ""}`,
            };
        case "vehicle_destroyed":
            return { what: "Vehicle lost", detail: `${tidy(e.subject ?? "?")}${e.state ? ` · ${e.state}` : ""}` };
        case "mission_end":
            return { what: "Mission", detail: e.state ?? "ended" };
        case "blueprint_received":
            return { what: "Blueprint", detail: `${e.subject ?? "—"}${e.channel ? ` · ${channelLabel(e.channel)}` : ""}` };
        case "contract_accepted":
            return { what: "Contract accepted", detail: e.subject ?? "—" };
        default:
            return { what: e.kind, detail: e.subject ?? "—" };
    }
}

/** Each award with when and on which environment. Rows from before a wipe (shown only on request) are dimmed. */
function BlueprintList({ summary, view }: { summary: StatsSummary; view: WipeView }) {
    return (
        <div className="space-y-2">
            <div className="flex flex-wrap items-baseline gap-x-3">
                <h3 className="text-[11px] uppercase tracking-wider text-slate-600">Blueprints received</h3>
                {["LIVE", "PTU"].map((b) => (
                    <WipeNote key={b} summary={summary} backend={b} flag="blueprints" view={view} showBackend />
                ))}
            </div>
            <PagedTable<StatsBlueprint>
                id="blueprints"
                load={(q, limit) => api.getStatsTable<StatsBlueprint>(q, { table: "blueprints" }, limit)}
                rowKey={(b, i) => `${b.at_ms}-${i}`}
                rowClass={(b) => (b.pre_wipe ? "opacity-50" : "")}
                columns={[
                    {
                        header: "Blueprint",
                        cell: (b) => (
                            <>
                                {b.name}
                                {b.pre_wipe && (
                                    <span className="ml-2 rounded bg-amber-500/10 px-1.5 py-0.5 text-[10px] uppercase tracking-wider text-amber-400" title="Received before a recorded wipe">
                                        pre-wipe
                                    </span>
                                )}
                            </>
                        ),
                    },
                    { header: "Received", cell: (b) => formatDateTime(b.at_ms), className: "whitespace-nowrap" },
                    { header: "Environment", cell: (b) => channelLabel(b.channel) },
                ]}
            />
        </div>
    );
}

function ImportLogs({ onDone }: { onDone: () => void }) {
    const [busy, setBusy] = useState(false);
    const [message, setMessage] = useState<string | null>(null);
    const run = async () => {
        setBusy(true);
        setMessage(null);
        try {
            const r = await api.importLogBackups();
            setMessage(`${r.events} blueprint awards and ${r.missions} missions found in ${r.files} logs${r.skipped > 0 ? ` (${r.skipped} unreadable)` : ""}`);
            onDone();
        } catch (e) {
            setMessage(`Import failed: ${e}`);
        } finally {
            setBusy(false);
        }
    };
    return (
        <div className="flex items-center gap-3 text-xs text-slate-500">
            <button
                className="rounded border border-surface-600 px-2 py-1 text-slate-300 hover:bg-surface-700 disabled:opacity-50"
                onClick={() => void run()}
                disabled={busy}
                title="Read the game's LogBackups folders for blueprint awards from before recording was on, and for missions from sessions recording missed"
            >
                {busy ? "Importing…" : "Import old logs"}
            </button>
            {message && <span>{message}</span>}
        </div>
    );
}

export function GameLogSection({ summary, view, onImported }: { summary: StatsSummary; view: WipeView; onImported: () => void }) {
    const g = summary.game_log;
    const empty =
        g.kills.total + g.deaths.total + g.vehicles.total + g.missions.accepted + g.zones.length + g.insurance_claims + g.session_count + g.blueprints.total === 0 &&
        g.missions.ended.length === 0;
    return (
        <Section title="Game.log" actions={<ImportLogs onDone={onImported} />}>
            {empty ? (
                <Empty text="No Game.log events recorded in this range. They are read while the game runs and recording is on." />
            ) : (
                <>
                    <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
                        <Stat label="Kills" value={String(g.kills.total)} hint={`${g.kills.npc} NPC · ${g.kills.creature} creature · ${g.kills.player} player`} />
                        <Stat label="Deaths" value={String(g.deaths.total)} />
                        <Stat label="Vehicles lost" value={String(g.vehicles.total)} />
                        <Stat label="Contracts accepted" value={String(g.missions.accepted)} hint={g.missions.reputation > 0 ? `${g.missions.reputation.toLocaleString("en-US")} rep offered` : undefined} />
                    </div>

                    <div className="grid gap-x-8 gap-y-4 md:grid-cols-2">
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Kills by target</h3>
                            <CountBars items={g.kills.victims} label={tidy} />
                        </div>
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Kills by weapon</h3>
                            <CountBars items={g.kills.weapons} />
                        </div>
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Killed by</h3>
                            <CountBars items={g.deaths.killers} label={tidy} />
                        </div>
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Vehicle losses by cause</h3>
                            <CountBars items={g.vehicles.causes} />
                        </div>
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Missions ended</h3>
                            <CountBars items={g.missions.ended} />
                        </div>
                        <div>
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600 mb-1">Zones entered</h3>
                            <CountBars items={g.zones} />
                        </div>
                    </div>

                    <div className="grid grid-cols-2 gap-3 md:grid-cols-3">
                        <KV label="Insurance claims" value={String(g.insurance_claims)} />
                        <KV label="Server disconnects" value={String(g.disconnects)} />
                        <KV label="Game sessions" value={String(g.session_count)} />
                    </div>

                    {g.blueprints.total > 0 && <BlueprintList summary={summary} view={view} />}

                    {g.missions.accepted > 0 && (
                        <PagedTable<StatsAcceptedContract>
                            id="accepted-contracts"
                            load={(q, limit) => api.getStatsTable<StatsAcceptedContract>(q, { table: "accepted_contracts" }, limit)}
                            rowKey={(c) => c.title}
                            columns={[
                                { header: "Contract", cell: (c) => c.title },
                                { header: "Accepted", cell: (c) => c.accepted, className: "tabular-nums" },
                                { header: "Rep offered", cell: (c) => (c.reputation > 0 ? c.reputation.toLocaleString("en-US") : "—"), className: "tabular-nums" },
                            ]}
                        />
                    )}

                    <PagedTable<StatsLogEvent>
                        id="game-events"
                        load={(q, limit) => api.getStatsTable<StatsLogEvent>(q, { table: "game_events" }, limit)}
                        rowKey={(e, i) => `${e.at_ms}-${i}`}
                        columns={[
                            { header: "When", cell: (e) => formatDateTime(e.at_ms), className: "whitespace-nowrap" },
                            { header: "Event", cell: (e) => describe(e).what, className: "whitespace-nowrap" },
                            { header: "Detail", cell: (e) => describe(e).detail },
                            { header: "Zone", cell: (e) => e.zone ?? "—" },
                        ]}
                    />

                    {g.session_count > 0 && (
                        <PagedTable<StatsLogSession>
                            id="game-sessions"
                            load={(q, limit) => api.getStatsTable<StatsLogSession>(q, { table: "sessions" }, limit)}
                            rowKey={(s) => String(s.at_ms)}
                            columns={[
                                { header: "Session started", cell: (s) => formatDateTime(s.at_ms), className: "whitespace-nowrap" },
                                { header: "Build", cell: (s) => s.build ?? "—" },
                                { header: "Environment", cell: (s) => s.environment ?? "—" },
                            ]}
                        />
                    )}
                </>
            )}
        </Section>
    );
}
