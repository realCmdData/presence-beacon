//! Sets the status in Teams and Wildix by operating their own status menus through Windows UI Automation
//! (the accessibility interface). Neither app offers a local command for it, and this needs no sign-in.

use std::thread::sleep;
use std::time::Duration;

use windows::core::{w, BSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TEAMS_EXE: &str = "ms-teams.exe";
pub const WILDIX_EXE: &str = "Wildix Collaboration 7.exe";

const AVAILABLE: usize = 0;
const AWAY: usize = 3;

/// Wildix' label of the button that opens its status menu, in every language the app has.
const WILDIX_BUTTON: [&str; 11] = [
    "Set presence status",
    "Anwesenheitsstatus festlegen",
    "Définir le statut de présence",
    "Imposta lo stato della presenza",
    "Establecer estado de presencia",
    "Aanwezigheidsstatus instellen",
    "Määra kohaloleku staatus",
    "Aseta tavoitettavuustila",
    "Ange närvarostatus",
    "Sæt tilstedeværelsesstatus",
    "Angi tilstedeværelsesstatus",
];

type Elements = Vec<IUIAutomationElement>;

/// Sets Teams (or Wildix) to the category `status`: Available, Busy or Away.
pub fn set_status(teams: bool, status: usize) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(text)?;
        let windows = if teams { windows_of(TEAMS_EXE, w!("TeamsWebView")) } else { windows_of(WILDIX_EXE, w!("Chrome_WidgetWin_1")) };
        // Teams closed to the tray has no UI to operate, so show its main window minimized for the moment.
        let hidden = windows.iter().copied().find(|&h| teams && !IsWindowVisible(h).as_bool() && title(h).contains(" | "));
        if let Some(h) = hidden {
            let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
        }
        let above: Vec<_> = windows.iter().map(|&h| GetWindow(h, GW_HWNDPREV).ok()).collect();
        let front = GetForegroundWindow();
        let focus = if windows.contains(&front) { ui.GetFocusedElement().ok() } else { None };

        let roots: Elements = windows.iter().filter_map(|&h| ui.ElementFromHandle(h).ok()).collect();
        let result = if teams { set_teams(&ui, &roots, status) } else { set_wildix(&ui, &roots, status) };

        if let Some(focus) = focus {
            let _ = focus.SetFocus(); // the user is working in this app: back to where they were
        } else {
            // Opening and closing the Teams menu brings Teams to the front, shortly after the call returns.
            for _ in 0..10 {
                if let Some(i) = windows.iter().position(|&h| h == GetForegroundWindow()) {
                    give_back(front, windows[i], above[i]);
                }
                sleep(Duration::from_millis(50));
            }
        }
        if let Some(h) = hidden.filter(|&h| IsIconic(h).as_bool()) {
            let _ = ShowWindow(h, SW_HIDE);
        }
        result
    }
}

/// Reactivates `front` and puts `window` back below the window that was above it.
unsafe fn give_back(front: HWND, window: HWND, above: Option<HWND>) {
    // Windows lets only the process with the latest input change the foreground window; an empty mouse move counts.
    let nothing = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } };
    SendInput(&[nothing], size_of::<INPUT>() as i32);
    let _ = SetForegroundWindow(front);
    let _ = SetWindowPos(window, above, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
}

unsafe fn set_teams(ui: &IUIAutomation, windows: &Elements, status: usize) -> Result<(), String> {
    let id = |id: &str| ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from(id))).map_err(text);
    let button = id("idna-me-control-avatar-trigger")?;
    let in_menu = id("idna-me-control-set-status-message-trigger")?; // any fixed entry of the profile menu
    let reset = id("nova-me-control-set-availability-reset-status")?;
    let menu_of = |w: &IUIAutomationElement| {
        let menus = find(ui, w, UIA_MenuControlTypeId);
        menus.into_iter().find(|m| m.FindFirst(TreeScope_Descendants, &in_menu).is_ok())
    };

    // While a menu is open, Teams hides everything behind it, also the profile button.
    if let Some((window, menu)) = windows.iter().find_map(|w| Some((w, menu_of(w)?))) {
        return choose_in_teams(ui, window, &menu, &reset, status);
    }
    let (window, button) = retry(|| windows.iter().find_map(|w| Some((w, w.FindFirst(TreeScope_Descendants, &button).ok()?))))
        .ok_or("Teams profile button not found")?;
    let menu: IUIAutomationExpandCollapsePattern = button.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).map_err(text)?;
    expand(&button)?;
    let result = match retry(|| menu_of(window)) {
        Some(m) => choose_in_teams(ui, window, &m, &reset, status),
        None => Err("Teams profile menu not found".into()),
    };
    // Choosing a status leaves the menu open.
    result.and(menu.Collapse().map_err(|e| format!("Teams menu did not close: {e}")))
}

unsafe fn choose_in_teams(
    ui: &IUIAutomation,
    window: &IUIAutomationElement,
    menu: &IUIAutomationElement,
    reset: &IUIAutomationCondition,
    status: usize,
) -> Result<(), String> {
    // The first entry opens the status list.
    let entry = find(ui, menu, UIA_MenuItemControlTypeId).into_iter().next().ok_or("Teams status entry not found")?;
    expand(&entry)?;
    let reset = retry(|| window.FindFirst(TreeScope_Descendants, reset).ok()).ok_or("Teams status list not found")?;
    if status == AVAILABLE {
        // Back to automatic, so that Teams still reacts to meetings and to an idle PC.
        return click(&reset);
    }
    // Available, Busy, Do not disturb, Be right back, Appear away, Appear offline
    let options: Elements = find(ui, window, UIA_RadioButtonControlTypeId)
        .into_iter()
        .filter(|e| e.CurrentAriaRole().is_ok_and(|r| r == "menuitemradio"))
        .collect();
    if options.len() != 6 {
        return Err(format!("unexpected Teams status list ({} entries)", options.len()));
    }
    click(&options[if status == AWAY { 4 } else { 1 }])
}

unsafe fn set_wildix(ui: &IUIAutomation, windows: &Elements, status: usize) -> Result<(), String> {
    // Available, Away, Busy; custom statuses are in a menu of their own.
    let options = || {
        let menus = windows.iter().flat_map(|w| find(ui, w, UIA_MenuControlTypeId));
        menus.map(|m| find(ui, &m, UIA_MenuItemControlTypeId)).find(|items| items.len() == 3)
    };
    let items = match options() {
        Some(open) => open,
        None => {
            let label = |b: &IUIAutomationElement| b.CurrentName().is_ok_and(|n| WILDIX_BUTTON.contains(&n.to_string().as_str()));
            let button = retry(|| windows.iter().flat_map(|w| find(ui, w, UIA_ButtonControlTypeId)).find(label))
                .ok_or("Wildix status button not found")?;
            click(&button)?;
            retry(options).ok_or("Wildix status menu not found")?
        }
    };
    click(&items[match status {
        AVAILABLE => 0,
        AWAY => 1,
        _ => 2,
    }])
}

fn text(e: windows::core::Error) -> String {
    e.to_string()
}

/// Both apps build their UI, and its accessibility tree, only when asked; give them up to 4 s.
fn retry<T>(f: impl Fn() -> Option<T>) -> Option<T> {
    (0..40).find_map(|_| {
        let found = f();
        if found.is_none() {
            sleep(Duration::from_millis(100));
        }
        found
    })
}

unsafe fn find(ui: &IUIAutomation, root: &IUIAutomationElement, kind: UIA_CONTROLTYPE_ID) -> Elements {
    let found = ui
        .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
        .and_then(|c| root.FindAll(TreeScope_Descendants, &c));
    let Ok(found) = found else { return Vec::new() };
    (0..found.Length().unwrap_or(0)).filter_map(|i| found.GetElement(i).ok()).collect()
}

unsafe fn expand(e: &IUIAutomationElement) -> Result<(), String> {
    let p: IUIAutomationExpandCollapsePattern = e.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).map_err(text)?;
    if p.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded) {
        return Ok(());
    }
    p.Expand().map_err(text)
}

unsafe fn click(e: &IUIAutomationElement) -> Result<(), String> {
    e.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)
        .and_then(|p| p.DoDefaultAction())
        .map_err(text)
}

/// Top-level windows of `class` that belong to `exe`, also hidden ones.
unsafe fn windows_of(exe: &str, class: PCWSTR) -> Vec<HWND> {
    let (mut found, mut last) = (Vec::new(), None);
    while let Ok(h) = FindWindowExW(None, last, class, None) {
        if exe_name(h).is_some_and(|n| n.eq_ignore_ascii_case(exe)) {
            found.push(h);
        }
        last = Some(h);
    }
    found
}

unsafe fn title(h: HWND) -> String {
    let mut name = [0u16; 512];
    let len = GetWindowTextW(h, &mut name);
    String::from_utf16_lossy(&name[..len as usize])
}

unsafe fn exe_name(h: HWND) -> Option<String> {
    let mut pid = 0; // stays 0 for a null window
    GetWindowThreadProcessId(h, Some(&mut pid));
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let (mut path, mut len) = ([0u16; 1024], 1024);
    let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
    let _ = CloseHandle(process);
    ok.ok()?;
    String::from_utf16_lossy(&path[..len as usize]).rsplit('\\').next().map(String::from)
}
