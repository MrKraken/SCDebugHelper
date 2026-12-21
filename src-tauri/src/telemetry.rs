//! Client for the game's `GameTelemetryService/TelemetryStream` (hosted by the SC client, default
//! `127.0.0.1:2942`, plaintext HTTP/2). Only what a debug display needs is kept in the snapshot, which is pushed
//! to the windows as `telemetry:state`, coalesced to ~4 Hz. Every frame is also offered to the stats recorder.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tonic::transport::Endpoint;

pub mod proto {
    tonic::include_proto!("sc.game.telemetry.v1");
}

use proto::game_telemetry_service_client::GameTelemetryServiceClient;
use proto::{TelemetryStreamRequest, TelemetryStreamResponse};

pub const STATE_EVENT: &str = "telemetry:state";

/// The statistics recorder, when enabled, and whether live telemetry frames are fed to it.
#[derive(Default)]
pub struct Stats {
    pub recorder: Mutex<Option<Arc<sc_stats::Recorder>>>,
    pub observe: AtomicBool,
}

pub type StatsSlot = Arc<Stats>;

fn recorder(slot: &StatsSlot) -> Option<Arc<sc_stats::Recorder>> {
    slot.recorder.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

const EMIT_INTERVAL: Duration = Duration::from_millis(250);
const STALE_AFTER: Duration = Duration::from_secs(3);
const RECONNECT_AFTER: Duration = Duration::from_secs(15);

// ── Snapshot ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConnState {
    #[default]
    Offline,
    Connecting,
    /// Connected to the game, but no frames are arriving (not loaded in).
    Waiting,
    Online,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub status: ConnState,
    pub message: String,
    pub address: String,
    /// Where the passphrase in use came from, or why detection found none. Never the passphrase itself.
    pub passphrase_source: Option<String>,
    pub player_name: Option<String>,
    pub game_mode: Option<String>,
    /// Absent while the game does not send `GameDebugInfo`.
    pub debug: Option<DebugDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DebugDto {
    pub fps: Option<f32>,
    pub frame_time_ms: f32,
    pub main_thread_ms: f32,
    pub render_thread_ms: f32,
    pub gpu_ms: f32,
    pub vram_used_mb: Option<u32>,
    pub vram_budget_mb: Option<u32>,
    pub server_fps: Option<f32>,
    pub ping_ms: Option<f32>,
    pub packet_loss_percent: Option<f32>,
    pub hitch_count: Option<u32>,
    pub shard_id: String,
    pub shard_name: String,
}

/// `VEHICLE_MASTER_MODE_SCM` with prefix `VEHICLE_MASTER_MODE_` → `scm`; UNSPECIFIED → None.
fn short_enum(name: Option<&str>, prefix: &str) -> Option<String> {
    let rest = name?.strip_prefix(prefix)?;
    (rest != "UNSPECIFIED").then(|| rest.to_ascii_lowercase())
}

fn nonzero(v: f32) -> Option<f32> {
    (v != 0.0).then_some(v)
}

fn debug_dto(d: &proto::GameDebugInfo) -> DebugDto {
    DebugDto {
        fps: nonzero(d.fps),
        frame_time_ms: d.frame_time_ms,
        main_thread_ms: d.main_thread_ms,
        render_thread_ms: d.render_thread_ms,
        gpu_ms: d.gpu_ms,
        vram_used_mb: d.vram.as_ref().map(|v| v.used_mb),
        vram_budget_mb: d.vram.as_ref().map(|v| v.budget_mb),
        server_fps: d.server.as_ref().and_then(|s| nonzero(s.fps)),
        ping_ms: d.network.as_ref().map(|n| n.ping_ms),
        packet_loss_percent: d.network.as_ref().map(|n| n.packet_loss_percent),
        hitch_count: d.server.as_ref().map(|s| s.hitch_count),
        shard_id: d.shard_id.clone(),
        shard_name: d.shard_name.clone(),
    }
}

/// Merges one frame into the snapshot. Returns true when the UI should be updated immediately instead of waiting
/// for the next coalesced emit (shard changes).
pub fn apply_frame(snapshot: &mut Snapshot, msg: &TelemetryStreamResponse) -> bool {
    let mut immediate = false;
    if let Some(name) = msg.actor.as_ref().and_then(|a| a.state.as_ref()).map(|s| s.player_name.clone()) {
        if !name.is_empty() {
            snapshot.player_name = Some(name);
        }
    }
    if let Some(game) = &msg.game {
        let before = snapshot.debug.as_ref().map(|d| d.shard_id.clone());
        if let Some(debug) = game.debug.as_ref() {
            snapshot.debug = Some(debug_dto(debug));
        }
        immediate |= before != snapshot.debug.as_ref().map(|d| d.shard_id.clone());
        snapshot.game_mode = Some(game.game_mode.clone()).filter(|m| !m.is_empty());
    }
    immediate
}

// The mapping into the statistics recorder's observations.
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../crates/sc-stats/shared/stats_frame.rs"));

// ── Listener ─────────────────────────────────────────────────────────────────

type Shared = Arc<Mutex<Snapshot>>;
type Emit = Arc<dyn Fn(Snapshot) + Send + Sync>;

/// Owns the listener task; dropping it stops the stream.
pub struct TelemetryHandle {
    connection: Connection,
    shared: Shared,
    stats: StatsSlot,
    task: tauri::async_runtime::JoinHandle<()>,
}

/// What the listener connects with; changing any of it restarts the listener.
#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    pub address: String,
    /// The passphrase typed in Settings; sent when detection is off or finds nothing.
    pub passphrase: String,
    /// Read the passphrase from the game's profile before each connection attempt.
    pub auto_passphrase: bool,
    /// Channel folders to search for the game profile when the game isn't running.
    pub search_roots: Vec<std::path::PathBuf>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("address", &self.address)
            .field("passphrase", &"<redacted>")
            .field("auto_passphrase", &self.auto_passphrase)
            .field("search_roots", &self.search_roots)
            .finish()
    }
}

impl TelemetryHandle {
    pub fn matches(&self, connection: &Connection) -> bool {
        self.connection == *connection
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().unwrap().clone()
    }
}

impl Drop for TelemetryHandle {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(recorder) = recorder(&self.stats) {
            recorder.stream_lost();
        }
    }
}

pub fn spawn(app: AppHandle, connection: Connection, stats: StatsSlot) -> TelemetryHandle {
    let shared: Shared = Arc::new(Mutex::new(Snapshot { address: connection.address.clone(), ..Default::default() }));
    let emit: Emit = Arc::new(move |snapshot| {
        crate::tray::refresh(&app, &snapshot);
        let _ = app.emit(STATE_EVENT, snapshot);
    });
    let task = tauri::async_runtime::spawn(run(shared.clone(), connection.clone(), emit, stats.clone()));
    TelemetryHandle { connection, shared, stats, task }
}

/// The game sends a tracked contract's details only when its `revision` changes (including the first frame of a
/// stream); later frames carry the revision alone. Restores the details so every frame is self-contained, which
/// the recorder's contract tracking relies on.
#[derive(Default)]
struct ContractCache(Option<(u32, proto::ContractDetails)>);

impl ContractCache {
    fn fill(&mut self, msg: &mut TelemetryStreamResponse) {
        let Some(state) = msg.actor.as_mut().and_then(|a| a.state.as_mut()) else { return };
        let Some(contract) = state.tracked_contract.as_mut() else {
            self.0 = None;
            return;
        };
        if let Some(details) = &contract.details {
            self.0 = Some((contract.revision, details.clone()));
            return;
        }
        match &self.0 {
            Some((revision, details)) if *revision == contract.revision => contract.details = Some(details.clone()),
            _ => self.0 = None,
        }
    }
}

struct Backoff(u32);

impl Backoff {
    fn next(&mut self) -> Duration {
        let d = Duration::from_millis((1000u64 << self.0.min(4)).min(10_000));
        self.0 += 1;
        d
    }
}

fn describe(err: &(dyn std::error::Error + 'static), address: &str) -> String {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = source {
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::ConnectionRefused {
                return not_reachable(address);
            }
        }
        source = e.source();
    }
    let text = err.to_string();
    if text.contains("refused") || format!("{err:?}").contains("ConnectionRefused") {
        return not_reachable(address);
    }
    text
}

fn not_reachable(address: &str) -> String {
    format!(
        "Game telemetry not reachable at {address}. Is Star Citizen running with telemetry enabled? \
         Add server.game.telemetry.enabled = 1 to user.cfg, or set GRPC_CLIENT_SERVER_ENABLED=true."
    )
}

fn set_status(shared: &Shared, emit: &Emit, status: ConnState, message: impl Into<String>) {
    let snapshot = {
        let mut s = shared.lock().unwrap();
        s.status = status;
        s.message = message.into();
        if status != ConnState::Online && status != ConnState::Waiting {
            s.debug = None;
            s.game_mode = None;
        }
        s.clone()
    };
    emit(snapshot);
}

/// Why a stream attempt ended.
struct Ended {
    /// Whether any frame arrived.
    received: bool,
    message: String,
    /// The game refused the passphrase (or required one).
    rejected: bool,
}

fn ended(received: bool, message: impl Into<String>) -> Ended {
    Ended { received, message: message.into(), rejected: false }
}

/// Picks the passphrase off the async threads: reading the game profile touches the disk and scans processes.
async fn resolve(connection: &Connection) -> sc_passphrase::Resolved {
    let owned = connection.clone();
    tokio::task::spawn_blocking(move || sc_passphrase::resolve(owned.auto_passphrase, &owned.passphrase, &owned.search_roots))
        .await
        .unwrap_or_else(|_| sc_passphrase::resolve_with(false, &connection.passphrase, || Err(sc_passphrase::Miss::NoGame)))
}

async fn run(shared: Shared, connection: Connection, emit: Emit, stats: StatsSlot) {
    let address = connection.address.clone();
    let mut backoff = Backoff(0);
    // The phrase the game last refused. Re-sending the same one only backs off further; a different one retries at once.
    let mut refused: Option<String> = None;
    loop {
        let resolved = resolve(&connection).await;
        if refused.as_ref().is_some_and(|phrase| *phrase != resolved.phrase) {
            refused = None;
            backoff = Backoff(0);
        }
        shared.lock().unwrap().passphrase_source = resolved.label();
        set_status(&shared, &emit, ConnState::Connecting, format!("Connecting to {address}"));
        let end = stream_once(&shared, &emit, &address, &resolved, &stats).await;
        if let Some(recorder) = recorder(&stats) {
            recorder.stream_lost();
        }
        if end.received {
            backoff = Backoff(0);
        }
        if end.rejected {
            refused = Some(resolved.phrase.clone());
        }
        log::info!("telemetry: {}", end.message);
        set_status(&shared, &emit, ConnState::Offline, end.message);
        tokio::time::sleep(backoff.next()).await;
    }
}

/// Builds the stream request; the game expects `authorization: Bearer <passphrase>` when a passphrase is set.
fn stream_request(passphrase: &str) -> Result<tonic::Request<TelemetryStreamRequest>, String> {
    let mut request = tonic::Request::new(TelemetryStreamRequest {});
    if !passphrase.is_empty() {
        let value = tonic::metadata::MetadataValue::try_from(format!("Bearer {passphrase}"))
            .map_err(|_| "The telemetry passphrase contains characters that cannot be sent. Re-enter it in Settings.".to_string())?;
        request.metadata_mut().insert("authorization", value);
    }
    Ok(request)
}

fn rejected(status: &tonic::Status, resolved: &sc_passphrase::Resolved) -> Ended {
    if status.code() != tonic::Code::Unauthenticated {
        return ended(false, format!("Telemetry stream rejected: {}", status.message()));
    }
    use sc_passphrase::Source;
    let message = match &resolved.source {
        Source::Missing { detect_miss: Some(miss) } => format!(
            "The game requires a telemetry passphrase. {}. You can also enter it in Settings.",
            miss.message()
        ),
        Source::Missing { detect_miss: None } => "The game requires a telemetry passphrase. Enter it in Settings.".into(),
        Source::Detected { .. } => "The game rejected the passphrase read from its profile. Check it in Options > Comms, FOIP, VR & Head Tracking, \
                                    or turn off detection and enter it in Settings."
            .into(),
        Source::Manual { .. } => "The game rejected the telemetry passphrase. Check it in Settings.".into(),
    };
    Ended { received: false, message, rejected: true }
}

/// Streams until the connection ends; reports whether any frame arrived and why it ended.
async fn stream_once(shared: &Shared, emit: &Emit, address: &str, resolved: &sc_passphrase::Resolved, stats: &StatsSlot) -> Ended {
    let endpoint = match Endpoint::from_shared(format!("http://{address}")) {
        Ok(e) => e.connect_timeout(Duration::from_secs(3)).tcp_nodelay(true),
        Err(e) => return ended(false, format!("Invalid telemetry address '{address}': {e}")),
    };
    let channel = match endpoint.connect().await {
        Ok(c) => c,
        Err(e) => return ended(false, describe(&e, address)),
    };
    let request = match stream_request(&resolved.phrase) {
        Ok(r) => r,
        Err(e) => return ended(false, e),
    };
    let mut client = GameTelemetryServiceClient::new(channel);
    let mut stream = match client.telemetry_stream(request).await {
        Ok(r) => r.into_inner(),
        Err(status) => return rejected(&status, resolved),
    };

    log::info!("telemetry: connected to {address}");
    set_status(shared, emit, ConnState::Waiting, "Connected, but no player data. Are you loaded into the game?");
    let mut received = false;
    let mut last_frame = Instant::now();
    let mut last_emit = Instant::now();
    let mut dirty = false;
    let mut contracts = ContractCache::default();
    loop {
        match tokio::time::timeout(EMIT_INTERVAL, stream.message()).await {
            Ok(Ok(Some(mut msg))) => {
                contracts.fill(&mut msg);
                received = true;
                last_frame = Instant::now();
                if stats.observe.load(Ordering::Relaxed) {
                    if let Some(recorder) = recorder(stats) {
                        recorder.observe(&stats_frame(&msg));
                    }
                }
                let (immediate, promoted) = {
                    let mut s = shared.lock().unwrap();
                    let immediate = apply_frame(&mut s, &msg);
                    let promoted = s.status != ConnState::Online;
                    if promoted {
                        s.status = ConnState::Online;
                        s.message.clear();
                    }
                    (immediate, promoted)
                };
                dirty = true;
                if immediate || promoted {
                    flush(shared, emit, &mut dirty, &mut last_emit);
                }
            }
            Ok(Ok(None)) => return ended(received, "Telemetry stream ended"),
            Ok(Err(status)) => return ended(received, format!("Telemetry stream error: {}", status.message())),
            Err(_) => {}
        }
        if dirty && last_emit.elapsed() >= EMIT_INTERVAL {
            flush(shared, emit, &mut dirty, &mut last_emit);
        }
        let idle = last_frame.elapsed();
        if idle > RECONNECT_AFTER {
            return ended(received, "No telemetry for 15 s; reconnecting");
        }
        let online = shared.lock().unwrap().status == ConnState::Online;
        if idle > STALE_AFTER && online {
            if let Some(recorder) = recorder(stats) {
                recorder.stream_lost();
            }
            set_status(shared, emit, ConnState::Waiting, "Connected, but no player data. Are you loaded into the game?");
        }
    }
}

fn flush(shared: &Shared, emit: &Emit, dirty: &mut bool, last_emit: &mut Instant) {
    let snapshot = shared.lock().unwrap().clone();
    emit(snapshot);
    *dirty = false;
    *last_emit = Instant::now();
}
