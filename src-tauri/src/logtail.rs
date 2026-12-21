//! Watches for the running game and follows its `Game.log` for the console tail. It is independent of the stats
//! recorder, so the tail works with recording off. Lines are numbered so a window that attaches late (or hears
//! the same line twice) can merge the buffer with the event stream.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sc_gamelog::Tailer;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

pub const LINES_EVENT: &str = "logtail:lines";
pub const RESET_EVENT: &str = "logtail:reset";
pub const PROCESS_EVENT: &str = "process:info";

/// Lines kept for windows that open later.
const BUFFER: usize = 5000;
/// A poll of a long log is capped before it is sent to the UI.
const MAX_EMIT: usize = 500;
const POLL: Duration = Duration::from_millis(250);
const DETECT_EVERY: u32 = 8; // × POLL = 2 s

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub seq: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProcessInfo {
    pub running: bool,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub game_log: Option<String>,
    /// When this app first saw the game running (the game's real start time isn't read).
    pub seen_since_ms: Option<i64>,
}

impl ProcessInfo {
    fn stopped() -> Self {
        Self { running: false, channel: None, branch: None, p4_change: None, game_log: None, seen_since_ms: None }
    }
}

#[derive(Default)]
struct Inner {
    lines: VecDeque<Line>,
    next_seq: u64,
    process: Option<ProcessInfo>,
}

#[derive(Clone, Default)]
pub struct LogTail {
    inner: Arc<Mutex<Inner>>,
}

impl LogTail {
    pub fn lines(&self) -> Vec<Line> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).lines.iter().cloned().collect()
    }

    pub fn process(&self) -> ProcessInfo {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).process.clone().unwrap_or_else(ProcessInfo::stopped)
    }

    fn push(&self, texts: Vec<String>) -> Vec<Line> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = Vec::with_capacity(texts.len());
        for text in texts {
            let line = Line { seq: inner.next_seq, text };
            inner.next_seq += 1;
            inner.lines.push_back(line.clone());
            if inner.lines.len() > BUFFER {
                inner.lines.pop_front();
            }
            added.push(line);
        }
        let skip = added.len().saturating_sub(MAX_EMIT);
        added.split_off(skip)
    }

    fn clear(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).lines.clear();
    }

    /// Starts the watcher thread for the life of the app.
    pub fn start(&self, app: AppHandle) {
        let tail = self.clone();
        let spawned = std::thread::Builder::new().name("log-tail".into()).spawn(move || tail.run(app));
        if let Err(e) = spawned {
            log::warn!("logtail: could not start: {e}");
        }
    }

    fn set_process(&self, app: &AppHandle, next: ProcessInfo) {
        let changed = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let changed = inner.process.as_ref() != Some(&next);
            inner.process = Some(next.clone());
            changed
        };
        if changed {
            let _ = app.emit(PROCESS_EVENT, next);
        }
    }

    fn run(&self, app: AppHandle) {
        let mut tailer: Option<Tailer> = None;
        let mut path: Option<PathBuf> = None;
        let mut seen_since: Option<i64> = None;
        let mut tick = DETECT_EVERY; // detect right away
        loop {
            if tick >= DETECT_EVERY {
                tick = 0;
                match sc_stats::process::detect_game() {
                    Some(game) => {
                        let since = *seen_since.get_or_insert_with(sc_stats::db::now_ms);
                        self.set_process(
                            &app,
                            ProcessInfo {
                                running: true,
                                channel: game.channel,
                                branch: game.branch,
                                p4_change: game.p4_change,
                                game_log: game.game_log.as_ref().map(|p| p.display().to_string()),
                                seen_since_ms: Some(since),
                            },
                        );
                        if game.game_log != path {
                            path = game.game_log;
                            tailer = path.clone().map(Tailer::new);
                            self.clear();
                            let _ = app.emit(RESET_EVENT, ());
                        }
                    }
                    None => {
                        seen_since = None;
                        self.set_process(&app, ProcessInfo::stopped());
                        if path.take().is_some() {
                            tailer = None;
                            self.clear();
                            let _ = app.emit(RESET_EVENT, ());
                        }
                    }
                }
            }
            tick += 1;
            if let Some(t) = tailer.as_mut() {
                match t.poll() {
                    Ok(lines) if !lines.is_empty() => {
                        let added = self.push(lines);
                        let _ = app.emit(LINES_EVENT, added);
                    }
                    Ok(_) => {}
                    Err(e) => log::debug!("logtail: {}: {e}", t.path().display()),
                }
            }
            std::thread::sleep(POLL);
        }
    }
}
