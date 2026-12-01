//! Terminal UI: event loop, file polling and text/ANSI snapshots.

pub mod app;
pub mod ui;

use crate::tail::Tailer;
use anyhow::Result;
use app::App;
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use std::time::{Duration, Instant};

/// Runs the TUI until the user quits, polling the files every `interval`.
pub fn run(mut app: App, mut tailers: Vec<Tailer>, interval: Duration) -> Result<()> {
    let mut terminal = ratatui::init();
    let result = (|| -> Result<()> {
        let mut last_poll = Instant::now();
        loop {
            terminal.draw(|f| ui::draw(f, &app))?;
            let timeout = interval.saturating_sub(last_poll.elapsed());
            if event::poll(timeout)?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                app.handle_key(key);
                if app.quit {
                    return Ok(());
                }
            }
            if last_poll.elapsed() >= interval {
                last_poll = Instant::now();
                if !app.paused {
                    for (i, t) in tailers.iter_mut().enumerate() {
                        match t.poll() {
                            Ok(lines) if !lines.is_empty() => app.ingest(i, lines),
                            Ok(_) => {}
                            Err(e) => app.error = Some(format!("{}: {e}", t.path.display())),
                        }
                    }
                }
                app.stats.tick();
            }
        }
    })();
    ratatui::restore();
    result
}

pub fn render_buffer(app: &App, width: u16, height: u16) -> Result<Buffer> {
    let mut terminal = Terminal::new(TestBackend::new(width, height))?;
    terminal.draw(|f| ui::draw(f, app))?;
    Ok(terminal.backend().buffer().clone())
}

pub fn buffer_to_text(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let line: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn ansi_fg(color: Color) -> Option<u8> {
    Some(match color {
        Color::Black => 30,
        Color::Red => 31,
        Color::Green => 32,
        Color::Yellow => 33,
        Color::Blue => 34,
        Color::Magenta => 35,
        Color::Cyan => 36,
        Color::Gray => 37,
        Color::DarkGray => 90,
        Color::LightRed => 91,
        Color::LightGreen => 92,
        Color::LightYellow => 93,
        Color::LightBlue => 94,
        Color::LightMagenta => 95,
        Color::LightCyan => 96,
        Color::White => 97,
        _ => return None,
    })
}

/// Buffer as text with ANSI foreground colors and bold (for README screenshots).
pub fn buffer_to_ansi(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut current: Option<(Option<u8>, bool)> = None;
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            let fg = if cell.fg == Color::Black && cell.bg != Color::Reset {
                ansi_fg(cell.bg)
            } else {
                ansi_fg(cell.fg)
            };
            let style = (fg, cell.modifier.contains(Modifier::BOLD));
            if current != Some(style) {
                out.push_str("\x1b[0m");
                if style.1 {
                    out.push_str("\x1b[1m");
                }
                if let Some(c) = style.0 {
                    out.push_str(&format!("\x1b[{c}m"));
                }
                current = Some(style);
            }
            out.push_str(cell.symbol());
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn app() -> App {
        let mut a = App::new(vec!["api.log".into(), "worker.log".into()]);
        a.ingest(
            0,
            vec![
                r#"{"time":"2026-12-01T10:00:00Z","level":"info","msg":"GET /health","status":200}"#.into(),
                r#"{"time":"2026-12-01T10:00:01Z","level":"error","msg":"POST /pay timeout","status":504}"#.into(),
            ],
        );
        a.ingest(
            1,
            vec!["ts=2026-12-01T10:00:02Z level=warn msg=\"retrying\" job=42".into()],
        );
        a.stats.tick();
        a
    }

    #[test]
    fn renders_lines_stats_and_footer() {
        let text = buffer_to_text(&render_buffer(&app(), 130, 24).unwrap());
        assert!(text.contains("3 / 3 lines"), "{text}");
        assert!(
            text.contains("10:00:01     ERROR api.log    POST /pay timeout  status=504"),
            "{text}"
        );
        assert!(text.contains("WARN  worker.log retrying  job=42"));
        assert!(text.contains("Stats"));
        assert!(text.contains("Top warnings/errors"));
        assert!(text.contains("regex"));
    }

    #[test]
    fn renders_filters_and_detail_popup() {
        let mut a = app();
        a.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        a.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        a.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        a.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let text = buffer_to_text(&render_buffer(&a, 130, 30).unwrap());
        assert!(text.contains("level≥WARN"), "{text}");
        assert!(text.contains("2 / 3 lines"));
        assert!(text.contains("Line details"));
        assert!(text.contains("job      42"));
    }

    #[test]
    fn empty_view_message() {
        let a = App::new(vec!["x.log".into()]);
        let text = buffer_to_text(&render_buffer(&a, 80, 10).unwrap());
        assert!(text.contains("Waiting for log lines"));
        assert!(buffer_to_ansi(&render_buffer(&a, 80, 10).unwrap()).contains("\x1b[36m"));
    }
}
