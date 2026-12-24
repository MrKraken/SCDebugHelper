//! The interval tracker: turns observations into state intervals and discrete events.
//!
//! Pure apart from the [`Sink`] it writes to; all times are passed in (UTC unix milliseconds).

use crate::model::{
    ActorObs, CARRY_MS, ContractObs, EventKind, FPS_BANDS, Frame, PATH_SEPARATOR, PerfObs, Place, SurvivalObs, VehicleObs,
    WeaponsObs, fps_band, kind, shield_face_name, vehicle_class, vehicle_label,
};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct IntervalRow {
    pub kind: &'static str,
    pub key: String,
    pub label: String,
    pub detail: Option<String>,
    pub player: Option<String>,
    pub channel: Option<String>,
    /// Build branch from `build_manifest.id` (e.g. `sc-alpha-5.0.0`).
    pub branch: Option<String>,
    /// `RequestedP4ChangeNum` from `build_manifest.id`.
    pub p4_change: Option<String>,
    pub start_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub kind: EventKind,
    pub at_ms: i64,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    /// Location labels joined with ` > `.
    pub location: Option<String>,
    pub vehicle: Option<String>,
    pub shard_id: Option<String>,
    pub shard_name: Option<String>,
    /// Numeric payload for events that carry one (aUEC delta, jump distance in metres).
    pub value: Option<i64>,
    /// Text payload (new balance, destination).
    pub detail: Option<String>,
}

/// One per-minute aggregate of sampled values, for one player, shard and vehicle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SampleRow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub shard_id: Option<String>,
    pub shard_name: Option<String>,
    pub vehicle: Option<String>,
    pub distance_m: f64,
    pub max_speed: f64,
    pub max_g: f64,
    pub fps_sum: f64,
    pub fps_n: i64,
    pub fps_min: Option<f64>,
    pub ping_sum: f64,
    pub ping_n: i64,
    pub ping_max: f64,
    pub loss_sum: f64,
    pub loss_n: i64,
    pub loss_max: f64,
    pub hitches: i64,
    /// Hull lost, in permille of full health.
    pub hull_lost: i64,
    pub shield_collapses: i64,
    pub decoys_used: i64,
    pub noise_used: i64,
    /// Fuel burned, in the game's units. Refuelling is not subtracted.
    pub hydrogen_used: f64,
    pub quantum_fuel_used: f64,
    /// Sum and count of speeds above [`MOVING_SPEED`], for the average speed while moving.
    pub speed_sum: f64,
    pub speed_n: i64,
    pub max_altitude: f64,
    pub heart_sum: f64,
    pub heart_n: i64,
    pub max_heart: f64,
    /// Frames with client performance figures, and their sums and extremes.
    pub cperf_n: i64,
    pub cfps_sum: f64,
    pub cfps_min: Option<f64>,
    /// In-game milliseconds in each of [`FPS_BANDS`].
    pub cfps_ms: [i64; FPS_BANDS.len()],
    pub frame_ms_sum: f64,
    pub frame_ms_max: f64,
    pub main_ms_sum: f64,
    pub render_ms_sum: f64,
    pub gpu_ms_sum: f64,
    pub vram_max_mb: f64,
    pub vram_budget_mb: f64,
}

/// One stint of the telemetry tracking a contract: from when it became the tracked contract until it stopped being
/// tracked, the stream ended or the shard changed. The game reuses contract ids, so a contract id says nothing about
/// which mission this was; [`crate::missions::link_tracks`] matches stints to Game.log missions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackRow {
    pub contract_id: String,
    pub title: String,
    pub giver_name: String,
    pub objectives_completed: u32,
    pub objectives_total: u32,
    pub ends_at_ms: i64,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub shard_id: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// Where the player is and what they are in, for tagging Game.log events with the telemetry's view of the moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LogContext {
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    /// Location labels joined with ` > `.
    pub location: Option<String>,
    pub vehicle: Option<String>,
    pub shard_id: Option<String>,
    pub shard_name: Option<String>,
}

/// One per-minute aggregate of a continuous reading (body temperature, gravity, shield face level, ...).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MetricRow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub metric: String,
    /// The vehicle class for readings from a ship; `None` for the player's own.
    pub vehicle: Option<String>,
    pub n: i64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
}

/// Where the tracker writes. Failures are the sink's to log; the tracker keeps going.
pub trait Sink {
    /// Inserts the metric aggregate (`id` is `None`) or updates it; returns its row id when stored.
    fn write_metric(&mut self, _id: Option<i64>, _row: &MetricRow, _open: bool) -> Option<i64> {
        None
    }

    /// Opens an interval whose end equals its start; returns its row id when stored.
    fn open_interval(&mut self, row: &IntervalRow) -> Option<i64>;
    fn update_interval(&mut self, id: i64, end_ms: i64, open: bool);
    fn record_event(&mut self, event: &EventRow);
    /// Inserts the sample (`id` is `None`) or updates it; returns its row id when stored.
    fn write_sample(&mut self, id: Option<i64>, sample: &SampleRow, open: bool) -> Option<i64>;
    /// Inserts a contract tracking stint (`id` is `None`) or updates it; returns its row id when stored.
    fn write_track(&mut self, id: Option<i64>, track: &TrackRow, open: bool) -> Option<i64>;
}

/// The running game process as seen by the process watcher.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameProcess {
    pub channel: Option<String>,
    /// `Data.Branch` from the install's `build_manifest.id`.
    pub branch: Option<String>,
    /// `Data.RequestedP4ChangeNum` from the install's `build_manifest.id`.
    pub p4_change: Option<String>,
    /// The install's `Game.log`, next to `Bin64`.
    pub game_log: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
struct Value {
    key: String,
    label: String,
    detail: Option<String>,
}

impl Value {
    fn simple(key: &str, label: &str) -> Self {
        Self { key: key.to_string(), label: label.to_string(), detail: None }
    }
}

struct Open {
    value: Value,
    start_ms: i64,
    id: Option<i64>,
}

/// Longest frame gap that counts towards distance flown and time at a frame rate.
const MAX_DT_MS: i64 = 1_000;
const SAMPLE_MS: i64 = 60_000;
/// Speeds above this are treated as bad data.
const MAX_SPEED: f32 = 3.0e8;

/// Speeds above this (m/s) count towards the average speed while moving.
const MOVING_SPEED: f32 = 1.0;
/// A hunger, thirst or oxygen gauge below this fraction is a condition; it ends again at [`CONDITION_END`].
const CONDITION_START: f32 = 0.25;
const CONDITION_END: f32 = 0.30;

type Context = (Option<String>, Option<String>, Option<(String, String)>);

struct Jump {
    start_ms: i64,
    distance_m: f64,
    destination: Option<String>,
    context: Context,
}

/// Previous readings of the vehicle the player is seated in, to turn levels into damage, fuel use and switch-offs.
struct CombatBase {
    vehicle: String,
    hull: Option<f32>,
    shields: f32,
    countermeasures: HashMap<String, u32>,
    hydrogen: Option<f32>,
    quantum_fuel: Option<f32>,
    powerplants: Option<bool>,
    weapons: Option<bool>,
    shield_generators: Option<bool>,
    /// The previous frame was in SCM mode.
    scm: bool,
    /// Shield level per face on the previous frame.
    faces: Vec<f32>,
}

/// The contract being tracked right now and the stint it belongs to.
struct Tracked {
    obs: ContractObs,
    start_ms: i64,
    shard: Option<String>,
    id: Option<i64>,
}

struct CurrentSample {
    row: SampleRow,
    id: Option<i64>,
    dirty: bool,
}

struct MetricAgg {
    row: MetricRow,
    id: Option<i64>,
    dirty: bool,
}

/// Hull or shield-face damage that is still arriving; drops less than [`HIT_DEBOUNCE_MS`] apart are one hit.
struct PendingHit {
    first_at: i64,
    last_at: i64,
    permille: i64,
    frames: u32,
    context: Context,
}

/// Drops in hull or a shield face closer together than this are one hit.
const HIT_DEBOUNCE_MS: i64 = 1_000;
/// Gunfire and the stick shaker are on/off per frame; they count as on this long after the last frame that had them.
const DEVICE_HOLD_MS: i64 = 500;

/// What a frame added to the current sample.
#[derive(Default)]
struct SampleDelta {
    distance_m: f64,
    speed: f64,
    g: f64,
    hull_lost: i64,
    collapses: i64,
    decoys: i64,
    noise: i64,
    perf: Option<PerfObs>,
    /// In-game time the client frame rate in `perf` stands for.
    fps_ms: i64,
    hitches: i64,
    hydrogen_used: f64,
    quantum_fuel_used: f64,
    altitude: f64,
    heart_rate: Option<f64>,
}

pub struct Tracker<S: Sink> {
    sink: S,
    open: HashMap<&'static str, Open>,
    want: HashMap<&'static str, Value>,
    player: Option<String>,
    channel: Option<String>,
    branch: Option<String>,
    p4_change: Option<String>,
    role: Option<String>,
    game_state: Option<String>,
    shard: Option<(String, String)>,
    actor_seen: bool,
    contract: Option<Tracked>,
    location_label: Option<String>,
    vehicle_name: Option<String>,
    last_frame_ms: Option<i64>,
    lost_since: Option<i64>,
    uec_last: Option<i64>,
    jump: Option<Jump>,
    combat: Option<CombatBase>,
    last_hitches: Option<u32>,
    /// When the client frame rate was last read in game; `None` when the last reading was not in game.
    last_fps_ms: Option<i64>,
    sample: Option<CurrentSample>,
    /// The previous state of the warning panel and landing gear, to tell when one changes.
    states_prev: HashMap<&'static str, String>,
    pending_hits: HashMap<String, PendingHit>,
    metrics: HashMap<(String, Option<String>), MetricAgg>,
    firing_until: i64,
    shaker_until: i64,
}

fn place_path(places: &[Place], pick: impl Fn(&Place) -> &str) -> String {
    places.iter().map(pick).collect::<Vec<_>>().join(&PATH_SEPARATOR.to_string())
}

/// The interval value for a cockpit or systems state: a flag (`on`) is labelled with its kind, a named state with its name.
fn state_value(kind: &str, state: &str) -> Value {
    let label = if state == "on" { kind.replace('_', " ") } else { state.replace('_', " ") };
    Value::simple(state, &label)
}

/// `minor` or `major` for an annunciator state in alert, else `None`.
fn alert_severity(state: &str) -> Option<&'static str> {
    if state.starts_with("minor") {
        Some("minor")
    } else if state.starts_with("major") {
        Some("major")
    } else {
        None
    }
}

impl<S: Sink> Tracker<S> {
    pub fn new(sink: S) -> Self {
        Self {
            sink,
            open: HashMap::new(),
            want: HashMap::new(),
            player: None,
            channel: None,
            branch: None,
            p4_change: None,
            role: None,
            game_state: None,
            shard: None,
            actor_seen: false,
            contract: None,
            location_label: None,
            vehicle_name: None,
            last_frame_ms: None,
            lost_since: None,
            uec_last: None,
            jump: None,
            combat: None,
            last_hitches: None,
            last_fps_ms: None,
            sample: None,
            states_prev: HashMap::new(),
            pending_hits: HashMap::new(),
            metrics: HashMap::new(),
            firing_until: 0,
            shaker_until: 0,
        }
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    /// Drops all state without writing (used when another instance takes over recording).
    pub fn forget(&mut self) {
        self.open.clear();
        self.clear_stream_context();
        self.player = None;
        self.channel = None;
        self.branch = None;
        self.p4_change = None;
    }

    pub fn is_open(&self, kind: &str) -> bool {
        self.open.contains_key(kind)
    }

    /// What the telemetry currently says about the player. Location, vehicle and shard are only meaningful while
    /// the stream is live.
    pub fn log_context(&self) -> LogContext {
        LogContext {
            player: self.player.clone(),
            channel: self.channel.clone(),
            branch: self.branch.clone(),
            p4_change: self.p4_change.clone(),
            location: self.location_label.clone(),
            vehicle: self.vehicle_name.clone(),
            shard_id: self.shard.as_ref().map(|s| s.0.clone()),
            shard_name: self.shard.as_ref().map(|s| s.1.clone()),
        }
    }

    pub fn apply(&mut self, at: i64, frame: &Frame) {
        if let Some(lost) = self.lost_since.take() {
            if at - lost > CARRY_MS {
                self.expire_stream(lost);
            }
        }

        // Events describe the moment before this frame's state changes.
        let context = (self.location_label.clone(), self.vehicle_name.clone(), self.shard.clone());

        if let Some(actor) = &frame.actor {
            self.apply_actor(at, actor, &context);
            self.set_vehicle(frame.vehicle.as_ref());
            self.set_weapons(frame.weapons.as_ref());
            self.set_devices(at, frame);
        } else if frame.vehicle.is_some() || frame.weapons.is_some() {
            self.set_vehicle(frame.vehicle.as_ref());
            self.set_weapons(frame.weapons.as_ref());
            self.set_devices(at, frame);
        }
        if let Some(game) = &frame.game {
            self.game_state = game.state.clone();
            match &self.game_state {
                Some(s) => self.want.insert(kind::GAME_STATE, Value::simple(s, &s.replace('_', " "))),
                None => self.want.remove(kind::GAME_STATE),
            };
            match game.game_mode.as_deref().filter(|m| !m.is_empty()) {
                Some(m) => self.want.insert(kind::GAME_MODE, Value::simple(m, m)),
                None => self.want.remove(kind::GAME_MODE),
            };
            match game.menu_open {
                Some(true) => self.want.insert(kind::MENU, Value::simple("open", "Menu open")),
                _ => self.want.remove(kind::MENU),
            };
            if let Some(shard) = &game.shard {
                let next = (!shard.id.is_empty()).then(|| (shard.id.clone(), shard.name.clone()));
                let moved = next.as_ref().map(|s| &s.0) != self.shard.as_ref().map(|s| &s.0);
                if moved {
                    self.last_hitches = None;
                }
                let next_id = next.as_ref().map(|s| s.0.clone());
                self.shard = next;
                // A stint is on one shard: moving shard can end the mission, so the tracking after it is another stint.
                // A stint that started before the shard was known just learns it.
                if moved {
                    match self.contract.as_mut() {
                        Some(t) if t.shard.is_none() => t.shard = next_id,
                        Some(t) => {
                            let obs = t.obs.clone();
                            self.end_track(at);
                            self.start_track(obs, at);
                        }
                        None => {}
                    }
                }
                match &self.shard {
                    Some((id, name)) => {
                        let label = if name.is_empty() { id.clone() } else { name.clone() };
                        self.want.insert(kind::SHARD, Value { key: id.clone(), label, detail: None })
                    }
                    None => self.want.remove(kind::SHARD),
                };
            }
        }

        let in_game = match &self.game_state {
            Some(s) => s == "in_game",
            None => self.actor_seen,
        };
        if in_game {
            self.want.insert(kind::IN_GAME, Value::simple("in_game", "In game"));
        } else {
            self.want.remove(kind::IN_GAME);
        }
        self.sync(at);
        self.observe_extras(at, frame, in_game, &context);

        for event in &frame.events {
            self.sink.record_event(&EventRow {
                kind: *event,
                at_ms: at,
                player: self.player.clone(),
                channel: self.channel.clone(),
                branch: self.branch.clone(),
                p4_change: self.p4_change.clone(),
                location: context.0.clone(),
                vehicle: context.1.clone(),
                shard_id: context.2.as_ref().map(|s| s.0.clone()),
                shard_name: context.2.as_ref().map(|s| s.1.clone()),
                value: None,
                detail: None,
            });
        }
        self.last_frame_ms = Some(at);
    }

    fn apply_actor(&mut self, at: i64, actor: &ActorObs, context: &Context) {
        self.actor_seen = true;
        if !actor.player.is_empty() && self.player.as_deref() != Some(actor.player.as_str()) {
            if self.player.is_some() {
                self.close_stream(at);
                self.reset_extras();
            }
            self.player = Some(actor.player.clone());
        }
        self.role = actor.crew_role.clone();

        match &actor.locomotion {
            Some(l) => self.want.insert(kind::LOCOMOTION, Value::simple(l, &l.replace('_', " "))),
            None => self.want.remove(kind::LOCOMOTION),
        };
        if actor.crime_stat > 0 {
            let level = actor.crime_stat.to_string();
            self.want.insert(kind::CRIME, Value::simple(&level, &format!("level {level}")));
        } else {
            self.want.remove(kind::CRIME);
        }
        if let Some(balance) = actor.uec_balance {
            self.observe_balance(at, balance, context);
        }

        match &actor.operator_mode {
            Some(m) => self.want.insert(kind::OPERATOR_MODE, Value::simple(m, &m.replace('_', " "))),
            None => self.want.remove(kind::OPERATOR_MODE),
        };

        if actor.location.is_empty() {
            self.want.remove(kind::LOCATION);
            self.location_label = None;
        } else {
            let key = place_path(&actor.location, |p| &p.id);
            let label = place_path(&actor.location, |p| if p.name.is_empty() { &p.id } else { &p.name });
            self.location_label = Some(label.replace(PATH_SEPARATOR, " > "));
            self.want.insert(kind::LOCATION, Value { key, label, detail: None });
        }
        for k in kind::ACTOR_STATES {
            self.want.remove(k);
        }
        for (k, state) in &actor.states {
            self.want.insert(k, state_value(k, state));
        }

        // Untracking, tracking another contract and tracking this one again are separate stints. How the contract
        // ended is Game.log's to say: the telemetry has no completion event.
        let contract = actor.contract.clone().filter(|c| !c.id.is_empty());
        match (&mut self.contract, contract) {
            (Some(current), Some(next)) if current.obs.id == next.id => current.obs = next,
            (_, next) => {
                self.end_track(at);
                if let Some(next) = next {
                    self.start_track(next, at);
                }
            }
        }
        self.set_survival(actor.survival.as_ref());
    }

    /// Survival conditions: low hunger, thirst or oxygen (with hysteresis so a gauge hovering at the
    /// threshold doesn't flood the table), intoxication and an unbreathable atmosphere.
    fn set_survival(&mut self, s: Option<&SurvivalObs>) {
        let Some(s) = s else {
            for k in kind::CONDITIONS {
                self.want.remove(k);
            }
            return;
        };
        let low = |want: &HashMap<&'static str, Value>, k: &'static str, fraction: Option<f32>| {
            let limit = if want.contains_key(k) { CONDITION_END } else { CONDITION_START };
            fraction.is_some_and(|f| f < limit)
        };
        let flags = [
            (kind::HUNGRY, low(&self.want, kind::HUNGRY, s.hunger)),
            (kind::THIRSTY, low(&self.want, kind::THIRSTY, s.thirst)),
            (kind::LOW_OXYGEN, low(&self.want, kind::LOW_OXYGEN, s.oxygen)),
            (kind::INTOXICATED, s.intoxication > 0),
            (kind::NO_ATMOSPHERE, s.breathable == Some(false)),
        ];
        for (k, on) in flags {
            if on {
                self.want.insert(k, Value::simple("on", k));
            } else {
                self.want.remove(k);
            }
        }
    }

    /// Light amplification in a turret, gunfire and the stick shaker. The last two flicker frame to frame, so they
    /// stay on for [`DEVICE_HOLD_MS`] after the last frame that had them.
    fn set_devices(&mut self, at: i64, frame: &Frame) {
        for k in kind::DEVICE_STATES {
            self.want.remove(k);
        }
        if frame.turret_lamp == Some(true) {
            self.want.insert(kind::LAMP_TURRET, state_value(kind::LAMP_TURRET, "on"));
        }
        let Some(f) = frame.feedback else { return };
        if f.gunfire > 0.01 {
            self.firing_until = at + DEVICE_HOLD_MS;
        }
        if f.stick_shaker > 0.01 {
            self.shaker_until = at + DEVICE_HOLD_MS;
        }
        if at < self.firing_until {
            self.want.insert(kind::FIRING, state_value(kind::FIRING, "on"));
        }
        if at < self.shaker_until {
            self.want.insert(kind::STICK_SHAKER, state_value(kind::STICK_SHAKER, "on"));
        }
    }

    fn set_weapons(&mut self, weapons: Option<&WeaponsObs>) {
        let Some(w) = weapons else {
            for k in [kind::WEAPON_PRESET, kind::GIMBALS_LOCKED, kind::STAGGERED_FIRE] {
                self.want.remove(k);
            }
            return;
        };
        match w.preset.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => self.want.insert(kind::WEAPON_PRESET, Value::simple(p, p)),
            None => self.want.remove(kind::WEAPON_PRESET),
        };
        for (k, on) in [(kind::GIMBALS_LOCKED, w.gimbals_locked), (kind::STAGGERED_FIRE, w.staggered_fire)] {
            if on {
                self.want.insert(k, Value::simple("on", k));
            } else {
                self.want.remove(k);
            }
        }
    }

    fn set_vehicle(&mut self, vehicle: Option<&VehicleObs>) {
        let Some(v) = vehicle else {
            self.want.remove(kind::VEHICLE);
            self.want.remove(kind::VEHICLE_TYPE);
            self.want.remove(kind::QUANTUM);
            self.want.remove(kind::FLIGHT);
            self.want.remove(kind::BOOST);
            self.want.remove(kind::WEAPONS_POWERED);
            self.want.remove(kind::SHIELDS_POWERED);
            for k in kind::IFCS {
                self.want.remove(k);
            }
            for k in kind::VEHICLE_STATES {
                self.want.remove(k);
            }
            self.vehicle_name = None;
            return;
        };
        for (k, on) in [
            (kind::BOOST, v.boosting),
            (kind::WEAPONS_POWERED, v.weapons_powered == Some(true)),
            (kind::SHIELDS_POWERED, v.shields_powered == Some(true)),
        ] {
            if on {
                self.want.insert(k, Value::simple("on", k));
            } else {
                self.want.remove(k);
            }
        }
        for k in kind::IFCS {
            self.want.remove(k);
        }
        for (k, on) in &v.ifcs {
            if *on {
                self.want.insert(k, Value::simple("on", k));
            }
        }
        for k in kind::VEHICLE_STATES {
            self.want.remove(k);
        }
        for (k, state) in &v.states {
            self.want.insert(k, state_value(k, state));
        }
        match v.landed {
            Some(true) => self.want.insert(kind::FLIGHT, Value::simple("landed", "landed")),
            Some(false) => self.want.insert(kind::FLIGHT, Value::simple("flying", "flying")),
            None => self.want.remove(kind::FLIGHT),
        };
        let class = vehicle_class(v);
        let detail = serde_json::json!({ "class": class, "role": self.role }).to_string();
        self.want.insert(
            kind::VEHICLE,
            Value { key: v.name.clone(), label: vehicle_label(&class), detail: Some(detail) },
        );
        match &v.vehicle_type {
            Some(t) => self.want.insert(kind::VEHICLE_TYPE, Value::simple(t, t)),
            None => self.want.remove(kind::VEHICLE_TYPE),
        };
        self.vehicle_name = Some(v.name.clone());
        match &v.quantum_state {
            Some(q) => self.want.insert(kind::QUANTUM, Value::simple(q, &q.replace('_', " "))),
            None => self.want.remove(kind::QUANTUM),
        };
    }

    fn start_track(&mut self, obs: ContractObs, at: i64) {
        let shard = self.shard.as_ref().map(|s| s.0.clone());
        self.contract = Some(Tracked { obs, start_ms: at, shard, id: None });
        self.write_track(at, true);
    }

    /// Writes the current stint as lasting until `at`.
    fn write_track(&mut self, at: i64, open: bool) {
        let Some(t) = &self.contract else { return };
        let row = TrackRow {
            contract_id: t.obs.id.clone(),
            title: t.obs.title.clone(),
            giver_name: t.obs.giver_name.clone(),
            objectives_completed: t.obs.objectives_completed,
            objectives_total: t.obs.objectives_total,
            ends_at_ms: t.obs.ends_at_ms,
            player: self.player.clone(),
            channel: self.channel.clone(),
            branch: self.branch.clone(),
            p4_change: self.p4_change.clone(),
            shard_id: t.shard.clone(),
            start_ms: t.start_ms,
            end_ms: at.max(t.start_ms),
        };
        let id = self.sink.write_track(t.id, &row, open);
        if let Some(t) = &mut self.contract {
            t.id = id;
        }
    }

    /// Closes the current stint at `at`.
    fn end_track(&mut self, at: i64) {
        self.write_track(at, false);
        self.contract = None;
    }

    /// Reconciles every stream-derived interval with the wanted values.
    fn sync(&mut self, at: i64) {
        for k in kind::stream() {
            let want = self.want.get(k).cloned();
            self.set_value(k, want, at);
        }
    }

    fn set_value(&mut self, kind: &'static str, want: Option<Value>, at: i64) {
        if let (Some(open), Some(w)) = (self.open.get(kind), &want) {
            if &open.value == w {
                return;
            }
        }
        self.close(kind, at);
        if let Some(value) = want {
            let row = IntervalRow {
                kind,
                key: value.key.clone(),
                label: value.label.clone(),
                detail: value.detail.clone(),
                player: self.player.clone(),
                channel: self.channel.clone(),
                branch: self.branch.clone(),
                p4_change: self.p4_change.clone(),
                start_ms: at,
            };
            let id = self.sink.open_interval(&row);
            self.open.insert(kind, Open { value, start_ms: at, id });
        }
    }

    fn close(&mut self, kind: &str, end_ms: i64) {
        if let Some(open) = self.open.remove(kind) {
            if let Some(id) = open.id {
                self.sink.update_interval(id, end_ms.max(open.start_ms), false);
            }
        }
    }

    fn close_stream(&mut self, end_ms: i64) {
        self.flush_extras(end_ms);
        for k in kind::stream() {
            self.close(k, end_ms);
        }
    }

    fn clear_stream_context(&mut self) {
        self.want.clear();
        self.role = None;
        self.game_state = None;
        self.shard = None;
        self.actor_seen = false;
        self.contract = None;
        self.location_label = None;
        self.vehicle_name = None;
        self.last_frame_ms = None;
        self.lost_since = None;
        self.reset_extras();
    }

    /// Forgets the baselines the aUEC, combat, jump and sample tracking compare against, without writing.
    fn reset_extras(&mut self) {
        self.uec_last = None;
        self.jump = None;
        self.combat = None;
        self.last_hitches = None;
        self.last_fps_ms = None;
        self.sample = None;
        self.states_prev.clear();
        self.pending_hits.clear();
        self.metrics.clear();
        self.firing_until = 0;
        self.shaker_until = 0;
    }

    /// Writes what is pending (the open sample, hits still arriving and the minute's readings) at `end_ms`.
    fn flush_extras(&mut self, end_ms: i64) {
        self.flush_hits(end_ms, true);
        self.flush_metrics(end_ms);
        if let Some(mut current) = self.sample.take() {
            current.row.end_ms = current.row.end_ms.min(end_ms).max(current.row.start_ms);
            self.sink.write_sample(current.id, &current.row, false);
        }
    }

    /// Records each aUEC balance change as its own event, with where and in what it happened (the context is the
    /// moment before the frame). The first balance seen is only a baseline.
    fn observe_balance(&mut self, at: i64, balance: i64, context: &Context) {
        let Some(last) = self.uec_last.replace(balance) else { return };
        if last == balance {
            return;
        }
        self.sink.record_event(&EventRow {
            kind: EventKind::Uec,
            at_ms: at,
            player: self.player.clone(),
            channel: self.channel.clone(),
            branch: self.branch.clone(),
            p4_change: self.p4_change.clone(),
            location: context.0.clone(),
            vehicle: context.1.clone(),
            shard_id: context.2.as_ref().map(|s| s.0.clone()),
            shard_name: context.2.as_ref().map(|s| s.1.clone()),
            value: Some(balance - last),
            detail: Some(balance.to_string()),
        });
    }

    /// Combat, jump and sample tracking for one frame.
    fn observe_extras(&mut self, at: i64, frame: &Frame, in_game: bool, context: &Context) {
        self.flush_hits(at, false);
        let dt_ms = self.last_frame_ms.map_or(0, |last| (at - last).clamp(0, MAX_DT_MS));
        let mut delta = SampleDelta::default();
        let seated = frame.vehicle.is_some();
        let presence = frame.actor.is_some() || seated;

        // Baselines belong to one vehicle; leaving the seat or changing vehicle starts over.
        if presence {
            let name = frame.vehicle.as_ref().map(|v| v.name.as_str());
            if name != self.combat.as_ref().map(|c| c.vehicle.as_str()) {
                self.states_prev.clear();
                self.combat = frame.vehicle.as_ref().map(|v| CombatBase {
                    vehicle: v.name.clone(),
                    hull: None,
                    shields: 0.0,
                    countermeasures: HashMap::new(),
                    hydrogen: None,
                    quantum_fuel: None,
                    powerplants: None,
                    weapons: None,
                    shield_generators: None,
                    scm: false,
                    faces: Vec::new(),
                });
            }
        }

        let mut switched_off = Vec::new();
        let mut hits: Vec<(String, i64)> = Vec::new();
        let mut state_events: Vec<(EventKind, Option<String>)> = Vec::new();
        if let (Some(v), Some(base)) = (&frame.vehicle, self.combat.as_mut()) {
            if let Some(hull) = v.hull {
                if let Some(previous) = base.hull.filter(|p| hull < *p) {
                    delta.hull_lost = ((previous - hull) * 1000.0).round() as i64;
                    if delta.hull_lost > 0 {
                        hits.push(("hull".to_string(), delta.hull_lost));
                    }
                }
                base.hull = Some(hull);
            }
            // Navigation mode drains the shields to 0 on purpose, so only a collapse in SCM counts.
            let scm = v.master_mode.as_deref() == Some("scm");
            if scm && base.shields > 0.0 && v.shield_level <= 0.0 {
                delta.collapses = 1;
            }
            base.shields = v.shield_level;
            // A face losing level is a hit, but only in SCM with the shields powered: NAV and switching them off drain them.
            let faces = v.shield_faces.len();
            if scm && base.scm && v.shields_powered != Some(false) && base.faces.len() == faces {
                for (i, (now, before)) in v.shield_faces.iter().zip(&base.faces).enumerate() {
                    let lost = ((before - now) * 1000.0).round() as i64;
                    if lost > 0 {
                        hits.push((format!("shield:{}", shield_face_name(i, faces)), lost));
                    }
                }
            }
            base.faces = v.shield_faces.clone();
            // The warning panel going into alert, and the landing gear starting to move, are counted.
            for (k, state) in &v.states {
                let previous = self.states_prev.insert(k, state.clone());
                let Some(previous) = previous.filter(|p| p != state) else { continue };
                if let Some((name, _)) = kind::ANNUNCIATORS.iter().find(|(_, kk)| kk == k) {
                    if let Some(severity) = alert_severity(state).filter(|s| Some(*s) != alert_severity(&previous)) {
                        state_events.push((EventKind::Warning, Some(format!("{name}:{severity}"))));
                    }
                } else if *k == kind::GEAR {
                    match state.as_str() {
                        "deploying" => state_events.push((EventKind::GearDeploy, None)),
                        "retracting" => state_events.push((EventKind::GearRetract, None)),
                        _ => {}
                    }
                }
            }
            if let Some(list) = &frame.countermeasures {
                for (name, amount) in list {
                    let used = base.countermeasures.insert(name.clone(), *amount).map_or(0, |p| p.saturating_sub(*amount));
                    match name.as_str() {
                        "decoy" => delta.decoys += i64::from(used),
                        "noise" => delta.noise += i64::from(used),
                        _ => {}
                    }
                }
            }
            // Fuel only counts as used when the level drops; refuelling raises it.
            let burned = |slot: &mut Option<f32>, now: Option<f32>| {
                let now = now.filter(|f| f.is_finite() && *f >= 0.0)?;
                slot.replace(now).filter(|previous| *previous > now).map(|previous| f64::from(previous - now))
            };
            delta.hydrogen_used = burned(&mut base.hydrogen, v.hydrogen_fuel).unwrap_or(0.0);
            delta.quantum_fuel_used = burned(&mut base.quantum_fuel, v.quantum_fuel).unwrap_or(0.0);
            // Switching to NAV unpowers the weapons and shields on purpose, so those only count within SCM.
            let off = |slot: &mut Option<bool>, now: Option<bool>| {
                let went_off = now == Some(false) && *slot == Some(true);
                if now.is_some() {
                    *slot = now;
                }
                went_off
            };
            if off(&mut base.powerplants, v.powerplants_on) {
                switched_off.push(EventKind::PowerOff);
            }
            let (was_scm, weapons_off, shields_off) = (
                base.scm,
                off(&mut base.weapons, v.weapons_powered),
                off(&mut base.shield_generators, v.shields_powered),
            );
            if was_scm && scm {
                if shields_off {
                    switched_off.push(EventKind::ShieldsOff);
                }
                if weapons_off {
                    switched_off.push(EventKind::WeaponsOff);
                }
            }
            base.scm = scm;
        }
        for kind in switched_off {
            self.push_event(kind, at, context);
        }
        for (key, permille) in hits {
            self.note_hit(key, at, permille, context);
        }
        for (kind, detail) in state_events {
            self.push_event_with(kind, at, context, None, detail);
        }
        self.observe_metrics(at, frame);

        if let Some(v) = &frame.vehicle {
            let traveling = v.quantum_state.as_deref() == Some("traveling");
            // Quantum travel is reported separately, so it is left out of the top speed and distance flown.
            if !traveling {
                if let Some(speed) = v.speed.filter(|s| s.is_finite() && (0.0..=MAX_SPEED).contains(s)) {
                    delta.speed = f64::from(speed);
                    delta.distance_m = f64::from(speed) * dt_ms as f64 / 1000.0;
                }
                if let Some(g) = v.g_force.filter(|g| g.is_finite()) {
                    delta.g = f64::from(g.abs());
                }
                if let Some(altitude) = v.altitude.filter(|a| a.is_finite() && *a > 0.0) {
                    delta.altitude = f64::from(altitude);
                }
            }
            self.observe_jump(at, v, context);
        } else if presence {
            // Out of the seat mid-jump: the jump never completed.
            self.jump = None;
        }

        if let Some(perf) = frame.game.as_ref().and_then(|g| g.perf) {
            delta.perf = Some(perf);
            if let Some(last) = self.last_hitches.replace(perf.hitches) {
                delta.hitches = i64::from(perf.hitches.saturating_sub(last));
            }
            // A reading stands for the time since the one before it, so the first one in game counts for nothing.
            let previous = std::mem::replace(&mut self.last_fps_ms, (in_game && perf.client_fps > 0.0).then_some(at));
            if let (Some(last), Some(_)) = (previous, self.last_fps_ms) {
                delta.fps_ms = (at - last).clamp(0, MAX_DT_MS);
            }
        }
        delta.heart_rate = frame
            .actor
            .as_ref()
            .and_then(|a| a.survival)
            .map(|s| f64::from(s.heart_rate))
            .filter(|h| h.is_finite() && *h > 0.0);

        let has_data = seated || delta.perf.is_some() || delta.heart_rate.is_some();
        if has_data {
            self.add_to_sample(at, &delta);
        }
    }

    fn push_event(&mut self, kind: EventKind, at: i64, context: &Context) {
        self.push_event_with(kind, at, context, None, None);
    }

    fn push_event_with(&mut self, kind: EventKind, at: i64, context: &Context, value: Option<i64>, detail: Option<String>) {
        self.sink.record_event(&EventRow {
            kind,
            at_ms: at,
            player: self.player.clone(),
            channel: self.channel.clone(),
            branch: self.branch.clone(),
            p4_change: self.p4_change.clone(),
            location: context.0.clone(),
            vehicle: context.1.clone(),
            shard_id: context.2.as_ref().map(|s| s.0.clone()),
            shard_name: context.2.as_ref().map(|s| s.1.clone()),
            value,
            detail,
        });
    }

    /// Adds damage to a hit that is still arriving, or starts a new one.
    fn note_hit(&mut self, key: String, at: i64, permille: i64, context: &Context) {
        match self.pending_hits.get_mut(&key) {
            Some(h) if at - h.last_at <= HIT_DEBOUNCE_MS => {
                h.last_at = at;
                h.permille += permille;
                h.frames += 1;
            }
            _ => {
                self.flush_hit(&key);
                self.pending_hits
                    .insert(key, PendingHit { first_at: at, last_at: at, permille, frames: 1, context: context.clone() });
            }
        }
    }

    fn flush_hit(&mut self, key: &str) {
        let Some(h) = self.pending_hits.remove(key) else { return };
        let (kind, detail) = match key.strip_prefix("shield:") {
            Some(face) => (EventKind::ShieldHit, face.to_string()),
            None => (EventKind::HullHit, serde_json::json!({ "frames": h.frames }).to_string()),
        };
        self.push_event_with(kind, h.first_at, &h.context, Some(h.permille), Some(detail));
    }

    /// Writes the hits that stopped arriving (or all of them with `force`).
    fn flush_hits(&mut self, at: i64, force: bool) {
        let due: Vec<String> = self
            .pending_hits
            .iter()
            .filter(|(_, h)| force || at - h.last_at > HIT_DEBOUNCE_MS)
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            self.flush_hit(&key);
        }
    }

    /// Adds this frame's continuous readings to the current minute's aggregates.
    fn observe_metrics(&mut self, at: i64, frame: &Frame) {
        let vehicle = frame.vehicle.as_ref().map(|v| vehicle_class(v));
        let mut readings: Vec<(String, Option<String>, f64)> = Vec::new();
        if let Some(a) = &frame.actor {
            readings.extend(a.metrics.iter().map(|(m, v)| (m.to_string(), None, *v)));
        }
        if let Some(v) = &frame.vehicle {
            readings.extend(v.metrics.iter().map(|(m, x)| (m.clone(), vehicle.clone(), *x)));
        }
        if readings.is_empty() {
            return;
        }
        let minute = at / SAMPLE_MS;
        if self.metrics.values().any(|m| m.row.start_ms / SAMPLE_MS != minute) {
            self.flush_metrics(at);
        }
        for (metric, vehicle, value) in readings {
            let agg = self.metrics.entry((metric.clone(), vehicle.clone())).or_insert_with(|| MetricAgg {
                row: MetricRow {
                    start_ms: at,
                    end_ms: at,
                    player: self.player.clone(),
                    channel: self.channel.clone(),
                    branch: self.branch.clone(),
                    p4_change: self.p4_change.clone(),
                    metric,
                    vehicle,
                    min: value,
                    max: value,
                    ..Default::default()
                },
                id: None,
                dirty: true,
            });
            let r = &mut agg.row;
            r.end_ms = at;
            r.n += 1;
            r.sum += value;
            r.min = r.min.min(value);
            r.max = r.max.max(value);
            agg.dirty = true;
        }
    }

    /// Closes the minute's aggregates at `end_ms`.
    fn flush_metrics(&mut self, end_ms: i64) {
        for (_, mut agg) in std::mem::take(&mut self.metrics) {
            agg.row.end_ms = agg.row.end_ms.min(end_ms).max(agg.row.start_ms);
            self.sink.write_metric(agg.id, &agg.row, false);
        }
    }

    fn observe_jump(&mut self, at: i64, v: &VehicleObs, context: &Context) {
        if v.quantum_state.as_deref() == Some("traveling") {
            let destination = v.quantum_destination.clone().filter(|d| !d.is_empty());
            match self.jump.as_mut() {
                Some(j) => {
                    j.distance_m = j.distance_m.max(v.quantum_remaining_m);
                    if j.destination.is_none() {
                        j.destination = destination;
                    }
                }
                None => {
                    self.jump = Some(Jump {
                        start_ms: at,
                        distance_m: v.quantum_remaining_m,
                        destination,
                        context: context.clone(),
                    })
                }
            }
        } else if let Some(j) = self.jump.take() {
            self.sink.record_event(&EventRow {
                kind: EventKind::Jump,
                at_ms: j.start_ms,
                player: self.player.clone(),
                channel: self.channel.clone(),
                branch: self.branch.clone(),
                p4_change: self.p4_change.clone(),
                location: j.context.0,
                vehicle: j.context.1,
                shard_id: j.context.2.as_ref().map(|s| s.0.clone()),
                shard_name: j.context.2.as_ref().map(|s| s.1.clone()),
                value: Some(j.distance_m.round() as i64),
                detail: j.destination,
            });
        }
    }

    fn add_to_sample(&mut self, at: i64, d: &SampleDelta) {
        let shard = self.shard.clone();
        let matches = self.sample.as_ref().is_some_and(|s| {
            s.row.start_ms / SAMPLE_MS == at / SAMPLE_MS
                && s.row.vehicle == self.vehicle_name
                && s.row.shard_id == shard.as_ref().map(|x| x.0.clone())
                && s.row.player == self.player
        });
        if !matches {
            if let Some(old) = self.sample.take() {
                self.sink.write_sample(old.id, &old.row, false);
            }
            self.sample = Some(CurrentSample {
                row: SampleRow {
                    start_ms: at,
                    end_ms: at,
                    player: self.player.clone(),
                    channel: self.channel.clone(),
                    branch: self.branch.clone(),
                    p4_change: self.p4_change.clone(),
                    shard_id: shard.as_ref().map(|x| x.0.clone()),
                    shard_name: shard.as_ref().map(|x| x.1.clone()),
                    vehicle: self.vehicle_name.clone(),
                    ..Default::default()
                },
                id: None,
                dirty: true,
            });
        }
        let Some(s) = self.sample.as_mut() else { return };
        let r = &mut s.row;
        r.end_ms = at;
        r.distance_m += d.distance_m;
        r.max_speed = r.max_speed.max(d.speed);
        r.max_g = r.max_g.max(d.g);
        r.hull_lost += d.hull_lost;
        r.shield_collapses += d.collapses;
        r.decoys_used += d.decoys;
        r.noise_used += d.noise;
        r.hitches += d.hitches;
        r.hydrogen_used += d.hydrogen_used;
        r.quantum_fuel_used += d.quantum_fuel_used;
        r.max_altitude = r.max_altitude.max(d.altitude);
        if d.speed > f64::from(MOVING_SPEED) {
            r.speed_sum += d.speed;
            r.speed_n += 1;
        }
        if let Some(h) = d.heart_rate {
            r.heart_sum += h;
            r.heart_n += 1;
            r.max_heart = r.max_heart.max(h);
        }
        if let Some(p) = d.perf.filter(|p| p.client_fps > 0.0 || p.frame_ms > 0.0) {
            r.cperf_n += 1;
            r.cfps_sum += f64::from(p.client_fps);
            r.cfps_ms[fps_band(p.client_fps)] += d.fps_ms;
            if p.client_fps > 0.0 {
                r.cfps_min = Some(r.cfps_min.map_or(f64::from(p.client_fps), |m| m.min(f64::from(p.client_fps))));
            }
            r.frame_ms_sum += f64::from(p.frame_ms);
            r.frame_ms_max = r.frame_ms_max.max(f64::from(p.frame_ms));
            r.main_ms_sum += f64::from(p.main_ms);
            r.render_ms_sum += f64::from(p.render_ms);
            r.gpu_ms_sum += f64::from(p.gpu_ms);
            r.vram_max_mb = r.vram_max_mb.max(f64::from(p.vram_used_mb));
            r.vram_budget_mb = r.vram_budget_mb.max(f64::from(p.vram_budget_mb));
        }
        if let Some(p) = d.perf {
            if p.server_fps > 0.0 {
                r.fps_sum += f64::from(p.server_fps);
                r.fps_n += 1;
                r.fps_min = Some(r.fps_min.map_or(f64::from(p.server_fps), |m| m.min(f64::from(p.server_fps))));
            }
            if p.ping_ms > 0.0 {
                r.ping_sum += f64::from(p.ping_ms);
                r.ping_n += 1;
                r.ping_max = r.ping_max.max(f64::from(p.ping_ms));
            }
            r.loss_sum += f64::from(p.loss_pct);
            r.loss_n += 1;
            r.loss_max = r.loss_max.max(f64::from(p.loss_pct));
        }
        s.dirty = true;
    }

    /// Closes stream-derived intervals at `end_ms` and forgets the stream's context.
    fn expire_stream(&mut self, end_ms: i64) {
        self.end_track(end_ms);
        self.close_stream(end_ms);
        self.clear_stream_context();
    }

    /// The stream went stale or offline. State is carried for up to [`CARRY_MS`] after the last frame.
    pub fn stream_lost(&mut self, at: i64) {
        if self.lost_since.is_none() {
            if let Some(last) = self.last_frame_ms {
                self.lost_since = Some(last.min(at));
            }
        }
    }

    /// Expires a stream gap that outlived the carry window; call about once per second.
    pub fn tick(&mut self, at: i64) {
        if let Some(lost) = self.lost_since {
            if at - lost > CARRY_MS {
                self.expire_stream(lost);
            }
        }
    }

    /// Reports the game process (level-triggered; safe to call repeatedly).
    pub fn set_process(&mut self, at: i64, game: Option<&GameProcess>) {
        match game {
            Some(p) => {
                // A manifest that can't be read right now doesn't erase what the same install reported before.
                let same_install = self.channel == p.channel;
                self.channel = p.channel.clone();
                if p.branch.is_some() || p.p4_change.is_some() || !same_install {
                    self.branch = p.branch.clone();
                    self.p4_change = p.p4_change.clone();
                }
                let key = p.channel.clone().unwrap_or_default();
                let value = Value { key, label: "Game running".into(), detail: None };
                self.set_value(kind::RUNNING, Some(value), at);
            }
            None => {
                if self.open.contains_key(kind::RUNNING) {
                    self.close(kind::RUNNING, at);
                    let end = self.last_frame_ms.map_or(at, |last| last.min(at));
                    self.expire_stream(end);
                    self.channel = None;
                    self.branch = None;
                    self.p4_change = None;
                }
            }
        }
    }

    /// Extends open intervals and the current contract to `at`; call every few seconds.
    pub fn heartbeat(&mut self, at: i64) {
        for open in self.open.values() {
            if let Some(id) = open.id {
                self.sink.update_interval(id, at.max(open.start_ms), true);
            }
        }
        self.write_track(at, true);
        if let Some(s) = self.sample.as_mut().filter(|s| s.dirty) {
            s.id = self.sink.write_sample(s.id, &s.row, true);
            s.dirty = false;
        }
        self.flush_hits(at, false);
        for agg in self.metrics.values_mut().filter(|m| m.dirty) {
            agg.id = self.sink.write_metric(agg.id, &agg.row, true);
            agg.dirty = false;
        }
    }

    /// Closes everything at `at` (clean shutdown).
    pub fn finish(&mut self, at: i64) {
        let end = self.last_frame_ms.map_or(at, |last| last.min(at));
        self.flush_extras(end);
        self.end_track(end);
        let kinds: Vec<&'static str> = self.open.keys().copied().collect();
        for k in kinds {
            self.close(k, if k == kind::RUNNING { at } else { end });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{GameObs, Place, ShardObs};

    #[derive(Default)]
    pub struct MemorySink {
        pub rows: Vec<(IntervalRow, i64, bool)>,
        pub events: Vec<EventRow>,
        pub tracks: Vec<(TrackRow, bool)>,
        pub samples: Vec<(SampleRow, bool)>,
        pub metrics: Vec<(MetricRow, bool)>,
    }

    impl Sink for MemorySink {
        fn write_metric(&mut self, id: Option<i64>, row: &MetricRow, open: bool) -> Option<i64> {
            match id {
                Some(i) => {
                    self.metrics[i as usize] = (row.clone(), open);
                    Some(i)
                }
                None => {
                    self.metrics.push((row.clone(), open));
                    Some(self.metrics.len() as i64 - 1)
                }
            }
        }
        fn write_sample(&mut self, id: Option<i64>, sample: &SampleRow, open: bool) -> Option<i64> {
            match id {
                Some(i) => {
                    self.samples[i as usize] = (sample.clone(), open);
                    Some(i)
                }
                None => {
                    self.samples.push((sample.clone(), open));
                    Some(self.samples.len() as i64 - 1)
                }
            }
        }
        fn open_interval(&mut self, row: &IntervalRow) -> Option<i64> {
            self.rows.push((row.clone(), row.start_ms, true));
            Some(self.rows.len() as i64 - 1)
        }
        fn update_interval(&mut self, id: i64, end_ms: i64, open: bool) {
            let r = &mut self.rows[id as usize];
            r.1 = end_ms;
            r.2 = open;
        }
        fn record_event(&mut self, event: &EventRow) {
            self.events.push(event.clone());
        }
        fn write_track(&mut self, id: Option<i64>, track: &TrackRow, open: bool) -> Option<i64> {
            match id {
                Some(i) => {
                    self.tracks[i as usize] = (track.clone(), open);
                    Some(i)
                }
                None => {
                    self.tracks.push((track.clone(), open));
                    Some(self.tracks.len() as i64 - 1)
                }
            }
        }
    }

    pub fn actor(player: &str, mode: &str, places: &[(&str, &str)]) -> ActorObs {
        ActorObs {
            player: player.into(),
            operator_mode: Some(mode.into()),
            crew_role: Some("pilot".into()),
            location: places.iter().map(|(id, name)| Place { id: (*id).into(), name: (*name).into() }).collect(),
            contract: None,
            ..Default::default()
        }
    }

    fn frame(actor: ActorObs) -> Frame {
        Frame { actor: Some(actor), ..Default::default() }
    }

    fn ship(name: &str, quantum: &str) -> VehicleObs {
        VehicleObs { name: name.into(), class_name: "DRAK_Clipper".into(), quantum_state: Some(quantum.into()), ..Default::default() }
    }

    fn rows<'a>(t: &'a Tracker<MemorySink>, kind: &str) -> Vec<&'a (IntervalRow, i64, bool)> {
        t.sink().rows.iter().filter(|r| r.0.kind == kind).collect()
    }

    fn duration(t: &Tracker<MemorySink>, kind: &str, key: &str) -> i64 {
        rows(t, kind).iter().filter(|r| r.0.key == key).map(|r| r.1 - r.0.start_ms).sum()
    }

    #[test]
    fn records_changes_only_and_attributes_time() {
        let mut t = Tracker::new(MemorySink::default());
        let stanton = [("stanton", "Stanton"), ("crusader", "Crusader")];
        t.apply(1_000, &frame(actor("Kraken", "flight", &stanton)));
        for i in 1..50 {
            t.apply(1_000 + i * 50, &frame(actor("Kraken", "flight", &stanton)));
        }
        t.apply(10_000, &frame(actor("Kraken", "mining", &stanton)));
        t.apply(14_000, &frame(actor("Kraken", "flight", &stanton)));
        t.apply(20_000, &frame(actor("Kraken", "flight", &stanton)));
        t.finish(20_000);

        assert_eq!(rows(&t, kind::OPERATOR_MODE).len(), 3, "one row per change, not per frame");
        assert_eq!(duration(&t, kind::OPERATOR_MODE, "flight"), 9_000 + 6_000);
        assert_eq!(duration(&t, kind::OPERATOR_MODE, "mining"), 4_000);
        assert!(rows(&t, kind::OPERATOR_MODE).iter().all(|r| !r.2), "finish closes open rows");
        let loc = &rows(&t, kind::LOCATION)[0].0;
        assert_eq!(loc.key, "stanton\u{1f}crusader");
        assert_eq!(loc.label, "Stanton\u{1f}Crusader");
        assert_eq!(loc.player.as_deref(), Some("Kraken"));
    }

    #[test]
    fn vehicle_quantum_and_seat_presence() {
        let mut t = Tracker::new(MemorySink::default());
        let a = actor("Kraken", "flight", &[("a", "A")]);
        t.apply(0, &Frame { actor: Some(a.clone()), vehicle: Some(ship("DRAK_Clipper_1", "idle")), ..Default::default() });
        t.apply(5_000, &Frame { actor: Some(a.clone()), vehicle: Some(ship("DRAK_Clipper_1", "traveling")), ..Default::default() });
        // Actor without a vehicle: left the seat.
        t.apply(9_000, &frame(a.clone()));
        t.finish(10_000);

        assert_eq!(duration(&t, kind::QUANTUM, "idle"), 5_000);
        assert_eq!(duration(&t, kind::QUANTUM, "traveling"), 4_000);
        let v = rows(&t, kind::VEHICLE);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].0.key, "DRAK_Clipper_1");
        assert_eq!(v[0].0.label, "DRAK Clipper");
        assert_eq!(v[0].1 - v[0].0.start_ms, 9_000);
        assert!(v[0].0.detail.as_deref().unwrap().contains("\"role\":\"pilot\""));
    }

    #[test]
    fn vehicle_type_follows_the_vehicle() {
        let mut t = Tracker::new(MemorySink::default());
        let a = actor("Kraken", "flight", &[]);
        let typed = |ty: Option<&str>| VehicleObs { vehicle_type: ty.map(String::from), ..ship("DRAK_Clipper_1", "idle") };
        t.apply(0, &Frame { actor: Some(a.clone()), vehicle: Some(typed(Some("spaceship"))), ..Default::default() });
        t.apply(4_000, &Frame { actor: Some(a.clone()), vehicle: Some(typed(None)), ..Default::default() });
        t.apply(6_000, &Frame { actor: Some(a.clone()), vehicle: Some(typed(Some("ground"))), ..Default::default() });
        t.apply(8_000, &frame(a.clone()));
        t.finish(9_000);
        assert_eq!(duration(&t, kind::VEHICLE_TYPE, "spaceship"), 4_000);
        assert_eq!(duration(&t, kind::VEHICLE_TYPE, "ground"), 2_000);
        assert!(!t.is_open(kind::VEHICLE_TYPE), "leaving the seat ends it");
    }

    #[test]
    fn game_state_shard_and_in_game() {
        let mut t = Tracker::new(MemorySink::default());
        let game = |state: &str, shard: &str| Frame {
            game: Some(GameObs {
                state: Some(state.into()),
                shard: Some(ShardObs { id: shard.into(), name: format!("name-{shard}") }),
                ..Default::default()
            }),
            ..Default::default()
        };
        t.apply(0, &game("loading", ""));
        assert!(!t.is_open(kind::IN_GAME));
        t.apply(2_000, &game("in_game", "s1"));
        assert!(t.is_open(kind::IN_GAME));
        t.apply(8_000, &game("in_game", "s2"));
        t.apply(9_000, &game("front_end", "s2"));
        t.finish(9_000);
        assert_eq!(duration(&t, kind::IN_GAME, "in_game"), 7_000);
        assert_eq!(duration(&t, kind::SHARD, "s1"), 6_000);
        assert_eq!(rows(&t, kind::SHARD)[0].0.label, "name-s1");
        assert_eq!(duration(&t, kind::GAME_STATE, "loading"), 2_000);
    }

    #[test]
    fn game_frames_without_debug_info_keep_the_shard() {
        let mut t = Tracker::new(MemorySink::default());
        let with_shard = Frame {
            game: Some(GameObs { state: Some("in_game".into()), shard: Some(ShardObs { id: "s1".into(), name: "One".into() }), ..Default::default() }),
            ..Default::default()
        };
        let without = Frame { game: Some(GameObs { state: Some("in_game".into()), shard: None, ..Default::default() }), ..Default::default() };
        t.apply(0, &with_shard);
        t.apply(5_000, &without);
        assert!(t.is_open(kind::SHARD));
        assert_eq!(rows(&t, kind::SHARD).len(), 1);
        let empty_id = Frame {
            game: Some(GameObs { state: Some("in_game".into()), shard: Some(ShardObs::default()), ..Default::default() }),
            ..Default::default()
        };
        t.apply(6_000, &empty_id);
        assert!(!t.is_open(kind::SHARD), "an explicitly empty shard id ends the shard");
    }

    #[test]
    fn in_game_falls_back_to_actor_frames_without_game_state() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &frame(actor("K", "flight", &[])));
        assert!(t.is_open(kind::IN_GAME));
    }

    #[test]
    fn gaps_carry_state_up_to_thirty_seconds() {
        let mut t = Tracker::new(MemorySink::default());
        let a = frame(actor("K", "flight", &[("a", "A")]));
        t.apply(0, &a);
        t.stream_lost(5_000);
        t.apply(20_000, &a);
        assert_eq!(rows(&t, kind::OPERATOR_MODE).len(), 1, "short gap carries the open interval");
        assert!(t.is_open(kind::OPERATOR_MODE));

        t.stream_lost(25_000);
        t.tick(40_000);
        assert!(t.is_open(kind::OPERATOR_MODE), "still within 30 s of the last frame");
        t.tick(60_000);
        assert!(!t.is_open(kind::OPERATOR_MODE));
        let r = &rows(&t, kind::OPERATOR_MODE)[0];
        assert_eq!(r.1, 20_000, "closed at the last frame, not at expiry");
        assert!(!r.2);

        t.apply(90_000, &a);
        assert_eq!(rows(&t, kind::OPERATOR_MODE).len(), 2, "state restarts on the next frame");
    }

    #[test]
    fn long_gap_is_closed_on_the_next_frame_too() {
        let mut t = Tracker::new(MemorySink::default());
        let a = frame(actor("K", "flight", &[]));
        t.apply(0, &a);
        t.stream_lost(1_000);
        t.apply(100_000, &a);
        let r = rows(&t, kind::OPERATOR_MODE);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].1, 0);
        assert_eq!(r[1].0.start_ms, 100_000);
    }

    #[test]
    fn events_carry_the_context_from_before_the_frame() {
        let mut t = Tracker::new(MemorySink::default());
        let a = actor("K", "flight", &[("a", "Area18"), ("b", "Hangar")]);
        t.apply(
            0,
            &Frame {
                actor: Some(a.clone()),
                vehicle: Some(ship("DRAK_Clipper_1", "idle")),
                game: Some(GameObs {
                    state: Some("in_game".into()),
                    shard: Some(ShardObs { id: "sh".into(), name: "Shard".into() }),
                ..Default::default()
                }),
                ..Default::default()
            },
        );
        t.apply(
            1_000,
            &Frame { actor: Some(actor("K", "inactive", &[("c", "Elsewhere")])), events: vec![EventKind::Dead], ..Default::default() },
        );
        let e = &t.sink().events[0];
        assert_eq!(e.kind, EventKind::Dead);
        assert_eq!(e.location.as_deref(), Some("Area18 > Hangar"));
        assert_eq!(e.vehicle.as_deref(), Some("DRAK_Clipper_1"));
        assert_eq!(e.shard_id.as_deref(), Some("sh"));
        assert_eq!(e.player.as_deref(), Some("K"));
    }

    fn seated_frame(scm: bool, weapons: bool, shields: bool, powerplants: bool) -> Frame {
        Frame {
            actor: Some(actor("K", "flight", &[])),
            vehicle: Some(VehicleObs {
                name: "DRAK_Clipper_1".into(),
                master_mode: Some(if scm { "scm" } else { "navigation" }.into()),
                weapons_powered: Some(weapons),
                shields_powered: Some(shields),
                powerplants_on: Some(powerplants),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn switch_offs_only_count_within_scm_except_the_powerplants() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &seated_frame(true, true, true, true));
        // Switching to NAV unpowers the weapons and shields on purpose.
        t.apply(1_000, &seated_frame(false, false, false, true));
        t.apply(2_000, &seated_frame(true, true, true, true));
        t.apply(3_000, &seated_frame(true, true, false, true));
        t.apply(4_000, &seated_frame(true, true, false, false));
        t.finish(5_000);
        let kinds: Vec<EventKind> = t.sink().events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::ShieldsOff, EventKind::PowerOff]);
    }

    #[test]
    fn survival_conditions_end_with_hysteresis() {
        let mut t = Tracker::new(MemorySink::default());
        let hunger = |h: f32| {
            let mut a = actor("K", "flight", &[]);
            a.survival = Some(SurvivalObs { hunger: Some(h), thirst: Some(0.9), oxygen: Some(1.0), breathable: Some(true), ..Default::default() });
            frame(a)
        };
        t.apply(0, &hunger(0.9));
        t.apply(1_000, &hunger(0.24));
        t.apply(2_000, &hunger(0.28));
        t.apply(3_000, &hunger(0.31));
        t.apply(4_000, &hunger(0.26));
        t.finish(5_000);
        assert_eq!(rows(&t, kind::HUNGRY).len(), 1, "0.28 and 0.26 don't flip the condition");
        assert_eq!(duration(&t, kind::HUNGRY, "on"), 2_000);
        assert!(rows(&t, kind::THIRSTY).is_empty() && rows(&t, kind::LOW_OXYGEN).is_empty());
    }

    fn with_contract(id: &str, done: u32, total: u32) -> Frame {
        let mut a = actor("K", "flight", &[]);
        a.contract = (!id.is_empty()).then(|| ContractObs {
            id: id.into(),
            title: format!("T{id}"),
            giver_name: "G".into(),
            objectives_completed: done,
            objectives_total: total,
            ends_at_ms: 0,
        });
        frame(a)
    }

    #[test]
    fn each_tracking_stint_is_its_own_row() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(1_000, &with_contract("c1", 0, 2));
        t.heartbeat(5_000);
        t.apply(6_000, &with_contract("c1", 1, 2));
        t.apply(8_000, &with_contract("c2", 0, 1));
        t.apply(9_000, &with_contract("", 0, 0));
        t.apply(10_000, &with_contract("c1", 1, 2));
        t.heartbeat(12_000);
        let stints: Vec<(&str, i64, i64, bool)> =
            t.sink().tracks.iter().map(|(r, open)| (r.contract_id.as_str(), r.start_ms, r.end_ms, *open)).collect();
        assert_eq!(
            stints,
            [("c1", 1_000, 8_000, false), ("c2", 8_000, 9_000, false), ("c1", 10_000, 12_000, true)],
            "re-tracking the same contract id is a new stint, not a longer one"
        );
        assert_eq!(t.sink().tracks[0].0.objectives_completed, 1, "progress is kept up to date");
        assert_eq!(t.sink().tracks[1].0.giver_name, "G");
        t.finish(13_000);
        assert!(t.sink().tracks.iter().all(|(_, open)| !open), "finishing closes the stint");
    }

    #[test]
    fn a_stint_ends_with_the_stream_or_a_shard_change() {
        let mut t = Tracker::new(MemorySink::default());
        let on = |shard: &str, id: &str| {
            let mut f = with_contract(id, 0, 1);
            f.game = Some(GameObs { state: Some("in_game".into()), shard: Some(ShardObs { id: shard.into(), name: shard.into() }), ..Default::default() });
            f
        };
        t.apply(1_000, &on("s1", "c1"));
        t.apply(2_000, &on("s2", "c1"));
        t.stream_lost(3_000);
        t.tick(3_000 + CARRY_MS + 1);
        let stints: Vec<(i64, i64, Option<&str>, bool)> =
            t.sink().tracks.iter().map(|(r, open)| (r.start_ms, r.end_ms, r.shard_id.as_deref(), *open)).collect();
        assert_eq!(stints, [(1_000, 2_000, Some("s1"), false), (2_000, 2_000, Some("s2"), false)]);
    }

    #[test]
    fn player_change_restarts_intervals_for_the_new_player() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &frame(actor("A", "flight", &[])));
        t.apply(5_000, &frame(actor("B", "flight", &[])));
        let r = rows(&t, kind::OPERATOR_MODE);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].0.player.as_deref(), Some("A"));
        assert_eq!(r[0].1, 5_000);
        assert_eq!(r[1].0.player.as_deref(), Some("B"));
    }

    #[test]
    fn process_tracking_closes_stream_state_on_exit() {
        let mut t = Tracker::new(MemorySink::default());
        let p = GameProcess {
            channel: Some("LIVE".into()),
            branch: Some("sc-alpha-4.0.0".into()),
            p4_change: Some("123".into()),
            ..Default::default()
        };
        t.set_process(0, Some(&p));
        t.set_process(1_000, Some(&p));
        assert_eq!(rows(&t, kind::RUNNING).len(), 1, "level-triggered calls are idempotent");
        t.apply(2_000, &frame(actor("K", "flight", &[])));
        t.apply(9_000, &frame(actor("K", "flight", &[])));
        t.set_process(30_000, None);
        assert!(!t.is_open(kind::RUNNING));
        assert!(!t.is_open(kind::OPERATOR_MODE));
        assert_eq!(rows(&t, kind::RUNNING)[0].1, 30_000);
        assert_eq!(rows(&t, kind::OPERATOR_MODE)[0].1, 9_000, "stream intervals end at the last frame");
        assert_eq!(rows(&t, kind::RUNNING)[0].0.key, "LIVE");
        assert_eq!(rows(&t, kind::OPERATOR_MODE)[0].0.channel.as_deref(), Some("LIVE"));
        assert_eq!(rows(&t, kind::OPERATOR_MODE)[0].0.branch.as_deref(), Some("sc-alpha-4.0.0"));
        assert_eq!(rows(&t, kind::RUNNING)[0].0.p4_change.as_deref(), Some("123"));
    }

    #[test]
    fn build_info_survives_a_failed_manifest_read_and_clears_on_exit() {
        let mut t = Tracker::new(MemorySink::default());
        let full = GameProcess {
            channel: Some("PTU".into()),
            branch: Some("b".into()),
            p4_change: Some("9".into()),
            ..Default::default()
        };
        let unreadable = GameProcess { channel: Some("PTU".into()), ..Default::default() };
        t.set_process(0, Some(&full));
        t.set_process(5_000, Some(&unreadable));
        t.apply(6_000, &frame(actor("K", "flight", &[])));
        assert_eq!(rows(&t, kind::OPERATOR_MODE)[0].0.branch.as_deref(), Some("b"));
        t.set_process(9_000, None);
        t.set_process(20_000, Some(&unreadable));
        t.apply(21_000, &frame(actor("K", "flight", &[])));
        let last = rows(&t, kind::OPERATOR_MODE).pop().unwrap();
        assert_eq!(last.0.branch, None, "a new run of the game does not inherit the old build");
    }

    #[test]
    fn missing_process_does_not_disturb_stream_state_when_never_seen_running() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &frame(actor("K", "flight", &[])));
        t.set_process(5_000, None);
        assert!(t.is_open(kind::OPERATOR_MODE));
    }

    fn with_balance(balance: i64) -> Frame {
        let mut a = actor("K", "flight", &[]);
        a.uec_balance = Some(balance);
        frame(a)
    }

    fn uec(t: &Tracker<MemorySink>) -> Vec<(i64, i64, String)> {
        t.sink()
            .events
            .iter()
            .filter(|e| e.kind == EventKind::Uec)
            .map(|e| (e.at_ms, e.value.unwrap(), e.detail.clone().unwrap()))
            .collect()
    }

    #[test]
    fn each_balance_change_is_its_own_event_and_the_first_balance_is_a_baseline() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &with_balance(1_000));
        assert!(uec(&t).is_empty(), "the first balance is only a baseline");
        t.apply(1_000, &with_balance(1_000));
        t.apply(2_000, &with_balance(900));
        t.apply(3_000, &with_balance(850));
        assert_eq!(uec(&t), [(2_000, -100, "900".to_string()), (3_000, -50, "850".to_string())]);

        t.apply(30_000, &with_balance(1_850));
        assert_eq!(uec(&t).len(), 3);
        assert_eq!(uec(&t)[2], (30_000, 1_000, "1850".to_string()));
    }

    #[test]
    fn a_change_there_and_back_is_two_events_and_gaps_reset_the_baseline() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &with_balance(500));
        t.apply(1_000, &with_balance(400));
        t.apply(2_000, &with_balance(500));
        assert_eq!(uec(&t).iter().map(|e| e.1).collect::<Vec<_>>(), [-100, 100]);

        t.stream_lost(61_000);
        t.tick(200_000);
        let before = uec(&t).len();
        t.apply(300_000, &with_balance(9_999));
        t.apply(400_000, &with_balance(9_999));
        assert_eq!(uec(&t).len(), before, "the balance after a long gap is a new baseline, not a change");
    }

    #[test]
    fn a_balance_change_remembers_the_vehicle_the_player_was_in() {
        let mut t = Tracker::new(MemorySink::default());
        let mut seated = seated(|_| {});
        seated.actor.as_mut().unwrap().uec_balance = Some(10_000);
        t.apply(0, &seated);
        t.apply(1_000, &seated);
        seated.actor.as_mut().unwrap().uec_balance = Some(8_000);
        t.apply(2_000, &seated);
        let event = t.sink().events.iter().find(|e| e.kind == EventKind::Uec).unwrap();
        assert_eq!((event.value, event.vehicle.as_deref()), (Some(-2_000), Some("DRAK_Clipper_1")));
    }

    fn seat(name: &str, f: impl FnOnce(&mut VehicleObs)) -> VehicleObs {
        let mut v = ship(name, "idle");
        f(&mut v);
        v
    }

    fn seated(at_frame: impl FnOnce(&mut VehicleObs)) -> Frame {
        Frame { actor: Some(actor("K", "flight", &[])), vehicle: Some(seat("DRAK_Clipper_1", at_frame)), ..Default::default() }
    }

    fn total(t: &Tracker<MemorySink>, f: impl Fn(&SampleRow) -> i64) -> i64 {
        t.sink().samples.iter().map(|(s, _)| f(s)).sum()
    }

    fn states(list: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        list.iter().map(|(k, s)| (*k, s.to_string())).collect()
    }

    fn events_of(t: &Tracker<MemorySink>, kind: EventKind) -> Vec<&EventRow> {
        t.sink().events.iter().filter(|e| e.kind == kind).collect()
    }

    #[test]
    fn lights_lamp_gear_and_power_states_are_intervals_that_end_with_the_seat() {
        let mut t = Tracker::new(MemorySink::default());
        let with = |list: &[(&'static str, &str)]| {
            let list = states(list);
            seated(move |v| v.states = list)
        };
        t.apply(0, &with(&[(kind::LIGHTS, "on"), (kind::GEAR, "deployed"), (kind::POWER_SENSORS, "on")]));
        t.apply(1_000, &with(&[(kind::LIGHTS, "on"), (kind::GEAR, "retracting"), (kind::LAMP, "on")]));
        t.apply(5_000, &with(&[(kind::GEAR, "retracted")]));
        t.apply(9_000, &frame(actor("K", "flight", &[])));
        t.finish(10_000);

        assert_eq!(duration(&t, kind::LIGHTS, "on"), 5_000, "lights stay on across frames as one interval");
        assert_eq!(rows(&t, kind::LIGHTS).len(), 1);
        assert_eq!(duration(&t, kind::LAMP, "on"), 4_000);
        assert_eq!(rows(&t, kind::GEAR).iter().map(|r| r.0.key.as_str()).collect::<Vec<_>>(), ["deployed", "retracting", "retracted"]);
        assert_eq!(duration(&t, kind::GEAR, "retracted"), 4_000, "getting out of the seat ends them");
        assert_eq!(duration(&t, kind::POWER_SENSORS, "on"), 1_000);
        assert!(!t.is_open(kind::GEAR) && !t.is_open(kind::LAMP));
    }

    #[test]
    fn warnings_and_gear_moves_are_events_with_context() {
        let mut t = Tracker::new(MemorySink::default());
        let panel = |misl: &'static str, gear: &'static str| {
            let list = states(&[(kind::ANN_MISL, misl), (kind::ANN_HIT, "nominal"), (kind::GEAR, gear)]);
            seated(move |v| v.states = list)
        };
        t.apply(0, &panel("major_flashing", "deployed")); // already in alert when seated: a baseline, not a warning
        t.apply(1_000, &panel("major_flashing", "deployed"));
        t.apply(2_000, &panel("nominal", "retracting"));
        t.apply(3_000, &panel("minor_on", "retracted"));
        t.apply(4_000, &panel("minor_flashing", "retracted")); // same severity
        t.apply(5_000, &panel("major_on", "deploying"));
        t.finish(6_000);

        let warnings: Vec<_> = events_of(&t, EventKind::Warning).iter().map(|e| (e.at_ms, e.detail.clone().unwrap())).collect();
        assert_eq!(warnings, [(3_000, "misl:minor".to_string()), (5_000, "misl:major".to_string())]);
        assert_eq!(events_of(&t, EventKind::GearRetract).iter().map(|e| e.at_ms).collect::<Vec<_>>(), [2_000]);
        assert_eq!(events_of(&t, EventKind::GearDeploy).iter().map(|e| e.at_ms).collect::<Vec<_>>(), [5_000]);
        assert_eq!(events_of(&t, EventKind::Warning)[0].vehicle.as_deref(), Some("DRAK_Clipper_1"));
        assert_eq!(duration(&t, kind::ANN_MISL, "minor_on"), 1_000);
    }

    #[test]
    fn a_new_vehicle_starts_the_warning_baseline_over() {
        let mut t = Tracker::new(MemorySink::default());
        let in_ship = |name: &'static str, state: &'static str| Frame {
            actor: Some(actor("K", "flight", &[])),
            vehicle: Some(seat(name, |v| v.states = states(&[(kind::ANN_HIT, state)]))),
            ..Default::default()
        };
        t.apply(0, &in_ship("A_1", "nominal"));
        t.apply(1_000, &in_ship("B_2", "major_on"));
        assert!(events_of(&t, EventKind::Warning).is_empty(), "the first reading in a ship is a baseline");
        t.apply(2_000, &in_ship("B_2", "nominal"));
        t.apply(3_000, &in_ship("B_2", "major_on"));
        assert_eq!(events_of(&t, EventKind::Warning).len(), 1);
    }

    #[test]
    fn hull_and_shield_hits_are_debounced_and_shield_hits_only_count_in_scm() {
        let mut t = Tracker::new(MemorySink::default());
        let scm = |hull: f32, faces: &[f32]| {
            let faces = faces.to_vec();
            seated(move |v| {
                v.hull = Some(hull);
                v.shield_faces = faces;
                v.shield_level = 1.0;
                v.master_mode = Some("scm".into());
                v.shields_powered = Some(true);
            })
        };
        t.apply(0, &scm(1.0, &[1.0, 1.0, 1.0, 1.0]));
        t.apply(100, &scm(1.0, &[1.0, 1.0, 1.0, 1.0]));
        t.apply(200, &scm(0.99, &[0.9, 1.0, 1.0, 1.0])); // hit 1: hull 10, front 100
        t.apply(300, &scm(0.97, &[0.8, 1.0, 1.0, 1.0])); // same hit: hull +20, front +100
        t.apply(5_000, &scm(0.97, &[0.8, 1.0, 0.7, 1.0])); // a second shield hit, on the left
        t.apply(9_000, &scm(0.90, &[0.8, 1.0, 0.7, 1.0])); // a second hull hit
        t.finish(10_000);

        let hull: Vec<_> = events_of(&t, EventKind::HullHit).iter().map(|e| (e.at_ms, e.value.unwrap())).collect();
        assert_eq!(hull, [(200, 30), (9_000, 70)], "damage less than a second apart is one hit");
        assert_eq!(events_of(&t, EventKind::HullHit)[0].detail.as_deref(), Some("{\"frames\":2}"));
        let shield: Vec<_> = events_of(&t, EventKind::ShieldHit).iter().map(|e| (e.detail.clone().unwrap(), e.value.unwrap())).collect();
        assert_eq!(shield, [("front".to_string(), 200), ("left".to_string(), 300)]);

        // Navigation mode drains the shields on purpose, and that is not a hit.
        let mut t = Tracker::new(MemorySink::default());
        let nav = |faces: &[f32]| {
            let faces = faces.to_vec();
            seated(move |v| {
                v.shield_faces = faces;
                v.master_mode = Some("navigation".into());
            })
        };
        t.apply(0, &nav(&[1.0, 1.0]));
        t.apply(100, &nav(&[0.0, 0.0]));
        t.finish(1_000);
        assert!(events_of(&t, EventKind::ShieldHit).is_empty());
    }

    #[test]
    fn gunfire_and_the_stick_shaker_hold_through_flicker_and_turret_lamp_is_an_interval() {
        let mut t = Tracker::new(MemorySink::default());
        let with = |gunfire: f32, shaker: f32, lamp: bool| Frame {
            feedback: Some(crate::model::FeedbackObs { gunfire, stick_shaker: shaker }),
            turret_lamp: Some(lamp),
            ..seated(|_| {})
        };
        t.apply(0, &with(0.0, 0.0, false));
        t.apply(100, &with(0.8, 0.0, true));
        t.apply(300, &with(0.0, 0.0, true)); // between shots
        t.apply(500, &with(0.5, 0.2, true));
        t.apply(2_000, &with(0.0, 0.0, false));
        t.finish(3_000);
        assert_eq!(rows(&t, kind::FIRING).len(), 1, "the gap between shots is held through, so it is one burst");
        assert_eq!(duration(&t, kind::FIRING, "on"), 1_900, "from the first shot until the first frame after the hold");
        assert_eq!(duration(&t, kind::STICK_SHAKER, "on"), 1_500);
        assert_eq!(duration(&t, kind::LAMP_TURRET, "on"), 1_900);
    }

    #[test]
    fn actor_states_and_per_minute_metrics() {
        let mut t = Tracker::new(MemorySink::default());
        let reading = |zone: bool, temp: f64| {
            let mut a = actor("K", "flight", &[]);
            a.states = states(&[(kind::JURISDICTION, "Stanton"), (kind::SEAT, "pilot_seat")]);
            if zone {
                a.states.push((kind::ARMISTICE, "on".into()));
            }
            a.metrics = vec![("body_temperature", temp)];
            let mut f = frame(a);
            f.vehicle = Some(seat("DRAK_Clipper_1", |v| v.metrics = vec![("vertical_speed".into(), temp)]));
            f
        };
        t.apply(0, &reading(true, 36.0));
        t.apply(1_000, &reading(true, 38.0));
        t.apply(2_000, &reading(false, 37.0));
        t.apply(61_000, &reading(false, 40.0));
        t.finish(62_000);

        assert_eq!(duration(&t, kind::ARMISTICE, "on"), 2_000);
        assert_eq!(duration(&t, kind::JURISDICTION, "Stanton"), 61_000, "intervals end at the last frame");
        assert_eq!(rows(&t, kind::SEAT).len(), 1);

        let body: Vec<_> = t.sink().metrics.iter().filter(|(m, _)| m.metric == "body_temperature").collect();
        assert_eq!(body.len(), 2, "one aggregate per minute");
        let first = &body[0].0;
        assert_eq!((first.n, first.sum, first.min, first.max, first.vehicle.as_deref()), (3, 111.0, 36.0, 38.0, None));
        assert!(body.iter().all(|(_, open)| !open), "finish closes them");
        let ship: Vec<_> = t.sink().metrics.iter().filter(|(m, _)| m.metric == "vertical_speed").collect();
        assert_eq!(ship[0].0.vehicle.as_deref(), Some("DRAK_Clipper"), "ship readings carry the vehicle class");
    }

    #[test]
    fn combat_counts_hull_damage_shield_collapses_and_countermeasures() {
        let mut t = Tracker::new(MemorySink::default());
        let scm = |hull: f32, shield: f32| {
            seated(|v| {
                v.hull = Some(hull);
                v.shield_level = shield;
                v.master_mode = Some("scm".into());
            })
        };
        t.apply(0, &scm(1.0, 1.0));
        t.apply(50, &scm(0.9, 1.0));
        t.apply(100, &scm(0.9, 0.0)); // collapse
        t.apply(150, &scm(0.9, 0.0)); // already down
        t.apply(200, &scm(0.95, 0.0)); // repairs are not damage
        t.apply(250, &scm(0.85, 0.0)); // 0.95 -> 0.85
        t.finish(300);
        assert_eq!(total(&t, |s| s.hull_lost), 200, "a repair is not damage but raises the baseline");
        assert_eq!(total(&t, |s| s.shield_collapses), 1);

        let mut t = Tracker::new(MemorySink::default());
        let nav = |shield: f32| {
            seated(|v| {
                v.shield_level = shield;
                v.master_mode = Some("navigation".into());
            })
        };
        t.apply(0, &nav(1.0));
        t.apply(50, &nav(0.0));
        t.finish(100);
        assert_eq!(total(&t, |s| s.shield_collapses), 0, "navigation mode drains shields on purpose");
    }

    #[test]
    fn countermeasures_and_hull_baselines_reset_with_the_vehicle() {
        let mut t = Tracker::new(MemorySink::default());
        let with = |name: &str, hull: f32, decoys: u32| Frame {
            actor: Some(actor("K", "flight", &[])),
            vehicle: Some(seat(name, |v| v.hull = Some(hull))),
            countermeasures: Some(vec![("decoy".into(), decoys), ("noise".into(), 4)]),
            ..Default::default()
        };
        t.apply(0, &with("A_1", 1.0, 10));
        t.apply(50, &with("A_1", 1.0, 7));
        t.apply(100, &with("B_2", 0.2, 30)); // a different vehicle: no false drop or refill
        t.apply(150, &with("B_2", 0.2, 29));
        t.finish(200);
        assert_eq!(total(&t, |s| s.decoys_used), 4);
        assert_eq!(total(&t, |s| s.noise_used), 0);
        assert_eq!(total(&t, |s| s.hull_lost), 0);
        let vehicles: Vec<_> = t.sink().samples.iter().map(|(s, _)| s.vehicle.clone().unwrap()).collect();
        assert_eq!(vehicles, ["A_1", "B_2"], "samples are split per vehicle");
    }

    fn traveling(remaining: f64, dest: &str) -> Frame {
        seated(|v| {
            v.quantum_state = Some("traveling".into());
            v.quantum_remaining_m = remaining;
            v.quantum_destination = Some(dest.into());
        })
    }

    #[test]
    fn a_jump_is_recorded_when_travel_ends() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &seated(|_| {}));
        t.apply(1_000, &traveling(9_000_000.0, "Hurston"));
        t.apply(2_000, &traveling(4_000_000.0, "Hurston"));
        assert!(t.sink().events.iter().all(|e| e.kind != EventKind::Jump), "not finished yet");
        t.apply(3_000, &seated(|v| v.quantum_state = Some("cooldown".into())));
        let jumps: Vec<_> = t.sink().events.iter().filter(|e| e.kind == EventKind::Jump).collect();
        assert_eq!(jumps.len(), 1);
        assert_eq!((jumps[0].at_ms, jumps[0].value, jumps[0].detail.as_deref()), (1_000, Some(9_000_000), Some("Hurston")));

        // Leaving the seat mid-jump never completes it.
        t.apply(10_000, &traveling(5_000.0, "Daymar"));
        t.apply(11_000, &frame(actor("K", "inactive", &[])));
        t.apply(12_000, &seated(|_| {}));
        assert_eq!(t.sink().events.iter().filter(|e| e.kind == EventKind::Jump).count(), 1);
    }

    #[test]
    fn samples_add_distance_extremes_and_roll_over_each_minute() {
        let mut t = Tracker::new(MemorySink::default());
        let fly = |speed: f32, g: f32| {
            seated(|v| {
                v.speed = Some(speed);
                v.g_force = Some(g);
            })
        };
        t.apply(0, &fly(100.0, 1.0));
        t.apply(1_000, &fly(200.0, -3.0)); // 1 s at 200 m/s
        t.apply(2_000, &fly(150.0, 2.0));
        t.apply(30_000, &fly(900.0, 1.0)); // a long gap only counts for 1 s
        t.apply(61_000, &fly(50.0, 1.0)); // next minute
        t.finish(62_000);
        let samples = &t.sink().samples;
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].0.distance_m, 200.0 + 150.0 + 900.0);
        assert_eq!((samples[0].0.max_speed, samples[0].0.max_g), (900.0, 3.0));
        assert!(!samples[0].1 && !samples[1].1, "all samples are closed after finish");
    }

    #[test]
    fn quantum_travel_is_left_out_of_speed_and_distance() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &seated(|v| v.speed = Some(100.0)));
        t.apply(1_000, &seated(|v| {
            v.speed = Some(2.0e7);
            v.quantum_state = Some("traveling".into());
        }));
        t.finish(2_000);
        assert_eq!(t.sink().samples[0].0.max_speed, 100.0);
    }

    fn perf(fps: f32, ping: f32, loss: f32, hitches: u32) -> Frame {
        Frame {
            game: Some(GameObs {
                state: Some("in_game".into()),
                shard: Some(ShardObs { id: "s1".into(), name: "One".into() }),
                perf: Some(crate::model::PerfObs { server_fps: fps, ping_ms: ping, loss_pct: loss, hitches, ..Default::default() }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn client_fps(state: &str, fps: f32) -> Frame {
        Frame {
            game: Some(GameObs {
                state: Some(state.into()),
                perf: Some(crate::model::PerfObs { client_fps: fps, ..Default::default() }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn in_game_time_is_split_by_client_frame_rate() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &client_fps("front_end", 20.0));
        t.apply(500, &client_fps("front_end", 20.0));
        t.apply(1_000, &client_fps("in_game", 20.0)); // the time before it was in the menu
        t.apply(1_100, &client_fps("in_game", 29.9));
        t.apply(1_300, &client_fps("in_game", 30.0));
        t.apply(1_600, &client_fps("in_game", 60.0));
        t.apply(2_000, &client_fps("in_game", 0.0)); // not reported: neither this nor the next has a known length
        t.apply(2_100, &client_fps("in_game", 60.0));
        t.apply(12_100, &client_fps("in_game", 300.0)); // a long gap only counts for 1 s
        t.apply(12_200, &client_fps("loading", 10.0));
        t.finish(12_300);
        let s = &t.sink().samples[0].0;
        let spent: Vec<(u32, i64)> = FPS_BANDS.into_iter().zip(s.cfps_ms).filter(|(_, ms)| *ms > 0).collect();
        assert_eq!(spent, [(20, 100), (30, 200), (60, 300), (240, 1_000)]);
    }

    #[test]
    fn server_performance_is_aggregated_per_shard_and_hitches_use_deltas() {
        let mut t = Tracker::new(MemorySink::default());
        t.apply(0, &perf(30.0, 40.0, 0.0, 5));
        t.apply(1_000, &perf(20.0, 60.0, 2.0, 7));
        t.apply(2_000, &perf(0.0, 0.0, 1.0, 7));
        t.finish(3_000);
        let s = &t.sink().samples[0].0;
        assert_eq!((s.fps_n, s.fps_min, s.fps_sum), (2, Some(20.0), 50.0));
        assert_eq!((s.ping_n, s.ping_max), (2, 60.0));
        assert_eq!((s.loss_n, s.loss_max, s.loss_sum), (3, 2.0, 3.0));
        assert_eq!(s.hitches, 2, "the first reading is a baseline");
        assert_eq!(s.shard_id.as_deref(), Some("s1"));
    }

    #[test]
    fn locomotion_flight_crime_mode_and_menu_intervals() {
        let mut t = Tracker::new(MemorySink::default());
        let mut a = actor("K", "flight", &[]);
        a.locomotion = Some("seated".into());
        a.crime_stat = 2;
        let f = Frame {
            actor: Some(a.clone()),
            vehicle: Some(seat("A_1", |v| v.landed = Some(true))),
            game: Some(GameObs { game_mode: Some("pu".into()), menu_open: Some(true), ..Default::default() }),
            ..Default::default()
        };
        t.apply(0, &f);
        a.locomotion = Some("on_foot".into());
        a.crime_stat = 0;
        t.apply(5_000, &Frame {
            actor: Some(a.clone()),
            game: Some(GameObs { game_mode: Some("pu".into()), menu_open: Some(false), ..Default::default() }),
            ..Default::default()
        });
        t.apply(6_000, &frame(a));
        t.finish(6_000);
        assert_eq!(duration(&t, kind::LOCOMOTION, "seated"), 5_000);
        assert_eq!(duration(&t, kind::LOCOMOTION, "on_foot"), 1_000);
        assert_eq!(duration(&t, kind::FLIGHT, "landed"), 5_000);
        assert_eq!(duration(&t, kind::CRIME, "2"), 5_000);
        assert!(rows(&t, kind::CRIME).len() == 1, "no crime row while clean");
        assert_eq!(duration(&t, kind::GAME_MODE, "pu"), 6_000);
        assert_eq!(duration(&t, kind::MENU, "open"), 5_000);
    }
}
