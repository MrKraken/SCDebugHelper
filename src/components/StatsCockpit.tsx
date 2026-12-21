import type { StatsCount, StatsEntry, StatsSummary } from "../lib/tauri";
import { formatDuration } from "../lib/statsRange";
import { Empty, KV } from "./StatsExtras";
import { Section } from "./StatsParts";

/** What each recorded state is called on the page. Kinds not listed here are shown by their raw name. */
const LABEL: Record<string, string> = {
    lights: "Ship lights on",
    lamp: "LAMP (light amplification) on",
    lamp_turret: "LAMP in a turret",
    gear: "Landing gear",
    vtol: "VTOL",
    transform: "Transform",
    doors: "Doors",
    power_plants: "Powerplants on",
    power_engines: "Engines powered",
    power_coolers: "Coolers powered",
    power_life_support: "Life support powered",
    power_gravity: "Gravity generators powered",
    power_sensors: "Sensors powered",
    power_shield_emitters: "Shield emitters powered",
    ifcs_proximity: "Proximity assist",
    ifcs_proximity_landing: "Proximity assist (landing)",
    ifcs_stability: "Stability",
    ifcs_core: "IFCS core",
    ifcs_wind_comp: "Wind compensation",
    ifcs_command: "Command behaviour",
    spacebrake_boost: "Space brake enables boost",
    g_safe_off_by_boost: "G-safe off by boost",
    hud_advanced_scm: "Advanced HUD (SCM)",
    hud_advanced_nav: "Advanced HUD (NAV)",
    hud_labels: "HUD labels",
    course_prediction: "Course prediction",
    boost_critical: "Boost reserves critical",
    master_spooling: "Spooling master mode",
    armistice: "In an armistice zone",
    firing: "Weapons firing",
    stick_shaker: "Stick shaker",
    ann_pwr: "Power panel",
    ann_wpn: "Weapons panel",
    ann_thr: "Thruster panel",
    ann_shld: "Shield panel",
    ann_cool: "Cooling panel",
    ann_qdrv: "Quantum drive panel",
    ann_radr: "Radar / sensors panel",
    ann_prox: "Proximity panel",
    ann_hit: "Incoming hit panel",
    ann_misl: "Missile warning panel",
};

const ANNUNCIATOR_NAME: Record<string, string> = {
    pwr: "Power",
    wpn: "Weapons",
    thr: "Thrusters",
    shld: "Shields",
    cool: "Cooling",
    qdrv: "Quantum drive",
    radr: "Radar / sensors",
    prox: "Proximity",
    hit: "Incoming hit",
    misl: "Missile warning",
};

const METRIC_LABEL: Record<string, string> = {
    body_temperature: "Body temperature",
    external_temperature: "External temperature",
    gravity: "Gravity",
    pressure: "Pressure",
    radiation_rate: "Radiation rate",
    health_fraction: "Health",
    oxygen: "Oxygen",
    hunger: "Food",
    thirst: "Water",
    vertical_speed: "Vertical speed",
    atmospheric_density: "Atmospheric density",
    boost_output: "Boost output",
    boost_reserves: "Boost reserves",
};

const num = (n: number) => (Math.abs(n) >= 100 ? Math.round(n) : Math.round(n * 100) / 100).toLocaleString("en-US");
const total = (entries: StatsEntry[]) => entries.reduce((sum, e) => sum + e.ms, 0);

/** Time with a flag on, or the main (longest) state of a named one, as a row. */
function StateRows({ entries }: { entries: StatsEntry[] }) {
    return (
        <>
            {entries.map((e) => (
                <KV key={e.key} label={e.key === "on" ? "On" : e.label} value={formatDuration(e.ms)} />
            ))}
        </>
    );
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
    return (
        <div className="space-y-1.5">
            <h3 className="text-[11px] uppercase tracking-wider text-slate-600">{title}</h3>
            {children}
        </div>
    );
}

/** `misl:major` becomes "Missile warning · major". */
function warningLabel(w: StatsCount) {
    const [name, severity] = w.key.split(":");
    return `${ANNUNCIATOR_NAME[name] ?? name} · ${severity ?? ""}`;
}

export function CockpitSection({ summary }: { summary: StatsSummary }) {
    const c = summary.cockpit;
    const empty =
        c.states.length === 0 && c.warnings.length === 0 && c.gear_deploys + c.gear_retracts === 0 &&
        c.hits.hull_count === 0 && c.hits.shields.length === 0 && c.metrics.length === 0;
    const flags = c.states.filter((s) => !s.kind.startsWith("ann_") && s.kind !== "gear" && s.kind !== "doors");
    const gear = c.states.find((s) => s.kind === "gear");
    const doors = c.states.find((s) => s.kind === "doors");
    const alerts = c.states
        .filter((s) => s.kind.startsWith("ann_"))
        .map((s) => ({
            kind: s.kind,
            // Time in alert: minor or major, flashing or steady.
            ms: total(s.entries.filter((e) => e.key.startsWith("minor") || e.key.startsWith("major"))),
        }))
        .filter((a) => a.ms > 0);
    const shieldHits = c.hits.shields.reduce((sum, s) => sum + s.count, 0);
    return (
        <Section
            title="Cockpit and systems"
            hint="Everything is also in stats.db: intervals (lights, gear, power, panel states), events (warnings, hits, gear moves) and per-minute metrics"
        >
            {empty ? (
                <Empty text="Nothing recorded in this range yet. This is read from the game's telemetry while you are seated in a ship." />
            ) : (
                <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                    <Group title="Time with">
                        {flags.length === 0 ? <Empty /> : flags.map((s) => (
                            <KV key={s.kind} label={LABEL[s.kind] ?? s.kind} value={formatDuration(total(s.entries))} />
                        ))}
                    </Group>

                    <Group title="Landing gear">
                        <KV label="Deployed" value={String(c.gear_deploys)} hint="Times the gear started to deploy" />
                        <KV label="Retracted" value={String(c.gear_retracts)} hint="Times the gear started to retract" />
                        {gear && <StateRows entries={gear.entries} />}
                        {doors && (
                            <>
                                <h3 className="pt-2 text-[11px] uppercase tracking-wider text-slate-600">Doors</h3>
                                <StateRows entries={doors.entries} />
                            </>
                        )}
                    </Group>

                    <Group title="Warnings and hits">
                        <KV label="Hull hits" value={String(c.hits.hull_count)} hint="Drops less than a second apart count as one hit" />
                        {c.hits.hull_count > 0 && <KV label="Hull lost" value={`${num(c.hits.hull_permille / 10)}%`} hint="Of one full hull, over all hits" />}
                        <KV label="Shield hits" value={String(shieldHits)} hint="Counted in SCM with shields powered" />
                        {c.hits.shields.map((s) => (
                            <KV key={s.face} label={`  ${s.face}`} value={String(s.count)} hint={`${num(s.permille / 10)}% of a face lost in total`} />
                        ))}
                        {c.warnings.length === 0 ? (
                            <p className="text-xs text-slate-600">No warning-panel alerts.</p>
                        ) : (
                            c.warnings.map((w) => <KV key={w.key} label={warningLabel(w)} value={String(w.count)} tone={w.key.endsWith("major") ? "bad" : undefined} hint="Times the light went into alert" />)
                        )}
                        {alerts.map((a) => (
                            <KV key={a.kind} label={`${LABEL[a.kind] ?? a.kind} in alert`} value={formatDuration(a.ms)} />
                        ))}
                    </Group>

                    {c.metrics.length > 0 && (
                        <div className="md:col-span-3 space-y-1.5">
                            <h3 className="text-[11px] uppercase tracking-wider text-slate-600">Readings</h3>
                            <div className="grid gap-x-8 gap-y-1.5 md:grid-cols-3">
                                {c.metrics.map((m) => (
                                    <KV
                                        key={m.metric}
                                        label={METRIC_LABEL[m.metric] ?? m.metric.replace(/_/g, " ")}
                                        value={`${num(m.avg)} avg`}
                                        hint={`min ${num(m.min)} · max ${num(m.max)} · ${m.n.toLocaleString("en-US")} readings`}
                                    />
                                ))}
                            </div>
                        </div>
                    )}
                </div>
            )}
        </Section>
    );
}
