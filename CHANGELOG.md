# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.1.0] - 2026-12-01

### Added

- `-` reads log lines from stdin in print mode (streamed as they arrive) and in `logscope stats -`.

## [1.0.0] - 2026-12-01

### Added

- TUI that tails several files, merges them by time and colors each source.
- Automatic JSON, logfmt and plain-text parsing with levels, timestamps and fields.
- Level, field (`=`, `!=`, `~`), regex (smart case, highlighted) and per-file filters.
- Stats panel with level/file counts, a rate chart and top warnings/errors; line details popup.
- `--print` / `--follow` / `--json` non-interactive mode and a `stats` command.
- Release binaries for Linux (gnu, musl), macOS (x86_64, arm64) and Windows.

[Unreleased]: https://github.com/IvanowGG/logscope/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/IvanowGG/logscope/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/IvanowGG/logscope/releases/tag/v1.0.0
