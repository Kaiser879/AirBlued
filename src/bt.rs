use std::{collections::HashSet, time::Duration};

use bluer::{Adapter, AdapterEvent, Address, Device, Session};
use futures::{StreamExt, future::join_all};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::event::AppEvent;

#[derive(Clone, Debug)]
pub struct AdapterView {
    pub name: String,
    pub address: String,
    pub powered: bool,
    pub discoverable: bool,
    pub pairable: bool,
}

#[derive(Clone, Debug)]
pub struct DeviceView {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub rssi: Option<i16>,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug)]
pub enum BtEvent {
    Adapter(AdapterView),
    Device(DeviceView),
    DeviceRemoved(String),
    ScanStarted,
    ScanDevice(DeviceView),
    ScanLost(String),
    ScanFinished,
    ActionFinished,
    Unavailable(String),
    Status(String),
}

pub enum BtCommand {
    Refresh,
    StartDiscovery,
    StopDiscovery,
    Connect(String),
    Disconnect(String),
    SetTrusted(String, bool),
    Rename(String, String),
    Remove(String),
    Shutdown,
}

enum Action {
    Connect(Address),
    Disconnect(Address),
    SetTrusted(Address, bool),
    Rename(Address, String),
    Remove(Address),
}

/// Connects to the running `bluetoothd` and keeps the UI model in sync.
///
/// Reads are deliberately isolated in this task: the UI never touches D-Bus
/// directly and only ever sees `BtEvent`s.
pub fn spawn(tx: UnboundedSender<AppEvent>) -> UnboundedSender<BtCommand> {
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(run(tx, cmd_rx, cmd_tx.clone()));
    cmd_tx
}

async fn run(
    tx: UnboundedSender<AppEvent>,
    mut cmd_rx: UnboundedReceiver<BtCommand>,
    cmd_tx: UnboundedSender<BtCommand>,
) {
    let session = match Session::new().await {
        Ok(session) => session,
        Err(error) => {
            send(
                &tx,
                BtEvent::Unavailable(format!("Bluetooth unavailable: {error}")),
            );
            return;
        }
    };

    let adapter = match session.default_adapter().await {
        Ok(adapter) => adapter,
        Err(error) => {
            send(
                &tx,
                BtEvent::Unavailable(format!("No Bluetooth adapter: {error}")),
            );
            return;
        }
    };

    let mut known: HashSet<Address> = HashSet::new();
    refresh(&adapter, &tx, &mut known).await;

    let mut adapter_events = match adapter.events().await {
        Ok(stream) => {
            send(&tx, BtEvent::Status("Ready".into()));
            Some(Box::pin(stream))
        }
        Err(error) => {
            tracing::warn!(%error, "could not subscribe to adapter events; polling only");
            None
        }
    };
    let mut poll = tokio::time::interval(Duration::from_secs(2));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut scan: Option<tokio::task::JoinHandle<()>> = None;

    loop {
        tokio::select! {
            command = cmd_rx.recv() => match command {
                Some(BtCommand::Refresh) => {
                    refresh(&adapter, &tx, &mut known).await;
                }
                Some(BtCommand::StartDiscovery) => {
                    if let Some(handle) = scan.take() {
                        handle.abort();
                    }
                    scan = Some(tokio::spawn(scan_task(adapter.clone(), tx.clone())));
                }
                Some(BtCommand::StopDiscovery) => {
                    if let Some(handle) = scan.take() {
                        handle.abort();
                    }
                    send(&tx, BtEvent::ScanFinished);
                }
                Some(BtCommand::Connect(address)) => {
                    dispatch(&adapter, &tx, &cmd_tx, address, Action::Connect);
                }
                Some(BtCommand::Disconnect(address)) => {
                    dispatch(&adapter, &tx, &cmd_tx, address, Action::Disconnect);
                }
                Some(BtCommand::SetTrusted(address, trusted)) => {
                    dispatch(&adapter, &tx, &cmd_tx, address, |address| {
                        Action::SetTrusted(address, trusted)
                    });
                }
                Some(BtCommand::Rename(address, name)) => {
                    dispatch(&adapter, &tx, &cmd_tx, address, |address| {
                        Action::Rename(address, name)
                    });
                }
                Some(BtCommand::Remove(address)) => {
                    dispatch(&adapter, &tx, &cmd_tx, address, Action::Remove);
                }
                Some(BtCommand::Shutdown) | None => {
                    if let Some(handle) = scan.take() {
                        handle.abort();
                    }
                    break;
                }
            },
            _ = poll.tick() => {
                refresh(&adapter, &tx, &mut known).await;
            }
            event = next_adapter_event(&mut adapter_events) => {
                if event.is_some() {
                    refresh(&adapter, &tx, &mut known).await;
                }
            }
        }
    }
}

/// Owns one discovery session. Aborting the task drops the stream, which ends
/// the BlueZ discovery session and stops the radio scan.
async fn scan_task(adapter: Adapter, tx: UnboundedSender<AppEvent>) {
    let mut events = match adapter.discover_devices_with_changes().await {
        Ok(events) => events,
        Err(error) => {
            send(
                &tx,
                BtEvent::Status(format!("Could not start scan: {error}")),
            );
            send(&tx, BtEvent::ScanFinished);
            return;
        }
    };

    send(&tx, BtEvent::ScanStarted);
    while let Some(event) = events.next().await {
        match event {
            AdapterEvent::DeviceAdded(address) => {
                if let Some(view) = read_device(&adapter, address).await {
                    send(&tx, BtEvent::ScanDevice(view));
                }
            }
            AdapterEvent::DeviceRemoved(address) => {
                send(&tx, BtEvent::ScanLost(address.to_string()));
            }
            AdapterEvent::PropertyChanged(_) => {}
        }
    }
    send(&tx, BtEvent::ScanFinished);
}

fn dispatch(
    adapter: &Adapter,
    tx: &UnboundedSender<AppEvent>,
    cmd_tx: &UnboundedSender<BtCommand>,
    address: String,
    action: impl FnOnce(Address) -> Action,
) {
    let address = match address.parse::<Address>() {
        Ok(address) => address,
        Err(_) => {
            send(
                tx,
                BtEvent::Status(format!("Invalid Bluetooth address: {address}")),
            );
            send(tx, BtEvent::ActionFinished);
            return;
        }
    };

    let action = action(address);
    let adapter = adapter.clone();
    let tx = tx.clone();
    let cmd_tx = cmd_tx.clone();
    tokio::spawn(async move {
        let status = match perform(&adapter, action).await {
            Ok(status) => status,
            Err(status) => status,
        };
        send(&tx, BtEvent::Status(status));
        send(&tx, BtEvent::ActionFinished);
        // The main loop owns the known-device set, so let it do the refresh and
        // emit DeviceRemoved for deleted devices.
        let _ = cmd_tx.send(BtCommand::Refresh);
    });
}

async fn perform(adapter: &Adapter, action: Action) -> Result<String, String> {
    match action {
        Action::Connect(address) => {
            let (device, name) = lookup(adapter, address).await?;
            tokio::time::timeout(Duration::from_secs(30), device.connect())
                .await
                .map_err(|_| format!("Timed out connecting to {name}"))?
                .map_err(|error| format!("Could not connect to {name}: {error}"))?;
            Ok(format!("Connected to {name}"))
        }
        Action::Disconnect(address) => {
            let (device, name) = lookup(adapter, address).await?;
            tokio::time::timeout(Duration::from_secs(15), device.disconnect())
                .await
                .map_err(|_| format!("Timed out disconnecting from {name}"))?
                .map_err(|error| format!("Could not disconnect from {name}: {error}"))?;
            Ok(format!("Disconnected from {name}"))
        }
        Action::SetTrusted(address, trusted) => {
            let (device, name) = lookup(adapter, address).await?;
            tokio::time::timeout(Duration::from_secs(10), device.set_trusted(trusted))
                .await
                .map_err(|_| format!("Timed out updating trust for {name}"))?
                .map_err(|error| format!("Could not update trust for {name}: {error}"))?;
            Ok(if trusted {
                format!("Trusted {name}")
            } else {
                format!("Removed trust for {name}")
            })
        }
        Action::Rename(address, new_name) => {
            let (device, old_name) = lookup(adapter, address).await?;
            tokio::time::timeout(Duration::from_secs(10), device.set_alias(new_name.clone()))
                .await
                .map_err(|_| "Timed out renaming device".to_string())?
                .map_err(|error| format!("Could not rename {old_name}: {error}"))?;
            Ok(format!("Renamed {old_name} to {new_name}"))
        }
        Action::Remove(address) => {
            let (_, name) = lookup(adapter, address).await?;
            tokio::time::timeout(Duration::from_secs(10), adapter.remove_device(address))
                .await
                .map_err(|_| format!("Timed out removing {name}"))?
                .map_err(|error| format!("Could not remove {name}: {error}"))?;
            Ok(format!("Removed {name}"))
        }
    }
}

async fn lookup(adapter: &Adapter, address: Address) -> Result<(Device, String), String> {
    let device = adapter
        .device(address)
        .map_err(|error| format!("Device not found: {error}"))?;
    let name = match device.alias().await {
        Ok(alias) if !alias.trim().is_empty() => alias,
        _ => address.to_string(),
    };
    Ok((device, name))
}

async fn next_adapter_event(
    stream: &mut Option<
        std::pin::Pin<Box<impl futures::Stream<Item = bluer::AdapterEvent> + Send>>,
    >,
) -> Option<bluer::AdapterEvent> {
    match stream {
        Some(stream) => stream.next().await,
        None => futures::future::pending().await,
    }
}

async fn refresh(adapter: &Adapter, tx: &UnboundedSender<AppEvent>, known: &mut HashSet<Address>) {
    if let Some(view) = read_adapter(adapter).await {
        send(tx, BtEvent::Adapter(view));
    } else {
        send(tx, BtEvent::Status("Adapter properties unavailable".into()));
        return;
    }

    let addresses = match adapter.device_addresses().await {
        Ok(addresses) => addresses,
        Err(error) => {
            send(
                tx,
                BtEvent::Status(format!("Could not list devices: {error}")),
            );
            return;
        }
    };

    let current: HashSet<Address> = addresses.iter().copied().collect();
    let views: Vec<DeviceView> = join_all(
        addresses
            .iter()
            .copied()
            .map(|address| read_device(adapter, address)),
    )
    .await
    .into_iter()
    .flatten()
    .collect();

    for gone in known.difference(&current) {
        send(tx, BtEvent::DeviceRemoved(gone.to_string()));
    }
    *known = current;

    for view in views {
        send(tx, BtEvent::Device(view));
    }
}

async fn read_adapter(adapter: &Adapter) -> Option<AdapterView> {
    Some(AdapterView {
        name: adapter.alias().await.ok()?,
        address: adapter.address().await.ok()?.to_string(),
        powered: adapter.is_powered().await.ok()?,
        discoverable: adapter.is_discoverable().await.ok()?,
        pairable: adapter.is_pairable().await.ok()?,
    })
}

async fn read_device(adapter: &Adapter, address: Address) -> Option<DeviceView> {
    let device = adapter.device(address).ok()?;
    let alias = device.alias().await.ok();
    let name = device.name().await.ok().flatten();
    let name = alias
        .filter(|alias| !alias.trim().is_empty())
        .or(name)
        .unwrap_or_else(|| "Unknown device".to_string());

    Some(DeviceView {
        address: address.to_string(),
        name,
        paired: device.is_paired().await.ok()?,
        connected: device.is_connected().await.ok()?,
        trusted: device.is_trusted().await.ok()?,
        rssi: device.rssi().await.ok().flatten(),
        battery: device.battery_percentage().await.ok().flatten(),
    })
}

fn send(tx: &UnboundedSender<AppEvent>, event: BtEvent) {
    let _ = tx.send(AppEvent::Bt(event));
}
