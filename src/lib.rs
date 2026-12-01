//! logscope: a TUI log viewer that tails several files, understands JSON and logfmt,
//! and filters by level, field or regex.

pub mod cli;
pub mod filter;
pub mod parse;
pub mod stats;
pub mod tail;
pub mod tui;
