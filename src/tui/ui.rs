//! Drawing the TUI with ratatui.

use super::app::{App, Mode};
use crate::parse::{Level, Record};
use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use regex::Regex;

const ACCENT: Color = Color::Cyan;
const MUTED: Color = Color::DarkGray;
const SOURCE_COLORS: [Color; 6] = [
    Color::Blue,
    Color::Magenta,
    Color::Green,
    Color::Yellow,
    Color::LightCyan,
    Color::LightRed,
];

pub fn level_color(l: Option<Level>) -> Color {
    match l {
        Some(Level::Trace) => Color::DarkGray,
        Some(Level::Debug) => Color::Blue,
        Some(Level::Info) => Color::Green,
        Some(Level::Warn) => Color::Yellow,
        Some(Level::Error) => Color::LightRed,
        Some(Level::Fatal) => Color::Red,
        None => Color::Gray,
    }
}

fn panel(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(MUTED))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
        ))
}

/// `2026-12-01T10:00:05.123Z` → `10:00:05.123`; other formats are shortened.
pub fn short_time(t: &str) -> String {
    let after_date = t
        .split_once('T')
        .or_else(|| t.split_once(' ').filter(|(d, _)| d.len() == 10))
        .map(|(_, rest)| rest)
        .unwrap_or(t);
    let end = after_date
        .find(['Z', '+'])
        .or_else(|| after_date.rfind('-').filter(|&i| i > 5))
        .unwrap_or(after_date.len());
    after_date[..end].chars().take(12).collect()
}

/// Splits text into spans, highlighting regex matches.
fn highlighted(text: &str, style: Style, re: Option<&Regex>) -> Vec<Span<'static>> {
    let Some(re) = re else {
        return vec![Span::styled(text.to_string(), style)];
    };
    let mut spans = Vec::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        if m.start() > last {
            spans.push(Span::styled(text[last..m.start()].to_string(), style));
        }
        if !m.as_str().is_empty() {
            spans.push(Span::styled(
                m.as_str().to_string(),
                Style::new()
                    .fg(Color::LightMagenta)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            ));
        }
        last = m.end();
    }
    if last < text.len() {
        spans.push(Span::styled(text[last..].to_string(), style));
    }
    spans
}

pub fn record_line(app: &App, r: &Record, selected: bool) -> Line<'static> {
    let re = app.filter.regex.as_ref();
    let mut spans = vec![Span::styled(
        if selected { "► " } else { "  " },
        Style::new().fg(Color::LightYellow),
    )];
    spans.push(Span::styled(
        format!(
            "{:<12} ",
            r.time.as_deref().map(short_time).unwrap_or_default()
        ),
        Style::new().fg(MUTED),
    ));
    let label = r.level.map(Level::label).unwrap_or("·");
    spans.push(Span::styled(
        format!("{label:<5} "),
        Style::new()
            .fg(level_color(r.level))
            .add_modifier(Modifier::BOLD),
    ));
    if app.sources.len() > 1 {
        let name = app.sources.get(r.source).map(String::as_str).unwrap_or("?");
        let short: String = name.chars().take(10).collect();
        spans.push(Span::styled(
            format!("{short:<10} "),
            Style::new().fg(SOURCE_COLORS[r.source % SOURCE_COLORS.len()]),
        ));
    }
    let msg_style = if selected {
        Style::new().fg(Color::White).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::White)
    };
    spans.extend(highlighted(&r.message, msg_style, re));
    for (k, v) in &r.fields {
        spans.push(Span::styled(format!("  {k}="), Style::new().fg(MUTED)));
        spans.extend(highlighted(v, Style::new().fg(Color::Cyan), re));
    }
    Line::from(spans)
}

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    draw_header(frame, app, header);
    if app.show_stats {
        let [logs, side] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(36)]).areas(body);
        draw_logs(frame, app, logs);
        draw_stats(frame, app, side);
    } else {
        draw_logs(frame, app, body);
    }
    draw_footer(frame, app, footer);
    match app.mode {
        Mode::Detail => draw_detail(frame, app),
        Mode::Help => draw_help(frame),
        _ => {}
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let mut spans = vec![
        Span::styled(
            " logscope ",
            Style::new()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("{} / {} lines", app.visible.len(), app.records.len()),
            Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        if app.paused {
            Span::styled(
                "‖ paused",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else if app.follow {
            Span::styled("● following", Style::new().fg(Color::Green))
        } else {
            Span::styled("○ scrolled", Style::new().fg(MUTED))
        },
    ];
    let mut chip = |label: String, color: Color| {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            label,
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        ));
    };
    if let Some(l) = app.filter.min_level {
        chip(format!("level≥{l}"), level_color(Some(l)));
    }
    if !app.regex_text.is_empty() {
        chip(format!("/{}/", app.regex_text), Color::LightMagenta);
    }
    for c in &app.filter.fields {
        chip(c.to_string(), Color::Cyan);
    }
    if let Some(&s) = app.filter.sources.first() {
        chip(
            format!("[{}]", app.sources[s]),
            SOURCE_COLORS[s % SOURCE_COLORS.len()],
        );
    }
    frame.render_widget(Line::from(spans), area);
}

fn draw_logs(frame: &mut Frame, app: &App, area: Rect) {
    let names = app.sources.join(", ");
    let block = panel(&names);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let height = inner.height as usize;
    if app.visible.is_empty() {
        let msg = if app.records.is_empty() {
            "Waiting for log lines…"
        } else {
            "No lines match the filters (c clears them)."
        };
        frame.render_widget(Paragraph::new(msg).style(Style::new().fg(MUTED)), inner);
        return;
    }
    // Keep the selected line on screen; when following, show the tail.
    let start = (app.selected + 1).saturating_sub(height);
    let lines: Vec<Line> = app
        .visible
        .iter()
        .enumerate()
        .skip(start)
        .take(height)
        .map(|(pos, &i)| record_line(app, &app.records[i], pos == app.selected))
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Three-row bar chart drawn with half blocks (2 steps per row).
pub fn spark_rows(history: &[u64], width: usize, rows: usize) -> Vec<String> {
    let data: Vec<u64> = history.iter().rev().take(width).rev().copied().collect();
    let max = data.iter().copied().max().unwrap_or(0).max(1);
    let steps = rows * 2;
    let heights: Vec<usize> = data
        .iter()
        .map(|&v| ((v as f64 / max as f64) * steps as f64).ceil() as usize)
        .collect();
    (0..rows)
        .map(|row| {
            let base = (rows - 1 - row) * 2; // steps below this row
            let mut s = " ".repeat(width.saturating_sub(heights.len()));
            for &h in &heights {
                s.push(match h.saturating_sub(base) {
                    0 => ' ',
                    1 => '▄',
                    _ => '█',
                });
            }
            s
        })
        .collect()
}

fn draw_stats(frame: &mut Frame, app: &App, area: Rect) {
    let block = panel("Stats");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let s = &app.stats;
    let width = inner.width.saturating_sub(1) as usize;
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        "Levels",
        Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
    ))];
    let max = Level::ALL
        .iter()
        .map(|&l| s.level(l))
        .max()
        .unwrap_or(0)
        .max(1);
    let bar_w = width.saturating_sub(14);
    for l in Level::ALL.iter().rev() {
        let n = s.level(*l);
        let filled = ((n as f64 / max as f64) * bar_w as f64).round() as usize;
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<6}", l.label()),
                Style::new().fg(level_color(Some(*l))),
            ),
            Span::styled("█".repeat(filled), Style::new().fg(level_color(Some(*l)))),
            Span::styled("░".repeat(bar_w - filled), Style::new().fg(MUTED)),
            Span::styled(format!("{n:>7}"), Style::new().fg(Color::White)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Files",
        Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
    )));
    for (i, name) in app.sources.iter().enumerate() {
        let n = s.by_source.get(i).copied().unwrap_or(0);
        let short: String = name.chars().take(width.saturating_sub(9)).collect();
        lines.push(Line::from(vec![
            Span::styled(
                format!("{short:<w$}", w = width.saturating_sub(8)),
                Style::new().fg(SOURCE_COLORS[i % SOURCE_COLORS.len()]),
            ),
            Span::styled(format!("{n:>8}"), Style::new().fg(Color::White)),
        ]));
    }
    lines.push(Line::from(""));
    let last = s.history.last().copied().unwrap_or(0);
    lines.push(Line::from(vec![
        Span::styled(
            "Rate ",
            Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{last} lines/tick"), Style::new().fg(MUTED)),
    ]));
    for row in spark_rows(&s.history, width, 3) {
        lines.push(Line::from(Span::styled(row, Style::new().fg(ACCENT))));
    }
    let problems = s.top_problems(5);
    if !problems.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Top warnings/errors",
            Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
        )));
        for (msg, n) in problems {
            let text: String = msg.chars().take(width.saturating_sub(6)).collect();
            lines.push(Line::from(vec![
                Span::styled(format!("{n:>4}× "), Style::new().fg(Color::Yellow)),
                Span::styled(text, Style::new().fg(Color::White)),
            ]));
        }
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn hint<'a>(k: &'a str, label: &'a str) -> Vec<Span<'a>> {
    vec![
        Span::styled(k, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {label}  "), Style::new().fg(MUTED)),
    ]
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let line = match app.mode {
        Mode::Regex => Line::from(vec![
            Span::styled(
                " / ",
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::LightMagenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(app.input.clone(), Style::new().fg(Color::White)),
            Span::styled("█", Style::new().fg(Color::LightMagenta)),
            Span::styled(
                app.error
                    .clone()
                    .map(|e| format!("   {e}"))
                    .unwrap_or_else(|| "   Enter keep · Esc clear".into()),
                Style::new().fg(if app.error.is_some() {
                    Color::LightRed
                } else {
                    MUTED
                }),
            ),
        ]),
        Mode::Field => Line::from(vec![
            Span::styled(
                " field ",
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(app.input.clone(), Style::new().fg(Color::White)),
            Span::styled("█", Style::new().fg(Color::Cyan)),
            Span::styled(
                "   key=value · key!=value · key~text",
                Style::new().fg(MUTED),
            ),
        ]),
        _ => {
            if let Some(e) = &app.error {
                Line::from(Span::styled(
                    format!(" {e}"),
                    Style::new().fg(Color::LightRed),
                ))
            } else {
                let mut spans = vec![Span::raw(" ")];
                for (k, l) in [
                    ("/", "regex"),
                    ("f", "field"),
                    ("l", "level"),
                    ("Tab", "file"),
                    ("space", "pause"),
                    ("Enter", "details"),
                    ("s", "stats"),
                    ("c", "clear"),
                    ("?", "help"),
                    ("q", "quit"),
                ] {
                    spans.extend(hint(k, l));
                }
                Line::from(spans)
            }
        }
    };
    frame.render_widget(line, area);
}

fn popup(frame: &mut Frame, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(frame.area());
    let [area] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    frame.render_widget(Clear, area);
    area
}

fn draw_detail(frame: &mut Frame, app: &App) {
    let Some(r) = app.selected_record() else {
        return;
    };
    let w = frame.area().width.saturating_sub(8).min(100);
    let mut lines = vec![
        Line::from(vec![
            Span::styled("level    ", Style::new().fg(MUTED)),
            Span::styled(
                r.level.map(Level::label).unwrap_or("-"),
                Style::new()
                    .fg(level_color(r.level))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("time     ", Style::new().fg(MUTED)),
            Span::styled(
                r.time.clone().unwrap_or_else(|| "-".into()),
                Style::new().fg(Color::White),
            ),
        ]),
        Line::from(vec![
            Span::styled("source   ", Style::new().fg(MUTED)),
            Span::styled(
                app.sources[r.source].clone(),
                Style::new().fg(SOURCE_COLORS[r.source % SOURCE_COLORS.len()]),
            ),
            Span::styled(
                format!("  ({:?})", r.format).to_lowercase(),
                Style::new().fg(MUTED),
            ),
        ]),
        Line::from(vec![
            Span::styled("message  ", Style::new().fg(MUTED)),
            Span::styled(
                r.message.clone(),
                Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    for (k, v) in &r.fields {
        lines.push(Line::from(vec![
            Span::styled(format!("{k:<9}"), Style::new().fg(MUTED)),
            Span::styled(v.clone(), Style::new().fg(Color::Cyan)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        r.raw.clone(),
        Style::new().fg(MUTED),
    )));
    let h = (lines.len() as u16 + 4).min(frame.area().height.saturating_sub(2));
    let area = popup(frame, w, h);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel("Line details · any key closes")),
        area,
    );
}

fn draw_help(frame: &mut Frame) {
    let rows = [
        ("j/k ↑/↓ PgUp/PgDn", "scroll (stops following)"),
        ("G / End", "jump to the end and follow"),
        ("g / Home", "jump to the start"),
        ("space", "pause / resume reading"),
        ("/", "regex filter (smart case, live)"),
        ("f / F", "add field filter / remove last"),
        ("l", "cycle minimum level"),
        ("Tab", "cycle files"),
        ("Enter", "line details"),
        ("s", "toggle stats panel"),
        ("c / Esc", "clear all filters"),
        ("q", "quit"),
    ];
    let area = popup(frame, 56, rows.len() as u16 + 2);
    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, v)| {
            Line::from(vec![
                Span::styled(
                    format!(" {k:<20}"),
                    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(*v, Style::new().fg(Color::Gray)),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).block(panel("Keys")), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_times() {
        assert_eq!(short_time("2026-12-01T10:00:05.123Z"), "10:00:05.123");
        assert_eq!(short_time("2026-12-01 10:00:05,5"), "10:00:05,5");
        assert_eq!(short_time("2026-12-01T10:00:05+02:00"), "10:00:05");
        assert_eq!(short_time("1733047200000"), "173304720000");
    }

    #[test]
    fn sparkline_rows() {
        let rows = spark_rows(&[0, 3, 6], 4, 3);
        assert_eq!(rows, ["   █", "  ▄█", "  ██"]);
        let rows = spark_rows(&[1], 2, 1);
        assert_eq!(rows, [" █"]);
    }

    #[test]
    fn highlights_matches() {
        let re = Regex::new("o").unwrap();
        let spans = highlighted("foo", Style::new(), Some(&re));
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].content, "o");
    }
}
