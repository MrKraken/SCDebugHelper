//! Turns lines of Star Citizen's `Game.log` into structured events, and follows the file while the game runs.
//!
//! Every line is `<UTC timestamp> [Level] <Tag> text`. Only a handful of tags matter (kills, vehicle destruction,
//! missions, zone notices, insurance claims, inventory moves, quantum arrivals, boundary violations and session
//! metadata); everything else is ignored, so unknown or reworded lines never fail.

mod parse;
mod tail;
mod time;

pub use parse::{LogEvent, LogParser, kind};
pub use tail::Tailer;
pub use time::parse_timestamp;

/// `...\StarCitizen\LIVE\Bin64\StarCitizen.exe` gives `...\StarCitizen\LIVE\Game.log`.
pub fn game_log_path_from_exe_path(exe_path: &str) -> Option<std::path::PathBuf> {
    let lower = exe_path.to_ascii_lowercase();
    let at = lower.rfind("\\bin64").or_else(|| lower.rfind("/bin64"))?;
    (at > 0).then(|| std::path::PathBuf::from(&exe_path[..at]).join("Game.log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_log_sits_next_to_bin64() {
        let live = r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE\Bin64\StarCitizen.exe";
        assert_eq!(
            game_log_path_from_exe_path(live),
            Some(std::path::PathBuf::from(r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE").join("Game.log"))
        );
        assert_eq!(game_log_path_from_exe_path(r"C:\other\StarCitizen.exe"), None);
        assert_eq!(game_log_path_from_exe_path(r"\Bin64\StarCitizen.exe"), None);
    }
}
