# Contributing to logscope

Thanks for helping improve logscope!

## Setup

Install Rust 1.89 or newer via [rustup](https://rustup.rs), then:

```bash
git clone https://github.com/IvanowGG/logscope.git
cd logscope
cargo test
```

## Before opening a pull request

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

- New log formats go into `src/parse.rs` with unit tests using real-looking lines.
- TUI changes: test key handling in `src/tui/app.rs` and rendering in `src/tui/mod.rs` (TestBackend).
  `cargo run -- snapshot app.log --plain --keys "/error<Enter>"` prints a frame for a quick look.
- Add an entry under `## [Unreleased]` in `CHANGELOG.md` and use [Conventional Commits](https://www.conventionalcommits.org/).

## Reporting bugs

Please include `logscope --version`, your OS and terminal, and a few (anonymised) log lines that show the problem.
