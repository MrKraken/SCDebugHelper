// Types for the statistics summary returned by the Rust `sc-stats` crate.

export interface StatsQuery {
    from_ms: number;
    to_ms: number;
    channel?: string | null;
    /** Rows on an unnamed or blank channel (anything but LIVE, PTU, EPTU, TECH-PREVIEW). Ignored when `channel` is set. */
    channel_other?: boolean;
    /** Rows on any of these channels (e.g. PTU and EPTU). Ignored when `channel` is set. */
    channels?: string[];
    /** Rows recorded on this build branch. */
    branch?: string | null;
    player?: string | null;
    /** Keep rows from before a recorded wipe. By default each wiped category starts at the latest wipe in range. */
    include_pre_wipe?: boolean;
}

/** An account wipe the player recorded: per player and backend, with what it reset. */
export interface StatsWipe {
    id: number;
    player: string;
    backend: "LIVE" | "PTU";
    at_ms: number;
    auec: boolean;
    rep: boolean;
    blueprints: boolean;
}

export interface StatsEntry { key: string; label: string; ms: number }
export interface StatsLocation { path: string[]; ms: number }
export interface StatsVehicle { key: string; label: string; class: string; role: string | null; ms: number }

export interface StatsEvent {
    kind: string;
    at_ms: number;
    player: string | null;
    channel: string | null;
    location: string | null;
    vehicle: string | null;
    shard_id: string | null;
    shard_name: string | null;
}

/** How a mission ended. `lost`: the game dropped it when the player left (see `cause`). `dropped` only appears in
 *  databases not yet upgraded, where tracked contracts stood in for missions. */
export type StatsMissionOutcome = "completed" | "failed" | "expired" | "abandoned" | "withdrawn" | "lost" | "dropped";

/** Why a mission was lost, or (`kicked_inactive`) why it was abandoned. */
export type StatsMissionCause = "logout" | "shard_change" | "not_carried_over" | "no_rejoin" | "kicked_inactive";

/** One mission from Game.log, with what the telemetry added when it tracked it. */
export interface StatsContract {
    /** null for a tracked contract from a database not yet upgraded. */
    mission_id: string | null;
    title: string;
    /** Only known when the telemetry tracked the mission. */
    giver_name: string | null;
    player: string | null;
    channel: string | null;
    /** First acceptance; re-announcements after a reconnect don't move it. */
    accepted_ms: number;
    ended_ms: number | null;
    /** null while open. */
    outcome: StatsMissionOutcome | null;
    cause: StatsMissionCause | null;
    /** `log`: Game.log said so; `inferred`: worked out from the player leaving; `telemetry`: an older database. */
    source: "log" | "inferred" | "telemetry" | null;
    /** Open, but the player left: lost unless they are back in time and the game brings it back. */
    at_risk_until_ms: number | null;
    objectives_completed: number | null;
    objectives_total: number | null;
    /** Time the telemetry tracked it; null when never tracked. */
    tracked_ms: number | null;
    /** Some tracking came from an older recording that merged several missions and is left out of `tracked_ms`. */
    tracked_merged: boolean;
    /** aUEC paid when the mission completed; null when not known. */
    payout: number | null;
    reputation: number | null;
}

/** A telemetry tracking stint no single mission was matched to. */
export interface StatsTrack {
    contract_id: string;
    title: string;
    giver_name: string;
    player: string | null;
    channel: string | null;
    start_ms: number;
    end_ms: number;
    objectives_completed: number | null;
    objectives_total: number | null;
    /** `ambiguous`: several missions fit; `none`: none did; `legacy`: recorded before missions existed. */
    link: "ambiguous" | "none" | "legacy" | null;
    /** `merged`: an older recording merged several sightings into this row. */
    legacy: "legacy" | "merged" | null;
}

/** Mission outcomes in the range. `lost` is inferred from the player leaving; the others come from Game.log. */
export interface StatsContractStats {
    completed: number;
    expired: number;
    dropped: number;
    abandoned: number;
    failed: number;
    withdrawn: number;
    lost: number;
    lost_causes: { key: string; count: number }[];
    open: number;
    /** Average time from acceptance to completion. */
    completed_avg_ms: number;
    /** Time the telemetry spent tracking contracts. */
    tracked_ms: number;
    /** Tracking stints in range that no single mission was matched to. */
    unmatched_tracks: number;
}

/** Contract outcomes for one mission giver (blank name = the game gave none). */
export interface StatsContractGiver {
    giver_name: string;
    total: number;
    completed: number;
    expired: number;
    dropped: number;
    abandoned: number;
    failed: number;
    withdrawn: number;
    lost: number;
    open: number;
    completed_avg_ms: number;
    /** aUEC paid for completed contracts (schema v6); null when not known. */
    payout: number | null;
}

export interface StatsPlay {
    /** StarCitizen.exe was running. */
    running_ms: number;
    in_game_ms: number;
    front_end_ms: number;
    loading_ms: number;
    /** Loading intervals overlapping the range. */
    loads: number;
    longest_load_ms: number;
}

export interface StatsMoneyEvent { at_ms: number; delta: number; balance: number; location: string | null }

export type StatsMoneyCategory =
    | "contract_payout"
    | "purchase"
    | "sale"
    | "rental"
    | "refinery"
    | "insurance_claim"
    | "refuel"
    | "rrr_fee_likely"
    | "other"
    | "unclassified";

export interface StatsMoneyTransaction {
    at_ms: number;
    delta: number;
    balance: number;
    category: StatsMoneyCategory;
    /** log = confirmed by Game.log, inferred = the seated-in-a-ship rule, none = unexplained. */
    source: "log" | "inferred" | "none";
    label: string | null;
    location: string | null;
    vehicle: string | null;
}

/** What the aUEC changes were (schema v6). */
export interface StatsMoneyBreakdown {
    categories: { category: StatsMoneyCategory; count: number; gained: number; spent: number; confirmed: number }[];
    /** Seated losses nothing else explains: very likely repair, rearm and refuel fees (inferred). */
    rrr: { count: number; spent: number; vehicles: { class: string; label: string; count: number; spent: number }[] };
    payouts: { count: number; total: number; average: number; biggest: number };
}

/** One table's rows, trimmed to the requested count, and how many there were before trimming. */
export interface StatsPage<T> {
    rows: T[];
    total: number;
}

/** What the ship table can be ordered by. */
export type StatsShipSort = "label" | "seated" | "distance" | "top_speed" | "avg_speed" | "max_g" | "max_altitude" | "fuel";

export interface StatsShipVehicle {
    class: string;
    label: string;
    top_speed: number;
    avg_speed: number;
    max_g: number;
    distance_m: number;
    max_altitude: number;
    hydrogen_used: number;
    quantum_fuel_used: number;
    /** Time seated in the vehicle, flying or landed. */
    seated_ms: number;
}

/** aUEC balance changes, each labelled with its likely cause where known. */
export interface StatsEconomy {
    changes: number;
    net: number;
    gained: number;
    spent: number;
    start_balance: number | null;
    end_balance: number | null;
    biggest_gain: StatsMoneyEvent | null;
    biggest_loss: StatsMoneyEvent | null;
    series: { at_ms: number; balance: number }[];
    breakdown: StatsMoneyBreakdown;
}

/** aUEC for one backend: LIVE and PTU are separate accounts, so they are never added together. */
export interface StatsBackendEconomy extends StatsEconomy {
    /** `LIVE`, `PTU`, or blank for rows recorded without a channel. */
    backend: string;
}

export interface StatsShip {
    landed_ms: number;
    flying_ms: number;
    /** Assumed m/s. */
    top_speed: number;
    /** Average speed while moving. */
    avg_speed: number;
    max_g: number;
    distance_m: number;
    max_altitude: number;
    /** Fuel burned in the game's units; refuelling is not subtracted. */
    hydrogen_used: number;
    quantum_fuel_used: number;
    /** Every class, most distance first. The table itself is fetched with `getStatsShipVehicles`. */
    vehicles: StatsShipVehicle[];
}

/** Survival conditions: time spent with each (hungry, thirsty, intoxicated, low_oxygen, no_atmosphere). */
export interface StatsSurvival {
    conditions: StatsEntry[];
    max_heart_rate: number;
    avg_heart_rate: number;
}

export interface StatsSystems {
    weapons_powered_ms: number;
    shields_powered_ms: number;
    boost_ms: number;
    gimbals_locked_ms: number;
    staggered_fire_ms: number;
    presets: StatsEntry[];
    /** IFCS settings that were on, by time. */
    ifcs: StatsEntry[];
    power_offs: number;
    shield_offs: number;
    weapon_offs: number;
}

/** Game-client performance on one build and channel. */
export interface StatsClientBuild {
    channel: string | null;
    branch: string | null;
    p4_change: string | null;
    frames: number;
    fps_avg: number;
    fps_min: number | null;
    frame_ms_avg: number;
    frame_ms_max: number;
    main_ms_avg: number;
    render_ms_avg: number;
    gpu_ms_avg: number;
    vram_max_mb: number;
    vram_budget_mb: number;
    /** In-game time per frame-rate band, lowest first; empty when none was recorded. */
    fps_bands: { from_fps: number; ms: number }[];
}

export interface StatsTravel {
    jumps: number;
    total_m: number;
    avg_ms: number;
    destinations: { name: string; jumps: number; distance_m: number }[];
}

export interface StatsCombat {
    hull_lost_permille: number;
    shield_collapses: number;
    decoys_used: number;
    noise_used: number;
    vehicles: { class: string; label: string; hull_lost_permille: number; shield_collapses: number }[];
}

export interface StatsShardNetwork {
    id: string;
    name: string;
    frames: number;
    fps_avg: number | null;
    fps_min: number | null;
    ping_avg: number | null;
    ping_max: number;
    loss_avg: number;
    loss_max: number;
    hitches: number;
}

export interface StatsCount { key: string; count: number }

/** Lights, LAMP, gear, warnings, hits and other cockpit and systems data. */
export interface StatsCockpit {
    /** Only the interval kinds that have time in the range; entries are time per state (`on` for flags). */
    states: { kind: string; entries: StatsEntry[] }[];
    /** Warning-panel alerts by `<annunciator>:<severity>`, e.g. `misl:major`. */
    warnings: StatsCount[];
    gear_deploys: number;
    gear_retracts: number;
    hits: { hull_count: number; hull_permille: number; shields: { face: string; count: number; permille: number }[] };
    metrics: { metric: string; n: number; avg: number; min: number; max: number }[];
}

export interface StatsImportResult { files: number; events: number; missions: number; skipped: number }

export interface StatsLogEvent {
    at_ms: number;
    kind: string;
    subject: string | null;
    target: string | null;
    item: string | null;
    zone: string | null;
    state: string | null;
    channel: string | null;
}

export interface StatsBlueprint {
    at_ms: number;
    name: string;
    channel: string | null;
    player: string | null;
    /** Received before a recorded blueprint wipe (only present when pre-wipe data was asked for). */
    pre_wipe: boolean;
}

/** Events parsed from the game's Game.log (schema v5). */
export interface StatsGameLog {
    kills: { total: number; npc: number; creature: number; player: number; victims: StatsCount[]; weapons: StatsCount[] };
    deaths: { total: number; killers: StatsCount[]; damage: StatsCount[] };
    vehicles: { total: number; causes: StatsCount[] };
    missions: {
        accepted: number;
        reputation: number;
        ended: StatsCount[];
    };
    /** Awards in the range; the table is fetched with `getStatsTable`. */
    blueprints: { total: number };
    zones: StatsCount[];
    insurance_claims: number;
    disconnects: number;
    session_count: number;
}

export interface StatsLogSession { at_ms: number; build: string | null; environment: string | null }

export interface StatsAcceptedContract { title: string; accepted: number; reputation: number }

/** The history tables that are fetched a page at a time with `getStatsTable`. */
export type StatsTableRequest =
    | { table: "deaths" }
    | { table: "contracts"; giver?: string | null }
    | { table: "unmatched_tracks" }
    | { table: "blueprints" }
    | { table: "game_events" }
    | { table: "sessions" }
    | { table: "accepted_contracts" }
    | { table: "armour" }
    | { table: "weapons"; sort: StatsWeaponSort; descending: boolean };

export type StatsWeaponSort = "held" | "equipped";

/** One armour piece, undersuit or backpack (a skin is its own item) and how long it was worn. */
export interface StatsArmour { item: string; slot: string; worn_ms: number }

/** One weapon or tool: time in hand, and time in a holster, on the back or on the belt. */
export interface StatsWeapon { item: string; held_ms: number; equipped_ms: number }

export interface StatsSummary {
    from_ms: number;
    to_ms: number;
    recorded: boolean;
    play: StatsPlay;
    /** Game-running time per channel key (blank = unknown channel); follows the channel filter. */
    environments: StatsEntry[];
    operator_modes: StatsEntry[];
    quantum: StatsEntry[];
    locations: StatsLocation[];
    vehicles: StatsVehicle[];
    shards: StatsEntry[];
    deaths: { downed: number; dead: number; respawn: number };
    contract_stats: StatsContractStats;
    contract_givers: StatsContractGiver[];
    /** The whole range together; with both LIVE and PTU in view use `economy_backends` instead. */
    economy: StatsEconomy;
    /** aUEC per backend (LIVE, PTU), each with its own balance series and breakdown. */
    economy_backends: StatsBackendEconomy[];
    /** Every recorded wipe, newest first. */
    wipes: StatsWipe[];
    ship: StatsShip;
    foot: { locomotion: StatsEntry[]; time_split: StatsEntry[]; game_modes: StatsEntry[]; menu_ms: number };
    crime: { levels: StatsEntry[]; wanted_ms: number; peak: number };
    travel: StatsTravel;
    combat: StatsCombat;
    survival: StatsSurvival;
    systems: StatsSystems;
    network: StatsShardNetwork[];
    /** Game-client performance per build, newest first. */
    client: StatsClientBuild[];
    game_log: StatsGameLog;
    cockpit: StatsCockpit;
}

export interface StatsIdentities {
    players: string[];
    channels: string[];
    /** Build branches recorded from build_manifest.id (e.g. "sc-alpha-5.0.0"). */
    branches: string[];
    first_ms: number | null;
    last_ms: number | null;
}

