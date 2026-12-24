//! The recorder: owns the database connection, holds the writer lease, and runs a worker thread
//! for process detection, heartbeats and retention.

use crate::db::{self, SqliteSink};
use crate::gear::{self, GearTracker};
use crate::model::Frame;
use crate::process;
use crate::tracker::{GameProcess, Tracker};
use sc_gamelog::{LogParser, Tailer, kind as log_kind, parse_timestamp};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

const SLOW_INTERVAL_MS: i64 = 5_000;
const PURGE_INTERVAL_MS: i64 = 6 * 3_600_000;
const DAY_MS: i64 = 86_400_000;
/// Log events older than this when they are read (the game was already running, or the log was backed up) are
/// not tagged with the telemetry's current location, vehicle and shard, which would be wrong for them.
const LIVE_EVENT_MS: i64 = 15_000;

#[derive(Debug, Clone)]
pub struct RecorderConfig {
    pub db_path: PathBuf,
    /// Shown as the database writer lease holder.
    pub app: String,
    /// Delete history older than this many days; 0 keeps everything.
    pub retention_days: u32,
    /// Track the StarCitizen.exe process. Disable in tests.
    pub watch_process: bool,
    /// Also record the events in the game's `Game.log`. Off keeps the log out of the database entirely.
    pub ingest_log: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecorderState {
    /// This instance holds the writer lease and is recording.
    Recording,
    /// Another instance is recording into the same database.
    Passive,
}

/// Follows one `Game.log` and parses it.
struct LogIngest {
    tailer: Tailer,
    parser: LogParser,
    gear: GearTracker,
    /// When the gear still in use was last written, to extend it every few seconds rather than on every line.
    gear_written_ms: i64,
    /// The account's current character, from the log's login lines; names the player for log events.
    character: Option<String>,
    last_error: Option<String>,
}

struct Inner {
    tracker: Tracker<SqliteSink>,
    owner: String,
    app: String,
    leader: bool,
    retention_days: u32,
    last_purge_ms: Option<i64>,
    process: Option<Option<GameProcess>>,
    log: Option<LogIngest>,
    ingest_log: bool,
}

impl Inner {
    fn exec(&self, sql: &str) -> bool {
        match self.tracker.sink().conn.execute_batch(sql) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("stats: {sql}: {e}");
                false
            }
        }
    }

    /// Follows `path` for Game.log events. A path already being followed keeps its position.
    fn follow_game_log(&mut self, path: &Path) {
        if !self.ingest_log {
            return;
        }
        if self.log.as_ref().is_none_or(|l| l.tailer.path() != path) {
            self.log = Some(LogIngest {
                tailer: Tailer::new(path),
                parser: LogParser::new(),
                gear: GearTracker::default(),
                gear_written_ms: 0,
                character: None,
                last_error: None,
            });
        }
    }

    /// Re-derives the missions from Game.log (and links the telemetry's tracking stints to them), then explains the
    /// aUEC changes (payouts, purchases, RRR fees) now that the log may have more to say about them. Runs on every
    /// slow tick too, because a mission can become lost just by time passing.
    fn settle_contracts(&mut self) {
        if !self.leader {
            return;
        }
        match crate::missions::rebuild(&self.tracker.sink().conn, db::now_ms()) {
            Ok(n) if n > 0 => log::info!("stats: updated {n} missions from Game.log"),
            Ok(_) => {}
            Err(e) => log::warn!("stats: could not update missions from Game.log: {e}"),
        }
        if let Err(e) = crate::money::classify_money_events(&self.tracker.sink().conn, db::now_ms()) {
            log::warn!("stats: could not classify aUEC changes: {e}");
        }
    }

    /// Records the events written to Game.log since the last call. Only the lease holder reads the log.
    fn ingest_log(&mut self, now: i64) {
        if !self.leader {
            return;
        }
        let Some(ingest) = self.log.as_mut() else { return };
        let lines = match ingest.tailer.poll() {
            Ok(lines) => {
                ingest.last_error = None;
                lines
            }
            Err(e) => {
                let message = e.to_string();
                if ingest.last_error.as_ref() != Some(&message) {
                    log::warn!("stats: cannot read {}: {message}", ingest.tailer.path().display());
                    ingest.last_error = Some(message);
                }
                return;
            }
        };
        let mut events = Vec::new();
        for line in &lines {
            let parsed = ingest.parser.parse_line(line);
            if let Some((at, _)) = parse_timestamp(line) {
                ingest.gear.line(at, &parsed);
            }
            // Attachments are kept as time per slot in `gear`, not line by line.
            events.extend(parsed.into_iter().filter(|e| e.kind != log_kind::ATTACHED));
        }
        let gear = if ingest.gear.changed() || (!lines.is_empty() && now - ingest.gear_written_ms >= SLOW_INTERVAL_MS) {
            ingest.gear_written_ms = now;
            ingest.gear.take_rows()
        } else {
            Vec::new()
        };
        for e in &events {
            if e.kind == log_kind::LOGIN_CHARACTER && e.state.as_deref() == Some("current") {
                ingest.character = e.subject.clone();
            }
        }
        let character = ingest.character.clone();
        let oldest = (self.retention_days > 0).then(|| now - i64::from(self.retention_days) * DAY_MS);
        let live = self.tracker.log_context();
        if !gear.is_empty() && self.exec("BEGIN") {
            for row in gear.iter().filter(|g| oldest.is_none_or(|t| g.end_ms >= t)) {
                if let Err(e) = gear::write(&self.tracker.sink().conn, row, &live) {
                    log::warn!("stats: could not record gear: {e}");
                }
            }
            self.exec("COMMIT");
        }
        if events.is_empty() {
            return;
        }

        if !self.exec("BEGIN") {
            return;
        }
        for e in events.iter().filter(|e| oldest.is_none_or(|t| e.at_ms >= t)) {
            let mut context = live.clone();
            context.player = character.clone().or(context.player);
            if now - e.at_ms > LIVE_EVENT_MS {
                context.location = None;
                context.vehicle = None;
                context.shard_id = None;
                context.shard_name = None;
            }
            if let Err(err) = db::record_log_event(&self.tracker.sink().conn, e, &context) {
                log::warn!("stats: could not record a {} log event: {err}", e.kind);
            }
        }
        self.exec("COMMIT");
        self.settle_contracts();
    }

    /// Takes or refreshes the lease and writes a heartbeat; handles gaining and losing leadership.
    fn maintain(&mut self, now: i64) {
        if !self.exec("BEGIN IMMEDIATE") {
            return;
        }
        let held = db::claim_lease(&self.tracker.sink().conn, &self.owner, &self.app, now);
        match held {
            Ok(true) => {
                if !self.leader {
                    match db::recover_open(&self.tracker.sink().conn) {
                        Ok(n) if n > 0 => log::info!("stats: closed {n} intervals left open by a previous run"),
                        Ok(_) => {}
                        Err(e) => log::warn!("stats: crash recovery failed: {e}"),
                    }
                    self.leader = true;
                    log::info!("stats: recording as {}", self.app);
                    if let Some(p) = self.process.clone() {
                        self.tracker.set_process(now, p.as_ref());
                    }
                }
                self.tracker.heartbeat(now);
            }
            Ok(false) => {
                if self.leader {
                    self.leader = false;
                    self.tracker.forget();
                    log::info!("stats: another instance is recording; this one is passive");
                }
            }
            Err(e) => log::warn!("stats: lease: {e}"),
        }
        self.exec("COMMIT");

        if self.leader && self.last_purge_ms.is_none_or(|t| now - t >= PURGE_INTERVAL_MS) {
            self.last_purge_ms = Some(now);
            match db::purge_older_than(&self.tracker.sink().conn, self.retention_days, now) {
                Ok(n) if n > 0 => log::info!("stats: purged {n} old rows"),
                Ok(_) => {}
                Err(e) => log::warn!("stats: retention purge failed: {e}"),
            }
        }
    }

    fn report_process(&mut self, now: i64, game: Option<GameProcess>) {
        if let Some(path) = game.as_ref().and_then(|g| g.game_log.clone()) {
            self.follow_game_log(&path);
        }
        if self.leader {
            self.tracker.set_process(now, game.as_ref());
        }
        self.process = Some(game);
    }
}

pub struct Recorder {
    inner: Arc<Mutex<Inner>>,
    db_path: PathBuf,
    retention_days: u32,
    ingest_log: bool,
    stop: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(|e| e.into_inner())
}

fn owner_id(app: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{app}-{}-{nanos}", std::process::id())
}

impl Recorder {
    pub fn start(config: RecorderConfig) -> Result<Recorder, String> {
        let conn = db::open(&config.db_path)?;
        let mut inner = Inner {
            tracker: Tracker::new(SqliteSink::new(conn)),
            owner: owner_id(&config.app),
            app: config.app.clone(),
            leader: false,
            retention_days: config.retention_days,
            last_purge_ms: None,
            process: None,
            log: None,
            ingest_log: config.ingest_log,
        };
        inner.maintain(db::now_ms());
        let inner = Arc::new(Mutex::new(inner));

        let (stop, rx) = mpsc::channel();
        let worker = {
            let inner = inner.clone();
            let watch_process = config.watch_process;
            let db_path = config.db_path.clone();
            std::thread::Builder::new()
                .name("sc-stats".into())
                .spawn(move || worker(inner, rx, watch_process, db_path))
                .map_err(|e| format!("could not start the stats worker: {e}"))?
        };
        Ok(Recorder {
            inner,
            db_path: config.db_path,
            retention_days: config.retention_days,
            ingest_log: config.ingest_log,
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn retention_days(&self) -> u32 {
        self.retention_days
    }

    pub fn ingest_log(&self) -> bool {
        self.ingest_log
    }

    pub fn state(&self) -> RecorderState {
        if lock(&self.inner).leader { RecorderState::Recording } else { RecorderState::Passive }
    }

    /// Feeds one telemetry message. Cheap when this instance is passive.
    pub fn observe(&self, frame: &Frame) {
        let mut inner = lock(&self.inner);
        if inner.leader {
            inner.tracker.apply(db::now_ms(), frame);
        }
    }

    /// The telemetry stream went stale or offline.
    pub fn stream_lost(&self) {
        let mut inner = lock(&self.inner);
        if inner.leader {
            inner.tracker.stream_lost(db::now_ms());
        }
    }

    /// Renews the lease now instead of waiting for the worker (used by tests and on settings changes).
    pub fn refresh(&self) {
        lock(&self.inner).maintain(db::now_ms());
    }

    /// Deletes recorded history, keeping intervals that are open right now.
    pub fn clear_history(&self) -> Result<(), String> {
        db::clear_history(&lock(&self.inner).tracker.sink().conn).map_err(|e| e.to_string())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let mut inner = lock(&self.inner);
        if inner.leader {
            let now = db::now_ms();
            inner.ingest_log(now);
            inner.tracker.finish(now);
            db::release_lease(&inner.tracker.sink().conn, &inner.owner);
            inner.leader = false;
        }
    }
}

/// Fills in gear from logs written before it was recorded: once per install folder, on its own thread so that a
/// pile of logs doesn't hold up the heartbeat.
struct Backfill {
    /// Folders looked at in this run. One that failed is tried again the next time the app starts.
    seen: Vec<PathBuf>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Backfill {
    fn new() -> Self {
        Self { seen: Vec::new(), stop: Arc::new(AtomicBool::new(false)), thread: None }
    }

    /// Starts on the default installs, and on the running game's own folder once it is known.
    fn poll(&mut self, inner: &Mutex<Inner>, db_path: &Path) {
        if self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let (running, retention_days) = {
            let inner = lock(inner);
            if !inner.leader || !inner.ingest_log {
                return;
            }
            let running = inner.log.as_ref().and_then(|l| l.tailer.path().parent()).map(Path::to_path_buf);
            (running, inner.retention_days)
        };
        let roots: Vec<PathBuf> = sc_passphrase::candidate_roots(None, running.as_slice())
            .into_iter()
            .filter(|r| !self.seen.contains(r))
            .collect();
        if roots.is_empty() {
            return;
        }
        self.seen.extend(roots.iter().cloned());
        let (db_path, stop) = (db_path.to_path_buf(), self.stop.clone());
        let spawned = std::thread::Builder::new().name("sc-stats-gear".into()).spawn(move || {
            for root in roots {
                match gear::backfill(&db_path, &root, retention_days, db::now_ms(), &stop) {
                    Ok(Some(n)) => log::info!("stats: added {n} gear records from the logs in {}", root.display()),
                    Ok(None) => {}
                    Err(e) => log::warn!("stats: could not add gear from old logs: {e}"),
                }
            }
        });
        match spawned {
            Ok(thread) => self.thread = Some(thread),
            Err(e) => log::warn!("stats: could not start reading old logs: {e}"),
        }
    }
}

impl Drop for Backfill {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn worker(inner: Arc<Mutex<Inner>>, stop: mpsc::Receiver<()>, watch_process: bool, db_path: PathBuf) {
    let mut last_slow = db::now_ms();
    let mut backfill = Backfill::new();
    loop {
        match stop.recv_timeout(Duration::from_secs(1)) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        let now = db::now_ms();
        if now - last_slow >= SLOW_INTERVAL_MS {
            last_slow = now;
            let game = watch_process.then(process::detect_game);
            {
                let mut inner = lock(&inner);
                if let Some(game) = game {
                    inner.report_process(now, game);
                }
                inner.maintain(now);
                inner.ingest_log(now);
                inner.settle_contracts();
            }
            if watch_process {
                backfill.poll(&inner, &db_path);
            }
        } else {
            let mut inner = lock(&inner);
            if inner.leader {
                inner.tracker.tick(now);
                inner.ingest_log(now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_db;
    use crate::model::{ActorObs, EventKind};

    fn config(path: &Path, app: &str) -> RecorderConfig {
        RecorderConfig { db_path: path.to_path_buf(), app: app.into(), retention_days: 0, watch_process: false, ingest_log: true }
    }

    fn count(path: &Path, sql: &str) -> i64 {
        db::open(path).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn frame() -> Frame {
        Frame {
            actor: Some(ActorObs { player: "K".into(), operator_mode: Some("flight".into()), ..Default::default() }),
            events: vec![EventKind::Downed],
            ..Default::default()
        }
    }

    #[test]
    fn records_and_closes_cleanly() {
        let path = temp_db("recorder");
        let recorder = Recorder::start(config(&path, "test")).unwrap();
        assert_eq!(recorder.state(), RecorderState::Recording);
        recorder.observe(&frame());
        recorder.observe(&frame());
        drop(recorder);

        assert_eq!(count(&path, "SELECT COUNT(*) FROM intervals WHERE kind = 'operator_mode'"), 1);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM intervals WHERE open = 1"), 0, "shutdown closes intervals");
        assert_eq!(count(&path, "SELECT COUNT(*) FROM events WHERE kind = 'downed'"), 2);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM writer"), 0, "shutdown releases the lease");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn only_one_instance_records_and_the_other_takes_over() {
        let path = temp_db("handover");
        let first = Recorder::start(config(&path, "app")).unwrap();
        let second = Recorder::start(config(&path, "other-instance")).unwrap();
        assert_eq!(first.state(), RecorderState::Recording);
        assert_eq!(second.state(), RecorderState::Passive);

        first.observe(&frame());
        second.observe(&frame());
        assert_eq!(count(&path, "SELECT COUNT(*) FROM events"), 1, "the passive instance does not double-record");

        drop(first);
        second.refresh();
        assert_eq!(second.state(), RecorderState::Recording);
        second.observe(&frame());
        assert_eq!(count(&path, "SELECT COUNT(*) FROM events"), 2);
        drop(second);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn game_log_events_are_recorded_once_and_only_by_the_leader() {
        let path = temp_db("gamelog");
        let log = path.parent().unwrap().join("Game.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &log,
            "<2026-12-19T09:00:00.000Z> [Notice] <AccountLoginCharacterStatus_Character> Character: createdAt 1 - updatedAt 2 - geid 7 - accountId 9 - name Pilot - state STATE_CURRENT [Team]\n\
             <2026-12-19T09:00:01.000Z> [Notice] <Actor Death> CActor::Kill: 'PU_Human_Enemy_GroundCombat_NPC_ASD_grunt_55' [55] in zone 'Z' killed by 'Pilot' [7] using 'rifle_1' [Class rifle] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]\n",
        )
        .unwrap();

        let leader = Recorder::start(config(&path, "app")).unwrap();
        let passive = Recorder::start(config(&path, "other-instance")).unwrap();
        for recorder in [&leader, &passive] {
            let mut inner = lock(&recorder.inner);
            inner.follow_game_log(&log);
            inner.ingest_log(db::now_ms());
            inner.ingest_log(db::now_ms());
        }
        assert_eq!(count(&path, "SELECT COUNT(*) FROM log_events WHERE kind = 'kill'"), 1, "once, and only the leader reads");
        assert_eq!(count(&path, "SELECT COUNT(*) FROM log_events WHERE kind = 'login_character'"), 1);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM log_events WHERE kind = 'kill' AND player = 'Pilot'"), 1, "named by the login line");

        // A fresh reader (a restart, or a handover) reads the file from the top and records nothing twice.
        drop(leader);
        passive.refresh();
        assert_eq!(passive.state(), RecorderState::Recording);
        {
            let mut inner = lock(&passive.inner);
            inner.ingest_log(db::now_ms());
        }
        assert_eq!(count(&path, "SELECT COUNT(*) FROM log_events"), 2);
        drop(passive);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn gear_is_recorded_as_time_not_as_log_events() {
        let path = temp_db("gear_live");
        let log = path.parent().unwrap().join("Game.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&log, crate::gear::tests::session()).unwrap();
        for _ in 0..2 {
            // The second run reads the same log from the top.
            let recorder = Recorder::start(config(&path, "app")).unwrap();
            let mut inner = lock(&recorder.inner);
            inner.follow_game_log(&log);
            inner.ingest_log(db::now_ms());
        }
        assert_eq!(count(&path, "SELECT COUNT(*) FROM log_events WHERE kind = 'attached'"), 0);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM gear WHERE item = 'helmet_a'"), 1, "once, however often it is read");
        assert_eq!(count(&path, "SELECT SUM(end_ms - start_ms) FROM gear WHERE item = 'helmet_a'"), 600_000);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missions_come_from_game_log_and_tracked_contracts_are_linked_to_them() {
        let path = temp_db("missions");
        let log = path.parent().unwrap().join("Game.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = db::now_ms();
        let stamp = |ms: i64| {
            let secs = ms.div_euclid(1000);
            let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
            // Civil date from days since the epoch (Howard Hinnant's algorithm).
            let z = days + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = yoe + era * 400 + i64::from(m <= 2);
            format!("<{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z>", rest / 3600, rest / 60 % 60, rest % 60, ms.rem_euclid(1000))
        };
        let accept = |ms: i64, id: &str| format!("{} [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  Ship In Distress <EM4>[300 Rep] [BP]</EM4>: \" [0] to queue. New queue size: 1, MissionId: [{id}], ObjectiveId: [] [Team]", stamp(ms));
        std::fs::write(
            &log,
            format!(
                "{} [Notice] <AccountLoginCharacterStatus_Character> Character: createdAt 1 - updatedAt 2 - geid 7 - accountId 9 - name K - state STATE_CURRENT [Team]
{}
{}
",
                stamp(now - 120_000),
                accept(now - 60_000, "58d64f75-3d6d-47da-8296-a6e63060020e"),
                accept(now - 30_000, "58d64f75-3d6d-47da-8296-a6e63060020e"),
            ),
        )
        .unwrap();

        let recorder = Recorder::start(config(&path, "app")).unwrap();
        let tracked = Frame {
            actor: Some(ActorObs {
                player: "K".into(),
                contract: Some(crate::model::ContractObs { id: "48c283cc".into(), title: "Ship In Distress [300 Rep] [BP]".into(), giver_name: "Giver".into(), ..Default::default() }),
                ..Default::default()
            }),
            ..Default::default()
        };
        recorder.observe(&tracked);
        {
            let mut inner = lock(&recorder.inner);
            inner.follow_game_log(&log);
            inner.ingest_log(db::now_ms());
        }
        assert_eq!(count(&path, "SELECT COUNT(*) FROM missions"), 1, "the re-announcement is the same mission");
        assert_eq!(count(&path, "SELECT COUNT(*) FROM missions WHERE outcome IS NULL"), 1);
        assert_eq!(
            count(&path, "SELECT COUNT(*) FROM contract_tracks WHERE mission_id = '58d64f75-3d6d-47da-8296-a6e63060020e' AND link = 'auto'"),
            1,
            "the tracked contract is linked to its mission by title and time"
        );
        drop(recorder);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM contract_tracks WHERE open = 1"), 0, "shutdown closes the stint");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_new_writer_closes_intervals_left_by_a_crash() {
        let path = temp_db("crash");
        let recorder = Recorder::start(config(&path, "app")).unwrap();
        recorder.observe(&frame());
        drop(recorder);

        // Make it look like the writer died: intervals still open and a stale lease.
        let conn = db::open(&path).unwrap();
        conn.execute("UPDATE intervals SET open = 1", []).unwrap();
        conn.execute(
            "INSERT INTO writer (id, owner, app, heartbeat_ms) VALUES (1, 'dead', 'app', ?1)",
            [db::now_ms() - db::LEASE_STALE_MS - 1_000],
        )
        .unwrap();
        drop(conn);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM intervals WHERE open = 1"), 2);

        let next = Recorder::start(config(&path, "app")).unwrap();
        assert_eq!(next.state(), RecorderState::Recording);
        assert_eq!(count(&path, "SELECT COUNT(*) FROM intervals WHERE open = 1"), 0);
        drop(next);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
