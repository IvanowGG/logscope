//! Following files as they grow (like `tail -F`), including truncation and rotation.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Reads complete new lines from a growing file.
#[derive(Debug)]
pub struct Tailer {
    pub path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
}

impl Tailer {
    /// Starts at the beginning (call [`Tailer::initial`] to get existing lines).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Tailer {
            path: path.into(),
            offset: 0,
            partial: Vec::new(),
        }
    }

    /// Reads the existing content and returns the last `keep` lines (all with `None`).
    pub fn initial(&mut self, keep: Option<usize>) -> io::Result<Vec<String>> {
        let mut lines = self.poll()?;
        if let Some(k) = keep
            && lines.len() > k
        {
            lines.drain(..lines.len() - k);
        }
        Ok(lines)
    }

    /// Returns lines appended since the last call. If the file shrank (truncated or
    /// replaced by log rotation) reading restarts at the beginning.
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        let mut file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::with_capacity((len - self.offset) as usize);
        file.take(len - self.offset).read_to_end(&mut buf)?;
        self.offset += buf.len() as u64;
        self.partial.extend_from_slice(&buf);
        let mut lines = Vec::new();
        while let Some(pos) = self.partial.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            lines.push(text.trim_end_matches('\r').to_string());
        }
        Ok(lines)
    }

    /// Returns a trailing line without newline (used when not following).
    pub fn flush_partial(&mut self) -> Option<String> {
        if self.partial.is_empty() {
            return None;
        }
        let text = String::from_utf8_lossy(&self.partial)
            .trim_end_matches('\r')
            .to_string();
        self.partial.clear();
        Some(text)
    }
}

pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[test]
    fn follows_appends_partial_lines_and_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("app.log");
        fs::write(&p, "one\ntwo\nthr").unwrap();
        let mut t = Tailer::new(&p);
        assert_eq!(t.initial(Some(1)).unwrap(), ["two"]);
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"ee\r\nfour\n").unwrap();
        assert_eq!(t.poll().unwrap(), ["three", "four"]);
        assert!(t.poll().unwrap().is_empty());
        fs::write(&p, "new\n").unwrap(); // truncated / rotated
        assert_eq!(t.poll().unwrap(), ["new"]);
    }

    #[test]
    fn missing_file_is_empty_until_created() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("later.log");
        let mut t = Tailer::new(&p);
        assert!(t.poll().unwrap().is_empty());
        fs::write(&p, "hello\nwor").unwrap();
        assert_eq!(t.poll().unwrap(), ["hello"]);
        assert_eq!(t.flush_partial().as_deref(), Some("wor"));
    }
}
