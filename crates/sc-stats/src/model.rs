//! Neutral observation types. Each app maps its own telemetry frames into these, so the tracker
//! never depends on protobuf types.

use serde::{Deserialize, Serialize};

/// Interval kinds stored in the `intervals` table.
pub mod kind {
    /// StarCitizen.exe is running.
    pub const RUNNING: &str = "running";
    /// The telemetry stream is live and the player is loaded into the game.
    pub const IN_GAME: &str = "in_game";
    pub const OPERATOR_MODE: &str = "operator_mode";
    pub const QUANTUM: &str = "quantum";
    pub const GAME_STATE: &str = "game_state";
    pub const LOCATION: &str = "location";
    pub const VEHICLE: &str = "vehicle";
    /// The kind of vehicle the player is in: `spaceship`, `ground`, `gravlev` or `boat` (key and label are the type).
    /// Starts and ends with the `vehicle` interval. History from before it was recorded has none until it is backfilled.
    pub const VEHICLE_TYPE: &str = "vehicle_type";
    pub const SHARD: &str = "shard";
    /// `on_foot`, `eva` or `seated`.
    pub const LOCOMOTION: &str = "locomotion";
    /// `landed` or `flying`, while seated in a vehicle that reports its flight state.
    pub const FLIGHT: &str = "flight";
    /// Crime stat level (only while above 0).
    pub const CRIME: &str = "crime";
    pub const GAME_MODE: &str = "game_mode";
    /// The game menu is open.
    pub const MENU: &str = "menu";

    /// Kinds derived from the telemetry stream (everything except `running`).
    pub fn stream() -> impl Iterator<Item = &'static str> {
        STREAM.into_iter().chain(VEHICLE_STATES).chain(ACTOR_STATES).chain(DEVICE_STATES)
    }

    const STREAM: [&str; 30] = [
        IN_GAME, OPERATOR_MODE, QUANTUM, GAME_STATE, LOCATION, VEHICLE, VEHICLE_TYPE, SHARD, LOCOMOTION, FLIGHT, CRIME, GAME_MODE,
        MENU, BOOST, WEAPONS_POWERED, SHIELDS_POWERED, WEAPON_PRESET, GIMBALS_LOCKED, STAGGERED_FIRE, IFCS_DECOUPLED,
        IFCS_ESP, IFCS_SPEED_LIMITER, IFCS_CRUISE, IFCS_G_SAFE, IFCS_GRAVITY_COMP, HUNGRY, THIRSTY, INTOXICATED,
        LOW_OXYGEN, NO_ATMOSPHERE,
    ];

    // Cockpit and systems states. A flag has the key `on`; the others use the game's state name as the key.
    /// Ship lights are on.
    pub const LIGHTS: &str = "lights";
    /// Light amplification (LAMP) on the canopy and cockpit windows is on.
    pub const LAMP: &str = "lamp";
    /// Light amplification while in a turret.
    pub const LAMP_TURRET: &str = "lamp_turret";
    /// `retracted`, `deploying`, `deployed` or `retracting`.
    pub const GEAR: &str = "gear";
    pub const VTOL: &str = "vtol";
    pub const TRANSFORM: &str = "transform";
    /// Door state, e.g. `opened_unlocked`.
    pub const DOORS: &str = "doors";
    /// Cockpit warning panel, one kind per annunciator: `nominal`, `off`, `minor_on`, `minor_flashing`,
    /// `major_on` or `major_flashing`.
    pub const ANN_PWR: &str = "ann_pwr";
    pub const ANN_WPN: &str = "ann_wpn";
    pub const ANN_THR: &str = "ann_thr";
    pub const ANN_SHLD: &str = "ann_shld";
    pub const ANN_COOL: &str = "ann_cool";
    pub const ANN_QDRV: &str = "ann_qdrv";
    /// Radar / sensors status (not a lock warning).
    pub const ANN_RADR: &str = "ann_radr";
    pub const ANN_PROX: &str = "ann_prox";
    /// Incoming projectile hit.
    pub const ANN_HIT: &str = "ann_hit";
    /// Incoming missile warning.
    pub const ANN_MISL: &str = "ann_misl";
    /// Ship systems that are powered.
    pub const POWER_PLANTS: &str = "power_plants";
    pub const POWER_ENGINES: &str = "power_engines";
    pub const POWER_COOLERS: &str = "power_coolers";
    pub const POWER_LIFE_SUPPORT: &str = "power_life_support";
    pub const POWER_GRAVITY: &str = "power_gravity";
    pub const POWER_SENSORS: &str = "power_sensors";
    pub const POWER_SHIELD_EMITTERS: &str = "power_shield_emitters";
    /// Remaining IFCS and HUD settings that are on.
    pub const IFCS_PROXIMITY: &str = "ifcs_proximity";
    pub const IFCS_PROXIMITY_LANDING: &str = "ifcs_proximity_landing";
    pub const IFCS_STABILITY: &str = "ifcs_stability";
    pub const IFCS_CORE: &str = "ifcs_core";
    pub const IFCS_WIND_COMP: &str = "ifcs_wind_comp";
    pub const IFCS_COMMAND: &str = "ifcs_command";
    pub const SPACEBRAKE_BOOST: &str = "spacebrake_boost";
    pub const G_SAFE_OFF_BY_BOOST: &str = "g_safe_off_by_boost";
    pub const HUD_ADVANCED_SCM: &str = "hud_advanced_scm";
    pub const HUD_ADVANCED_NAV: &str = "hud_advanced_nav";
    pub const HUD_LABELS: &str = "hud_labels";
    pub const COURSE_PREDICTION: &str = "course_prediction";
    /// The thruster boost reserves are critically low.
    pub const BOOST_CRITICAL: &str = "boost_critical";
    /// The ship is still spooling into its master mode.
    pub const MASTER_SPOOLING: &str = "master_spooling";
    /// In an armistice zone.
    pub const ARMISTICE: &str = "armistice";
    /// The jurisdiction the player is in (key and label are its name).
    pub const JURISDICTION: &str = "jurisdiction";
    /// The seat the player is in (key and label are its name).
    pub const SEAT: &str = "seat";
    /// Weapons are firing (force-feedback gunfire above zero).
    pub const FIRING: &str = "firing";
    /// The stick shaker is warning of a stall or dangerous flight condition.
    pub const STICK_SHAKER: &str = "stick_shaker";

    /// Kinds set from the vehicle the player is seated in; they end when the player leaves the seat.
    pub const VEHICLE_STATES: [&str; 37] = [
        LIGHTS, LAMP, GEAR, VTOL, TRANSFORM, DOORS, ANN_PWR, ANN_WPN, ANN_THR, ANN_SHLD, ANN_COOL, ANN_QDRV, ANN_RADR,
        ANN_PROX, ANN_HIT, ANN_MISL, POWER_PLANTS, POWER_ENGINES, POWER_COOLERS, POWER_LIFE_SUPPORT, POWER_GRAVITY,
        POWER_SENSORS, POWER_SHIELD_EMITTERS, IFCS_PROXIMITY, IFCS_PROXIMITY_LANDING, IFCS_STABILITY, IFCS_CORE,
        IFCS_WIND_COMP, IFCS_COMMAND, SPACEBRAKE_BOOST, G_SAFE_OFF_BY_BOOST, HUD_ADVANCED_SCM, HUD_ADVANCED_NAV,
        HUD_LABELS, COURSE_PREDICTION, BOOST_CRITICAL, MASTER_SPOOLING,
    ];
    /// Kinds set from the actor frame.
    pub const ACTOR_STATES: [&str; 3] = [ARMISTICE, JURISDICTION, SEAT];
    /// Kinds set from the turret and force-feedback frames.
    pub const DEVICE_STATES: [&str; 3] = [LAMP_TURRET, FIRING, STICK_SHAKER];
    /// The annunciators, as (name, interval kind).
    pub const ANNUNCIATORS: [(&str, &str); 10] = [
        ("pwr", ANN_PWR),
        ("wpn", ANN_WPN),
        ("thr", ANN_THR),
        ("shld", ANN_SHLD),
        ("cool", ANN_COOL),
        ("qdrv", ANN_QDRV),
        ("radr", ANN_RADR),
        ("prox", ANN_PROX),
        ("hit", ANN_HIT),
        ("misl", ANN_MISL),
    ];

    /// Thrusters boosting.
    pub const BOOST: &str = "boost";
    /// The ship's weapons are powered.
    pub const WEAPONS_POWERED: &str = "weapons_powered";
    /// The ship's shield generators are powered.
    pub const SHIELDS_POWERED: &str = "shields_powered";
    /// The selected weapon preset (key and label are the preset name).
    pub const WEAPON_PRESET: &str = "weapon_preset";
    pub const GIMBALS_LOCKED: &str = "gimbals_locked";
    pub const STAGGERED_FIRE: &str = "staggered_fire";
    /// IFCS settings that are on (decoupled = coupled mode off).
    pub const IFCS_DECOUPLED: &str = "ifcs_decoupled";
    pub const IFCS_ESP: &str = "ifcs_esp";
    pub const IFCS_SPEED_LIMITER: &str = "ifcs_speed_limiter";
    pub const IFCS_CRUISE: &str = "ifcs_cruise";
    pub const IFCS_G_SAFE: &str = "ifcs_g_safe";
    pub const IFCS_GRAVITY_COMP: &str = "ifcs_gravity_comp";
    /// Survival conditions: hunger or thirst low, intoxicated, oxygen low, or no breathable atmosphere.
    pub const HUNGRY: &str = "hungry";
    pub const THIRSTY: &str = "thirsty";
    pub const INTOXICATED: &str = "intoxicated";
    pub const LOW_OXYGEN: &str = "low_oxygen";
    pub const NO_ATMOSPHERE: &str = "no_atmosphere";

    /// Kinds that are on/off flags rather than named states.
    pub const IFCS: [&str; 6] = [IFCS_DECOUPLED, IFCS_ESP, IFCS_SPEED_LIMITER, IFCS_CRUISE, IFCS_G_SAFE, IFCS_GRAVITY_COMP];
    pub const CONDITIONS: [&str; 5] = [HUNGRY, THIRSTY, INTOXICATED, LOW_OXYGEN, NO_ATMOSPHERE];
}

/// Separates path segments inside a location key or label.
pub const PATH_SEPARATOR: char = '\u{1f}';

/// How long a stream gap may last before open intervals are closed at the last frame.
pub const CARRY_MS: i64 = 30_000;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContractObs {
    pub id: String,
    pub title: String,
    pub giver_name: String,
    pub objectives_completed: u32,
    pub objectives_total: u32,
    /// Expiry (unix ms); 0 when the contract has none.
    pub ends_at_ms: i64,
}

/// Survival readings from the actor frame. Fractions are 0–1; `None` when the game sent no gauge.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SurvivalObs {
    pub hunger: Option<f32>,
    pub thirst: Option<f32>,
    pub oxygen: Option<f32>,
    /// 0 when not reported.
    pub heart_rate: f32,
    pub intoxication: i32,
    /// `None` when the frame has no environment data.
    pub breathable: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct ActorObs {
    pub player: String,
    /// Lower-case, e.g. `flight`, `mining`.
    pub operator_mode: Option<String>,
    /// Lower-case: `pilot`, `gunner`, `crew`.
    pub crew_role: Option<String>,
    /// Outermost first.
    pub location: Vec<Place>,
    pub contract: Option<ContractObs>,
    /// Lower-case: `on_foot`, `eva`, `seated`.
    pub locomotion: Option<String>,
    /// Crime stat level; 0 = clean.
    pub crime_stat: u32,
    /// aUEC balance; `None` when the frame carries no actor state.
    pub uec_balance: Option<i64>,
    pub survival: Option<SurvivalObs>,
    /// Interval states from the actor frame, as (kind, state): armistice zone, jurisdiction and seat.
    pub states: Vec<(&'static str, String)>,
    /// Continuous readings (body temperature, gravity, ...), as (metric, value).
    pub metrics: Vec<(&'static str, f64)>,
}

#[derive(Debug, Clone, Default)]
pub struct VehicleObs {
    /// Raw name including the entity-id suffix, e.g. `DRAK_Clipper_932106873742`.
    pub name: String,
    pub class_name: String,
    /// Lower-case: `spaceship`, `ground`, `gravlev` or `boat`; `None` when the game doesn't say.
    pub vehicle_type: Option<String>,
    /// Lower-case: `idle`, `aligning`, `traveling`, ...
    pub quantum_state: Option<String>,
    /// `None` when the vehicle reports no flight state.
    pub landed: Option<bool>,
    /// Reported speed (assumed m/s); `None` when absent.
    pub speed: Option<f32>,
    /// Current G load.
    pub g_force: Option<f32>,
    /// Hull 0–1; `None` when 0 or absent (proto3 cannot tell them apart).
    pub hull: Option<f32>,
    /// Shield level 0–1; 0 when collapsed or absent.
    pub shield_level: f32,
    /// Lower-case: `navigation`, `scm`, `stealth`.
    pub master_mode: Option<String>,
    pub quantum_destination: Option<String>,
    pub quantum_remaining_m: f64,
    /// Fuel as reported (game units); `None` when the vehicle reports no flight instruments.
    pub hydrogen_fuel: Option<f32>,
    pub quantum_fuel: Option<f32>,
    /// Metres; `None` when not applicable (the game sends FLT_MAX).
    pub altitude: Option<f32>,
    pub boosting: bool,
    pub powerplants_on: Option<bool>,
    pub weapons_powered: Option<bool>,
    pub shields_powered: Option<bool>,
    /// IFCS settings the game reported, as (interval kind, on).
    pub ifcs: Vec<(&'static str, bool)>,
    /// Cockpit and systems states the game reported, as (interval kind, state): `on` for flags, the state name
    /// otherwise. Only the states the vehicle has are listed.
    pub states: Vec<(&'static str, String)>,
    /// Shield level per face (front, back, left, right for four; front, back for two; one for a bubble), 0-1.
    pub shield_faces: Vec<f32>,
    /// Continuous readings (vertical speed, atmospheric density, boost, shield faces, ...), as (metric, value).
    pub metrics: Vec<(String, f64)>,
}

/// Force-feedback intensities (0-1) from the force-feedback frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FeedbackObs {
    pub gunfire: f32,
    pub stick_shaker: f32,
}

/// What the shield faces are called for a ship with `count` of them.
pub fn shield_face_name(index: usize, count: usize) -> String {
    match (count, index) {
        (1, _) => "bubble".into(),
        (2 | 4, 0) => "front".into(),
        (2 | 4, 1) => "back".into(),
        (4, 2) => "left".into(),
        (4, 3) => "right".into(),
        _ => format!("face{index}"),
    }
}

/// Weapon settings from the weapons frame, which only arrives while seated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeaponsObs {
    pub preset: Option<String>,
    pub gimbals_locked: bool,
    pub staggered_fire: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShardObs {
    pub id: String,
    pub name: String,
}

/// Where each client frame-rate band starts. A band runs up to the next start and the last has no upper end. In-game
/// time is stored per band, so a threshold can only be asked about when it is one of these. Each has a `cfps_ms_<start>`
/// column in `samples`: adding or moving one needs a schema change.
pub const FPS_BANDS: [u32; 15] = [0, 15, 20, 30, 40, 45, 50, 60, 75, 90, 100, 120, 144, 165, 240];

/// Index into [`FPS_BANDS`] of the band `fps` falls in.
pub fn fps_band(fps: f32) -> usize {
    FPS_BANDS.iter().rposition(|start| f64::from(fps) >= f64::from(*start)).unwrap_or(0)
}

/// Server and network performance from the game's debug info.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerfObs {
    /// 0 when not reported.
    pub server_fps: f32,
    /// 0 when not reported.
    pub ping_ms: f32,
    pub loss_pct: f32,
    /// The server's hitch counter (cumulative).
    pub hitches: u32,
    /// The game client's own frame rate and timings; 0 when not reported.
    pub client_fps: f32,
    pub frame_ms: f32,
    pub main_ms: f32,
    pub render_ms: f32,
    pub gpu_ms: f32,
    pub vram_used_mb: u32,
    pub vram_budget_mb: u32,
}

#[derive(Debug, Clone, Default)]
pub struct GameObs {
    /// Lower-case: `front_end`, `loading`, `in_game`.
    pub state: Option<String>,
    /// `None` when the frame carries no debug info: the previous shard is kept.
    pub shard: Option<ShardObs>,
    pub game_mode: Option<String>,
    pub menu_open: Option<bool>,
    /// `None` when the frame carries no debug info.
    pub perf: Option<PerfObs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Downed,
    Dead,
    Respawn,
    /// aUEC balance change: `value` is the delta, `detail` the new balance.
    Uec,
    /// A completed quantum jump: `value` is the distance in metres, `detail` the destination.
    Jump,
    /// The powerplants were switched off while seated in the same ship.
    PowerOff,
    /// The shield generators were switched off in SCM mode (NAV unpowers them on purpose).
    ShieldsOff,
    /// The weapons were switched off in SCM mode.
    WeaponsOff,
    /// A cockpit annunciator went to minor or major (or from minor to major): `detail` is `<name>:<severity>`,
    /// e.g. `misl:major`.
    Warning,
    /// The landing gear started to deploy.
    GearDeploy,
    /// The landing gear started to retract.
    GearRetract,
    /// Hull damage: `value` is the permille of hull lost; drops less than a second apart are one hit and `detail`
    /// has how many frames it spanned.
    HullHit,
    /// A shield face lost level: `value` is the permille lost, `detail` the face; counted in SCM only.
    ShieldHit,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::Downed => "downed",
            EventKind::Dead => "dead",
            EventKind::Respawn => "respawn",
            EventKind::Uec => "uec",
            EventKind::Jump => "jump",
            EventKind::PowerOff => "power_off",
            EventKind::ShieldsOff => "shields_off",
            EventKind::WeaponsOff => "weapons_off",
            EventKind::Warning => "warning",
            EventKind::GearDeploy => "gear_deploy",
            EventKind::GearRetract => "gear_retract",
            EventKind::HullHit => "hull_hit",
            EventKind::ShieldHit => "shield_hit",
        }
    }
}

/// One telemetry message. As on the wire, `actor` defines presence: when it is present and `vehicle`
/// is not, the player is not seated.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub actor: Option<ActorObs>,
    pub vehicle: Option<VehicleObs>,
    pub game: Option<GameObs>,
    pub events: Vec<EventKind>,
    /// Remaining countermeasures per type (`decoy`, `noise`); `None` when the frame has no weapons data.
    pub countermeasures: Option<Vec<(String, u32)>>,
    /// `None` when the frame has no weapons data.
    pub weapons: Option<WeaponsObs>,
    /// Light amplification in a turret; `None` when the frame has no turret data.
    pub turret_lamp: Option<bool>,
    /// `None` when the frame has no force-feedback data.
    pub feedback: Option<FeedbackObs>,
}

/// `VEHICLE_MASTER_MODE_SCM` with prefix `VEHICLE_MASTER_MODE_` becomes `scm`; `UNSPECIFIED` becomes `None`.
pub fn short_enum(name: &str, prefix: &str) -> Option<String> {
    let rest = name.strip_prefix(prefix)?;
    (rest != "UNSPECIFIED").then(|| rest.to_ascii_lowercase())
}

/// Removes a trailing `_<digits>` entity id.
pub fn strip_entity_id(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((head, tail)) if !head.is_empty() && !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => name,
    }
}

/// The vehicle class: the reported class name, or the raw name without its entity id.
pub fn vehicle_class(v: &VehicleObs) -> String {
    if v.class_name.trim().is_empty() { strip_entity_id(&v.name).to_string() } else { v.class_name.clone() }
}

/// `DRAK_Clipper` becomes `DRAK Clipper`.
pub fn vehicle_label(class: &str) -> String {
    class.replace('_', " ")
}
