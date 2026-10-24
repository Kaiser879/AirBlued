mod app;
mod bt;
mod event;
mod ui;
mod widgets;

use std::{
    io::{Stdout, stdout},
    panic,
    time::Duration,
};

use color_eyre::Result;
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    crossterm::{
        cursor,
        event::{DisableMouseCapture, EnableMouseCapture},
        execute,
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
};
use tokio::sync::mpsc;

use crate::{app::App, event::AppEvent};

/// Owns the terminal. Restoring is best-effort and also happens on drop, so a
/// panic or an early return cannot leave the terminal in raw mode.
struct Tui {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    restored: bool,
}

impl Tui {
    fn new() -> Result<Self> {
        enable_raw_mode()?;
        let mut out = stdout();
        execute!(out, EnterAlternateScreen, EnableMouseCapture, cursor::Hide)?;
        let terminal = Terminal::new(CrosstermBackend::new(out))?;
        Ok(Self {
            terminal,
            restored: false,
        })
    }

    fn restore(&mut self) {
        if self.restored {
            return;
        }
        self.restored = true;
        let _ = disable_raw_mode();
        let _ = execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            cursor::Show
        );
        let _ = self.terminal.show_cursor();
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        self.restore();
    }
}

fn install_panic_hook() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            cursor::Show
        );
        default_hook(info);
    }));
}

#[tokio::main]
async fn main() -> Result<()> {
    color_eyre::install()?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("airblued=info,warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    install_panic_hook();
    let mut tui = Tui::new()?;

    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    event::spawn_input(tx.clone());
    event::spawn_ticker(tx.clone(), Duration::from_millis(250));
    let bt_commands = bt::spawn(tx.clone());

    let mut app = App::new(bt_commands.clone());
    app.set_status("Reading Bluetooth state…".to_string());

    while !app.should_quit {
        tui.terminal.draw(|frame| ui::draw(frame, &mut app))?;

        match rx.recv().await {
            Some(event) => app.handle_event(event),
            None => break,
        }
    }

    let _ = bt_commands.send(bt::BtCommand::Shutdown);
    drop(tui);
    Ok(())
}
