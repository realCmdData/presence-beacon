# Presence Beacon

**English** · [Deutsch](README.de.md)

Makes a [Kuando Busylight](https://busylight.com/) follow your status in Microsoft Teams and Wildix Collaboration 7. It is a small Windows tray app written in Rust that talks to the light directly over USB.

- **No sign-in.** No Azure app registration, no Microsoft Graph, no admin consent.
- **No vendor software.** The Kuando app and SDK are not needed.
- **Small.** One exe, no window, no service.
- **English and German.** The app and the installer follow the Windows display language.

| Teams status | Wildix status | Default colour |
|---|---|---|
| Available | Available | 🟢 Green |
| Busy, in a call or meeting | Busy, in a call | 🔴 Red |
| Do not disturb | – | 🔴 Red |
| Away, Be right back | Away | 🟡 Yellow |
| Offline, or Teams is closed | Offline, or Collaboration 7 is closed | ⚫ Off |

If both apps are running, the first match in this order wins: Do not disturb, Busy, Away, Available, Offline. A Wildix call therefore turns the light red even if Teams says Available. Either app also works on its own.

## Install

1. Download **PresenceBeaconSetup.exe** from the [latest release](https://github.com/realCmdData/presence-beacon/releases/latest).
2. Run it. It installs for your user only, so it needs no admin rights.

The app starts right away and then every time you sign in to Windows. The installer is not code-signed, so Windows SmartScreen may show a warning.

**Requirements:** 64-bit Windows 10 or 11, the new Microsoft Teams or Wildix Collaboration 7 (desktop app with WIService), and a Kuando Busylight Alpha or Omega. Quit other software that controls the light, because the two would overwrite each other.

To uninstall, use *Settings → Apps → Installed apps*.

## Tray menu

The tray icon shows the current colour. Click it for:

| Item | What it does |
|---|---|
| Manual override | Shows a fixed status, or turns the light off, until you choose *Follow Teams and Wildix* again or restart the app |
| Colours | Sets the colour for each status |
| Brightness | 10 to 100 % |
| Sync Teams and Wildix | Copies a status change in one app to the other, see below. Off by default |
| Start with Windows | Turns autostart on or off |
| Install updates automatically | Turns automatic updates on or off |
| Check for updates | Checks now, and installs a newer version if there is one |
| Open log | Shows status changes and update results |
| Quit | Turns the light off and exits |

Settings and the log are in `%LOCALAPPDATA%\PresenceBeacon`.

## Sync Teams and Wildix

Turn on *Sync Teams and Wildix* in the tray menu, and a status you change in one app is set in the other a few seconds later. This also happens locally, without a sign-in or cloud service.

| Change | Result in the other app |
|---|---|
| Wildix: Available | Teams: status is reset, so Teams shows Available unless a meeting or an idle PC says otherwise |
| Wildix: Busy, or in a call | Teams: Busy |
| Wildix: Away | Teams: Appear away |
| Teams: Available | Wildix: Available |
| Teams: Busy, in a call or meeting, Do not disturb | Wildix: Busy |
| Teams: Away, Be right back, or the PC is idle | Wildix: Away |

- **Wildix Busy can affect your calls.** Depending on your Wildix call settings for Busy, calls may not ring during a Teams meeting.
- Offline is not copied. Turning the sync on does not change anything until the next status change.
- Neither app has a local command for this, so Presence Beacon operates their status menus through Windows UI Automation, the interface that screen readers use. The Teams menu opens for about a second and can take the keyboard focus during that time. If Teams is closed to the tray, it appears in the taskbar for that moment.
- Both apps have to be running. If a status cannot be set, for example because another menu is open, the app tries again every minute, up to five times.

## Updates

The app checks this repository's releases one minute after it starts and then every 6 hours. It downloads a newer installer over HTTPS, compares its SHA-256 hash with the one published in the release, installs it silently and restarts. Automatic updates wait while a manual override is active.

The hash protects against damaged downloads. It does not protect against a compromised GitHub account, because the hash comes from the same release. Turn off *Install updates automatically* if you would rather decide yourself.

Apart from this check, the app makes no network connections.

## How it works

**Teams status.** The new Teams writes its taskbar badge to a local log file. These lines are from a German Teams:

```
SetBadge Setting badge: GlyphBadge{"busy"}, overlay: Keine Elemente, Status Beschäftigt
SetBadge Setting badge: NumericBadge{2}, overlay: 2 Elemente, Status Beschäftigt
```

Presence Beacon reads new log lines every 2 seconds. With unread messages, only the translated label is left, so the app learns what each label means from the lines that also have a glyph. That way it does not need a translation table. It has been tested with Teams in German.

**Wildix status.** Collaboration 7 reports every status change to its local helper WIService, which writes it to `%APPDATA%\Wildix\WIService\wislog.txt`:

```
recv [wss:8] <- 'https://app.wildix.com' (340): {…,"message":"M_HEADSET","msgdata":{"command":"setpresence","presence":{"extra":{…,"device-show":"registered",…},"show":"available",…}},…}
```

`show` is the status and `device-show` is `talking` during a call. A ringing phone does not change the colour.

**Light.** The app sends 64-byte HID reports with the colour and a 15-second keepalive. If the app stops for any reason, the light turns itself off.

**Limits.** Both log formats and the status menus used for the sync are undocumented and can change with any Teams or Wildix update. Classic Teams is not supported, and neither is Wildix in a browser. WIService can also detect a Busylight through its headset integration, so the two may briefly overwrite each other.

## Troubleshooting

- **The light stays off:** hover over the tray icon. It shows whether a light is connected and which status was detected.
- **The colour is wrong:** check that *Manual override* is set to *Follow Teams and Wildix*, then choose *Open log*. If the log disagrees with Teams or Wildix, please [open an issue](https://github.com/realCmdData/presence-beacon/issues) with the version and display language of that app. Do not attach Teams or Wildix logs, because they contain personal data.

## Build

You need [Rust](https://rustup.rs/) with the MSVC toolchain and [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`).

```powershell
cargo test                 # unit tests
cargo test -- --ignored    # also needs a connected light, Teams and Wildix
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

This is an independent project. It is not affiliated with or endorsed by Plenom (Kuando), Microsoft or Wildix.
