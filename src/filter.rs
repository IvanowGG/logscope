//! Filters: minimum level, field conditions, regex and source selection.

use crate::parse::{Level, Record};
use regex::{Regex, RegexBuilder};
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum FilterError {
    #[error("invalid field filter '{0}' (use key=value, key!=value or key~substring)")]
    BadField(String),
    #[error("invalid regex: {0}")]
    BadRegex(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Contains,
}

/// `key=value`, `key!=value` or `key~substring` (case-insensitive values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldCond {
    pub key: String,
    pub op: Op,
    pub value: String,
}

impl FieldCond {
    pub fn parse(s: &str) -> Result<Self, FilterError> {
        let err = || FilterError::BadField(s.to_string());
        let (key, op, value) = if let Some((k, v)) = s.split_once("!=") {
            (k, Op::Ne, v)
        } else if let Some((k, v)) = s.split_once('=') {
            (k, Op::Eq, v)
        } else if let Some((k, v)) = s.split_once('~') {
            (k, Op::Contains, v)
        } else {
            return Err(err());
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(err());
        }
        Ok(FieldCond {
            key: key.to_string(),
            op,
            value: value.trim().to_string(),
        })
    }

    pub fn matches(&self, r: &Record) -> bool {
        let actual = r.field(&self.key);
        match self.op {
            Op::Eq => actual.is_some_and(|a| a.eq_ignore_ascii_case(&self.value)),
            Op::Ne => actual.is_none_or(|a| !a.eq_ignore_ascii_case(&self.value)),
            Op::Contains => {
                actual.is_some_and(|a| a.to_lowercase().contains(&self.value.to_lowercase()))
            }
        }
    }
}

impl std::fmt::Display for FieldCond {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let op = match self.op {
            Op::Eq => "=",
            Op::Ne => "!=",
            Op::Contains => "~",
        };
        write!(f, "{}{op}{}", self.key, self.value)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub min_level: Option<Level>,
    pub fields: Vec<FieldCond>,
    pub regex: Option<Regex>,
    /// Only these source indices (empty = all).
    pub sources: Vec<usize>,
}

pub fn build_regex(pattern: &str) -> Result<Regex, FilterError> {
    // Smart case: case-insensitive unless the pattern has an uppercase letter.
    let insensitive = !pattern.chars().any(char::is_uppercase);
    RegexBuilder::new(pattern)
        .case_insensitive(insensitive)
        .build()
        .map_err(|e| FilterError::BadRegex(e.to_string()))
}

impl Filter {
    pub fn matches(&self, r: &Record) -> bool {
        (self.sources.is_empty() || self.sources.contains(&r.source))
            // Lines without a level are kept unless a level filter is active.
            && self.min_level.is_none_or(|min| r.level.is_some_and(|l| l >= min))
            && self.fields.iter().all(|c| c.matches(r))
            && self.regex.as_ref().is_none_or(|re| re.is_match(&r.raw))
    }

    pub fn is_empty(&self) -> bool {
        self.min_level.is_none()
            && self.fields.is_empty()
            && self.regex.is_none()
            && self.sources.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_line;

    fn recs() -> Vec<Record> {
        vec![
            parse_line(0, r#"{"level":"info","msg":"GET /","status":200}"#),
            parse_line(
                0,
                r#"{"level":"error","msg":"GET /pay","status":500,"err":"Timeout talking to bank"}"#,
            ),
            parse_line(1, "level=warn msg=\"disk 91%\" host=web-2"),
            parse_line(1, "plain line without level"),
        ]
    }

    fn count(f: &Filter) -> usize {
        recs().iter().filter(|r| f.matches(r)).count()
    }

    #[test]
    fn field_conditions() {
        assert_eq!(FieldCond::parse("status=500").unwrap().op, Op::Eq);
        assert_eq!(FieldCond::parse("host != web-1").unwrap().op, Op::Ne);
        assert_eq!(FieldCond::parse("err~timeout").unwrap().value, "timeout");
        assert!(FieldCond::parse("novalue").is_err());
        assert!(FieldCond::parse("=x").is_err());
        assert_eq!(FieldCond::parse("a!=b").unwrap().to_string(), "a!=b");
    }

    #[test]
    fn filters_combine() {
        assert_eq!(count(&Filter::default()), 4);
        let f = Filter {
            min_level: Some(Level::Warn),
            ..Default::default()
        };
        assert_eq!(count(&f), 2);
        let f = Filter {
            fields: vec![FieldCond::parse("status=500").unwrap()],
            ..Default::default()
        };
        assert_eq!(count(&f), 1);
        let f = Filter {
            fields: vec![FieldCond::parse("err~TIMEOUT").unwrap()],
            ..Default::default()
        };
        assert_eq!(count(&f), 1);
        let f = Filter {
            regex: Some(build_regex("get /").unwrap()),
            sources: vec![0],
            ..Default::default()
        };
        assert_eq!(count(&f), 2);
        let f = Filter {
            sources: vec![1],
            fields: vec![FieldCond::parse("host!=web-1").unwrap()],
            ..Default::default()
        };
        assert_eq!(count(&f), 2);
    }

    #[test]
    fn smart_case_regex() {
        assert!(build_regex("timeout").unwrap().is_match("TIMEOUT"));
        assert!(!build_regex("Timeout").unwrap().is_match("TIMEOUT"));
        assert!(build_regex("(").is_err());
    }
}
