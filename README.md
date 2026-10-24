# airblued

An `nmtui`-style Bluetooth TUI for Linux, built on [ratatui](https://ratatui.rs)
and [bluer](https://github.com/bluez/bluer). It talks to the running
`bluetoothd` over the system D-Bus — no fork/exec of `bluetoothctl`.

## Status

Milestones 1–3 of the plan are implemented:

- [x] Scaffold: terminal RAII guard, panic hook, `Dialog` + `Menu` widgets,
      main menu stub
- [x] Read-only: connects to `bluetoothd`, enumerates the default adapter and
      known devices, renders them live in **Manage Devices**, `q` quits
- [x] Live scan: **Scan for New Devices** streams results via
      `discover_devices_with_changes()`, sorted by RSSI, with `F5` rescan
- [x] Device actions: connect/disconnect, trust/untrust, rename, remove with a
      Yes/No confirmation dialog
- [ ] Pairing agent prompts
- [ ] Adapter settings form
- [ ] Polish (filter, toasts, nmtui colors)
- [ ] Stretch (GATT browser, passive monitor)

The full design lives in `~/.opencode/plan/airblued-plan.md`.

## Requirements

- Linux with BlueZ (`bluetoothd`) running and at least one adapter
- Rust 1.88+
- Permission to use the system D-Bus (polkit may prompt for privileged
  operations in later milestones)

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
