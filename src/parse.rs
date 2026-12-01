//! Parsing log lines: JSON objects, logfmt and plain text.

use clap::ValueEnum;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::fmt;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
}

impl Level {
    pub const ALL: [Level; 6] = [
        Level::Trace,
        Level::Debug,
        Level::Info,
        Level::Warn,
        Level::Error,
        Level::Fatal,
    ];

    /// Understands names (`warning`, `ERR`, `critical`, ...) and numeric pino/bunyan levels.
    pub fn parse(s: &str) -> Option<Level> {
        let s = s.trim();
        if let Ok(n) = s.parse::<u32>() {
            return Some(match n {
                0..=10 => Level::Trace,
                11..=20 => Level::Debug,
                21..=30 => Level::Info,
                31..=40 => Level::Warn,
                41..=50 => Level::Error,
                _ => Level::Fatal,
            });
        }
        Some(match s.to_ascii_lowercase().as_str() {
            "trace" | "trc" | "verbose" => Level::Trace,
            "debug" | "dbg" | "d" => Level::Debug,
            "info" | "inf" | "information" | "notice" | "i" => Level::Info,
            "warn" | "warning" | "wrn" | "w" => Level::Warn,
            "error" | "err" | "e" => Level::Error,
            "fatal" | "critical" | "crit" | "panic" | "emerg" | "alert" | "f" => Level::Fatal,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
            Level::Fatal => "FATAL",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Json,
    Logfmt,
    Plain,
}

/// One parsed log line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    /// Index of the source file.
    pub source: usize,
    pub format: Format,
    pub level: Option<Level>,
    pub time: Option<String>,
    pub message: String,
    pub fields: Vec<(String, String)>,
    pub raw: String,
}

impl Record {
    pub fn field(&self, key: &str) -> Option<&str> {
        match key {
            "level" => self.level.map(Level::label),
            "msg" | "message" => Some(&self.message),
            "time" => self.time.as_deref(),
            _ => self
                .fields
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.as_str()),
        }
    }
}

const LEVEL_KEYS: [&str; 5] = ["level", "lvl", "severity", "loglevel", "log.level"];
const TIME_KEYS: [&str; 6] = ["time", "timestamp", "ts", "@timestamp", "t", "datetime"];
const MSG_KEYS: [&str; 5] = ["msg", "message", "@message", "event", "text"];

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

fn flatten(prefix: &str, v: &Value, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        other => out.push((prefix.to_string(), value_to_string(other))),
    }
}

/// (level, time, message, remaining fields)
type Extracted = (Option<Level>, Option<String>, String, Vec<(String, String)>);

/// Moves the well-known keys out of `fields` into level/time/message.
fn extract(mut fields: Vec<(String, String)>) -> Extracted {
    let mut take = |keys: &[&str]| -> Option<String> {
        let pos = fields
            .iter()
            .position(|(k, _)| keys.iter().any(|key| k.eq_ignore_ascii_case(key)))?;
        Some(fields.remove(pos).1)
    };
    let level_text = take(&LEVEL_KEYS);
    let level = level_text.as_deref().and_then(Level::parse);
    let time = take(&TIME_KEYS);
    let message = take(&MSG_KEYS).unwrap_or_default();
    if level.is_none()
        && let Some(t) = level_text
    {
        fields.insert(0, ("level".into(), t));
    }
    (level, time, message, fields)
}

/// Splits `key=value key2="quoted value"` pairs. Returns None if the line is not logfmt.
pub fn logfmt(line: &str) -> Option<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    let mut chars = line.trim().chars().peekable();
    while chars.peek().is_some() {
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c == ' ' {
                break;
            }
            key.push(c);
            chars.next();
        }
        if key.is_empty() {
            break;
        }
        if chars.peek() != Some(&'=') {
            // A bare word: allowed only if most of the line is still pairs.
            pairs.push((key, String::new()));
            continue;
        }
        chars.next(); // '='
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(match n {
                                'n' => '\n',
                                't' => '\t',
                                other => other,
                            });
                        }
                    }
                    '"' => break,
                    c => value.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ' ' {
                    break;
                }
                value.push(c);
                chars.next();
            }
        }
        pairs.push((key, value));
    }
    let with_values = pairs.iter().filter(|(_, v)| !v.is_empty()).count();
    let valid_keys = pairs.iter().all(|(k, _)| {
        k.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '@' | '/'))
    });
    (with_values >= 2 && with_values * 2 > pairs.len() && valid_keys).then_some(pairs)
}

static PLAIN_LEVEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(trace|debug|info|notice|warn(?:ing)?|error|err|fatal|critical|crit|panic)\b",
    )
    .unwrap()
});
static PLAIN_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\[?(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?(?:Z|[+-]\d{2}:?\d{2})?)\]?\s*",
    )
    .unwrap()
});

/// Parses one line from source `source`.
pub fn parse_line(source: usize, line: &str) -> Record {
    let raw = line.trim_end_matches(['\r', '\n']).to_string();
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{')
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed)
    {
        let mut fields = Vec::new();
        flatten("", &Value::Object(map), &mut fields);
        let (level, time, message, fields) = extract(fields);
        return Record {
            source,
            format: Format::Json,
            level,
            time,
            message,
            fields,
            raw,
        };
    }
    if let Some(pairs) = logfmt(trimmed) {
        let (level, time, message, fields) = extract(pairs);
        return Record {
            source,
            format: Format::Logfmt,
            level,
            time,
            message,
            fields,
            raw,
        };
    }
    let (time, rest) = match PLAIN_TIME.captures(&raw) {
        Some(c) => (
            Some(c[1].to_string()),
            raw[c.get(0).unwrap().end()..].to_string(),
        ),
        None => (None, raw.clone()),
    };
    let found = PLAIN_LEVEL.captures(&rest);
    let level = found.as_ref().and_then(|c| Level::parse(&c[1]));
    // "ERROR [main] boom" -> message "[main] boom" when the level leads the line.
    let message = match found.and_then(|c| c.get(0)) {
        Some(m) if level.is_some() && rest[..m.start()].trim().is_empty() => {
            rest[m.end()..].trim_start_matches([':', ' ']).to_string()
        }
        _ => rest,
    };
    Record {
        source,
        format: Format::Plain,
        level,
        time,
        message,
        fields: Vec::new(),
        raw,
    }
}

/// Sort key for timestamps of different styles (`2026-12-01T10:00:00Z`, `2026-12-01 10:00:00,5`).
fn time_key(t: &str) -> String {
    t.replace('T', " ").replace(',', ".")
}

/// Combines the lines of several files into one stream. When every record has a timestamp the
/// result is ordered by time (stable, so equal times keep file order); otherwise file order is kept.
pub fn merge_by_time(per_source: Vec<Vec<Record>>) -> Vec<Record> {
    let mut all: Vec<Record> = per_source.into_iter().flatten().collect();
    if all.iter().all(|r| r.time.is_some()) {
        all.sort_by_cached_key(|r| time_key(r.time.as_deref().unwrap_or_default()));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_sources_by_time() {
        let a = vec![
            parse_line(0, r#"{"time":"2026-12-01T10:00:00Z","msg":"a1"}"#),
            parse_line(0, r#"{"time":"2026-12-01T10:00:02Z","msg":"a2"}"#),
        ];
        let b = vec![parse_line(1, "2026-12-01 10:00:01,000 INFO b1")];
        let merged = merge_by_time(vec![a.clone(), b]);
        let msgs: Vec<&str> = merged.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(msgs, ["a1", "b1", "a2"]);
        let c = vec![parse_line(1, "no time")];
        let kept = merge_by_time(vec![a, c]);
        assert_eq!(kept[2].message, "no time");
    }

    #[test]
    fn levels() {
        assert_eq!(Level::parse("WARNING"), Some(Level::Warn));
        assert_eq!(Level::parse("critical"), Some(Level::Fatal));
        assert_eq!(Level::parse("30"), Some(Level::Info));
        assert_eq!(Level::parse("50"), Some(Level::Error));
        assert_eq!(Level::parse("chatty"), None);
        assert!(Level::Warn > Level::Info);
    }

    #[test]
    fn json_lines() {
        let r = parse_line(
            1,
            r#"{"time":"2026-12-01T10:00:00Z","level":"error","msg":"db timeout","req":{"id":"a1","ms":1200},"ok":false}"#,
        );
        assert_eq!(r.format, Format::Json);
        assert_eq!(r.level, Some(Level::Error));
        assert_eq!(r.time.as_deref(), Some("2026-12-01T10:00:00Z"));
        assert_eq!(r.message, "db timeout");
        assert_eq!(r.field("req.ms"), Some("1200"));
        assert_eq!(r.field("ok"), Some("false"));
        assert_eq!(r.source, 1);
    }

    #[test]
    fn pino_numeric_levels() {
        let r = parse_line(0, r#"{"level":40,"time":1733047200000,"msg":"slow"}"#);
        assert_eq!(r.level, Some(Level::Warn));
        assert_eq!(r.time.as_deref(), Some("1733047200000"));
    }

    #[test]
    fn logfmt_lines() {
        let r = parse_line(
            0,
            r#"ts=2026-12-01T10:00:01Z level=warn msg="cache miss for user" user=42 path=/api/v1"#,
        );
        assert_eq!(r.format, Format::Logfmt);
        assert_eq!(r.level, Some(Level::Warn));
        assert_eq!(r.message, "cache miss for user");
        assert_eq!(r.field("user"), Some("42"));
        assert_eq!(r.field("path"), Some("/api/v1"));
    }

    #[test]
    fn plain_lines() {
        let r = parse_line(0, "2026-12-01 10:00:02,123 ERROR [main] Connection refused");
        assert_eq!(r.format, Format::Plain);
        assert_eq!(r.level, Some(Level::Error));
        assert_eq!(r.time.as_deref(), Some("2026-12-01 10:00:02,123"));
        assert_eq!(r.message, "[main] Connection refused");
        let r = parse_line(0, "just some text without a level = here");
        assert_eq!(r.format, Format::Plain);
        assert_eq!(r.level, None);
    }

    #[test]
    fn logfmt_rejects_prose() {
        assert!(logfmt("the value is x=1 today").is_none());
        assert!(logfmt("a=1 b=2").is_some());
        let pairs = logfmt(r#"a="x \"y\"" b=2"#).unwrap();
        assert_eq!(pairs[0].1, r#"x "y""#);
    }

    #[test]
    fn unknown_level_text_is_kept_as_field() {
        let r = parse_line(0, r#"{"level":"chatty","msg":"hi"}"#);
        assert_eq!(r.level, None);
        assert_eq!(r.field("level"), None);
        assert_eq!(r.fields[0], ("level".to_string(), "chatty".to_string()));
    }
}
