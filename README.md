# Presence Beacon

**English** · [Deutsch](README.de.md)

Makes a [Kuando Busylight](https://busylight.com/) follow your Microsoft Teams status. It is a small Windows tray app written in Rust that talks to the light directly over USB.

- **No sign-in.** No Azure app registration, no Microsoft Graph, no admin consent.
- **No vendor software.** The Kuando app and SDK are not needed.
- **Small.** One exe, no window, no service.
- **English and German.** The app and the installer follow the Windows display language.

| Teams status | Default colour |
|---|---|
| Available | 🟢 Green |
| Busy, in a call or meeting | 🔴 Red |
| Do not disturb | 🔴 Red |
| Away, Be right back | 🟡 Yellow |
| Offline, or Teams is closed | ⚫ Off |

## Install

1. Download **PresenceBeaconSetup.exe** from the [latest release](https://github.com/realCmdData/presence-beacon/releases/latest).
2. Run it. It installs for your user only, so it needs no admin rights.

The app starts right away and then every time you sign in to Windows. The installer is not code-signed, so Windows SmartScreen may show a warning.

**Requirements:** 64-bit Windows 10 or 11, the new Microsoft Teams, and a Kuando Busylight Alpha or Omega. Quit other software that controls the light, because the two would overwrite each other.

To uninstall, use *Settings → Apps → Installed apps*.

## Tray menu

The tray icon shows the current colour. Click it for:

| Item | What it does |
|---|---|
| Manual override | Shows a fixed status, or turns the light off, until you choose *Follow Teams* again or restart the app |
| Colours | Sets the colour for each status |
| Brightness | 10 to 100 % |
| Start with Windows | Turns autostart on or off |
| Install updates automatically | Turns automatic updates on or off |
| Check for updates | Checks now, and installs a newer version if there is one |
| Open log | Shows status changes and update results |
| Quit | Turns the light off and exits |

Settings and the log are in `%LOCALAPPDATA%\PresenceBeacon`.

## Updates

The app checks this repository's releases one minute after it starts and then every 6 hours. It downloads a newer installer over HTTPS, compares its SHA-256 hash with the one published in the release, installs it silently and restarts. Automatic updates wait while a manual override is active.

The hash protects against damaged downloads. It does not protect against a compromised GitHub account, because the hash comes from the same release. Turn off *Install updates automatically* if you would rather decide yourself.

Apart from this check, the app makes no network connections.

## How it works

**Status.** The new Teams writes its taskbar badge to a local log file. These lines are from a German Teams:

```
SetBadge Setting badge: GlyphBadge{"busy"}, overlay: Keine Elemente, Status Beschäftigt
SetBadge Setting badge: NumericBadge{2}, overlay: 2 Elemente, Status Beschäftigt
```

Presence Beacon reads new log lines every 2 seconds. With unread messages, only the translated label is left, so the app learns what each label means from the lines that also have a glyph. That way it does not need a translation table. It has been tested with Teams in German.

**Light.** The app sends 64-byte HID reports with the colour and a 15-second keepalive. If the app stops for any reason, the light turns itself off.

**Limits.** The Teams log format is undocumented and can change with any Teams update. Classic Teams is not supported.

## Troubleshooting

- **The light stays off:** hover over the tray icon. It shows whether a light is connected and which status was detected.
- **The colour is wrong:** check that *Manual override* is set to *Follow Teams*, then choose *Open log*. If the log disagrees with Teams, please [open an issue](https://github.com/realCmdData/presence-beacon/issues) with your Teams version and display language. Do not attach Teams logs, because they contain personal data.

## Build

You need [Rust](https://rustup.rs/) with the MSVC toolchain and [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`).

```powershell
cargo test                 # unit tests
cargo test -- --ignored    # also needs a connected light and Teams
.\build.ps1                # creates dist\PresenceBeaconSetup.exe and dist\version.txt
```

### Publish a release

1. Raise `version` in `Cargo.toml`, run `.\build.ps1`, then commit and push.
2. Create the release. The tag must be `v` plus that version, and both files must be attached:

```powershell
gh release create v1.2.3 dist\PresenceBeaconSetup.exe dist\version.txt --generate-notes
```

Installed copies pick it up within 6 hours.

## Credits

The USB protocol is based on the work in [busylight-core](https://github.com/JnyJny/busylight-core).

## License

[GNU General Public License v3.0](LICENSE) (GPL-3.0-only). You may use, change and share it. If you distribute a version of it, you must provide its source code under the same license.

This is an independent project. It is not affiliated with or endorsed by Plenom (Kuando) or Microsoft.
