//! Command-line interface: TUI (default), print mode and stats.

use crate::filter::{FieldCond, Filter, build_regex};
use crate::parse::{Level, Record, merge_by_time, parse_line};
use crate::stats::Stats;
use crate::tail::{Tailer, display_name};
use crate::tui::{self, app::App, ui::short_time};
use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use colored::{Color as C, Colorize};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;

const EXAMPLES: &str = "\
Examples:
  logscope app.log worker.log               TUI: tail both files, JSON/logfmt/plain auto-detected
  logscope app.log -l warn -w status=500    start with filters applied
  logscope app.log -g 'timeout|refused'     regex filter (smart case)
  logscope app.log --print -l error         print matching lines (no TUI), also used when piped
  logscope app.log --print --follow         like tail -f with parsing and colors
  logscope app.log --print --json | jq .    parsed records as JSON lines
  logscope stats app.log worker.log         level/file counts and top errors
  kubectl logs -f api | logscope - -p -l warn   filter a stream from stdin

Keys in the TUI: / regex · f field filter · l level · Tab file · space pause · Enter details · s stats · q quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

/// TUI log viewer: tail several files, auto-detect JSON/logfmt, filter by level/field/regex, stats panel.
#[derive(Debug, Parser)]
#[command(name = "logscope", version, about, after_help = EXAMPLES)]
pub struct Cli {
    #[command(flatten)]
    pub view: ViewArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Args, Clone)]
pub struct FilterArgs {
    /// Minimum level (trace, debug, info, warn, error, fatal)
    #[arg(short, long, value_enum)]
    pub level: Option<Level>,
    /// Field condition: key=value, key!=value or key~substring (repeatable)
    #[arg(short = 'w', long = "where", value_name = "COND")]
    pub conditions: Vec<String>,
    /// Regex matched against the whole line (smart case)
    #[arg(short, long, value_name = "REGEX")]
    pub grep: Option<String>,
}

impl FilterArgs {
    pub fn build(&self) -> Result<Filter> {
        Ok(Filter {
            min_level: self.level,
            fields: self
                .conditions
                .iter()
                .map(|c| FieldCond::parse(c))
                .collect::<Result<_, _>>()?,
            regex: self.grep.as_deref().map(build_regex).transpose()?,
            sources: Vec::new(),
        })
    }
}

#[derive(Debug, Args, Clone)]
pub struct ViewArgs {
    /// Log files to show
    pub files: Vec<PathBuf>,
    #[command(flatten)]
    pub filter: FilterArgs,
    /// Only load the last N lines of each file at start
    #[arg(short = 'n', long, value_name = "N", default_value_t = 5000)]
    pub lines: usize,
    /// Print matching lines instead of opening the TUI
    #[arg(short, long)]
    pub print: bool,
    /// With --print: keep printing new lines (like tail -f)
    #[arg(short, long)]
    pub follow: bool,
    /// With --print: parsed records as JSON lines
    #[arg(long)]
    pub json: bool,
    /// Poll interval in milliseconds
    #[arg(long, default_value_t = 250, value_name = "MS")]
    pub interval: u64,
    /// When to use colors in print mode
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Summary of levels, files and the most frequent warnings/errors
    Stats {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        filter: FilterArgs,
        /// JSON output
        #[arg(long)]
        json: bool,
        /// When to use colors
        #[arg(long, value_enum, default_value_t = ColorChoice::Auto)]
        color: ColorChoice,
    },
    /// Render one TUI frame as text (docs and tests)
    #[command(hide = true)]
    Snapshot {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        filter: FilterArgs,
        #[arg(long, default_value_t = 140)]
        width: u16,
        #[arg(long, default_value_t = 32)]
        height: u16,
        #[arg(long, default_value = "")]
        keys: String,
        #[arg(long)]
        plain: bool,
    },
}

fn setup_colors(choice: ColorChoice) {
    let enabled = match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    colored::control::set_override(enabled);
}

/// `-` as the only file means standard input.
fn is_stdin(files: &[PathBuf]) -> bool {
    files.len() == 1 && files[0].as_os_str() == "-"
}

fn check_files(files: &[PathBuf]) -> Result<()> {
    if files.is_empty() {
        bail!("no log files given (try `logscope --help`)");
    }
    if is_stdin(files) {
        return Ok(());
    }
    if files.iter().any(|f| f.as_os_str() == "-") {
        bail!("`-` (stdin) cannot be combined with files");
    }
    for f in files {
        if !f.is_file() {
            bail!("{}: no such file", f.display());
        }
    }
    Ok(())
}

/// Parses the initial lines of all files and interleaves them by timestamp.
fn merged(initial: Vec<(usize, Vec<String>)>) -> Vec<Record> {
    merge_by_time(
        initial
            .into_iter()
            .map(|(i, lines)| lines.iter().map(|l| parse_line(i, l)).collect())
            .collect(),
    )
}

/// Tailers plus the initial lines of every file (by source index).
type Loaded = (Vec<Tailer>, Vec<(usize, Vec<String>)>);

/// Reads the existing lines of every file (last `keep` per file).
fn load(files: &[PathBuf], keep: Option<usize>) -> Result<Loaded> {
    let mut tailers = Vec::new();
    let mut initial = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let mut t = Tailer::new(f);
        let mut lines = t
            .initial(keep)
            .with_context(|| format!("cannot read {}", f.display()))?;
        if let Some(rest) = t.flush_partial() {
            lines.push(rest);
        }
        initial.push((i, lines));
        tailers.push(t);
    }
    Ok((tailers, initial))
}

pub fn run(cli: Cli) -> Result<i32> {
    match cli.command {
        Some(Command::Stats {
            files,
            filter,
            json,
            color,
        }) => stats(&files, &filter, json, color),
        Some(Command::Snapshot {
            files,
            filter,
            width,
            height,
            keys,
            plain,
        }) => snapshot(&files, &filter, width, height, &keys, plain),
        None => {
            let v = cli.view;
            check_files(&v.files)?;
            let filter = v.filter.build()?;
            if is_stdin(&v.files) {
                if !(v.print || v.json) && io::stdout().is_terminal() {
                    bail!(
                        "reading stdin works with --print (or --json) and `logscope stats -`, not in the TUI"
                    );
                }
                setup_colors(v.color);
                return stream_stdin(&v, &filter);
            }
            if v.print || v.json || !io::stdout().is_terminal() {
                setup_colors(v.color);
                print_mode(&v, &filter)
            } else {
                let names = v.files.iter().map(|f| display_name(f)).collect();
                let mut app = App::new(names);
                app.regex_text = v.filter.grep.clone().unwrap_or_default();
                app.filter = filter;
                let (tailers, initial) = load(&v.files, Some(v.lines))?;
                app.ingest_records(merged(initial));
                tui::run(app, tailers, Duration::from_millis(v.interval.max(20)))?;
                Ok(0)
            }
        }
    }
}

fn level_color(l: Option<Level>) -> C {
    match l {
        Some(Level::Trace) => C::BrightBlack,
        Some(Level::Debug) => C::Blue,
        Some(Level::Info) => C::Green,
        Some(Level::Warn) => C::Yellow,
        Some(Level::Error) => C::BrightRed,
        Some(Level::Fatal) => C::Red,
        None => C::White,
    }
}

const SOURCE_COLORS: [C; 6] = [
    C::Blue,
    C::Magenta,
    C::Green,
    C::Yellow,
    C::BrightCyan,
    C::BrightRed,
];

fn print_record(out: &mut dyn Write, r: &Record, names: &[String], json: bool) -> Result<()> {
    if json {
        #[derive(serde::Serialize)]
        struct J<'a> {
            file: &'a str,
            #[serde(flatten)]
            record: &'a Record,
        }
        writeln!(
            out,
            "{}",
            serde_json::to_string(&J {
                file: &names[r.source],
                record: r
            })?
        )?;
        return Ok(());
    }
    let mut line = String::new();
    if let Some(t) = &r.time {
        line.push_str(&format!("{} ", short_time(t).dimmed()));
    }
    let label = r.level.map(Level::label).unwrap_or("·");
    line.push_str(&format!(
        "{} ",
        format!("{label:<5}").color(level_color(r.level)).bold()
    ));
    if names.len() > 1 {
        line.push_str(&format!(
            "{} ",
            names[r.source].color(SOURCE_COLORS[r.source % SOURCE_COLORS.len()])
        ));
    }
    line.push_str(&r.message);
    for (k, v) in &r.fields {
        line.push_str(&format!("  {}{}", format!("{k}=").dimmed(), v.cyan()));
    }
    writeln!(out, "{line}")?;
    Ok(())
}

/// Prints matching lines from stdin as they arrive (works with `kubectl logs -f | logscope - -p`).
fn stream_stdin(v: &ViewArgs, filter: &Filter) -> Result<i32> {
    let names = vec!["stdin".to_string()];
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in io::stdin().lock().lines() {
        let line = line.context("cannot read stdin")?;
        let r = parse_line(0, &line);
        if filter.matches(&r) {
            print_record(&mut out, &r, &names, v.json)?;
            if out.flush().is_err() {
                break; // reader went away
            }
        }
    }
    Ok(0)
}

fn print_mode(v: &ViewArgs, filter: &Filter) -> Result<i32> {
    let names: Vec<String> = v.files.iter().map(|f| display_name(f)).collect();
    let keep = if v.follow { Some(v.lines) } else { None };
    let (mut tailers, initial) = load(&v.files, keep)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for r in merged(initial) {
        if filter.matches(&r) {
            print_record(&mut out, &r, &names, v.json)?;
        }
    }
    out.flush()?;
    if !v.follow {
        return Ok(0);
    }
    loop {
        std::thread::sleep(Duration::from_millis(v.interval.max(20)));
        for (i, t) in tailers.iter_mut().enumerate() {
            for l in t.poll()? {
                let r = parse_line(i, &l);
                if filter.matches(&r) {
                    print_record(&mut out, &r, &names, v.json)?;
                }
            }
        }
        if out.flush().is_err() {
            return Ok(0); // reader went away (e.g. `| head`)
        }
    }
}

fn stats(
    files: &[PathBuf],
    filter_args: &FilterArgs,
    json: bool,
    color: ColorChoice,
) -> Result<i32> {
    check_files(files)?;
    setup_colors(color);
    let filter = filter_args.build()?;
    let (names, initial): (Vec<String>, Vec<(usize, Vec<String>)>) = if is_stdin(files) {
        let lines = io::stdin()
            .lock()
            .lines()
            .collect::<io::Result<Vec<String>>>()
            .context("cannot read stdin")?;
        (vec!["stdin".to_string()], vec![(0, lines)])
    } else {
        (
            files.iter().map(|f| display_name(f)).collect(),
            load(files, None)?.1,
        )
    };
    let mut s = Stats::new(files.len());
    for (i, lines) in initial {
        for l in lines {
            let r = parse_line(i, &l);
            if filter.matches(&r) {
                s.add(&r);
            }
        }
    }
    s.finalize(10);
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if json {
        #[derive(serde::Serialize)]
        struct J<'a> {
            files: &'a [String],
            #[serde(flatten)]
            stats: &'a Stats,
        }
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&J {
                files: &names,
                stats: &s
            })?
        )?;
        return Ok(0);
    }
    writeln!(out, "{} {} lines", "Total".bold(), s.total)?;
    let max = Level::ALL
        .iter()
        .map(|&l| s.level(l))
        .max()
        .unwrap_or(0)
        .max(1);
    for l in Level::ALL.iter().rev() {
        let n = s.level(*l);
        let bar = "█".repeat(((n as f64 / max as f64) * 30.0).round() as usize);
        writeln!(
            out,
            "  {:<6} {:>8}  {}",
            l.label().color(level_color(Some(*l))).bold(),
            n,
            bar.color(level_color(Some(*l)))
        )?;
    }
    if s.no_level > 0 {
        writeln!(out, "  {:<6} {:>8}", "none".dimmed(), s.no_level)?;
    }
    writeln!(out, "\n{}", "Files".bold())?;
    for (i, name) in names.iter().enumerate() {
        writeln!(
            out,
            "  {:<24} {:>8}",
            name.color(SOURCE_COLORS[i % SOURCE_COLORS.len()]),
            s.by_source[i]
        )?;
    }
    if !s.top_messages.is_empty() {
        writeln!(out, "\n{}", "Top warnings/errors".bold())?;
        for (msg, n) in &s.top_messages {
            writeln!(out, "  {:>6}× {msg}", n.to_string().yellow())?;
        }
    }
    Ok(0)
}

/// Parses a key script: characters plus `<Enter>`, `<Esc>`, `<Tab>`, `<Up>`, `<Down>`, `<Space>`.
pub fn parse_keys(script: &str) -> Result<Vec<KeyEvent>> {
    let mut keys = Vec::new();
    let mut rest = script;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some(end) = rest.find('>')
        {
            let code = match rest[1..end].to_ascii_lowercase().as_str() {
                "enter" => KeyCode::Enter,
                "esc" => KeyCode::Esc,
                "tab" => KeyCode::Tab,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "space" => KeyCode::Char(' '),
                "bs" => KeyCode::Backspace,
                other => bail!("unknown key <{other}>"),
            };
            keys.push(KeyEvent::new(code, KeyModifiers::NONE));
            rest = &rest[end + 1..];
        } else {
            keys.push(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(keys)
}

fn snapshot(
    files: &[PathBuf],
    f: &FilterArgs,
    width: u16,
    height: u16,
    keys: &str,
    plain: bool,
) -> Result<i32> {
    check_files(files)?;
    let names = files.iter().map(|f| display_name(f)).collect();
    let mut app = App::new(names);
    app.regex_text = f.grep.clone().unwrap_or_default();
    app.filter = f.build()?;
    let (_, initial) = load(files, None)?;
    // Feed the lines in a few batches so the rate sparkline has some history.
    let records = merged(initial);
    // Replay in 10-second buckets of log time so the rate chart shows the real rhythm.
    let bucket = |r: &Record| {
        r.time
            .as_deref()
            .map(|t| short_time(t).chars().take(7).collect::<String>())
    };
    for chunk in records.chunk_by(|a, b| bucket(a) == bucket(b)) {
        app.ingest_records(chunk.to_vec());
        app.stats.tick();
    }
    for k in parse_keys(keys)? {
        app.handle_key(k);
    }
    let buf = tui::render_buffer(&app, width, height)?;
    let text = if plain {
        tui::buffer_to_text(&buf)
    } else {
        tui::buffer_to_ansi(&buf)
    };
    io::stdout().write_all(text.as_bytes())?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn filter_args_build() {
        let cli = Cli::try_parse_from([
            "logscope",
            "a.log",
            "-l",
            "warn",
            "-w",
            "status=500",
            "-g",
            "x+",
        ])
        .unwrap();
        let f = cli.view.filter.build().unwrap();
        assert_eq!(f.min_level, Some(Level::Warn));
        assert_eq!(f.fields.len(), 1);
        assert!(f.regex.is_some());
        let cli = Cli::try_parse_from(["logscope", "a.log", "-w", "bad"]).unwrap();
        assert!(cli.view.filter.build().is_err());
    }

    #[test]
    fn key_scripts() {
        let k = parse_keys("l<Enter><space>").unwrap();
        assert_eq!(k.len(), 3);
        assert_eq!(k[2].code, KeyCode::Char(' '));
        assert!(parse_keys("<nope>").is_err());
    }
}
