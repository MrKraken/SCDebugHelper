// Maps game telemetry messages into the statistics recorder's neutral observations.
//
// Not a module of this crate: the desktop app and StarSocket each `include!` this file next to their own
// generated `proto` module, so the mapping exists once. The including module must have `proto`,
// `TelemetryStreamResponse` and a `short_enum(Option<&str>, &str) -> Option<String>` helper in scope.

fn stats_event(event: &proto::GameEvent) -> Option<sc_stats::EventKind> {
    let name = proto::game_event::GameEventType::try_from(event.r#type).ok()?.as_str_name();
    match name {
        "GAME_EVENT_TYPE_ACTOR_DOWNED" => Some(sc_stats::EventKind::Downed),
        "GAME_EVENT_TYPE_ACTOR_DEAD" => Some(sc_stats::EventKind::Dead),
        "GAME_EVENT_TYPE_ACTOR_RESPAWN" => Some(sc_stats::EventKind::Respawn),
        _ => None,
    }
}

/// A gauge as a 0–1 fraction; `None` without a gauge or a maximum.
fn stats_fraction(g: &Option<proto::Gauge>) -> Option<f32> {
    g.as_ref().filter(|g| g.max > 0.0).map(|g| (g.current / g.max).clamp(0.0, 1.0))
}

/// The IFCS settings the game reported, as (interval kind, on). "Decoupled" is the coupled mode being off.
fn stats_ifcs(flight: &proto::VehicleFlight) -> Vec<(&'static str, bool)> {
    use sc_stats::kind;
    let Some(s) = flight.settings.as_ref() else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(a) = &s.ifcs_coupled {
        out.push((kind::IFCS_DECOUPLED, !a.active));
    }
    for (k, setting) in [
        (kind::IFCS_ESP, &s.ifcs_esp),
        (kind::IFCS_SPEED_LIMITER, &s.ifcs_speed_limiter),
        (kind::IFCS_CRUISE, &s.ifcs_cruise_mode),
        (kind::IFCS_G_SAFE, &s.ifcs_g_safe),
        (kind::IFCS_GRAVITY_COMP, &s.ifcs_gravity_compensation),
    ] {
        if let Some(a) = setting {
            out.push((k, a.active));
        }
    }
    out
}

/// Adds a flag state (`on`) when the flag is set.
fn stats_flag(out: &mut Vec<(&'static str, String)>, kind: &'static str, on: bool) {
    if on {
        out.push((kind, "on".to_string()));
    }
}

/// The cockpit and systems states the vehicle reported: lights, LAMP, gear, doors, the warning panel, power, the
/// remaining IFCS and HUD settings, boost and master-mode spooling. Only what applies to the vehicle is listed.
fn stats_vehicle_states(s: &proto::VehicleState) -> Vec<(&'static str, String)> {
    use sc_stats::kind;
    let mut out = Vec::new();
    stats_flag(&mut out, kind::LIGHTS, s.lights_enabled);
    if let Some(f) = &s.flight {
        if let Some(st) = &f.state {
            for (k, v) in [(kind::GEAR, st.gear), (kind::VTOL, st.vtol), (kind::TRANSFORM, st.transformation)] {
                let name = short_enum(
                    proto::VehicleComponentDeploymentState::try_from(v).ok().map(|e| e.as_str_name()),
                    "VEHICLE_COMPONENT_DEPLOYMENT_STATE_",
                );
                if let Some(name) = name {
                    out.push((k, name));
                }
            }
        }
        if let Some(se) = &f.settings {
            let active = |a: &Option<proto::Availability>| a.as_ref().is_some_and(|a| a.active);
            for (k, on) in [
                (kind::LAMP, se.flight_light_amplification),
                (kind::IFCS_PROXIMITY, active(&se.ifcs_proximity_assist)),
                (kind::IFCS_PROXIMITY_LANDING, active(&se.ifcs_proximity_assist_landing)),
                (kind::IFCS_STABILITY, active(&se.ifcs_stability)),
                (kind::IFCS_CORE, active(&se.ifcs_core)),
                (kind::IFCS_WIND_COMP, active(&se.ifcs_wind_compensation)),
                (kind::IFCS_COMMAND, active(&se.ifcs_command_behaviour)),
                (kind::SPACEBRAKE_BOOST, se.ifcs_spacebreak_enables_boost),
                (kind::G_SAFE_OFF_BY_BOOST, se.ifcs_g_safe_disabled_by_boost),
                (kind::HUD_ADVANCED_SCM, se.advanced_hud_enabled_scm),
                (kind::HUD_ADVANCED_NAV, se.advanced_hud_enabled_nav),
                (kind::HUD_LABELS, se.advanced_hud_labels),
                (kind::COURSE_PREDICTION, se.course_prediction),
            ] {
                stats_flag(&mut out, k, on);
            }
        }
        stats_flag(&mut out, kind::BOOST_CRITICAL, f.instruments.as_ref().and_then(|i| i.boost.as_ref()).is_some_and(|b| b.critical));
    }
    if let Some(d) = &s.doors {
        let open = short_enum(
            proto::vehicle_door_state::DoorOpenState::try_from(d.open_state).ok().map(|e| e.as_str_name()),
            "DOOR_OPEN_STATE_",
        );
        let lock = short_enum(
            proto::vehicle_door_state::DoorLockState::try_from(d.lock_state).ok().map(|e| e.as_str_name()),
            "DOOR_LOCK_STATE_",
        );
        let state = [open, lock].into_iter().flatten().collect::<Vec<_>>().join("_");
        if !state.is_empty() {
            out.push((kind::DOORS, state));
        }
    }
    if let Some(a) = &s.annunciators {
        for (k, v) in [
            (kind::ANN_PWR, a.pwr),
            (kind::ANN_WPN, a.wpn),
            (kind::ANN_THR, a.thr),
            (kind::ANN_SHLD, a.shld),
            (kind::ANN_COOL, a.cool),
            (kind::ANN_QDRV, a.qdrv),
            (kind::ANN_RADR, a.radr),
            (kind::ANN_PROX, a.prox),
            (kind::ANN_HIT, a.hit),
            (kind::ANN_MISL, a.misl),
        ] {
            let name = short_enum(
                proto::vehicle_annunciator::AnnunciatorState::try_from(v).ok().map(|e| e.as_str_name()),
                "ANNUNCIATOR_STATE_",
            );
            if let Some(name) = name {
                out.push((k, name));
            }
        }
    }
    if let Some(p) = &s.power {
        for (k, on) in [
            (kind::POWER_PLANTS, p.powerplants),
            (kind::POWER_ENGINES, p.engines),
            (kind::POWER_COOLERS, p.coolers),
            (kind::POWER_LIFE_SUPPORT, p.life_support),
            (kind::POWER_GRAVITY, p.gravity_generators),
            (kind::POWER_SENSORS, p.sensors),
            (kind::POWER_SHIELD_EMITTERS, p.shield_emitters),
        ] {
            stats_flag(&mut out, k, on);
        }
    }
    stats_flag(&mut out, kind::MASTER_SPOOLING, s.master_mode.as_ref().is_some_and(|m| !m.spooled));
    out
}

/// A reading as a metric when it is a real number (the game sends FLT_MAX for "not applicable").
fn stats_metric(out: &mut Vec<(String, f64)>, name: impl Into<String>, value: f32) {
    if value.is_finite() && value.abs() < 1.0e30 {
        out.push((name.into(), f64::from(value)));
    }
}

/// Continuous vehicle readings, aggregated per minute by the recorder.
fn stats_vehicle_metrics(s: &proto::VehicleState, faces: &[f32]) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    if let Some(i) = s.flight.as_ref().and_then(|f| f.instruments.as_ref()) {
        stats_metric(&mut out, "vertical_speed", i.vertical_speed_indicator);
        stats_metric(&mut out, "atmospheric_density", i.atmospheric_density);
        if let Some(b) = &i.boost {
            stats_metric(&mut out, "boost_output", b.output);
            stats_metric(&mut out, "boost_reserves", b.reserves);
        }
    }
    for (i, level) in faces.iter().enumerate() {
        stats_metric(&mut out, format!("shield_{}", sc_stats::shield_face_name(i, faces.len())), *level);
    }
    out
}

/// Armistice zone, jurisdiction and seat from the actor state.
fn stats_actor_states(state: &proto::ActorState) -> Vec<(&'static str, String)> {
    use sc_stats::kind;
    let mut out = Vec::new();
    if let Some(l) = &state.location {
        stats_flag(&mut out, kind::ARMISTICE, l.armistice_zone);
        if let Some(j) = &l.jurisdiction {
            let name = if j.display_name.is_empty() { &j.id } else { &j.display_name };
            if !name.is_empty() {
                out.push((kind::JURISDICTION, name.clone()));
            }
        }
    }
    if !state.seat_name.is_empty() {
        out.push((kind::SEAT, state.seat_name.clone()));
    }
    out
}

/// Body, gauge and environment readings from the actor frame.
fn stats_actor_metrics(a: &proto::ActorFrame) -> Vec<(&'static str, f64)> {
    let mut out: Vec<(&'static str, f64)> = Vec::new();
    let mut add = |name: &'static str, value: f32| {
        if value.is_finite() && value.abs() < 1.0e30 {
            out.push((name, f64::from(value)));
        }
    };
    if let Some(v) = &a.vitals {
        add("body_temperature", v.body_temperature.as_ref().map_or(f32::NAN, |g| g.current));
        add("gravity", v.gravity);
        add("pressure", v.pressure);
        for (name, gauge) in [("health_fraction", &v.health), ("oxygen", &v.oxygen), ("hunger", &v.hunger), ("thirst", &v.thirst)] {
            if let Some(f) = stats_fraction(gauge) {
                add(name, f);
            }
        }
    }
    if let Some(e) = &a.environment {
        add("external_temperature", e.external_temperature);
        add("radiation_rate", e.ambient_radiation_rate);
    }
    out
}

/// Maps one telemetry message into the statistics recorder's neutral observation.
pub fn stats_frame(msg: &TelemetryStreamResponse) -> sc_stats::Frame {
    let actor = msg.actor.as_ref().map(|a| {
        let fallback = proto::ActorState::default();
        let state = a.state.as_ref().unwrap_or(&fallback);
        sc_stats::ActorObs {
            player: state.player_name.clone(),
            operator_mode: short_enum(
                proto::ActorOperatorMode::try_from(state.operator_mode).ok().map(|e| e.as_str_name()),
                "ACTOR_OPERATOR_MODE_",
            ),
            crew_role: short_enum(
                proto::ActorCrewRole::try_from(state.crew_role).ok().map(|e| e.as_str_name()),
                "ACTOR_CREW_ROLE_",
            ),
            location: state
                .location
                .as_ref()
                .map(|l| {
                    l.hierarchy
                        .iter()
                        .map(|p| sc_stats::Place { id: p.id.clone(), name: p.display_name.clone() })
                        .collect()
                })
                .unwrap_or_default(),
            contract: state.tracked_contract.as_ref().and_then(|c| c.details.as_ref()).map(|d| sc_stats::ContractObs {
                id: d.contract_id.clone(),
                title: d.title.clone(),
                giver_name: d.giver_name.clone(),
                objectives_completed: d.objectives_completed,
                objectives_total: d.objectives_total,
                ends_at_ms: d.ends_at_unix_ms,
            }),
            locomotion: short_enum(
                proto::ActorLocomotionState::try_from(state.locomotion).ok().map(|e| e.as_str_name()),
                "ACTOR_LOCOMOTION_STATE_",
            ),
            crime_stat: state.crime_stat,
            uec_balance: a.state.as_ref().map(|s| s.uec_balance),
            survival: (a.vitals.is_some() || a.environment.is_some()).then(|| {
                let v = a.vitals.clone().unwrap_or_default();
                sc_stats::SurvivalObs {
                    hunger: stats_fraction(&v.hunger),
                    thirst: stats_fraction(&v.thirst),
                    oxygen: stats_fraction(&v.oxygen),
                    heart_rate: v.heart_rate,
                    intoxication: v.intoxication_level,
                    breathable: a.environment.as_ref().map(|e| e.breathable_atmosphere),
                }
            }),
            states: stats_actor_states(state),
            metrics: stats_actor_metrics(a),
        }
    });
    let vehicle = msg.vehicle.as_ref().and_then(|v| v.state.as_ref()).map(|s| {
        let instruments = s.flight.as_ref().and_then(|f| f.instruments.as_ref());
        sc_stats::VehicleObs {
            name: s.name.clone(),
            class_name: s.class_name.clone(),
            vehicle_type: short_enum(
                proto::VehicleType::try_from(s.r#type).ok().map(|e| e.as_str_name()),
                "VEHICLE_TYPE_",
            ),
            quantum_state: s.quantum_travel.as_ref().and_then(|q| {
                short_enum(
                    proto::QuantumTravelState::try_from(q.state).ok().map(|e| e.as_str_name()),
                    "QUANTUM_TRAVEL_STATE_",
                )
            }),
            landed: s.flight.as_ref().and_then(|f| f.state.as_ref()).map(|f| f.is_landed),
            speed: instruments.map(|i| i.speed),
            g_force: instruments.and_then(|i| i.g_meter.as_ref()).map(|g| g.current),
            hull: (s.health > 0.0).then_some(s.health),
            shield_level: s.shields.as_ref().map(|x| x.level).unwrap_or(0.0),
            master_mode: s.master_mode.as_ref().and_then(|m| {
                short_enum(
                    proto::VehicleMasterMode::try_from(m.mode).ok().map(|e| e.as_str_name()),
                    "VEHICLE_MASTER_MODE_",
                )
            }),
            quantum_destination: s
                .quantum_travel
                .as_ref()
                .and_then(|q| q.destination.as_ref())
                .map(|d| if d.display_name.is_empty() { d.id.clone() } else { d.display_name.clone() }),
            quantum_remaining_m: s.quantum_travel.as_ref().map(|q| q.remaining_distance_m).unwrap_or(0.0),
            hydrogen_fuel: instruments.map(|i| i.hydrogen_fuel),
            quantum_fuel: instruments.map(|i| i.quantum_fuel),
            // The game sends FLT_MAX when the altitude doesn't apply.
            altitude: instruments.map(|i| i.altitude).filter(|a| a.is_finite() && *a < 1.0e30),
            boosting: instruments.and_then(|i| i.boost.as_ref()).is_some_and(|b| b.engaged),
            powerplants_on: s.power.as_ref().map(|p| p.powerplants),
            weapons_powered: s.power.as_ref().map(|p| p.weapons),
            shields_powered: s.power.as_ref().map(|p| p.shield_generators),
            ifcs: s.flight.as_ref().map(stats_ifcs).unwrap_or_default(),
            states: stats_vehicle_states(s),
            shield_faces: s.shields.as_ref().map(|x| x.faces.clone()).unwrap_or_default(),
            metrics: stats_vehicle_metrics(s, s.shields.as_ref().map_or(&[], |x| x.faces.as_slice())),
        }
    });
    let game = msg.game.as_ref().map(|g| sc_stats::GameObs {
        state: short_enum(proto::GameState::try_from(g.state).ok().map(|e| e.as_str_name()), "GAME_STATE_"),
        shard: g.debug.as_ref().map(|d| sc_stats::ShardObs { id: d.shard_id.clone(), name: d.shard_name.clone() }),
        game_mode: Some(g.game_mode.clone()).filter(|m| !m.is_empty()),
        menu_open: Some(g.menu_open),
        perf: g.debug.as_ref().map(|d| sc_stats::PerfObs {
            server_fps: d.server.as_ref().map(|s| s.fps).unwrap_or(0.0),
            ping_ms: d.network.as_ref().map(|n| n.ping_ms).unwrap_or(0.0),
            loss_pct: d.network.as_ref().map(|n| n.packet_loss_percent).unwrap_or(0.0),
            hitches: d.server.as_ref().map(|s| s.hitch_count).unwrap_or(0),
            client_fps: d.fps,
            frame_ms: d.frame_time_ms,
            main_ms: d.main_thread_ms,
            render_ms: d.render_thread_ms,
            gpu_ms: d.gpu_ms,
            vram_used_mb: d.vram.as_ref().map(|v| v.used_mb).unwrap_or(0),
            vram_budget_mb: d.vram.as_ref().map(|v| v.budget_mb).unwrap_or(0),
        }),
    });
    let countermeasures = msg.weapons.as_ref().map(|w| {
        w.countermeasures
            .iter()
            .filter_map(|c| {
                let kind = short_enum(
                    proto::countermeasures::CountermeasureType::try_from(c.r#type).ok().map(|e| e.as_str_name()),
                    "COUNTERMEASURE_TYPE_",
                )?;
                Some((kind, c.amount))
            })
            .collect()
    });
    let weapons = msg.weapons.as_ref().map(|w| sc_stats::WeaponsObs {
        preset: Some(w.preset_name.clone()).filter(|p| !p.is_empty()),
        gimbals_locked: w.settings.as_ref().is_some_and(|s| s.gimbals_locked),
        staggered_fire: w.settings.as_ref().is_some_and(|s| s.staggered_fire),
    });
    let events = msg.events.as_ref().map(|e| e.events.iter().filter_map(stats_event).collect()).unwrap_or_default();
    let turret_lamp = msg.turret.as_ref().map(|t| t.light_amplification);
    let feedback = msg
        .force_feedback
        .as_ref()
        .map(|f| sc_stats::FeedbackObs { gunfire: f.gunfire, stick_shaker: f.stick_shaker });
    sc_stats::Frame { actor, vehicle, game, events, countermeasures, weapons, turret_lamp, feedback }
}
