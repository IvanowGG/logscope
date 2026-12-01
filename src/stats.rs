//! Counting records per level and per source, plus a lines-per-second history.

use crate::parse::{Level, Record};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Stats {
    pub total: u64,
    pub by_level: BTreeMap<Level, u64>,
    pub no_level: u64,
    pub by_source: Vec<u64>,
    /// Lines received per tick (newest last), for the rate sparkline.
    #[serde(skip)]
    pub history: Vec<u64>,
    #[serde(skip)]
    current: u64,
    pub top_messages: Vec<(String, u64)>,
    #[serde(skip)]
    messages: BTreeMap<String, u64>,
}

const HISTORY: usize = 120;

impl Stats {
    pub fn new(sources: usize) -> Self {
        Stats {
            by_source: vec![0; sources],
            ..Default::default()
        }
    }

    pub fn add(&mut self, r: &Record) {
        self.total += 1;
        self.current += 1;
        match r.level {
            Some(l) => *self.by_level.entry(l).or_default() += 1,
            None => self.no_level += 1,
        }
        if let Some(c) = self.by_source.get_mut(r.source) {
            *c += 1;
        }
        if r.level.is_some_and(|l| l >= Level::Warn) && !r.message.is_empty() {
            let key: String = r.message.chars().take(60).collect();
            *self.messages.entry(key).or_default() += 1;
        }
    }

    /// Closes the current time bucket (called on every refresh tick).
    pub fn tick(&mut self) {
        self.history.push(self.current);
        self.current = 0;
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    /// Most frequent warning/error messages.
    pub fn top_problems(&self, n: usize) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> =
            self.messages.iter().map(|(k, v)| (k.clone(), *v)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }

    pub fn level(&self, l: Level) -> u64 {
        self.by_level.get(&l).copied().unwrap_or(0)
    }

    pub fn finalize(&mut self, n: usize) {
        self.top_messages = self.top_problems(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_line;

    #[test]
    fn counts_levels_sources_and_problems() {
        let mut s = Stats::new(2);
        for line in [
            r#"{"level":"info","msg":"ok"}"#,
            r#"{"level":"error","msg":"db timeout"}"#,
            r#"{"level":"error","msg":"db timeout"}"#,
            r#"{"level":"warn","msg":"slow"}"#,
        ] {
            s.add(&parse_line(0, line));
        }
        s.add(&parse_line(1, "no level here"));
        s.tick();
        assert_eq!(s.total, 5);
        assert_eq!(s.level(Level::Error), 2);
        assert_eq!(s.no_level, 1);
        assert_eq!(s.by_source, [4, 1]);
        assert_eq!(s.history, [5]);
        assert_eq!(s.top_problems(1), [("db timeout".to_string(), 2)]);
    }
}
