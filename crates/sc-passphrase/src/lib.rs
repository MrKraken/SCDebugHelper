//! Finds the telemetry passphrase the game saves in its player profile. See the crate README.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// The profile attribute that holds the passphrase.
const ATTRIBUTE: &str = "GameTelemetryPassphrase";

/// Channel folders of a default release install, tried when no game is running.
pub const DEFAULT_ROOTS: &[&str] = &[
    r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE",
    r"C:\Program Files\Roberts Space Industries\StarCitizen\PTU",
    r"C:\Program Files\Roberts Space Industries\StarCitizen\EPTU",
];

const GAME_EXES: &[&str] = &["StarCitizen.exe", "StarCitizenDev.exe"];

/// A passphrase the game would accept: non-empty, printable ASCII. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Passphrase(String);

/// The text is not a usable passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidPassphrase;

impl Passphrase {
    /// Trims `raw`; empty text is `Ok(None)`, anything outside printable ASCII is an error.
    pub fn parse(raw: &str) -> Result<Option<Self>, InvalidPassphrase> {
        let text = raw.trim();
        if text.is_empty() {
            return Ok(None);
        }
        if text.bytes().any(|b| !(0x20..=0x7e).contains(&b)) {
            return Err(InvalidPassphrase);
        }
        Ok(Some(Self(text.to_string())))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passphrase(<redacted>)")
    }
}

/// What one profile file says about the passphrase.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(Passphrase),
    Missing,
    Invalid,
}

/// A passphrase read from a profile, and where it came from.
#[derive(Debug, Clone)]
pub struct Found {
    pub passphrase: Passphrase,
    /// The channel folder's name, e.g. `LIVE`.
    pub channel: String,
    pub file: PathBuf,
    pub modified: Option<SystemTime>,
}

/// Why no passphrase was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    /// Neither a running game nor an install folder to read.
    NoGame,
    /// An install exists but has no player profile yet.
    NoProfile,
    /// Profiles exist but none has a passphrase.
    NoPassphrase,
    /// A passphrase exists but is not printable ASCII.
    Invalid,
}

impl Miss {
    /// Short text for a status line.
    pub fn message(self) -> &'static str {
        match self {
            Miss::NoGame => "Star Citizen isn't running and no install folder was found to read the passphrase from",
            Miss::NoProfile => "No game profile was found. Start the game once so it saves one",
            Miss::NoPassphrase => {
                "The game profile has no telemetry passphrase. Set one in Options > Comms, FOIP, VR & Head Tracking"
            }
            Miss::Invalid => "The passphrase in the game profile contains characters that cannot be sent",
        }
    }
}

/// The channel folder that holds the exe's `Bin64` folder.
pub fn channel_root(exe: &Path) -> Option<PathBuf> {
    exe.parent()?.parent().map(Path::to_path_buf)
}

fn channel_name(root: &Path) -> String {
    root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The directory entry named `name`, matched without regard to case.
fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|entry| entry.path())
}

fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// Every client's default profile file under the channel folder, newest first.
pub fn profile_files(root: &Path) -> Vec<PathBuf> {
    let Some(clients) = child(root, "USER").and_then(|user| child(&user, "Client")) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(clients) else { return Vec::new() };
    let mut files: Vec<(Option<SystemTime>, PathBuf)> = entries
        .flatten()
        .filter_map(|client| {
            let profiles = child(&client.path(), "Profiles")?;
            let file = child(&child(&profiles, "default")?, "attributes.xml")?;
            file.is_file().then(|| (modified(&file), file))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    files.into_iter().map(|(_, file)| file).collect()
}

/// Reads the passphrase row out of a profile's XML; malformed XML reads as missing.
pub fn passphrase_in(xml: &str) -> Lookup {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) if tag.name().as_ref() == b"Attr" => {
                if let Some(lookup) = passphrase_row(&tag) {
                    return lookup;
                }
            }
            Ok(Event::Eof) | Err(_) => return Lookup::Missing,
            Ok(_) => {}
        }
    }
}

fn passphrase_row(tag: &BytesStart<'_>) -> Option<Lookup> {
    let mut named = false;
    let mut value = None;
    for attr in tag.attributes().flatten() {
        match attr.key.as_ref() {
            b"name" => named = attr.value.as_ref() == ATTRIBUTE.as_bytes(),
            b"value" => value = Some(attr.unescape_value()),
            _ => {}
        }
    }
    if !named {
        return None;
    }
    Some(match value {
        None => Lookup::Missing,
        Some(Err(_)) => Lookup::Invalid,
        Some(Ok(text)) => match Passphrase::parse(&text) {
            Ok(Some(p)) => Lookup::Found(p),
            Ok(None) => Lookup::Missing,
            Err(_) => Lookup::Invalid,
        },
    })
}

/// Searches each root's profiles in turn (newest first); the first valid passphrase wins.
pub fn lookup_in(roots: &[PathBuf]) -> Result<Found, Miss> {
    let mut saw_profile = false;
    let mut saw_invalid = false;
    for root in roots {
        for file in profile_files(root) {
            let Ok(xml) = fs::read_to_string(&file) else { continue };
            saw_profile = true;
            match passphrase_in(&xml) {
                Lookup::Found(passphrase) => {
                    return Ok(Found { passphrase, channel: channel_name(root), modified: modified(&file), file });
                }
                Lookup::Invalid => saw_invalid = true,
                Lookup::Missing => {}
            }
        }
    }
    Err(match (saw_profile, saw_invalid) {
        (false, _) => Miss::NoProfile,
        (true, true) => Miss::Invalid,
        (true, false) => Miss::NoPassphrase,
    })
}

/// Where to look: the running game's channel only, else `extra` followed by the default installs that exist.
pub fn candidate_roots(running: Option<&Path>, extra: &[PathBuf]) -> Vec<PathBuf> {
    if let Some(root) = running.and_then(channel_root) {
        return vec![root];
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let defaults = DEFAULT_ROOTS.iter().map(PathBuf::from).filter(|root| root.is_dir());
    for root in extra.iter().filter(|r| !r.as_os_str().is_empty()).cloned().chain(defaults) {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// The exe of the most recently started game process, if one runs and its path is readable.
pub fn running_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        windows::newest_game_exe()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Reads the passphrase from the running game's profile, else from `extra` and the default installs.
pub fn lookup(extra: &[PathBuf]) -> Result<Found, Miss> {
    let roots = candidate_roots(running_exe().as_deref(), extra);
    if roots.is_empty() {
        return Err(Miss::NoGame);
    }
    lookup_in(&roots)
}

/// Where the effective passphrase came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Read from the game's profile.
    Detected { channel: String },
    /// Typed by the user; `detect_miss` says why detection found nothing, when it was tried.
    Manual { detect_miss: Option<Miss> },
    /// No passphrase will be sent; `detect_miss` says why detection found nothing, when it was tried.
    Missing { detect_miss: Option<Miss> },
}

/// The passphrase to send and where it came from.
#[derive(Clone, PartialEq, Eq)]
pub struct Resolved {
    /// Empty when no passphrase will be sent.
    pub phrase: String,
    pub source: Source,
}

impl fmt::Debug for Resolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolved").field("phrase", &"<redacted>").field("source", &self.source).finish()
    }
}

impl Resolved {
    /// A line for the connection status, or `None` when there is nothing worth saying.
    pub fn label(&self) -> Option<String> {
        match &self.source {
            Source::Detected { channel } if channel.is_empty() => Some("Passphrase detected from the game profile".into()),
            Source::Detected { channel } => Some(format!("Passphrase detected from the {channel} game profile")),
            Source::Manual { detect_miss: None } => Some("Using the passphrase you entered".into()),
            Source::Manual { detect_miss: Some(miss) } => {
                Some(format!("Using the passphrase you entered. Detection failed: {}", miss.message()))
            }
            Source::Missing { detect_miss: Some(miss) } => Some(miss.message().to_string()),
            Source::Missing { detect_miss: None } => None,
        }
    }
}

/// Picks the passphrase: detected first when `auto` is on, else (or when nothing is detected) the trimmed `manual` one.
/// `detect` only runs when `auto` is on.
pub fn resolve_with(auto: bool, manual: &str, detect: impl FnOnce() -> Result<Found, Miss>) -> Resolved {
    let manual = manual.trim();
    let mut detect_miss = None;
    if auto {
        match detect() {
            Ok(found) => {
                return Resolved {
                    phrase: found.passphrase.as_str().to_string(),
                    source: Source::Detected { channel: found.channel },
                };
            }
            Err(miss) => detect_miss = Some(miss),
        }
    }
    if manual.is_empty() {
        Resolved { phrase: String::new(), source: Source::Missing { detect_miss } }
    } else {
        Resolved { phrase: manual.to_string(), source: Source::Manual { detect_miss } }
    }
}

/// [`resolve_with`] using [`lookup`]; blocks on the filesystem and a process scan.
pub fn resolve(auto: bool, manual: &str, extra: &[PathBuf]) -> Resolved {
    resolve_with(auto, manual, || lookup(extra))
}

#[cfg(windows)]
mod windows {
    use super::GAME_EXES;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    fn exe_name(entry: &PROCESSENTRY32W) -> String {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        String::from_utf16_lossy(&entry.szExeFile[..len])
    }

    /// The process's image path and start time.
    fn inspect(pid: u32) -> Option<(PathBuf, u64)> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buffer = vec![0u16; 1024];
            let mut size = buffer.len() as u32;
            let named = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) != 0;
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            let timed = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0;
            CloseHandle(handle);
            if !named {
                return None;
            }
            let started = if timed { (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime) } else { 0 };
            Some((PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize])), started))
        }
    }

    pub fn newest_game_exe() -> Option<PathBuf> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut pids = Vec::new();
            let mut ok = Process32FirstW(snapshot, &mut entry);
            while ok != 0 {
                let name = exe_name(&entry);
                if GAME_EXES.iter().any(|exe| exe.eq_ignore_ascii_case(&name)) {
                    pids.push(entry.th32ProcessID);
                }
                ok = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
            pids.into_iter().filter_map(inspect).max_by_key(|(_, started)| *started).map(|(path, _)| path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const FAKE: &str = "pilot-vanguard-missile";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("sc-passphrase-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn profile(&self, parts: &[&str], xml: &str, age_secs: u64) -> PathBuf {
            let dir = parts.iter().fold(self.0.clone(), |dir, part| dir.join(part));
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("attributes.xml");
            fs::write(&file, xml).unwrap();
            let when = SystemTime::now() - Duration::from_secs(age_secs);
            fs::File::options().write(true).open(&file).and_then(|h| h.set_modified(when)).unwrap();
            file
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn attributes(rows: &str) -> String {
        format!("<Attributes Version=\"35\">\n {rows}\n</Attributes>\n")
    }

    fn row(value: &str) -> String {
        attributes(&format!("<Attr name=\"GameTelemetryPassphrase\" value=\"{value}\"/>"))
    }

    fn fake() -> Passphrase {
        Passphrase::parse(FAKE).unwrap().unwrap()
    }

    #[test]
    fn passphrases_are_trimmed_printable_ascii() {
        assert_eq!(Passphrase::parse("  a phrase \t").unwrap().unwrap().as_str(), "a phrase");
        assert_eq!(Passphrase::parse(" \t "), Ok(None));
        assert_eq!(Passphrase::parse("pilot-é"), Err(InvalidPassphrase));
        assert_eq!(Passphrase::parse("tab\there"), Err(InvalidPassphrase));
    }

    #[test]
    fn debug_output_never_shows_the_passphrase() {
        let found = Found { passphrase: fake(), channel: "LIVE".into(), file: PathBuf::from("a.xml"), modified: None };
        let resolved = Resolved { phrase: FAKE.into(), source: Source::Detected { channel: "LIVE".into() } };
        let shown = format!("{found:?} {resolved:?} {:?}", Lookup::Found(fake()));
        assert!(!shown.contains(FAKE), "Debug output leaks the passphrase: {shown}");
    }

    #[test]
    fn the_root_is_two_levels_above_the_exe() {
        let install = Path::new("Program Files").join("StarCitizen");
        for channel in ["LIVE", "PTU"] {
            let exe = install.join(channel).join("Bin64").join("StarCitizen.exe");
            assert_eq!(channel_root(&exe), Some(install.join(channel)));
        }
    }

    #[test]
    fn the_attribute_is_read_and_unescaped() {
        let xml = attributes("<Attr name=\"Other\" value=\"x\"/>\n <Attr name=\"GameTelemetryPassphrase\" value=\"pilot&amp;vanguard\"/>");
        let expected = Passphrase::parse("pilot&vanguard").unwrap().unwrap();
        assert_eq!(passphrase_in(&xml), Lookup::Found(expected));
        let reordered = attributes("<Attr value=\"abc\" name=\"GameTelemetryPassphrase\"></Attr>");
        assert_eq!(passphrase_in(&reordered), Lookup::Found(Passphrase::parse("abc").unwrap().unwrap()));
    }

    #[test]
    fn missing_empty_invalid_and_malformed_values() {
        assert_eq!(passphrase_in(&attributes("<Attr name=\"Other\" value=\"x\"/>")), Lookup::Missing);
        assert_eq!(passphrase_in(&row("  ")), Lookup::Missing);
        assert_eq!(passphrase_in(&attributes("<Attr name=\"GameTelemetryPassphrase\"/>")), Lookup::Missing);
        assert_eq!(passphrase_in(&row("pilot-é")), Lookup::Invalid);
        assert_eq!(passphrase_in("<Attributes><Attr name=\"Game"), Lookup::Missing);
        assert_eq!(passphrase_in("</Attr><<"), Lookup::Missing);
    }

    #[test]
    fn profile_files_match_any_case_and_put_the_newest_first() {
        let scratch = Scratch::new("case");
        let xml = attributes("<Attr name=\"Other\" value=\"1\"/>");
        let old = scratch.profile(&["USER", "Client", "0", "Profiles", "default"], &xml, 600);
        let new = scratch.profile(&["USER", "Client", "1", "profiles", "Default"], &xml, 10);
        scratch.profile(&["USER", "Client", "2", "Profiles", "other"], &xml, 0);
        assert_eq!(profile_files(&scratch.0), vec![new, old]);
    }

    #[test]
    fn a_profile_without_the_row_falls_through_to_the_next() {
        let scratch = Scratch::new("fall-through");
        let root = scratch.0.join("LIVE");
        let older = scratch.profile(&["LIVE", "USER", "Client", "0", "Profiles", "default"], &row(FAKE), 600);
        scratch.profile(&["LIVE", "USER", "Client", "1", "Profiles", "default"], &attributes("<Attr name=\"Other\" value=\"x\"/>"), 10);
        let found = lookup_in(&[scratch.0.join("missing"), root]).unwrap();
        assert!(found.passphrase == fake());
        assert_eq!(found.channel, "LIVE");
        assert_eq!(found.file, older);
        assert!(found.modified.is_some());
    }

    #[test]
    fn misses_say_why() {
        let none = Scratch::new("miss-none");
        assert_eq!(lookup_in(&[none.0.join("missing")]).map(|f| f.file), Err(Miss::NoProfile));

        let plain = Scratch::new("miss-plain");
        plain.profile(&["USER", "Client", "0", "Profiles", "default"], &attributes("<Attr name=\"Other\" value=\"x\"/>"), 0);
        assert_eq!(lookup_in(std::slice::from_ref(&plain.0)).map(|f| f.file), Err(Miss::NoPassphrase));

        let bad = Scratch::new("miss-bad");
        bad.profile(&["USER", "Client", "0", "Profiles", "default"], &row("pilot-é"), 0);
        assert_eq!(lookup_in(std::slice::from_ref(&bad.0)).map(|f| f.file), Err(Miss::Invalid));
    }

    #[test]
    fn a_running_game_limits_the_search_to_its_channel() {
        let exe = Path::new("D").join("Games").join("PTU").join("Bin64").join("StarCitizen.exe");
        let extra = [PathBuf::from("Elsewhere")];
        assert_eq!(candidate_roots(Some(&exe), &extra), vec![Path::new("D").join("Games").join("PTU")]);
        let idle = candidate_roots(None, &[PathBuf::from("Elsewhere"), PathBuf::from("Elsewhere"), PathBuf::new()]);
        assert_eq!(idle.first(), Some(&PathBuf::from("Elsewhere")));
        assert_eq!(idle.iter().filter(|r| r.as_path() == Path::new("Elsewhere")).count(), 1, "duplicates and blanks are dropped");
    }

    fn detected() -> Result<Found, Miss> {
        Ok(Found { passphrase: fake(), channel: "PTU".into(), file: PathBuf::new(), modified: None })
    }

    #[test]
    fn detection_wins_when_on_and_manual_is_the_fallback() {
        let on = resolve_with(true, "typed", detected);
        assert_eq!(on.phrase, FAKE);
        assert_eq!(on.source, Source::Detected { channel: "PTU".into() });
        assert_eq!(on.label().as_deref(), Some("Passphrase detected from the PTU game profile"));

        let fallback = resolve_with(true, "  typed ", || Err(Miss::NoProfile));
        assert_eq!(fallback.phrase, "typed");
        assert_eq!(fallback.source, Source::Manual { detect_miss: Some(Miss::NoProfile) });

        let nothing = resolve_with(true, "", || Err(Miss::NoGame));
        assert_eq!(nothing.phrase, "");
        assert_eq!(nothing.label().as_deref(), Some(Miss::NoGame.message()));
    }

    #[test]
    fn detection_is_not_attempted_when_off() {
        let off = resolve_with(false, "typed", || panic!("detection must not run"));
        assert_eq!(off.phrase, "typed");
        assert_eq!(off.source, Source::Manual { detect_miss: None });
        let blank = resolve_with(false, " ", || panic!("detection must not run"));
        assert_eq!(blank.source, Source::Missing { detect_miss: None });
        assert_eq!(blank.label(), None);
    }

    #[test]
    fn scanning_for_the_game_never_panics() {
        let _ = running_exe();
    }
}
