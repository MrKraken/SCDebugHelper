//! Follows `Game.log` while the game writes to it.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The first bytes of a log identify it: the first line holds the build and start time of the session.
const SIGNATURE_LEN: usize = 96;
/// At most this much is read per poll, so attaching to a long log doesn't stall the caller.
const MAX_READ: u64 = 8 * 1024 * 1024;

/// Reads the lines appended to a log since the last poll. When the game starts it replaces `Game.log` with a new
/// file; that is noticed (the file shrank or its first line changed) and reading restarts from the top.
pub struct Tailer {
    path: PathBuf,
    offset: u64,
    signature: Vec<u8>,
    /// A trailing line without its newline yet.
    pending: Vec<u8>,
}

impl Tailer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), offset: 0, signature: Vec::new(), pending: Vec::new() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn restart(&mut self) {
        self.offset = 0;
        self.signature.clear();
        self.pending.clear();
    }

    /// The complete lines written since the previous call. A missing file is simply no lines.
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        let mut file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let len = file.metadata()?.len();

        let mut head = vec![0u8; SIGNATURE_LEN.min(len as usize)];
        file.read_exact(&mut head)?;
        let replaced = len < self.offset || !head.starts_with(&self.signature);
        if replaced {
            self.restart();
        }
        if head.len() > self.signature.len() {
            self.signature = head;
        }

        if len <= self.offset {
            return Ok(Vec::new());
        }
        let want = (len - self.offset).min(MAX_READ);
        file.seek(SeekFrom::Start(self.offset))?;
        let mut chunk = Vec::with_capacity(want as usize);
        file.take(want).read_to_end(&mut chunk)?;
        self.offset += chunk.len() as u64;
        self.pending.extend_from_slice(&chunk);

        let Some(last_newline) = self.pending.iter().rposition(|&b| b == b'\n') else { return Ok(Vec::new()) };
        let rest = self.pending.split_off(last_newline + 1);
        let complete = std::mem::replace(&mut self.pending, rest);
        Ok(complete
            .split(|&b| b == b'\n')
            .map(|line| String::from_utf8_lossy(line).trim_end_matches('\r').to_string())
            .filter(|line| !line.is_empty())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_log(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sc-gamelog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("Game.log")
    }

    fn append(path: &Path, text: &str) {
        std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn reads_only_new_complete_lines() {
        let path = temp_log("append");
        let mut tail = Tailer::new(&path);
        assert!(tail.poll().unwrap().is_empty(), "a missing file is no lines");

        append(&path, "first\r\nsecond\npart");
        assert_eq!(tail.poll().unwrap(), ["first", "second"]);
        assert!(tail.poll().unwrap().is_empty());
        append(&path, "ial\nthird\n");
        assert_eq!(tail.poll().unwrap(), ["partial", "third"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_new_log_restarts_reading_even_if_it_is_longer() {
        let path = temp_log("rotate");
        let mut tail = Tailer::new(&path);
        append(&path, "<2026-12-19T08:09:38.115Z> BackupNameAttachment=\" Build(1) 19 Dec 26 (08 09 32)\"\nold line\n");
        assert_eq!(tail.poll().unwrap().len(), 2);

        // The game replaced the file with a new session's log.
        std::fs::remove_file(&path).unwrap();
        append(&path, "<2026-12-19T10:00:00.000Z> BackupNameAttachment=\" Build(1) 19 Dec 26 (10 00 00)\"\nnew line\nanother new line\nand more\n");
        assert_eq!(tail.poll().unwrap().len(), 4, "read from the top of the new file");

        // A shorter replacement is caught by the size check.
        std::fs::write(&path, "x\n").unwrap();
        assert_eq!(tail.poll().unwrap(), ["x"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn invalid_utf8_does_not_fail() {
        let path = temp_log("utf8");
        std::fs::write(&path, b"caf\xe9 ok\n").unwrap();
        assert_eq!(Tailer::new(&path).poll().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
