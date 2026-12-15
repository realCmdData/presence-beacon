// No console window: runs silently in the tray.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod sync;

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};
use std::{collections::HashMap, env, process::Command, ptr::null_mut, thread};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const APP: &str = "Presence Beacon";
const APP_ID: &str = "PresenceBeacon"; // data folder, autostart value and mutex name; installer uses it too
const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/realCmdData/presence-beacon/releases";
const TEAMS_LOGS: &str = r"Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\Logs"; // below %LOCALAPPDATA%
const WILDIX_LOG: &str = r"Wildix\WIService\wislog.txt"; // below %APPDATA%
const UPDATE_INTERVAL: Duration = Duration::from_secs(6 * 3600);
const SYNC_RETRY: Duration = Duration::from_secs(60);
const SYNC_TRIES: u32 = 5;

// Kuando VID/PIDs (Alpha + Omega, incl. the older Microchip-VID Alpha).
const DEVICES: &[(u16, u16)] = &[
    (0x04D8, 0xF848),
    (0x27BB, 0x3BCA),
    (0x27BB, 0x3BCB),
    (0x27BB, 0x3BCD),
    (0x27BB, 0x3BCE),
    (0x27BB, 0x3BCF),
];

/// Status groups the user can colour. Index = category id. The English names are also the settings.ini keys.
const CATEGORIES: [&str; 5] = ["Available", "Busy", "Do not disturb", "Away", "Offline"];
const CATEGORIES_DE: [&str; 5] = ["Verfügbar", "Beschäftigt", "Nicht stören", "Abwesend", "Offline"]; // as in Teams
const OFFLINE: usize = 4;
const LIGHT_OFF: usize = CATEGORIES.len(); // manual override only
/// Colours on the Kuando 0-100 scale.
const PALETTE: [(&str, [u8; 3]); 9] = [
    ("Green", [0, 100, 0]),
    ("Red", [100, 0, 0]),
    ("Yellow", [100, 70, 0]),
    ("Orange", [100, 25, 0]),
    ("Blue", [0, 0, 100]),
    ("Purple", [60, 0, 100]),
    ("Cyan", [0, 100, 100]),
    ("White", [100, 100, 100]),
    ("Off", [0, 0, 0]),
];
const PALETTE_DE: [&str; 9] = ["Grün", "Rot", "Gelb", "Orange", "Blau", "Lila", "Türkis", "Weiß", "Aus"];
const BRIGHTNESS: [u8; 5] = [10, 25, 50, 75, 100];

/// Picks the text for the Windows display language. The log and settings.ini stay English.
fn t(en: &'static str, de: &'static str) -> &'static str {
    let lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if lang & 0x3FF == 0x07 { de } else { en } // primary language id: LANG_GERMAN
}

fn category_name(c: usize) -> &'static str {
    t(CATEGORIES[c], CATEGORIES_DE[c])
}

/// Teams availability ("BusyIdle") or badge glyph ("busy", "OofAvailable", "doNotDistrb" [sic]) -> category.
fn category(teams: &str) -> usize {
    let t = teams.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["available"]) {
        0
    } else if has(&["busy"]) {
        1
    } else if has(&["donotdist"]) {
        2
    } else if has(&["away", "berightback"]) {
        3
    } else {
        OFFLINE // also "Unknown"
    }
}

/// Teams and Wildix together: the status that asks for the most quiet wins. Away beats Available because
/// only Teams notices that the user has left the PC.
fn combine(teams: Option<usize>, wildix: Option<usize>) -> Option<usize> {
    [2, 1, 3, 0, OFFLINE].into_iter().find(|&c| teams == Some(c) || wildix == Some(c))
}

/// Status as (log text, translated text).
fn status_text(status: Option<usize>, running: bool) -> (&'static str, &'static str) {
    match status {
        Some(c) => (CATEGORIES[c], category_name(c)),
        None if running => ("unknown", t("unknown", "unbekannt")),
        None => ("not running", t("not running", "nicht gestartet")),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Settings {
    colors: [usize; 5], // PALETTE index per category
    brightness: u8,
    auto_update: bool,
    sync: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { colors: [0, 1, 1, 2, 8], brightness: 100, auto_update: true, sync: false }
    }
}

impl Settings {
    /// Plain `key=value` lines; unknown or invalid entries keep their defaults.
    fn load(path: &Path) -> Self {
        let mut s = Settings::default();
        for (k, v) in fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| l.split_once('=')) {
            let (k, v) = (k.trim(), v.trim());
            if k == "Brightness" {
                if let Some(b) = v.parse().ok().filter(|b| BRIGHTNESS.contains(b)) {
                    s.brightness = b;
                }
            } else if k == "AutoUpdate" {
                s.auto_update = v != "off";
            } else if k == "SyncStatus" {
                s.sync = v == "on";
            } else if let (Some(c), Some(p)) =
                (CATEGORIES.iter().position(|n| *n == k), PALETTE.iter().position(|(n, _)| *n == v))
            {
                s.colors[c] = p;
            }
        }
        s
    }

    fn save(&self, path: &Path) {
        let on = |v| if v { "on" } else { "off" };
        let mut out = format!("Brightness={}\nAutoUpdate={}\nSyncStatus={}\n", self.brightness, on(self.auto_update), on(self.sync));
        for (c, name) in CATEGORIES.iter().enumerate() {
            out += &format!("{name}={}\n", PALETTE[self.colors[c]].0);
        }
        let _ = fs::write(path, out);
    }

    fn rgb(&self, cat: usize) -> [u8; 3] {
        if cat == LIGHT_OFF {
            return [0; 3];
        }
        PALETTE[self.colors[cat]].1.map(|v| (v as u16 * self.brightness as u16 / 100) as u8)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Follow,
    Force(usize),
    Color(usize, usize),
    Brightness(u8),
    Autostart,
    AutoUpdate,
    Sync,
}

/// Decides when a status change in one app has to be copied to the other. Arrays are [Teams, Wildix].
#[derive(Default)]
struct Sync {
    seen: [Option<usize>; 2],    // at the previous tick
    settled: [Option<usize>; 2], // last status that lasted two ticks
    echo: [Option<usize>; 2],    // set by us, so its arrival is not a change made by the user
    want: Option<(usize, usize)>, // (app, status) still to be set
    tries: u32,
    next_try: Option<Instant>,
    job: Option<Receiver<Result<(), String>>>,
}

impl Sync {
    /// Offline is never copied: it usually means that an app is starting or has lost its connection.
    fn observe(&mut self, teams: Option<usize>, wildix: Option<usize>) {
        // Wildix has no Do not disturb, its Busy is the counterpart.
        let now = [teams, wildix].map(|s| s.filter(|&c| c != OFFLINE).map(|c| if c == 2 { 1 } else { c }));
        for app in [0, 1] {
            let other = 1 - app;
            if now[app].is_some() && now[app] == self.seen[app] && now[app] != self.settled[app] {
                let before = self.settled[app].replace(now[app].unwrap());
                let echo = self.echo[app].take() == now[app];
                if before.is_some() && !echo {
                    self.want = now[app].map(|status| (other, status));
                    (self.tries, self.next_try) = (0, None);
                }
            }
        }
        // Done, or the other app is not online.
        self.want = self.want.filter(|&(app, status)| now[app].is_some_and(|s| s != status));
        self.seen = now;
    }

    /// Called every tick; sets one status at a time, off the UI thread. Returns a line for the log.
    fn poll(&mut self, teams: Option<usize>, wildix: Option<usize>, enabled: bool) -> Option<String> {
        // Nothing is observed while a status is being set, so a half-done change is not copied back.
        if let Some(job) = &self.job {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("crashed".into()),
                Ok(result) => result,
            };
            self.job = None;
            if result.is_ok() || self.tries >= SYNC_TRIES {
                self.want = None;
            }
            if let Err(e) = result {
                return Some(format!("Sync failed: {e}"));
            }
        }
        self.observe(teams, wildix);
        if !enabled {
            self.want = None;
        }
        let (app, status) = self.want?;
        if self.next_try.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        self.tries += 1;
        self.next_try = Some(Instant::now() + SYNC_RETRY);
        self.echo[app] = Some(status);
        let (tx, rx) = channel();
        thread::spawn(move || tx.send(sync::set_status(app == 0, status)));
        self.job = Some(rx);
        Some(format!("Sync: setting {} to {}", ["Teams", "Wildix"][app], CATEGORIES[status]))
    }
}

struct App {
    teams_logs: PathBuf,
    wildix_log: PathBuf,
    data: PathBuf,
    settings: Settings,
    forced: Option<usize>,
    tail: Tail,
    wildix: Wildix,
    sync: Sync,
    api: Option<hidapi::HidApi>,
    log: Option<File>,
    last_logged: [&'static str; 2], // Teams, Wildix
    last_ui: (String, [u8; 3]),
    tray: TrayIcon,
    checks: Vec<(CheckMenuItem, Action)>,
    status_item: MenuItem,
    light_item: MenuItem,
    open_log: MenuItem,
    update_item: MenuItem,
    quit: MenuItem,
    next_update: Instant,
    updating: Option<Receiver<Result<Option<String>, String>>>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    // One instance only; the mutex handle lives as long as the process.
    unsafe {
        CreateMutexW(std::ptr::null(), 0, wide(&format!("Local\\{APP_ID}")).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
    }

    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA not set")?);
    let data = local.join(APP_ID);
    fs::create_dir_all(&data)?;

    let mut checks = Vec::new();
    let mut check = |label: &str, a: Action| {
        let item = CheckMenuItem::new(label, true, false, None);
        checks.push((item.clone(), a));
        item
    };

    let overrides = Submenu::new(t("Manual override", "Status manuell setzen"), true);
    overrides.append(&check(t("Follow Teams and Wildix", "Teams und Wildix folgen"), Action::Follow))?;
    overrides.append(&PredefinedMenuItem::separator())?;
    for c in 0..OFFLINE {
        overrides.append(&check(category_name(c), Action::Force(c)))?;
    }
    overrides.append(&check(t("Light off", "Licht aus"), Action::Force(LIGHT_OFF)))?;

    let colours = Submenu::new(t("Colours", "Farben"), true);
    for c in 0..CATEGORIES.len() {
        let sub = Submenu::new(category_name(c), true);
        for (p, (colour, _)) in PALETTE.iter().enumerate() {
            sub.append(&check(t(colour, PALETTE_DE[p]), Action::Color(c, p)))?;
        }
        colours.append(&sub)?;
    }

    let brightness = Submenu::new(t("Brightness", "Helligkeit"), true);
    for b in BRIGHTNESS {
        brightness.append(&check(&format!("{b} %"), Action::Brightness(b)))?;
    }

    let sync = check(t("Sync Teams and Wildix", "Teams und Wildix abgleichen"), Action::Sync);
    let autostart = check(t("Start with Windows", "Mit Windows starten"), Action::Autostart);
    let auto_update = check(t("Install updates automatically", "Updates automatisch installieren"), Action::AutoUpdate);
    let status_item = MenuItem::new("Teams: …", false, None);
    let light_item = MenuItem::new("Busylight: …", false, None);
    let open_log = MenuItem::new(t("Open log", "Protokoll öffnen"), true, None);
    let update_item = MenuItem::new(format!("{} (v{VERSION})", t("Check for updates", "Nach Updates suchen")), true, None);
    let quit = MenuItem::new(t("Quit", "Beenden"), true, None);

    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &light_item,
        &PredefinedMenuItem::separator(),
        &overrides,
        &colours,
        &brightness,
        &PredefinedMenuItem::separator(),
        &sync,
        &autostart,
        &auto_update,
        &update_item,
        &open_log,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;

    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(APP).with_icon(icon([0; 3])).build()?;

    let mut app = App {
        teams_logs: local.join(TEAMS_LOGS),
        wildix_log: PathBuf::from(env::var_os("APPDATA").ok_or("APPDATA not set")?).join(WILDIX_LOG),
        settings: Settings::load(&data.join("settings.ini")),
        log: File::create(data.join("presence-beacon.log")).ok(),
        data,
        forced: None,
        tail: Tail::default(),
        wildix: Wildix::default(),
        sync: Sync::default(),
        api: None,
        last_logged: [""; 2],
        last_ui: (String::new(), [0; 3]),
        tray,
        checks,
        status_item,
        light_item,
        open_log,
        update_item,
        quit,
        next_update: Instant::now() + Duration::from_secs(60), // let the network come up after logon
        updating: None,
    };
    app.sync_checks();
    app.tick();

    // Win32 message loop: drives the tray menu; a 2 s thread timer drives the light.
    unsafe { SetTimer(null_mut(), 0, 2000, None) };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if msg.message == WM_TIMER {
            app.tick();
        }
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if e.id == *app.quit.id() {
                send(&mut app.api, &[command([0x10, 0, 0, 0, 0, 0, 0, 0])]);
                return Ok(());
            }
            app.handle(&e.id);
        }
    }
    Ok(())
}

impl App {
    fn handle(&mut self, id: &tray_icon::menu::MenuId) {
        if id == self.open_log.id() {
            let _ = Command::new("notepad.exe").arg(self.data.join("presence-beacon.log")).spawn();
        } else if id == self.update_item.id() {
            self.start_update();
        } else if let Some(&(_, a)) = self.checks.iter().find(|(item, _)| item.id() == id) {
            match a {
                Action::Follow => self.forced = None,
                Action::Force(c) => self.forced = Some(c),
                Action::Color(c, p) => self.settings.colors[c] = p,
                Action::Brightness(b) => self.settings.brightness = b,
                Action::Autostart => set_autostart(!autostart_enabled()),
                Action::AutoUpdate => self.settings.auto_update = !self.settings.auto_update,
                Action::Sync => self.settings.sync = !self.settings.sync,
            }
            if matches!(a, Action::Color(..) | Action::Brightness(_) | Action::AutoUpdate | Action::Sync) {
                self.settings.save(&self.data.join("settings.ini"));
            }
        }
        self.sync_checks(); // clicking a check item toggles it; make each group behave like radio buttons
        self.tick();
    }

    fn sync_checks(&self) {
        let autostart = autostart_enabled();
        for (item, a) in &self.checks {
            item.set_checked(match *a {
                Action::Follow => self.forced.is_none(),
                Action::Force(c) => self.forced == Some(c),
                Action::Color(c, p) => self.settings.colors[c] == p,
                Action::Brightness(b) => self.settings.brightness == b,
                Action::Autostart => autostart,
                Action::AutoUpdate => self.settings.auto_update,
                Action::Sync => self.settings.sync,
            });
        }
    }

    fn write_log(&mut self, text: &str) {
        if let Some(f) = self.log.as_mut() {
            let _ = writeln!(f, "{} {text}", now());
        }
    }

    fn start_update(&mut self) {
        if self.updating.is_some() {
            return;
        }
        self.next_update = Instant::now() + UPDATE_INTERVAL;
        self.update_item.set_text(t("Checking for updates…", "Suche nach Updates…"));
        let (tx, rx) = channel();
        let data = self.data.clone();
        thread::spawn(move || tx.send(update(&data)));
        self.updating = Some(rx);
    }

    fn poll_update(&mut self) {
        // An automatic update restarts the app and would drop a manual override, so wait for it to end.
        if self.settings.auto_update && self.forced.is_none() && Instant::now() >= self.next_update {
            self.start_update();
        }
        let Some(result) = self.updating.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.updating = None;
        let (menu, log) = match result {
            Ok(Some(v)) => (format!("{} v{v}…", t("Installing", "Installiere")), format!("Update: installing v{v}")),
            Ok(None) => (format!("{} (v{VERSION})", t("Up to date", "Aktuell")), format!("Update: v{VERSION} is up to date")),
            Err(e) => (format!("{} (v{VERSION})", t("Update failed, try again", "Update fehlgeschlagen, erneut versuchen")), format!("Update failed: {e}")),
        };
        self.update_item.set_text(menu);
        self.write_log(&log);
    }

    fn tick(&mut self) {
        let running = process_running(sync::TEAMS_EXE);
        let teams = if running { self.tail.poll(&self.teams_logs) } else { None };
        let wildix_running = process_running(sync::WILDIX_EXE);
        let wildix = self.wildix.poll(&self.wildix_log, wildix_running);
        let (teams_text, teams_shown) = status_text(teams, running);
        let (wildix_text, wildix_shown) = status_text(wildix, wildix_running);
        let [last_teams, last_wildix] = std::mem::replace(&mut self.last_logged, [teams_text, wildix_text]);
        if last_teams != teams_text {
            self.write_log(&format!("Teams: {teams_text}"));
        }
        if last_wildix != wildix_text {
            self.write_log(&format!("Wildix: {wildix_text}"));
        }
        self.poll_update();
        if let Some(line) = self.sync.poll(teams, wildix, self.settings.sync) {
            self.write_log(&line);
        }

        let cat = self.forced.or(combine(teams, wildix)).unwrap_or(OFFLINE);
        let [r, g, b] = self.settings.rgb(cat);
        // Resent every tick: handles hot-plugging, and the keepalive makes the light
        // switch itself off ~15 s after this app stops (logoff, crash, uninstall).
        let lights = send(&mut self.api, &[command([0x10, 0, r, g, b, 0, 0, 0]), command([0x8F, 0, 0, 0, 0, 0, 0, 0])]);

        let mut status = format!("Teams: {teams_shown}");
        if wildix_running {
            status += &format!(" · Wildix: {wildix_shown}");
        }
        if let Some(c) = self.forced {
            let name = if c == LIGHT_OFF { t("light off", "Licht aus") } else { category_name(c) };
            status += &format!(" ({}: {name})", t("override", "manuell"));
        }
        let light = match lights {
            0 => t("Busylight: not connected", "Busylight: nicht verbunden").to_string(),
            1 => t("Busylight: connected", "Busylight: verbunden").to_string(),
            n => format!("Busylights: {n} {}", t("connected", "verbunden")),
        };
        // Tray icon shows the chosen colour at full strength so dimmed settings stay visible.
        let shown = if cat == LIGHT_OFF { [0; 3] } else { PALETTE[self.settings.colors[cat]].1 };
        let ui = (format!("{APP}\n{status}\n{light}"), shown);
        if ui != self.last_ui {
            self.status_item.set_text(&status);
            self.light_item.set_text(&light);
            let _ = self.tray.set_tooltip(Some(&ui.0));
            let _ = self.tray.set_icon(Some(icon(shown)));
            self.last_ui = ui;
        }
    }
}

/// 32x32 tray icon: a filled circle in the light's colour, or a grey ring when off.
fn icon(rgb: [u8; 3]) -> Icon {
    let off = rgb == [0; 3];
    let c = if off { [140; 3] } else { rgb.map(|v| (v as u16 * 255 / 100) as u8) };
    let mut px = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let d = ((x as f32 - 15.5).powi(2) + (y as f32 - 15.5).powi(2)).sqrt();
            let mut a = (15.5 - d).clamp(0.0, 1.0); // anti-aliased edge
            if off {
                a *= (d - 10.5).clamp(0.0, 1.0);
            }
            px.extend([c[0], c[1], c[2], (a * 255.0) as u8]);
        }
    }
    Icon::from_rgba(px, 32, 32).expect("valid icon size")
}

/// 64-byte Kuando command with step 0 set, prefixed by HID report id 0.
/// Payload: 7 steps x 8 bytes, sensitivity, timeout, trigger, 3 pad bytes, BE checksum.
fn command(step0: [u8; 8]) -> [u8; 65] {
    let mut b = [0u8; 65];
    b[1..9].copy_from_slice(&step0);
    b[60..63].fill(0xFF);
    let sum: u16 = b[1..63].iter().map(|&x| x as u16).sum();
    b[63..65].copy_from_slice(&sum.to_be_bytes());
    b
}

/// Writes the commands to every connected Busylight; returns how many accepted them.
fn send(api: &mut Option<hidapi::HidApi>, cmds: &[[u8; 65]]) -> usize {
    if api.is_none() {
        *api = hidapi::HidApi::new().ok();
    }
    let Some(api) = api.as_mut() else { return 0 };
    let _ = api.refresh_devices();
    api.device_list()
        .filter(|d| DEVICES.contains(&(d.vendor_id(), d.product_id())))
        .filter(|d| d.open_device(api).is_ok_and(|dev| cmds.iter().all(|c| dev.write(c).is_ok())))
        .count()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn autostart_enabled() -> bool {
    use windows_sys::Win32::System::Registry::*;
    let (key, name) = (wide(RUN_KEY), wide(APP_ID));
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0
    }
}

fn set_autostart(on: bool) {
    use windows_sys::Win32::System::Registry::*;
    let (key, name) = (wide(RUN_KEY), wide(APP_ID));
    unsafe {
        if on {
            let Ok(exe) = env::current_exe() else { return };
            let data = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

fn now() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn process_running(exe: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return true; // can't tell: rely on the log instead of blanking the light
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case(exe) {
                found = true;
                break;
            }
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
        found
    }
}

/// Installs the latest GitHub release if it is newer; returns its version. The installer stops and restarts the app.
/// Each release carries `version.txt` ("1.2.3 <sha256 of the installer>"), written by build.ps1.
fn update(data: &Path) -> Result<Option<String>, String> {
    let info = data.join("version.txt");
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    download(&format!("{RELEASES}/latest/download/version.txt?t={secs}"), &info)?; // ?t= bypasses the WinINet cache
    let text = fs::read_to_string(&info).map_err(|e| e.to_string())?;
    let (version, hash) = parse_release(&text).ok_or("unexpected version.txt")?;
    if parse_version(version) <= parse_version(VERSION) {
        return Ok(None);
    }
    let setup = data.join("PresenceBeaconSetup.exe");
    download(&format!("{RELEASES}/download/v{version}/PresenceBeaconSetup.exe"), &setup)?;
    if sha256(&fs::read(&setup).map_err(|e| e.to_string())?) != hash {
        let _ = fs::remove_file(&setup);
        return Err("installer checksum mismatch".into());
    }
    Command::new(&setup)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(Some(version.into()))
}

fn parse_version(v: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = v.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn parse_release(text: &str) -> Option<(&str, &str)> {
    let (version, hash) = text.trim().split_once(' ')?;
    parse_version(version)?;
    (hash.len() == 64).then_some((version, hash))
}

/// Windows' own downloader: system proxy and certificate store, no TLS dependency.
fn download(url: &str, to: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Com::Urlmon::URLDownloadToFileW;
    let (u, f) = (wide(url), wide(&to.to_string_lossy()));
    match unsafe { URLDownloadToFileW(null_mut(), u.as_ptr(), f.as_ptr(), 0, null_mut()) } {
        0 => Ok(()),
        e => Err(format!("download of {url} failed (0x{e:08X})")),
    }
}

fn sha256(bytes: &[u8]) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let status = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null_mut(), 0, bytes.as_ptr(), bytes.len() as u32, out.as_mut_ptr(), 32)
    };
    assert_eq!(status, 0, "BCryptHash failed");
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// Returns the complete lines added since `pos`; a half-written line is re-read next time.
fn read_new(path: &Path, pos: &mut u64) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    if f.metadata()?.len() < *pos {
        *pos = 0;
    }
    let mut buf = Vec::new();
    f.seek(SeekFrom::Start(*pos))?;
    f.read_to_end(&mut buf)?;
    buf.truncate(buf.iter().rposition(|&c| c == b'\n').map_or(0, |nl| nl + 1));
    *pos += buf.len() as u64;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Follows the log of WIService, the helper that Wildix Collaboration 7 reports its status to.
#[derive(Default)]
struct Wildix {
    pos: u64,
    status: Option<usize>,
}

impl Wildix {
    fn poll(&mut self, log: &Path, running: bool) -> Option<usize> {
        if let Ok(text) = read_new(log, &mut self.pos) {
            self.status = text.lines().filter_map(wildix_status).last().or(self.status);
        }
        if !running {
            self.status = None; // WIService keeps running, so its last line would be stale on the next start
        }
        self.status
    }
}

/// `... {"message":"M_HEADSET","msgdata":{"command":"setpresence","presence":{"extra":{...,"device-show":"registered",...},"show":"dnd",...}}}`
fn wildix_status(line: &str) -> Option<usize> {
    let (_, presence) = line.split_once(r#""message":"M_HEADSET","msgdata":{"command":"setpresence","#)?;
    let has = |field: &str| presence.contains(field);
    Some(if has(r#""device-show":"talking""#) || has(r#""show":"dnd""#) {
        1 // Wildix calls "dnd" Busy
    } else if has(r#""show":"away""#) {
        3
    } else if has(r#""show":"unavailable""#) {
        OFFLINE
    } else {
        0 // "available", or no "show" right after sign-in
    })
}

/// Follows the new-Teams logs and remembers the last reported status.
#[derive(Default)]
struct Tail {
    path: Option<PathBuf>,
    pos: u64,
    badge: Option<usize>,
    action: Option<usize>,
    labels: HashMap<String, usize>,
}

impl Tail {
    fn poll(&mut self, dir: &Path) -> Option<usize> {
        let mut logs: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("MSTeams_") && n.ends_with(".log"))
            })
            .collect();
        logs.sort(); // names embed the timestamp, so lexical order = chronological
        // First call: replay recent logs to learn the badge labels. Later: finish the current file, then newer ones.
        let start = match &self.path {
            Some(cur) => logs.partition_point(|p| p < cur),
            None => logs.len().saturating_sub(48),
        };
        for p in &logs[start..] {
            if self.path.as_ref() != Some(p) {
                self.path = Some(p.clone());
                self.pos = 0;
            }
            if let Ok(text) = read_new(p, &mut self.pos) {
                self.scan(&text);
            }
        }
        self.badge.or(self.action)
    }

    /// The taskbar badge is what the user sees in Teams, so it wins. UserPresenceAction can lag behind
    /// (e.g. "Available" during a meeting) and is only the fallback when there is no readable badge.
    ///   SetBadge Setting badge: GlyphBadge{"busy"}, overlay: Keine Elemente, Status Beschäftigt
    ///   SetBadge Setting badge: NumericBadge{2}, overlay: 2 Elemente, Status Beschäftigt
    /// With unread messages only the translated label remains; its meaning is learned from glyph lines.
    fn scan(&mut self, text: &str) {
        for l in text.lines() {
            if let Some((_, badge)) = l.split_once("SetBadge Setting badge: ") {
                let label = badge.split_once("overlay: ").and_then(|(_, o)| o.split_once(", ")).map(|(_, s)| s.trim());
                let glyph = badge.strip_prefix("GlyphBadge{\"").and_then(|g| g.split('"').next()).map(category);
                if let (Some(g), Some(label)) = (glyph, label) {
                    self.labels.insert(label.into(), g);
                }
                self.badge = glyph.or_else(|| self.labels.get(label?).copied());
            } else if let Some((_, a)) = l.split_once("UserPresenceAction: {") {
                if let Some((_, v)) = a.split_once("availability: ") {
                    self.action = Some(category(v));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_beats_stale_presence_action() {
        let badge = |b: &str| format!("x <DBG> TaskbarBadgeServiceLegacy:Work: SetBadge Setting badge: {b}\r\n");
        let action = |a: &str| format!("x Received Action: UserPresenceAction: {{cloud_context: https://x, availability: {a}}}\r\n");
        let mut t = Tail::default();
        let mut after = |text: String| {
            t.scan(&text);
            t.badge.or(t.action).map(|c| CATEGORIES[c])
        };
        assert_eq!(after("nothing here\n".into()), None);
        assert_eq!(after(action("BusyIdle")), Some("Busy"));
        // Label not learned yet: fall back to the action.
        assert_eq!(after(badge("NumericBadge{1}, overlay: 1 Elemente, Status Abwesend")), Some("Busy"));
        // The reported bug: action says Available while the badge says busy.
        assert_eq!(after(badge("GlyphBadge{\"busy\"}, overlay: Keine Elemente, Status Beschäftigt") + &action("Available")), Some("Busy"));
        assert_eq!(after(badge("GlyphBadge{\"OofAvailable\"}, overlay: Keine Elemente, Status Verfügbar, Außer Haus")), Some("Available"));
        assert_eq!(after(badge("NumericBadge{9}, overlay: 9+ Elemente, Status Beschäftigt")), Some("Busy"));
        assert_eq!(after(badge("GlyphBadge{\"doNotDistrb\"}, overlay: Keine Elemente, Status Nicht stören")), Some("Do not disturb"));
        assert_eq!(after(badge("GlyphBadge{\"Unknown\"}, overlay: Keine Elemente, Status Unbekannt")), Some("Offline"));
        assert_eq!(after(badge("NoBadge")), Some("Available")); // back to the action
    }

    #[test]
    fn tail_follows_log_rotation() {
        let dir = env::temp_dir().join("presence-beacon-tail-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let line = |g: &str| format!("SetBadge Setting badge: GlyphBadge{{\"{g}\"}}, overlay: -, {g}\n");
        let (a, b) = (dir.join("MSTeams_1.log"), dir.join("MSTeams_2.log"));
        fs::write(&a, line("busy") + "SetBadge Setting badge: GlyphBadge{\"aw").unwrap(); // half-written line
        let mut t = Tail::default();
        assert_eq!(t.poll(&dir), Some(1));
        // Rest of the old file is still read although a newer one exists.
        fs::write(&a, line("busy") + &line("away")).unwrap();
        fs::write(&b, "startup\n").unwrap();
        assert_eq!(t.poll(&dir), Some(3));
        fs::write(&b, "startup\n".to_string() + &line("available")).unwrap();
        assert_eq!(t.poll(&dir), Some(0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn wildix_log_and_combined_status() {
        let line = |device: &str, show: &str| {
            format!(
                "15/12/2026 16:13:02.381527|00004|info |WebSocketServiceImpl.cpp:325     (server) recv [wss:8] <- 'https://app.wildix.com' (340): \
                 {{\"id\":\"1\",\"message\":\"M_HEADSET\",\"msgdata\":{{\"command\":\"setpresence\",\"presence\":{{\"extra\":{{\"call\":{{\"name\":\"\",\"number\":\"\"}},\
                 \"device-show\":\"{device}\",\"location\":{{\"address\":\"\",\"lat\":\"\",\"lng\":\"\"}}}},{show}\"status\":\"\",\"type\":\"available\",\"until\":\"\"}}}}}}\r\n"
            )
        };
        let log = env::temp_dir().join("presence-beacon-wildix-test.txt");
        let _ = fs::remove_file(&log);
        let mut w = Wildix::default();
        assert_eq!(w.poll(&log, true), None); // WIService not installed
        let mut text = String::from("drawing trayicon 5 with presence ''\r\n");
        for (device, show, want) in [
            ("registered", r#""show":"unavailable","#, OFFLINE),
            ("registered", "", 0),
            ("registered", r#""show":"available","#, 0),
            ("registered", r#""show":"away","#, 3),
            ("registered", r#""show":"dnd","#, 1),
            ("ringing", r#""show":"available","#, 0),
            ("talking", r#""show":"available","#, 1),
        ] {
            text += &line(device, show);
            fs::write(&log, &text).unwrap();
            assert_eq!(w.poll(&log, true), Some(want), "{device} {show}");
        }
        assert_eq!(w.poll(&log, true), Some(1)); // nothing new
        fs::write(&log, line("registered", r#""show":"away","#)).unwrap(); // log started over
        assert_eq!(w.poll(&log, true), Some(3));
        assert_eq!(w.poll(&log, false), None);
        assert_eq!(w.poll(&log, true), None); // the old status does not come back
        fs::remove_file(&log).unwrap();

        assert_eq!(combine(Some(0), Some(1)), Some(1)); // a Wildix call while Teams is free
        assert_eq!(combine(Some(3), Some(0)), Some(3));
        assert_eq!(combine(Some(OFFLINE), Some(0)), Some(0));
        assert_eq!(combine(Some(2), None), Some(2));
        assert_eq!(combine(None, None), None);
    }

    #[test]
    fn sync_copies_only_real_changes() {
        const TEAMS: usize = 0;
        const WILDIX: usize = 1;
        let mut s = Sync::default();
        // Two ticks with these statuses; returns what should be set, as if it had then been set.
        let mut after = |teams, wildix| {
            s.observe(teams, wildix);
            s.observe(teams, wildix);
            let want = s.want.take();
            if let Some((app, status)) = want {
                s.echo[app] = Some(status);
            }
            want
        };
        assert_eq!(after(None, Some(0)), None);
        assert_eq!(after(Some(3), Some(0)), None); // Teams was just started
        assert_eq!(after(Some(0), Some(0)), None);
        assert_eq!(after(Some(1), Some(0)), Some((WILDIX, 1)));
        assert_eq!(after(Some(1), Some(1)), None); // our own change arrives
        assert_eq!(after(Some(2), Some(1)), None); // Do not disturb is already Busy in Wildix
        assert_eq!(after(Some(2), Some(0)), Some((TEAMS, 0)));
        assert_eq!(after(Some(1), Some(0)), None); // Teams stays busy because of a meeting
        assert_eq!(after(Some(0), Some(0)), None);
        assert_eq!(after(Some(0), Some(OFFLINE)), None); // connection lost and back
        assert_eq!(after(Some(0), Some(0)), None);
        assert_eq!(after(Some(0), Some(3)), Some((TEAMS, 3)));
        assert_eq!(after(Some(0), Some(1)), Some((TEAMS, 1))); // changed again before Teams followed
        assert_eq!(after(Some(3), Some(1)), Some((WILDIX, 3)));
        assert_eq!(after(None, Some(1)), None);

        let mut s = Sync::default();
        s.observe(Some(0), Some(0));
        s.observe(Some(0), Some(0));
        s.observe(Some(3), Some(0)); // flickers for one tick
        s.observe(Some(0), Some(0));
        assert_eq!(s.want, None);
    }

    /// Needs Teams and Wildix: `cargo test -- --ignored --nocapture live_sync`. Syncs for 90 s; change a status meanwhile.
    #[test]
    #[ignore]
    fn live_sync() {
        let dir = |var: &str, path: &str| PathBuf::from(env::var_os(var).unwrap()).join(path);
        let (teams_logs, wildix_log) = (dir("LOCALAPPDATA", TEAMS_LOGS), dir("APPDATA", WILDIX_LOG));
        let (mut t, mut w, mut s, start) = (Tail::default(), Wildix::default(), Sync::default(), Instant::now());
        let mut last = (None, None);
        while start.elapsed() < Duration::from_secs(90) {
            let now = (t.poll(&teams_logs), w.poll(&wildix_log, true));
            if now != last {
                println!("{} Teams {:?}, Wildix {:?}", super::now(), now.0.map(|c| CATEGORIES[c]), now.1.map(|c| CATEGORIES[c]));
                last = now;
            }
            if let Some(line) = s.poll(now.0, now.1, true) {
                println!("{} {line}", super::now());
            }
            thread::sleep(Duration::from_secs(2));
        }
    }

    /// Needs Wildix Collaboration 7: `cargo test -- --ignored --nocapture live`.
    #[test]
    #[ignore]
    fn live_wildix_status() {
        let log = PathBuf::from(env::var_os("APPDATA").unwrap()).join(WILDIX_LOG);
        let status = Wildix::default().poll(&log, process_running(sync::WILDIX_EXE)).map(|c| CATEGORIES[c]);
        println!("Wildix: {status:?}");
        assert!(status.is_some());
    }

    #[test]
    fn release_info_and_hash() {
        let hash = sha256(b"abc");
        assert_eq!(hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(parse_release(&format!("1.10.0 {hash}\r\n")), Some(("1.10.0", hash.as_str())));
        assert_eq!(parse_release("<html>Not Found</html>"), None);
        assert_eq!(parse_release(&format!("../evil {hash}")), None);
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
        assert!(parse_version(VERSION).is_some());
    }

    /// Needs Teams: `cargo test -- --ignored --nocapture live`. Prints what the app would show right now.
    #[test]
    #[ignore]
    fn live_teams_status() {
        let dir = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(TEAMS_LOGS);
        let (mut t, start) = (Tail::default(), Instant::now());
        let status = t.poll(&dir).map(|c| CATEGORIES[c]);
        println!("{status:?} in {:?}; badge {:?}, action {:?}, labels {:?}", start.elapsed(), t.badge, t.action, t.labels);
        assert!(status.is_some());
    }

    #[test]
    fn settings_round_trip_and_colours() {
        let path = env::temp_dir().join("presence-beacon-test.ini");
        let s = Settings { colors: [5, 1, 4, 3, 8], brightness: 50, auto_update: false, sync: true };
        s.save(&path);
        assert_eq!(Settings::load(&path), s);
        fs::write(&path, "Brightness=33\nBusy=Pink\nAway=Cyan\njunk\n").unwrap();
        let loaded = Settings::load(&path);
        assert_eq!((loaded.brightness, loaded.colors[1], loaded.colors[3]), (100, 1, 6)); // invalid values ignored
        let _ = fs::remove_file(&path);

        assert_eq!(s.rgb(category("Busy")), [50, 0, 0]);
        assert_eq!(s.rgb(category("PresenceUnknown")), [0, 0, 0]);
        assert_eq!(s.rgb(LIGHT_OFF), [0, 0, 0]);
    }

    /// Needs a plugged-in light: `cargo test -- --ignored`. Shows blue for 3 s.
    #[test]
    #[ignore]
    fn hardware_write() {
        let api = hidapi::HidApi::new().unwrap();
        let d = api.device_list().find(|d| DEVICES.contains(&(d.vendor_id(), d.product_id()))).expect("no Busylight found");
        let dev = d.open_device(&api).unwrap();
        assert_eq!(dev.write(&command([0x10, 0, 0, 0, 100, 0, 0, 0])).unwrap(), 65);
        std::thread::sleep(std::time::Duration::from_secs(3));
    }

    #[test]
    fn command_layout_and_checksum() {
        let c = command([0x10, 0, 0, 100, 0, 0, 0, 0]);
        assert_eq!(c[0], 0); // report id
        assert_eq!(&c[1..9], &[0x10, 0, 0, 100, 0, 0, 0, 0]);
        assert_eq!(&c[60..63], &[0xFF; 3]);
        let sum = 0x10 + 100 + 3 * 0xFF;
        assert_eq!(u16::from_be_bytes([c[63], c[64]]), sum);
    }
}
