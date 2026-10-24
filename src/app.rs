use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    bt::{AdapterView, BtCommand, BtEvent, DeviceView},
    event::AppEvent,
};

const STATUS_TTL: Duration = Duration::from_secs(6);
const SCAN_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct ScanEntry {
    pub device: DeviceView,
    pub last_seen: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    MainMenu,
    DeviceList,
    Scan,
    AdapterSettings,
    DeviceActions(String),
    Confirm {
        message: String,
        action: DeviceAction,
    },
    Rename(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceAction {
    Connect(String),
    Disconnect(String),
    Trust(String, bool),
    Remove(String),
    Rename(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionChoice {
    Connect,
    Disconnect,
    Trust,
    Untrust,
    Rename,
    Remove,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainMenuItem {
    ManageDevices,
    Scan,
    AdapterSettings,
    Quit,
}

impl MainMenuItem {
    pub const ALL: [Self; 4] = [
        Self::ManageDevices,
        Self::Scan,
        Self::AdapterSettings,
        Self::Quit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ManageDevices => "Manage Devices",
            Self::Scan => "Scan for New Devices",
            Self::AdapterSettings => "Adapter Settings",
            Self::Quit => "Quit",
        }
    }
}

pub struct App {
    stack: Vec<Screen>,
    bt: UnboundedSender<BtCommand>,
    pub adapter: Option<AdapterView>,
    pub devices: BTreeMap<String, DeviceView>,
    pub scan: BTreeMap<String, ScanEntry>,
    pub scan_selected: Option<String>,
    pub scanning: bool,
    pub tick: u64,
    pub selected: usize,
    pub should_quit: bool,
    pub busy: bool,
    pub confirm_yes: bool,
    pub rename_input: String,
    pub status: String,
    status_set_at: Option<Instant>,
    pub bluetooth_available: bool,
}

impl App {
    pub fn new(bt: UnboundedSender<BtCommand>) -> Self {
        Self {
            stack: vec![Screen::MainMenu],
            bt,
            adapter: None,
            devices: BTreeMap::new(),
            scan: BTreeMap::new(),
            scan_selected: None,
            scanning: false,
            tick: 0,
            selected: 0,
            should_quit: false,
            busy: false,
            confirm_yes: false,
            rename_input: String::new(),
            status: String::new(),
            status_set_at: None,
            bluetooth_available: true,
        }
    }

    pub fn screen(&self) -> &Screen {
        self.stack.last().unwrap_or(&Screen::MainMenu)
    }

    pub fn set_status(&mut self, status: String) {
        self.status = status;
        self.status_set_at = Some(Instant::now());
    }

    pub fn push(&mut self, screen: Screen) {
        if matches!(self.screen(), Screen::Scan) && screen != Screen::Scan {
            self.stop_scan();
        }
        if screen == Screen::Scan {
            self.start_scan();
        }
        if matches!(&screen, Screen::Confirm { .. }) {
            self.confirm_yes = false;
        }
        self.stack.push(screen);
        self.selected = 0;
    }

    pub fn pop(&mut self) {
        if self.stack.len() > 1 {
            if matches!(self.screen(), Screen::Scan) {
                self.stop_scan();
            }
            self.stack.pop();
            self.selected = 0;
            if matches!(self.screen(), Screen::Scan) && !self.scanning {
                self.start_scan();
            }
        }
    }

    /// Devices in display order. Kept separate from the map so selection is
    /// stable and rendering never depends on hash/insertion order.
    pub fn device_list(&self) -> Vec<&DeviceView> {
        let mut devices: Vec<_> = self.devices.values().collect();
        devices.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.address.cmp(&b.address))
        });
        devices
    }

    pub fn selected_device(&self) -> Option<&DeviceView> {
        self.device_list().get(self.selected).copied()
    }

    /// Scan results, strongest signal first. Entries without RSSI (known but
    /// not currently present) sort last.
    pub fn scan_list(&self) -> Vec<&ScanEntry> {
        let mut entries: Vec<_> = self
            .scan
            .values()
            .filter(|entry| entry.device.rssi.is_some())
            .collect();
        entries.sort_by(|a, b| {
            b.device
                .rssi
                .unwrap_or(i16::MIN)
                .cmp(&a.device.rssi.unwrap_or(i16::MIN))
                .then_with(|| {
                    a.device
                        .name
                        .to_lowercase()
                        .cmp(&b.device.name.to_lowercase())
                })
                .then_with(|| a.device.address.cmp(&b.device.address))
        });
        entries
    }

    /// Selection is tracked by address so live re-sorting by RSSI does not move
    /// the highlight to a different device.
    pub fn scan_index(&self) -> usize {
        let entries = self.scan_list();
        if entries.is_empty() {
            return 0;
        }
        self.scan_selected
            .as_ref()
            .and_then(|address| {
                entries
                    .iter()
                    .position(|entry| &entry.device.address == address)
            })
            .unwrap_or(0)
    }

    pub fn selected_scan(&self) -> Option<&ScanEntry> {
        self.scan_list().get(self.scan_index()).copied()
    }

    pub fn device_by_address(&self, address: &str) -> Option<&DeviceView> {
        self.devices
            .get(address)
            .or_else(|| self.scan.get(address).map(|entry| &entry.device))
    }

    /// Human-readable name for status messages: falls back to the address when
    /// BlueZ only has the MAC as an alias.
    pub fn device_label(&self, address: &str) -> String {
        match self.device_by_address(address) {
            Some(device) if !is_address_name(&device.name, &device.address) => device.name.clone(),
            _ => address.to_string(),
        }
    }

    pub fn device_action_labels(&self, address: &str) -> Vec<String> {
        match self.device_by_address(address) {
            Some(device) => vec![
                if device.connected {
                    "Disconnect"
                } else {
                    "Connect"
                }
                .to_string(),
                if device.trusted { "Untrust" } else { "Trust" }.to_string(),
                "Rename".to_string(),
                "Remove".to_string(),
                "Back".to_string(),
            ],
            None => vec!["Back".to_string()],
        }
    }

    pub fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Key(key) => self.handle_key(key),
            AppEvent::Bt(event) => self.handle_bt(event),
            AppEvent::Tick => {
                self.tick = self.tick.wrapping_add(1);
                if self.scanning {
                    self.scan
                        .retain(|_, entry| entry.last_seen.elapsed() <= SCAN_TTL);
                }
                if self
                    .status_set_at
                    .is_some_and(|set| set.elapsed() > STATUS_TTL)
                {
                    self.status.clear();
                    self.status_set_at = None;
                }
            }
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }

        let screen = self.screen().clone();
        match screen {
            Screen::MainMenu => self.handle_main_menu_key(key),
            Screen::DeviceList => self.handle_device_list_key(key),
            Screen::Scan => self.handle_scan_key(key),
            Screen::DeviceActions(address) => self.handle_device_actions_key(key, &address),
            Screen::Confirm { .. } => self.handle_confirm_key(key),
            Screen::Rename(address) => self.handle_rename_key(key, &address),
            Screen::AdapterSettings => {
                if key.code == KeyCode::Esc {
                    self.pop();
                }
            }
        }
    }

    fn handle_main_menu_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_up(MainMenuItem::ALL.len()),
            KeyCode::Down | KeyCode::Char('j') => self.move_down(MainMenuItem::ALL.len()),
            KeyCode::Enter => match MainMenuItem::ALL[self.selected] {
                MainMenuItem::ManageDevices => self.push(Screen::DeviceList),
                MainMenuItem::Scan => self.push(Screen::Scan),
                MainMenuItem::AdapterSettings => self.push(Screen::AdapterSettings),
                MainMenuItem::Quit => self.should_quit = true,
            },
            KeyCode::Char('q') => self.should_quit = true,
            _ => {}
        }
    }

    fn handle_device_list_key(&mut self, key: KeyEvent) {
        let len = self.devices.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_up(len),
            KeyCode::Down | KeyCode::Char('j') => self.move_down(len),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = len.saturating_sub(1),
            KeyCode::Enter => {
                if let Some(device) = self.selected_device() {
                    self.push(Screen::DeviceActions(device.address.clone()));
                }
            }
            KeyCode::F(5) => self.refresh(),
            KeyCode::Esc => self.pop(),
            _ => {}
        }
    }

    fn handle_device_actions_key(&mut self, key: KeyEvent, address: &str) {
        let len = self.device_action_labels(address).len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_up(len),
            KeyCode::Down | KeyCode::Char('j') => self.move_down(len),
            KeyCode::Enter => match self.action_choice(address, self.selected) {
                ActionChoice::Back => self.pop(),
                ActionChoice::Rename => self.open_rename(address),
                ActionChoice::Remove => self.open_remove_confirm(address),
                ActionChoice::Connect => {
                    self.run_action(DeviceAction::Connect(address.to_string()))
                }
                ActionChoice::Disconnect => {
                    self.run_action(DeviceAction::Disconnect(address.to_string()))
                }
                ActionChoice::Trust => {
                    self.run_action(DeviceAction::Trust(address.to_string(), true))
                }
                ActionChoice::Untrust => {
                    self.run_action(DeviceAction::Trust(address.to_string(), false))
                }
            },
            KeyCode::Esc => self.pop(),
            _ => {}
        }
    }

    fn action_choice(&self, address: &str, index: usize) -> ActionChoice {
        match (self.device_by_address(address), index) {
            (Some(device), 0) => {
                if device.connected {
                    ActionChoice::Disconnect
                } else {
                    ActionChoice::Connect
                }
            }
            (Some(device), 1) => {
                if device.trusted {
                    ActionChoice::Untrust
                } else {
                    ActionChoice::Trust
                }
            }
            (Some(_), 2) => ActionChoice::Rename,
            (Some(_), 3) => ActionChoice::Remove,
            _ => ActionChoice::Back,
        }
    }

    fn handle_confirm_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.confirm_yes = !self.confirm_yes;
            }
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.confirm_yes = true;
                self.apply_confirm();
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.pop(),
            KeyCode::Enter => {
                if self.confirm_yes {
                    self.apply_confirm();
                } else {
                    self.pop();
                }
            }
            _ => {}
        }
    }

    fn apply_confirm(&mut self) {
        let Screen::Confirm { action, .. } = self.screen().clone() else {
            return;
        };
        self.pop();
        self.run_action(action);
    }

    fn open_rename(&mut self, address: &str) {
        let current = match self.device_by_address(address) {
            Some(device) if !is_address_name(&device.name, &device.address) => device.name.clone(),
            _ => String::new(),
        };
        self.rename_input = current;
        self.push(Screen::Rename(address.to_string()));
    }

    fn handle_rename_key(&mut self, key: KeyEvent, address: &str) {
        match key.code {
            KeyCode::Enter => {
                let name = self.rename_input.trim().to_string();
                if name.is_empty() {
                    self.set_status("Name cannot be empty".into());
                    return;
                }
                self.pop();
                self.run_action(DeviceAction::Rename(address.to_string(), name));
            }
            KeyCode::Esc => self.pop(),
            KeyCode::Backspace => {
                self.rename_input.pop();
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && self.rename_input.chars().count() < 64 =>
            {
                self.rename_input.push(c);
            }
            _ => {}
        }
    }

    fn open_remove_confirm(&mut self, address: &str) {
        let name = self.device_label(address);
        let paired = self
            .device_by_address(address)
            .is_some_and(|device| device.paired);
        let note = if paired {
            "This deletes the pairing and the device from BlueZ."
        } else {
            "This removes the device from BlueZ's known list."
        };
        self.push(Screen::Confirm {
            message: format!("Remove {name}?\n\n{note}"),
            action: DeviceAction::Remove(address.to_string()),
        });
    }

    fn run_action(&mut self, action: DeviceAction) {
        if self.busy {
            self.set_status("An action is already in progress…".into());
            return;
        }

        let label = match &action {
            DeviceAction::Connect(address)
            | DeviceAction::Disconnect(address)
            | DeviceAction::Trust(address, _)
            | DeviceAction::Remove(address)
            | DeviceAction::Rename(address, _) => self.device_label(address),
        };

        let (command, status) = match action {
            DeviceAction::Connect(address) => (
                BtCommand::Connect(address),
                format!("Connecting to {label}…"),
            ),
            DeviceAction::Disconnect(address) => (
                BtCommand::Disconnect(address),
                format!("Disconnecting from {label}…"),
            ),
            DeviceAction::Trust(address, trusted) => (
                BtCommand::SetTrusted(address, trusted),
                if trusted {
                    format!("Trusting {label}…")
                } else {
                    format!("Removing trust for {label}…")
                },
            ),
            DeviceAction::Remove(address) => {
                (BtCommand::Remove(address), format!("Removing {label}…"))
            }
            DeviceAction::Rename(address, name) => (
                BtCommand::Rename(address, name.clone()),
                format!("Renaming to {name}…"),
            ),
        };

        self.busy = true;
        self.set_status(status);
        if self.bt.send(command).is_err() {
            self.busy = false;
            self.set_status("Bluetooth task is not running".into());
        }
    }

    fn handle_scan_key(&mut self, key: KeyEvent) {
        let len = self.scan.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scan_move(-1, len),
            KeyCode::Down | KeyCode::Char('j') => self.scan_move(1, len),
            KeyCode::Home => self.select_scan_index(0),
            KeyCode::End => self.select_scan_index(len.saturating_sub(1)),
            KeyCode::Enter => {
                if let Some(entry) = self.selected_scan() {
                    let address = entry.device.address.clone();
                    self.push(Screen::DeviceActions(address));
                } else {
                    self.set_status("No device selected yet".into());
                }
            }
            KeyCode::F(5) => self.start_scan(),
            KeyCode::Esc => self.pop(),
            _ => {}
        }
    }

    fn scan_move(&mut self, delta: isize, len: usize) {
        if len == 0 {
            self.scan_selected = None;
            return;
        }
        let current = self.scan_index() as isize;
        let next = (current + delta).rem_euclid(len as isize) as usize;
        self.select_scan_index(next);
    }

    fn select_scan_index(&mut self, index: usize) {
        let address = self
            .scan_list()
            .get(index)
            .map(|entry| entry.device.address.clone());
        if address.is_some() {
            self.scan_selected = address;
        }
    }

    fn start_scan(&mut self) {
        self.scan.clear();
        self.scan_selected = None;
        self.scanning = true;
        self.set_status("Scanning for devices…".into());
        if self.bt.send(BtCommand::StartDiscovery).is_err() {
            self.scanning = false;
            self.set_status("Bluetooth task is not running".into());
        }
    }

    fn stop_scan(&mut self) {
        self.scanning = false;
        // Keep the last results around so the Device Actions screen can still
        // resolve names; the next start_scan() clears them.
        let _ = self.bt.send(BtCommand::StopDiscovery);
    }

    fn move_up(&mut self, len: usize) {
        if len == 0 {
            self.selected = 0;
        } else if self.selected == 0 {
            self.selected = len - 1;
        } else {
            self.selected -= 1;
        }
    }

    fn move_down(&mut self, len: usize) {
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = (self.selected + 1) % len;
        }
    }

    fn refresh(&mut self) {
        if self.bt.send(BtCommand::Refresh).is_err() {
            self.set_status("Bluetooth task is not running".into());
        } else {
            self.set_status("Refreshing…".into());
        }
    }

    fn handle_bt(&mut self, event: BtEvent) {
        match event {
            BtEvent::Adapter(adapter) => {
                let first = self.adapter.is_none();
                self.adapter = Some(adapter);
                self.bluetooth_available = true;
                if first && self.status.is_empty() {
                    self.set_status("Bluetooth adapter ready".into());
                }
            }
            BtEvent::Device(device) => {
                self.devices.insert(device.address.clone(), device);
                self.clamp_selection();
            }
            BtEvent::DeviceRemoved(address) => {
                self.devices.remove(&address);
                self.clamp_selection();
                if let Screen::DeviceActions(current) = self.screen().clone()
                    && current == address
                {
                    self.pop();
                }
            }
            BtEvent::ScanStarted => {
                self.scanning = true;
                self.set_status("Scanning for devices…".into());
            }
            BtEvent::ScanDevice(device) => {
                let address = device.address.clone();
                self.scan.insert(
                    address,
                    ScanEntry {
                        device,
                        last_seen: Instant::now(),
                    },
                );
            }
            BtEvent::ScanLost(address) => {
                self.scan.remove(&address);
                if self.scan_selected.as_deref() == Some(address.as_str()) {
                    self.scan_selected = None;
                }
            }
            BtEvent::ScanFinished => {
                self.scanning = false;
                if self.status.starts_with("Scanning") {
                    self.set_status("Scan stopped".into());
                }
            }
            BtEvent::ActionFinished => {
                self.busy = false;
            }
            BtEvent::Unavailable(reason) => {
                self.bluetooth_available = false;
                self.adapter = None;
                self.devices.clear();
                self.scan.clear();
                self.scan_selected = None;
                self.scanning = false;
                self.busy = false;
                self.selected = 0;
                self.set_status(reason);
            }
            BtEvent::Status(status) => self.set_status(status),
        }
    }

    fn clamp_selection(&mut self) {
        let len = self.devices.len();
        if self.selected >= len {
            self.selected = len.saturating_sub(1);
        }
    }
}

fn is_address_name(name: &str, address: &str) -> bool {
    name.replace(':', "-")
        .eq_ignore_ascii_case(&address.replace(':', "-"))
}

pub fn display_name(device: &DeviceView) -> String {
    if is_address_name(&device.name, &device.address) {
        "Unknown device".to_string()
    } else {
        device.name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> (App, tokio::sync::mpsc::UnboundedReceiver<BtCommand>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (App::new(tx), rx)
    }

    fn device(address: &str, name: &str, rssi: Option<i16>) -> DeviceView {
        DeviceView {
            address: address.to_string(),
            name: name.to_string(),
            paired: false,
            connected: false,
            trusted: false,
            rssi,
            battery: None,
        }
    }

    fn seen(app: &mut App, address: &str, name: &str, rssi: Option<i16>) {
        app.handle_bt(BtEvent::ScanDevice(device(address, name, rssi)));
    }

    #[test]
    fn scan_list_sorts_by_rssi_and_hides_absent_devices() {
        let (mut app, _rx) = test_app();
        seen(&mut app, "AA:00:00:00:00:01", "Weak", Some(-85));
        seen(&mut app, "AA:00:00:00:00:02", "Strong", Some(-42));
        seen(&mut app, "AA:00:00:00:00:03", "Absent", None);

        let addresses: Vec<_> = app
            .scan_list()
            .iter()
            .map(|entry| entry.device.address.as_str())
            .collect();
        assert_eq!(addresses, ["AA:00:00:00:00:02", "AA:00:00:00:00:01"]);
    }

    #[test]
    fn scan_selection_follows_the_device_not_the_row() {
        let (mut app, _rx) = test_app();
        seen(&mut app, "AA:00:00:00:00:01", "First", Some(-50));
        seen(&mut app, "AA:00:00:00:00:02", "Second", Some(-40));
        app.scan_selected = Some("AA:00:00:00:00:01".into());

        // Second becomes stronger and moves to the top; selection must stay put.
        seen(&mut app, "AA:00:00:00:00:02", "Second", Some(-30));
        assert_eq!(
            app.selected_scan()
                .map(|entry| entry.device.address.as_str()),
            Some("AA:00:00:00:00:01")
        );
        assert_eq!(app.scan_index(), 1);
    }

    #[test]
    fn entering_scan_starts_discovery_and_leaving_stops_it() {
        let (mut app, mut rx) = test_app();
        app.push(Screen::Scan);
        assert!(matches!(rx.try_recv(), Ok(BtCommand::StartDiscovery)));
        assert!(app.scanning);

        app.pop();
        assert!(matches!(rx.try_recv(), Ok(BtCommand::StopDiscovery)));
        assert!(!app.scanning);
    }

    #[test]
    fn opening_device_actions_pauses_scan_and_returning_restarts_it() {
        let (mut app, mut rx) = test_app();
        app.push(Screen::Scan);
        assert!(matches!(rx.try_recv(), Ok(BtCommand::StartDiscovery)));

        app.push(Screen::DeviceActions("AA:00:00:00:00:01".into()));
        assert!(matches!(rx.try_recv(), Ok(BtCommand::StopDiscovery)));
        assert!(!app.scanning);

        app.pop();
        assert!(matches!(rx.try_recv(), Ok(BtCommand::StartDiscovery)));
        assert!(app.scanning);
    }

    #[test]
    fn leaving_scan_keeps_last_results_for_name_lookup() {
        let (mut app, _rx) = test_app();
        app.push(Screen::Scan);
        seen(&mut app, "AA:00:00:00:00:01", "Headphones", Some(-44));
        app.push(Screen::DeviceActions("AA:00:00:00:00:01".into()));

        assert_eq!(
            app.device_by_address("AA:00:00:00:00:01")
                .map(|device| device.name.as_str()),
            Some("Headphones")
        );
    }

    fn key(app: &mut App, code: KeyCode) {
        app.handle_event(AppEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn connected_device(address: &str) -> DeviceView {
        DeviceView {
            paired: true,
            connected: true,
            trusted: true,
            ..device(address, "Headphones", Some(-40))
        }
    }

    fn open_actions(app: &mut App, address: &str) {
        app.devices
            .insert(address.to_string(), connected_device(address));
        app.push(Screen::DeviceList);
        app.push(Screen::DeviceActions(address.to_string()));
    }

    #[test]
    fn action_labels_reflect_device_state() {
        let (mut app, _rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);

        assert_eq!(
            app.device_action_labels(address),
            ["Disconnect", "Untrust", "Rename", "Remove", "Back"]
        );

        app.devices.get_mut(address).unwrap().connected = false;
        app.devices.get_mut(address).unwrap().trusted = false;
        assert_eq!(
            app.device_action_labels(address),
            ["Connect", "Trust", "Rename", "Remove", "Back"]
        );
        assert_eq!(app.device_action_labels("AA:00:00:00:00:99"), ["Back"]);
    }

    #[test]
    fn connect_sends_a_command_and_marks_the_app_busy() {
        let (mut app, mut rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);
        app.devices.get_mut(address).unwrap().connected = false;

        key(&mut app, KeyCode::Enter);
        assert!(matches!(rx.try_recv(), Ok(BtCommand::Connect(_))));
        assert!(app.busy);

        // A second action is ignored while the first is in flight.
        app.run_action(DeviceAction::Disconnect(address.to_string()));
        assert!(rx.try_recv().is_err());

        app.handle_bt(BtEvent::ActionFinished);
        assert!(!app.busy);
    }

    #[test]
    fn remove_requires_confirmation_and_defaults_to_no() {
        let (mut app, mut rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);
        app.selected = 3;

        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.screen(), Screen::Confirm { .. }));

        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.screen(), Screen::DeviceActions(_)));
        assert!(rx.try_recv().is_err(), "No must not remove anything");

        app.selected = 3;
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::Enter);
        assert!(matches!(rx.try_recv(), Ok(BtCommand::Remove(_))));
        assert!(app.busy);
    }

    #[test]
    fn rename_prefills_the_name_and_submits_edits() {
        let (mut app, mut rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);
        app.selected = 2;

        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.screen(), Screen::Rename(_)));
        assert_eq!(app.rename_input, "Headphones");

        app.rename_input.clear();
        for c in "Kitchen".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        key(&mut app, KeyCode::Backspace);
        key(&mut app, KeyCode::Enter);

        assert!(matches!(
            rx.try_recv(),
            Ok(BtCommand::Rename(_, name)) if name == "Kitche"
        ));
        assert!(matches!(app.screen(), Screen::DeviceActions(_)));
    }

    #[test]
    fn rename_rejects_an_empty_name() {
        let (mut app, mut rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);
        app.selected = 2;
        key(&mut app, KeyCode::Enter);
        app.rename_input.clear();

        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.screen(), Screen::Rename(_)));
        assert!(rx.try_recv().is_err());
        assert_eq!(app.status, "Name cannot be empty");
    }

    #[test]
    fn removing_the_current_device_closes_its_actions_screen() {
        let (mut app, _rx) = test_app();
        let address = "AA:00:00:00:00:01";
        open_actions(&mut app, address);

        app.handle_bt(BtEvent::DeviceRemoved(address.to_string()));
        assert!(matches!(app.screen(), Screen::DeviceList));
    }
}
