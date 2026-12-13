<p align="center">
  <img src="assets/readme-banner.gif" alt="AirBlued: scanning Bluetooth devices, connecting to a pair of headphones and trusting them, from the terminal" width="960">
</p>

# AirBlued

An `nmtui`-style Bluetooth TUI for Linux, built on [ratatui](https://ratatui.rs)
and [bluer](https://github.com/bluez/bluer). It talks to the running
`bluetoothd` over the system D-Bus — no fork/exec of `bluetoothctl`.

## Features

- View the default adapter and known devices with live updates.
- Scan for nearby devices, sorted by signal strength; restart a scan with `F5`.
- Connect and disconnect devices.
- Trust or untrust, rename, and remove devices; removal asks for confirmation.
- Use keyboard navigation throughout the terminal interface.

Pairing-agent prompts and the adapter settings form are not implemented.
Devices that require interactive pairing need to be paired outside AirBlued.

## Requirements

- Linux with BlueZ (`bluetoothd`) running and at least one adapter
- Rust 1.88+
- Permission to access BlueZ through the system D-Bus; authorization depends
  on the host's BlueZ and polkit configuration

## Build and run

```sh
cargo run --release
```

## Keys

| Key | Action |
|---|---|
| Up / Down, `j` / `k` | Move selection |
| Enter | Activate / open |
| Esc | Back / cancel |
| `q` | Quit (main menu only) |
| F5 | Refresh devices / restart scan |
| Ctrl-C | Quit from anywhere |

## Architecture

```
src/
  main.rs      startup, terminal guard + panic hook, event loop
  event.rs     crossterm EventStream -> AppEvent, ticker
  bt.rs        bluer task: adapter/device reads -> BtEvent
  app.rs       Model + Screen stack + key handling
  ui.rs        screen rendering, footer
  widgets/     Dialog, Menu
```

All state lives in `App`. Background tasks only send `AppEvent`s over an
unbounded channel, so no mutable state is shared between the UI and D-Bus
tasks. Known devices are polled every 2 s and refreshed on adapter property
events. The scan screen runs a dedicated `discover_devices_with_changes()`
task; aborting it drops the BlueZ discovery session and stops the radio scan.
Device actions run as short-lived tasks (with timeouts), report back through
the same channel, and ask the main loop to refresh afterwards.
