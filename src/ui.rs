use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph, Wrap},
};

use crate::{
    app::{App, MainMenuItem, ScanEntry, Screen, display_name},
    bt::DeviceView,
    widgets::{Dialog, Menu},
};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    // Clears stale cells from the previous screen; ratatui keeps its buffer
    // between frames, so only explicitly touched cells get redrawn otherwise.
    frame.render_widget(ratatui::widgets::Clear, area);

    let body = if area.height > 1 {
        Rect {
            height: area.height - 1,
            ..area
        }
    } else {
        area
    };

    match app.screen().clone() {
        Screen::MainMenu => draw_main_menu(frame, app, body),
        Screen::DeviceList => draw_device_list(frame, app, body),
        Screen::Scan => draw_scan(frame, app, body),
        Screen::AdapterSettings => draw_stub(
            frame,
            body,
            "Adapter Settings",
            "Milestone 6: powered / discoverable / pairable toggles and friendly name.",
        ),
        Screen::DeviceActions(address) => draw_device_actions(frame, app, body, &address),
        Screen::Confirm { message, .. } => draw_confirm(frame, app, body, &message),
        Screen::Rename(address) => draw_rename(frame, app, body, &address),
    }

    if area.height > 1 {
        draw_footer(
            frame,
            app,
            Rect {
                y: area.y + area.height - 1,
                height: 1,
                ..area
            },
        );
    }
}

fn draw_main_menu(frame: &mut Frame, app: &App, area: Rect) {
    let inner = Dialog::new("airblued").size(58, 11).render(frame, area);
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    frame.render_widget(
        Paragraph::new("Bluetooth")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::White).add_modifier(Modifier::BOLD)),
        rows[0],
    );

    let items: Vec<String> = MainMenuItem::ALL
        .iter()
        .map(|item| item.label().to_string())
        .collect();
    frame.render_widget(Menu::new(&items, app.selected), rows[1]);

    frame.render_widget(
        Paragraph::new("↑/↓ move · Enter select · q quit")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[2],
    );
}

fn draw_device_list(frame: &mut Frame, app: &App, area: Rect) {
    let count = app.devices.len();
    let height = (count as u16 + 5).clamp(9, 24);
    let title = format!("Manage Devices ({count})");
    let inner = Dialog::new(&title).size(78, height).render(frame, area);
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    let devices = app.device_list();
    if devices.is_empty() {
        let message = if app.bluetooth_available {
            "No known devices.\n\nUse Scan for New Devices to discover nearby devices."
        } else {
            "Bluetooth is unavailable.\n\nCheck that bluetoothd is running and an adapter exists."
        };
        frame.render_widget(
            Paragraph::new(message)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .style(Style::new().fg(Color::Gray)),
            rows[0],
        );
    } else {
        let items: Vec<ListItem> = devices
            .iter()
            .map(|device| ListItem::new(device_line(device)))
            .collect();
        let list = List::new(items)
            .style(Style::new().fg(Color::White))
            .highlight_style(
                Style::new()
                    .bg(Color::Rgb(35, 60, 75))
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(" ");
        let mut state = ListState::default();
        state.select(Some(app.selected.min(devices.len() - 1)));
        frame.render_stateful_widget(list, rows[0], &mut state);
    }

    frame.render_widget(
        Paragraph::new("↑/↓ move · Enter actions · F5 refresh · Esc back")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[1],
    );
}

fn scan_line(entry: &ScanEntry) -> Line<'static> {
    let device = &entry.device;
    let (bars, color) = signal_bars(device.rssi);

    let mut spans = vec![
        Span::styled(format!("{bars} "), Style::new().fg(color)),
        Span::styled(
            format!("{:<26}", truncate(&display_name(device), 26)),
            Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{} ", device.address),
            Style::new().fg(Color::DarkGray),
        ),
        Span::styled(
            match device.rssi {
                Some(rssi) => format!("{rssi:>4} dBm "),
                None => "   ? dBm ".to_string(),
            },
            Style::new().fg(Color::Gray),
        ),
    ];

    if device.paired {
        spans.push(Span::styled("[paired] ", Style::new().fg(Color::Yellow)));
    }
    if device.trusted {
        spans.push(Span::styled("[trusted] ", Style::new().fg(Color::Green)));
    }

    Line::from(spans)
}

fn signal_bars(rssi: Option<i16>) -> (&'static str, Color) {
    match rssi {
        Some(rssi) if rssi >= -55 => ("▂▄▆█", Color::Green),
        Some(rssi) if rssi >= -67 => ("▂▄▆_", Color::Green),
        Some(rssi) if rssi >= -78 => ("▂▄__", Color::Yellow),
        Some(_) => ("▂___", Color::Red),
        None => ("____", Color::DarkGray),
    }
}

fn draw_scan(frame: &mut Frame, app: &App, area: Rect) {
    let entries = app.scan_list();
    let count = entries.len();
    let height = (count as u16 + 5).clamp(10, 22);
    let title = format!("Scan for New Devices ({count})");
    let inner = Dialog::new(&title).size(82, height).render(frame, area);
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    if entries.is_empty() {
        let message = if app.scanning {
            let dots = ["   ", ".  ", ".. ", "..."][(app.tick / 2) as usize % 4];
            format!(
                "Scanning for nearby devices{dots}\n\nPut the device in pairing / discoverable mode."
            )
        } else {
            "No devices found.\n\nPress F5 to scan again.".to_string()
        };
        frame.render_widget(
            Paragraph::new(message)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .style(Style::new().fg(Color::Gray)),
            rows[0],
        );
    } else {
        let items: Vec<ListItem> = entries
            .iter()
            .map(|entry| ListItem::new(scan_line(entry)))
            .collect();
        let list = List::new(items)
            .style(Style::new().fg(Color::White))
            .highlight_style(
                Style::new()
                    .bg(Color::Rgb(35, 60, 75))
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(" ");
        let mut state = ListState::default();
        state.select(Some(app.scan_index().min(count - 1)));
        frame.render_stateful_widget(list, rows[0], &mut state);
    }

    let help = if app.scanning {
        "↑/↓ move · Enter actions · F5 rescan · Esc stop"
    } else {
        "↑/↓ move · Enter actions · F5 rescan · Esc back"
    };
    frame.render_widget(
        Paragraph::new(help)
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[1],
    );
}

fn device_line(device: &DeviceView) -> Line<'static> {
    let (glyph, color) = if device.connected {
        ("●", Color::Green)
    } else if device.paired {
        ("◉", Color::Yellow)
    } else {
        ("○", Color::DarkGray)
    };

    let mut spans = vec![
        Span::styled(format!("{glyph} "), Style::new().fg(color)),
        Span::styled(
            format!("{:<28}", truncate(&display_name(device), 28)),
            Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{} ", device.address),
            Style::new().fg(Color::DarkGray),
        ),
    ];

    if device.paired {
        spans.push(Span::styled("[paired] ", Style::new().fg(Color::Yellow)));
    }
    if device.trusted {
        spans.push(Span::styled("[trusted] ", Style::new().fg(Color::Green)));
    }
    if let Some(rssi) = device.rssi {
        spans.push(Span::styled(
            format!("{rssi:>4} dBm "),
            Style::new().fg(Color::Gray),
        ));
    }
    if let Some(battery) = device.battery {
        spans.push(Span::styled(
            format!("{battery:>3}%"),
            Style::new().fg(Color::Cyan),
        ));
    }

    Line::from(spans)
}

fn draw_device_actions(frame: &mut Frame, app: &App, area: Rect, address: &str) {
    let labels = app.device_action_labels(address);
    let height = (labels.len() as u16 + 7).clamp(11, 18);
    let inner = Dialog::new("Device Actions")
        .size(68, height)
        .render(frame, area);
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    if let Some(device) = app.device_by_address(address) {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    display_name(device),
                    Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
                )),
                Line::from(vec![
                    Span::styled(address.to_string(), Style::new().fg(Color::DarkGray)),
                    Span::styled("  ", Style::new()),
                    Span::styled(device_state(device), Style::new().fg(Color::Gray)),
                ]),
            ]),
            rows[0],
        );
    } else {
        frame.render_widget(
            Paragraph::new("Device is no longer known.").style(Style::new().fg(Color::Yellow)),
            rows[0],
        );
    }

    frame.render_widget(Menu::new(&labels, app.selected), rows[1]);

    let help = if app.busy {
        "Working… · Esc back"
    } else {
        "↑/↓ move · Enter select · Esc back"
    };
    frame.render_widget(
        Paragraph::new(help)
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[2],
    );
}

fn draw_confirm(frame: &mut Frame, app: &App, area: Rect, message: &str) {
    let inner = Dialog::new("Confirm").size(64, 10).render(frame, area);
    let rows = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);

    frame.render_widget(
        Paragraph::new(message)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .style(Style::new().fg(Color::White)),
        rows[0],
    );

    let button = |label: &str, active: bool| {
        Span::styled(
            format!("< {label} >"),
            if active {
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(Color::White)
            },
        )
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            button("Yes", app.confirm_yes),
            Span::raw("      "),
            button("No", !app.confirm_yes),
        ]))
        .alignment(Alignment::Center),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new("←/→ or Tab choose · Enter confirm · Esc cancel")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[2],
    );
}

fn draw_rename(frame: &mut Frame, app: &App, area: Rect, address: &str) {
    let inner = Dialog::new("Rename Device")
        .size(64, 10)
        .render(frame, area);
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    frame.render_widget(
        Paragraph::new("New name").style(Style::new().fg(Color::DarkGray)),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(app.rename_input.clone(), Style::new().fg(Color::Yellow)),
            Span::styled("▏", Style::new().fg(Color::Cyan)),
        ]))
        .style(Style::new().bg(Color::Rgb(20, 24, 34))),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(address.to_string()).style(Style::new().fg(Color::DarkGray)),
        rows[2],
    );
    frame.render_widget(
        Paragraph::new("Enter save · Esc cancel")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[3],
    );
}

fn device_state(device: &DeviceView) -> String {
    let mut flags = Vec::new();
    if device.connected {
        flags.push("connected");
    }
    if device.paired {
        flags.push("paired");
    }
    if device.trusted {
        flags.push("trusted");
    }
    if flags.is_empty() {
        flags.push("not connected");
    }

    let mut state = flags.join(", ");
    if let Some(rssi) = device.rssi {
        state.push_str(&format!(" · {rssi} dBm"));
    }
    if let Some(battery) = device.battery {
        state.push_str(&format!(" · {battery}%"));
    }
    state
}

fn draw_stub(frame: &mut Frame, area: Rect, title: &str, message: &str) {
    let inner = Dialog::new(title).size(68, 10).render(frame, area);
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    frame.render_widget(
        Paragraph::new(message)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .style(Style::new().fg(Color::Gray)),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new("Esc back")
            .alignment(Alignment::Center)
            .style(Style::new().fg(Color::DarkGray)),
        rows[1],
    );
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let adapter = match &app.adapter {
        Some(adapter) => {
            let mut flags = vec![if adapter.powered {
                "powered"
            } else {
                "powered off"
            }];
            if adapter.discoverable {
                flags.push("discoverable");
            }
            if adapter.pairable {
                flags.push("pairable");
            }
            format!(
                " {} · {} · {}",
                adapter.name,
                adapter.address,
                flags.join(", ")
            )
        }
        None => " no adapter".to_string(),
    };

    let line = Line::from(vec![
        Span::styled(adapter, Style::new().fg(Color::DarkGray)),
        Span::styled("  ", Style::new()),
        Span::styled(
            if app.scanning && app.status.is_empty() {
                "Scanning…".to_string()
            } else {
                app.status.clone()
            },
            Style::new().fg(Color::Yellow),
        ),
    ]);

    frame.render_widget(
        Paragraph::new(line).style(Style::new().bg(Color::Rgb(20, 24, 34))),
        area,
    );
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(max.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}
