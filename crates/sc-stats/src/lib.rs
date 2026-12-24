//! Records Star Citizen telemetry into a SQLite database and summarises it by date range.
//!
//! Each app maps its own telemetry frames into [`Frame`]s and feeds a [`Recorder`]; the page and
//! API read the same database through [`query`].

pub mod db;
pub mod gear;
pub mod import;
pub mod cockpit_query;
pub mod log_query;
pub mod missions;
pub mod model;
pub mod money;
pub mod money_query;
pub mod process;
pub mod query;
pub mod recorder;
pub mod tracker;
pub mod wipes;

pub use db::{default_db_path, resolve_db_path};
pub use model::{
    ActorObs, ContractObs, EventKind, FeedbackObs, Frame, GameObs, PerfObs, Place, ShardObs, SurvivalObs, VehicleObs,
    WeaponsObs, kind, shield_face_name, short_enum, strip_entity_id,
};
pub use recorder::{Recorder, RecorderConfig, RecorderState};
