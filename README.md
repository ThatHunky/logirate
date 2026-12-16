# logirate

Per-app polling rate (and DPI) for Logitech mice on Windows, without G HUB.

8000 Hz is great in a competitive shooter and can make other games stutter. logirate watches which app is in
focus (or running) and switches the mouse's report rate to match your rules, for example 8000 Hz in CS2 and the
mouse's own profile everywhere else.

## How it works

- Talks to the mouse directly over Logitech's HID++ 2.0 protocol through the LIGHTSPEED receiver (or a cable).
- Changing the rate puts the mouse into its temporary **host mode** (feature `0x8100`) and sets the rate with
  `0x8061` (extended report rate, up to 8 kHz) or `0x8060` (up to 1 kHz). The DPI from your onboard profile is
  carried over unless a rule sets its own.
- `onboard` hands control back to the mouse's saved profile.
- **Nothing is written to the mouse's flash.** Unplugging it or switching it off always brings back its own profile.
- If the mouse loses host mode (power cycle, sleep), logirate notices within a few seconds and re-applies.

## Parts

| File | What it is |
|---|---|
| `logirate-gui.exe` | Window: mouse status and battery, rule editor, start/stop the service, start at login |
| `logirated.exe` | The background service, with a tray icon. Logs to `%LOCALAPPDATA%\logirate\logirate.log` |
| `logirate.exe` | Command line: `info`, `set`, `rules`, `add`, `remove`, `default`, `watch` |

## Tray icon

While the service runs it shows the mouse's battery level as a number in the notification area: white
normally, amber at 20% and below, red at 10%, green while charging, grey while the mouse sleeps (last known
value). The tooltip shows the mouse, battery and the rate in use. Click it to open the logirate window; right-click
for the menu, where **Quit** hands the mouse back to its own profile and stops the service. Closing the window keeps
the service and the icon. Windows 11 puts new tray icons in the overflow (^) at first; drag it onto the taskbar to
keep it visible.

Battery is read with HID++ feature `0x1004` (unified battery), about once a minute.

## Configuration

`%APPDATA%\logirate\config.toml`, reloaded automatically on save:

```toml
default = "onboard"      # when no rule matches: "onboard" or a rate
poll_ms = 500

[[rule]]
name = "CS2"
process = "cs2.exe"      # one or a list; * and ? wildcards; a pattern with \ matches the full path
rate = 8000
# dpi = 800              # optional
# title = "counter"      # optional: window title must contain this
# when = "running"       # default "focused"
```

Rates: 125, 250, 500, 1000, 2000, 4000, 8000 (whatever your mouse supports, see `logirate info`), or `onboard`.

```powershell
logirate info
logirate add cs2.exe 8000
logirate add "D:\Games\*" 2000 --name "Everything in D:\Games"
logirate add obs64.exe 1000 --running
logirate rules
```

## Build

```powershell
cargo build --release
```

Needs Rust with the MSVC toolchain (Visual Studio Build Tools, C++).

## Linux

Everything works on Linux except rules that depend on the focused window: only `when = "running"` rules apply, others
are skipped with a note in the log. Made for KDE Plasma; the tray icon needs a desktop with StatusNotifierItem support.

```sh
./installer/install-linux.sh
```

This builds logirate, puts the programs in `~/.local/bin`, adds a menu entry and starts a systemd user service at login.

- Config: `~/.config/logirate/config.toml`. Log: `journalctl --user -u logirate`.
- A Windows config works as it is: native programs also match with `.exe` added, so `cs2.exe` matches `cs2`.
- Your user needs access to the mouse's `/dev/hidraw*` device. The udev rules that come with Solaar or Steam provide it.

## Notes

- Tested with a LIGHTSPEED receiver (`046d:c54d`). Other HID++ 2.0 mice with `0x8060`/`0x8061` should work.
- Don't run G HUB at the same time; both would fight over the mouse.
- In host mode the mouse's onboard button mappings and profile switching are not active.

## License

MIT
