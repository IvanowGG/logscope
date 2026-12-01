<div align="center">

# 🔭 logscope

**A TUI log viewer that tails several files at once, understands JSON and logfmt, and filters by level, field or regex.**

[![CI](https://github.com/IvanowGG/logscope/actions/workflows/ci.yml/badge.svg)](https://github.com/IvanowGG/logscope/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IvanowGG/logscope)](https://github.com/IvanowGG/logscope/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-1.89%2B-orange?logo=rust)
![ratatui](https://img.shields.io/badge/TUI-ratatui-8a2be2)

<img src="docs/screenshots/tui.png" alt="logscope tailing three log files with a stats panel" width="820">

</div>

## Features

- **Tail many files** at once (like `tail -F`): new lines appear live, truncated or rotated files are picked up again
- **Auto-detects the format of every line**:
  - JSON objects (nested keys flattened to `req.id`; pino/bunyan numeric levels understood)
  - logfmt (`level=warn msg="cache miss" user=42`)
  - plain text with a leading timestamp and a level word (`2026-12-01 10:00:02,123 ERROR [main] ...`)
- Lines from all files are **merged by timestamp**; each file gets its own color
- **Filters**, live in the TUI or from the command line:
  - minimum **level** (`l` cycles DEBUG → INFO → WARN → ERROR)
  - **fields**: `status=500`, `host!=web-1`, `err~timeout`
  - **regex** over the whole line with smart case; matches are highlighted
  - one **file** at a time (`Tab`)
- **Stats panel**: counts per level and file, a live lines-per-tick chart and the most frequent warnings/errors
- **Line details** popup with every parsed field and the raw line; pause/resume; follow mode that stops when you scroll
- **Non-interactive mode** for pipes and scripts: `--print` (with `--follow`), `--json` records, `logscope stats`

## Quick start

```bash
cargo install --git https://github.com/IvanowGG/logscope
logscope /var/log/app/*.log
logscope api.log -p -l error            # print errors, no TUI
```

## Installation

**Release binary**: download the archive for your platform from the
[releases page](https://github.com/IvanowGG/logscope/releases) (`x86_64-unknown-linux-gnu`,
`x86_64-unknown-linux-musl`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`):

```bash
curl -LO https://github.com/IvanowGG/logscope/releases/download/v1.1.0/logscope-v1.1.0-x86_64-unknown-linux-musl.tar.gz
tar xzf logscope-v1.1.0-x86_64-unknown-linux-musl.tar.gz
sudo mv logscope-v1.1.0-x86_64-unknown-linux-musl/logscope /usr/local/bin/
```

On Windows, unzip `logscope-v1.1.0-x86_64-pc-windows-msvc.zip` and add the folder to `PATH`.

**With cargo** (Rust 1.89+): `cargo install --git https://github.com/IvanowGG/logscope`

**From source**: `git clone https://github.com/IvanowGG/logscope && cd logscope && cargo build --release`

## Usage

### TUI

```bash
logscope api.log worker.log app.log
logscope api.log -l warn -w status=500 -g 'timeout|refused'   # start with filters
```

| Key | Action |
|-----|--------|
| `j` `k` `↑` `↓` `PgUp` `PgDn` | Scroll (stops following) |
| `G` / `End` | Jump to the end and follow new lines |
| `g` / `Home` | Jump to the start |
| `space` | Pause / resume reading the files |
| `/` | Regex filter (live, smart case; `Esc` clears) |
| `f` / `F` | Add a field filter (`key=value`, `key!=value`, `key~text`) / remove the last one |
| `l` | Cycle the minimum level |
| `Tab` | Show one file at a time |
| `Enter` | Line details |
| `s` | Toggle the stats panel |
| `c` / `Esc` | Clear all filters |
| `?` / `q` | Help / quit |

| Regex filter with highlighting | Level + field filter and line details |
|--------------------------------|---------------------------------------|
| <img src="docs/screenshots/regex.png" width="440"> | <img src="docs/screenshots/detail.png" width="440"> |

### Print mode and stats

When stdout is not a terminal (or with `--print`), logscope prints the matching lines instead of opening the TUI.

```bash
logscope api.log worker.log --print -l error           # merged by time, colored
logscope api.log --print --follow -w status=500        # like tail -f, but filtered
logscope api.log --print --json | jq 'select(.fields)' # parsed records as JSON lines
logscope stats api.log worker.log                      # levels, files, top problems
logscope stats api.log --json
kubectl logs -f deploy/api | logscope - -p -l warn   # stdin: streamed, filtered, colored
docker logs web 2>&1 | logscope stats -
```

<img src="docs/screenshots/cli.png" alt="logscope print mode and stats" width="680">

## Options

| Option | Default | Description |
|--------|---------|-------------|
| `-l, --level <LEVEL>` | – | Minimum level: trace, debug, info, warn, error, fatal |
| `-w, --where <COND>` | – | Field condition, repeatable: `k=v`, `k!=v`, `k~text` |
| `-g, --grep <REGEX>` | – | Regex on the whole line (smart case) |
| `-n, --lines <N>` | `5000` | Lines loaded per file at start |
| `-p, --print` | off | Print instead of the TUI (automatic when piped) |
| `-f, --follow` | off | With `--print`: keep printing new lines |
| `--json` | off | With `--print`: JSON lines |
| `--interval <MS>` | `250` | File poll interval |
| `--color <WHEN>` | `auto` | Print mode colors |

### Field names

`level`, `time` and `msg`/`message` work for every format. JSON keys are flattened with dots (`req.id`);
the usual aliases are recognised: `lvl`/`severity` for the level, `ts`/`timestamp`/`@timestamp` for the time,
`message`/`@message`/`event` for the message.

## How it works

```
Tailer (per file: offset + partial line, resets on truncation)
   └─ parse_line: JSON → logfmt → plain (timestamp + level regex) ─► Record {level, time, message, fields, raw}
        └─ merge_by_time (initial load) ─► App: records + visible indices (Filter: level · fields · regex · file)
             ├─ ui.rs   log list with highlights · stats panel · popups
             └─ print mode / --json / stats
```

```
src/
├── main.rs        # entry point
├── cli.rs         # options, TUI start, print mode, stats, snapshot
├── parse.rs       # JSON / logfmt / plain parsing, levels, time merge
├── filter.rs      # level, field conditions, smart-case regex
├── tail.rs        # following growing / rotated files
├── stats.rs       # counters, rate history, top problems
└── tui/
    ├── app.rs     # state machine and key handling (unit-tested)
    ├── ui.rs      # ratatui rendering
    └── mod.rs     # event loop, TestBackend snapshots
tests/cli.rs       # print/follow/json/stats/snapshot end-to-end tests
```

The TUI state never touches the terminal, so key handling and rendering are tested with ratatui's
`TestBackend`; the screenshots above come from the same renderer.

## Development

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Roadmap

- [ ] Stdin in the TUI and `journalctl -o json` field names
- [ ] Time-range filter (`--since 10m`)
- [ ] Save/load filter presets

## License

[MIT](LICENSE) © Ivailo Ivanov
