//! TUI state and key handling (no terminal I/O, so it is unit-testable).

use crate::filter::{FieldCond, Filter, build_regex};
use crate::parse::{Level, Record, parse_line};
use crate::stats::Stats;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Records kept in memory; the oldest 10% are dropped when the limit is reached.
pub const MAX_RECORDS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Regex,
    Field,
    Detail,
    Help,
}

pub struct App {
    pub sources: Vec<String>,
    pub records: Vec<Record>,
    /// Indices into `records` that pass the filter.
    pub visible: Vec<usize>,
    pub filter: Filter,
    pub regex_text: String,
    /// Position in `visible` of the selected line.
    pub selected: usize,
    pub follow: bool,
    pub paused: bool,
    pub show_stats: bool,
    pub mode: Mode,
    pub input: String,
    pub error: Option<String>,
    pub stats: Stats,
    pub quit: bool,
}

impl App {
    pub fn new(sources: Vec<String>) -> Self {
        let n = sources.len();
        App {
            sources,
            records: Vec::new(),
            visible: Vec::new(),
            filter: Filter::default(),
            regex_text: String::new(),
            selected: 0,
            follow: true,
            paused: false,
            show_stats: true,
            mode: Mode::Normal,
            input: String::new(),
            error: None,
            stats: Stats::new(n),
            quit: false,
        }
    }

    /// Adds raw lines from one source.
    pub fn ingest(&mut self, source: usize, lines: Vec<String>) {
        let records = lines.iter().map(|l| parse_line(source, l)).collect();
        self.ingest_records(records);
    }

    /// Adds already parsed records (used for the time-merged initial load).
    pub fn ingest_records(&mut self, records: Vec<Record>) {
        for r in records {
            self.stats.add(&r);
            if self.filter.matches(&r) {
                self.visible.push(self.records.len());
            }
            self.records.push(r);
        }
        if self.records.len() > MAX_RECORDS {
            let drop = MAX_RECORDS / 10;
            self.records.drain(..drop);
            self.refilter();
        }
        if self.follow {
            self.selected = self.visible.len().saturating_sub(1);
        }
    }

    pub fn refilter(&mut self) {
        let current = self.visible.get(self.selected).copied();
        self.visible = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| self.filter.matches(r))
            .map(|(i, _)| i)
            .collect();
        self.selected = if self.follow {
            self.visible.len().saturating_sub(1)
        } else {
            current
                .and_then(|c| self.visible.iter().position(|&i| i >= c))
                .unwrap_or(self.visible.len().saturating_sub(1))
        };
    }

    pub fn selected_record(&self) -> Option<&Record> {
        self.visible.get(self.selected).map(|&i| &self.records[i])
    }

    fn scroll(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let max = self.visible.len() as isize - 1;
        let next = (self.selected as isize + delta).clamp(0, max) as usize;
        self.selected = next;
        self.follow = next as isize == max && delta > 0;
    }

    fn cycle_level(&mut self) {
        self.filter.min_level = match self.filter.min_level {
            None => Some(Level::Debug),
            Some(Level::Trace) | Some(Level::Debug) => Some(Level::Info),
            Some(Level::Info) => Some(Level::Warn),
            Some(Level::Warn) => Some(Level::Error),
            Some(Level::Error) | Some(Level::Fatal) => None,
        };
        self.refilter();
    }

    fn cycle_source(&mut self) {
        if self.sources.len() < 2 {
            return;
        }
        self.filter.sources = match self.filter.sources.first() {
            None => vec![0],
            Some(&i) if i + 1 < self.sources.len() => vec![i + 1],
            Some(_) => vec![],
        };
        self.refilter();
    }

    pub fn set_regex(&mut self, text: &str) {
        self.regex_text = text.to_string();
        if text.is_empty() {
            self.filter.regex = None;
            self.error = None;
        } else {
            match build_regex(text) {
                Ok(re) => {
                    self.filter.regex = Some(re);
                    self.error = None;
                }
                Err(e) => self.error = Some(e.to_string()), // keep the last valid regex
            }
        }
        self.refilter();
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match self.mode {
            Mode::Normal => self.normal_key(key),
            Mode::Regex => self.regex_key(key),
            Mode::Field => self.field_key(key),
            Mode::Detail | Mode::Help => self.mode = Mode::Normal,
        }
    }

    fn normal_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::PageDown | KeyCode::Char('d') => self.scroll(20),
            KeyCode::PageUp | KeyCode::Char('u') => self.scroll(-20),
            KeyCode::Home | KeyCode::Char('g') => {
                self.follow = false;
                self.selected = 0;
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.follow = true;
                self.selected = self.visible.len().saturating_sub(1);
            }
            KeyCode::Char(' ') | KeyCode::Char('p') => self.paused = !self.paused,
            KeyCode::Char('l') => self.cycle_level(),
            KeyCode::Tab => self.cycle_source(),
            KeyCode::Char('s') => self.show_stats = !self.show_stats,
            KeyCode::Char('/') => {
                self.mode = Mode::Regex;
                self.input = self.regex_text.clone();
            }
            KeyCode::Char('f') => {
                self.mode = Mode::Field;
                self.input.clear();
            }
            KeyCode::Char('F') => {
                self.filter.fields.pop();
                self.refilter();
            }
            KeyCode::Char('c') | KeyCode::Esc => {
                self.filter = Filter::default();
                self.regex_text.clear();
                self.error = None;
                self.refilter();
            }
            KeyCode::Enter => {
                if self.selected_record().is_some() {
                    self.mode = Mode::Detail;
                }
            }
            KeyCode::Char('?') => self.mode = Mode::Help,
            _ => {}
        }
    }

    fn regex_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.mode = Mode::Normal,
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.set_regex("");
            }
            KeyCode::Backspace => {
                self.input.pop();
                let t = self.input.clone();
                self.set_regex(&t);
            }
            KeyCode::Char(c) => {
                self.input.push(c);
                let t = self.input.clone();
                self.set_regex(&t);
            }
            _ => {}
        }
    }

    fn field_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Enter => {
                match FieldCond::parse(&self.input) {
                    Ok(c) => {
                        self.filter.fields.push(c);
                        self.error = None;
                        self.refilter();
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(c) => self.input.push(c),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn typed(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
    }

    fn app() -> App {
        let mut app = App::new(vec!["api.log".into(), "worker.log".into()]);
        app.ingest(
            0,
            vec![
                r#"{"level":"info","msg":"GET /health","status":200}"#.into(),
                r#"{"level":"error","msg":"POST /pay failed","status":500}"#.into(),
            ],
        );
        app.ingest(
            1,
            vec![
                "level=warn msg=\"retrying job\" job=42".into(),
                "plain text".into(),
            ],
        );
        app
    }

    #[test]
    fn ingest_follows_the_end() {
        let a = app();
        assert_eq!(a.visible.len(), 4);
        assert_eq!(a.selected, 3);
        assert_eq!(a.stats.total, 4);
    }

    #[test]
    fn level_cycle_and_sources() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('l'))); // >= debug: plain line dropped
        assert_eq!(a.visible.len(), 3);
        a.handle_key(key(KeyCode::Char('l'))); // info
        a.handle_key(key(KeyCode::Char('l'))); // warn
        assert_eq!(a.visible.len(), 2);
        a.handle_key(key(KeyCode::Tab)); // api.log only
        assert_eq!(a.visible.len(), 1);
        a.handle_key(key(KeyCode::Char('c')));
        assert_eq!(a.visible.len(), 4);
    }

    #[test]
    fn regex_is_live_and_tolerates_typos() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('/')));
        typed(&mut a, "pay|retry");
        assert_eq!(a.visible.len(), 2);
        typed(&mut a, "(");
        assert!(a.error.is_some());
        assert_eq!(a.visible.len(), 2, "last valid regex stays active");
        a.handle_key(key(KeyCode::Esc));
        assert_eq!(a.visible.len(), 4);
    }

    #[test]
    fn field_filters() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('f')));
        typed(&mut a, "status=500");
        a.handle_key(key(KeyCode::Enter));
        assert_eq!(a.visible.len(), 1);
        a.handle_key(key(KeyCode::Char('F')));
        assert_eq!(a.visible.len(), 4);
        a.handle_key(key(KeyCode::Char('f')));
        typed(&mut a, "broken");
        a.handle_key(key(KeyCode::Enter));
        assert!(a.error.as_deref().unwrap().contains("invalid field filter"));
    }

    #[test]
    fn scrolling_stops_following_and_g_resumes() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('k')));
        assert!(!a.follow);
        assert_eq!(a.selected, 2);
        a.ingest(0, vec!["new line".into()]);
        assert_eq!(a.selected, 2, "view stays put while not following");
        a.handle_key(key(KeyCode::Char('G')));
        assert!(a.follow);
        assert_eq!(a.selected, 4);
    }

    #[test]
    fn pause_detail_and_quit() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char(' ')));
        assert!(a.paused);
        a.handle_key(key(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Detail);
        a.handle_key(key(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        a.handle_key(key(KeyCode::Char('q')));
        assert!(a.quit);
    }
}
