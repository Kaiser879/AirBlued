use std::time::Duration;

use futures::StreamExt;
use ratatui::crossterm::event::{Event as CrosstermEvent, EventStream, KeyEvent, KeyEventKind};
use tokio::sync::mpsc::UnboundedSender;

use crate::bt::BtEvent;

pub enum AppEvent {
    Key(KeyEvent),
    Bt(BtEvent),
    Tick,
}

/// Reads keys from the terminal without blocking the render/event loop.
pub fn spawn_input(tx: UnboundedSender<AppEvent>) {
    tokio::spawn(async move {
        let mut stream = EventStream::new();
        while let Some(event) = stream.next().await {
            match event {
                Ok(CrosstermEvent::Key(key)) if key.kind == KeyEventKind::Press => {
                    if tx.send(AppEvent::Key(key)).is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "terminal input stream failed");
                    break;
                }
            }
        }
    });
}

/// Drives redraws and future time-based work (status expiry, pairing timeouts).
pub fn spawn_ticker(tx: UnboundedSender<AppEvent>, period: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            if tx.send(AppEvent::Tick).is_err() {
                break;
            }
        }
    });
}
