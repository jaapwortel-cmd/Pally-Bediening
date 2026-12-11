//! [C04] Read and control the screen with UI Automation, the way a screen reader does:
//! every control in a window, numbered; click, fill in, and choose menus by name or number.
//! UI Automation runs on its own thread. If a program stops responding, Pally Bediening does not wait forever:
//! after the time limit a new thread is started (the old one may stay stuck).

use crate::basis::kort;
use crate::computer::{self, Gegevens, Uitkomst};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

struct Staat {
    auto: IUIAutomation,
    genummerd: Vec<IUIAutomationElement>,
    venster: isize,
}

type Taak = Box<dyn FnOnce(&mut Staat) + Send>;
static WERKER: Mutex<Option<mpsc::Sender<Taak>>> = Mutex::new(None);
static NAMEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn werker() -> mpsc::Sender<Taak> {
    let mut g = WERKER.lock().unwrap();
    if let Some(s) = g.as_ref() {
        return s.clone();
    }
    let (tx, rx) = mpsc::channel::<Taak>();
    std::thread::Builder::new()
        .name("uia".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(auto) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
            let mut st = Staat { auto, genummerd: vec![], venster: 0 };
            while let Ok(taak) = rx.recv() {
                taak(&mut st);
            }
        })
        .expect("uia-draad");
    *g = Some(tx.clone());
    tx
}

/// Run something on the UIA thread, with a time limit.
fn met_limiet<T: Send + 'static>(seconden: u64, wat: &str, f: impl FnOnce(&mut Staat) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    let taak: Taak = Box::new(move |st| {
        let _ = tx.send(f(st));
    });
    if werker().send(taak).is_err() {
        *WERKER.lock().unwrap() = None;
        return Err(format!("{} failed: UI Automation is not available.", wat));
    }
    match rx.recv_timeout(Duration::from_secs(seconden)) {
        Ok(r) => r,
        Err(_) => {
            *WERKER.lock().unwrap() = None;
            NAMEN.lock().unwrap().clear();
            Err(format!("{} took longer than {} seconds; the program may not be responding. Use read_window again.", wat, seconden))
        }
    }
}

fn soort_naam(id: i32) -> &'static str {
    const N: [&str; 41] = [
        "Button", "Calendar", "CheckBox", "ComboBox", "Edit", "Hyperlink", "Image", "ListItem", "List", "Menu", "MenuBar", "MenuItem", "ProgressBar", "RadioButton",
        "ScrollBar", "Slider", "Spinner", "StatusBar", "Tab", "TabItem", "Text", "ToolBar", "ToolTip", "Tree", "TreeItem", "Custom", "Group", "Thumb", "DataGrid",
        "DataItem", "Document", "SplitButton", "Window", "Pane", "Header", "HeaderItem", "Table", "TitleBar", "Separator", "SemanticZoom", "AppBar",
    ];
    N.get((id - 50000).max(0) as usize).copied().unwrap_or("?")
}

unsafe fn naam(e: &IUIAutomationElement) -> String {
    e.CurrentName().map(|b| b.to_string()).unwrap_or_default()
}

unsafe fn soort(e: &IUIAutomationElement) -> i32 {
    e.CurrentControlType().map(|c| c.0).unwrap_or(0)
}

unsafe fn patroon<T: Interface>(e: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    e.GetCurrentPatternAs::<T>(id).ok()
}

unsafe fn waarde(e: &IUIAutomationElement) -> Option<String> {
    if let Some(p) = patroon::<IUIAutomationValuePattern>(e, UIA_ValuePatternId) {
        let v = p.CurrentValue().map(|b| b.to_string()).unwrap_or_default();
        return if v.is_empty() { None } else { Some(v) };
    }
    if let Some(p) = patroon::<IUIAutomationTextPattern>(e, UIA_TextPatternId) {
        let v = p.DocumentRange().and_then(|r| r.GetText(3000)).map(|b| b.to_string()).unwrap_or_default();
        return if v.is_empty() { None } else { Some(v) };
    }
    if let Some(p) = patroon::<IUIAutomationRangeValuePattern>(e, UIA_RangeValuePatternId) {
        return p.CurrentValue().ok().map(|v| format!("{}", v));
    }
    None
}

unsafe fn staat_tekst(e: &IUIAutomationElement) -> String {
    let mut d = vec![];
    if let Some(p) = patroon::<IUIAutomationTogglePattern>(e, UIA_TogglePatternId) {
        d.push(if p.CurrentToggleState().map(|s| s == ToggleState_On).unwrap_or(false) { "(checked)" } else { "(not checked)" });
    }
    if let Some(p) = patroon::<IUIAutomationSelectionItemPattern>(e, UIA_SelectionItemPatternId) {
        if p.CurrentIsSelected().map(|b| b.as_bool()).unwrap_or(false) {
            d.push("(selected)");
        }
    }
    if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(e, UIA_ExpandCollapsePatternId) {
        match p.CurrentExpandCollapseState() {
            Ok(s) if s == ExpandCollapseState_Expanded => d.push("(open)"),
            Ok(s) if s == ExpandCollapseState_Collapsed => d.push("(closed)"),
            _ => {}
        }
    }
    d.join(" ")
}

unsafe fn loop_boom(w: &IUIAutomationTreeWalker, e: &IUIAutomationElement, diepte: usize, s: &mut String, lijst: &mut Vec<IUIAutomationElement>) {
    if diepte > 14 || lijst.len() >= 600 {
        return;
    }
    let mut kind = w.GetFirstChildElement(e).ok();
    while let Some(k) = kind {
        if lijst.len() >= 600 {
            break;
        }
        let ct = soort(&k);
        let buiten = k.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false);
        if !buiten || ct == UIA_MenuItemControlTypeId.0 || ct == UIA_TabItemControlTypeId.0 {
            lijst.push(k.clone());
            s.push_str(&format!("{}[{}] {}", "  ".repeat(diepte), lijst.len(), soort_naam(ct)));
            let n = naam(&k);
            if !n.is_empty() {
                s.push_str(&format!(" \"{}\"", kort(&n, 150)));
            }
            if let Some(v) = waarde(&k) {
                s.push_str(&format!(" = \"{}\"", kort(&v, 400)));
            }
            if !k.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true) {
                s.push_str(" (disabled)");
            }
            if k.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false) {
                s.push_str(" (FOCUS)");
            }
            let st = staat_tekst(&k);
            if !st.is_empty() {
                s.push(' ');
                s.push_str(&st);
            }
            s.push('\n');
        }
        loop_boom(w, &k, diepte + 1, s, lijst);
        kind = w.GetNextSiblingElement(&k).ok();
    }
}

pub fn lees_venster(g: &Gegevens) -> Uitkomst {
    let h = computer::vind_venster(&g.s("window"), true)?;
    lees_hwnd(h)
}

pub fn lees_hwnd(h: HWND) -> Uitkomst {
    let tt = computer::titel(h);
    let pn = computer::proces_naam(computer::proces_van(h));
    let hv = h.0 as isize;
    met_limiet(25, "Reading the window", move |st| unsafe {
        let wortel = st.auto.ElementFromHandle(HWND(hv as _)).map_err(|e| e.to_string())?;
        let w = st.auto.ControlViewWalker().map_err(|e| e.to_string())?;
        let mut s = format!("Window \"{}\" ({})\n", tt, pn);
        let mut lijst = vec![];
        loop_boom(&w, &wortel, 0, &mut s, &mut lijst);
        *NAMEN.lock().unwrap() = lijst.iter().map(|e| naam(e)).collect();
        st.genummerd = lijst;
        st.venster = hv;
        if s.chars().count() > 14000 {
            s = s.chars().take(14000).collect::<String>() + "\n... (cut off; ask for a smaller part or use find_files/read_file)";
        }
        Ok(s)
    })
}

pub fn onderdeel_naam(g: &Gegevens) -> String {
    if g.heeft("id") {
        let n = g.i("id", 0);
        let nr = crate::basis::t("nummer ", "number ");
        if let Some(x) = NAMEN.lock().unwrap().get((n - 1).max(0) as usize).filter(|_| n >= 1) {
            return format!("\"{}\" ({}{})", x, nr, n);
        }
        return format!("{}{}", nr, n);
    }
    format!("\"{}\"", g.s("name"))
}

/// Clean up names: strip &, strip accelerator after a tab, strip ..., lowercase.
fn schoon(s: &str) -> String {
    let s = s.split('\t').next().unwrap_or("");
    s.replace('&', "").replace("...", "").replace('…', "").trim().to_lowercase()
}

fn score(n: &str, z: &str) -> i32 {
    if n.is_empty() || z.is_empty() {
        0
    } else if n == z {
        3
    } else if n.starts_with(z) {
        2
    } else if n.contains(z) {
        1
    } else {
        0
    }
}

unsafe fn zoek_op_naam(st: &Staat, wortel: &IUIAutomationElement, naam_z: &str, alleen: Option<&[i32]>) -> Result<Option<IUIAutomationElement>, String> {
    let cond = st.auto.CreateTrueCondition().map_err(|e| e.to_string())?;
    let alle = wortel.FindAll(TreeScope_Descendants, &cond).map_err(|e| e.to_string())?;
    let z = schoon(naam_z);
    let mut beste: (i32, Option<IUIAutomationElement>) = (0, None);
    for i in 0..alle.Length().unwrap_or(0) {
        let Ok(e) = alle.GetElement(i) else { continue };
        if !e.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true) {
            continue;
        }
        if let Some(soorten) = alleen {
            if !soorten.contains(&soort(&e)) {
                continue;
            }
        }
        let sc = score(&schoon(&naam(&e)), &z);
        if sc > beste.0 {
            beste = (sc, Some(e));
            if sc == 3 {
                break;
            }
        }
    }
    Ok(beste.1)
}

unsafe fn vind_onderdeel(st: &Staat, id: i64, naam_z: &str, h: HWND, venster_gegeven: bool) -> Result<IUIAutomationElement, String> {
    if id != 0 {
        if id < 1 || id as usize > st.genummerd.len() {
            return Err(format!("There is no control number {}. Use read_window first.", id));
        }
        if !venster_gegeven && st.venster != 0 && !windows::Win32::UI::WindowsAndMessaging::IsWindow(HWND(st.venster as _)).as_bool() {
            return Err("That window is gone. Use read_window again.".into());
        }
        return Ok(st.genummerd[id as usize - 1].clone());
    }
    if naam_z.trim().is_empty() {
        return Err("Give \"id\" (from read_window) or \"name\".".into());
    }
    let wortel = st.auto.ElementFromHandle(h).map_err(|e| e.to_string())?;
    zoek_op_naam(st, &wortel, naam_z, None)?.ok_or_else(|| format!("No control named \"{}\" found. Use read_window to see the controls.", naam_z))
}

/// Operate a control: press a button, toggle, select, open/close, otherwise use the mouse.
unsafe fn activeer(e: &IUIAutomationElement, h: HWND) -> Result<String, String> {
    if let Some(p) = patroon::<IUIAutomationInvokePattern>(e, UIA_InvokePatternId) {
        p.Invoke().map_err(|e| e.to_string())?;
        return Ok("pressed".into());
    }
    if let Some(p) = patroon::<IUIAutomationTogglePattern>(e, UIA_TogglePatternId) {
        p.Toggle().map_err(|e| e.to_string())?;
        let aan = p.CurrentToggleState().map(|s| s == ToggleState_On).unwrap_or(false);
        return Ok(format!("toggled, now {}", if aan { "checked" } else { "not checked" }));
    }
    if let Some(p) = patroon::<IUIAutomationSelectionItemPattern>(e, UIA_SelectionItemPatternId) {
        p.Select().map_err(|e| e.to_string())?;
        return Ok("selected".into());
    }
    if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(e, UIA_ExpandCollapsePatternId) {
        if p.CurrentExpandCollapseState().map(|s| s == ExpandCollapseState_Expanded).unwrap_or(false) {
            p.Collapse().map_err(|e| e.to_string())?;
            return Ok("closed".into());
        }
        p.Expand().map_err(|e| e.to_string())?;
        return Ok("opened".into());
    }
    // No pattern: then really click with the mouse, in the middle of the control.
    computer::zet_voor(h);
    let mut pt = POINT::default();
    let ok = e.GetClickablePoint(&mut pt).map(|b| b.as_bool()).unwrap_or(false);
    if !ok {
        let r = e.CurrentBoundingRectangle().map_err(|e| e.to_string())?;
        if r.right <= r.left {
            return Err(format!("\"{}\" cannot be clicked (not visible).", naam(e)));
        }
        pt = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    }
    computer::muisklik(pt.x, pt.y);
    Ok("clicked with the mouse".into())
}

pub fn klik(g: &Gegevens) -> Uitkomst {
    let h = computer::vind_venster(&g.s("window"), true)?;
    let (id, naam_z, gegeven) = (g.i("id", 0), g.s("name"), g.heeft("window"));
    let hv = h.0 as isize;
    let r = met_limiet(20, "Clicking", move |st| unsafe {
        let h = HWND(hv as _);
        let e = vind_onderdeel(st, id, &naam_z, h, gegeven)?;
        let n = naam(&e);
        let hoe = activeer(&e, h)?;
        Ok(format!("\"{}\" {}.", n, hoe))
    })?;
    std::thread::sleep(Duration::from_millis(500));
    Ok(format!("{} Window now in front: {}", r, computer::titel(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() })))
}

/// Fill in; returns true if SetValue succeeded, otherwise focus was set and typing is needed.
fn vul_in_nu(h: HWND, id: i64, naam_z: String, gegeven: bool, tekst: String) -> Result<(String, bool), String> {
    let hv = h.0 as isize;
    met_limiet(20, "Filling in", move |st| unsafe {
        let h = HWND(hv as _);
        let e = vind_onderdeel(st, id, &naam_z, h, gegeven)?;
        let n = naam(&e);
        if let Some(p) = patroon::<IUIAutomationValuePattern>(&e, UIA_ValuePatternId) {
            if !p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) && p.SetValue(&BSTR::from(tekst.as_str())).is_ok() {
                return Ok((n, true));
            }
        }
        let _ = e.SetFocus();
        Ok((n, false))
    })
}

pub fn vul_in(g: &Gegevens) -> Uitkomst {
    let h = computer::vind_venster(&g.s("window"), true)?;
    let tekst = g.s("text");
    let (n, gelukt) = vul_in_nu(h, g.i("id", 0), g.s("name"), g.heeft("window"), tekst.clone())?;
    if gelukt {
        return Ok(format!("Filled in \"{}\".", n));
    }
    // Otherwise: focus is already set; select all and type.
    computer::zet_voor(h);
    std::thread::sleep(Duration::from_millis(150));
    computer::druk_combinatie(&[0x11, b'A' as u16]);
    computer::typ_tekst(&tekst);
    Ok(format!("Typed into \"{}\".", n))
}

/// Read all items of a menu on the menu bar (for example Window in GoldWave), then close the menu again.
pub fn menu_regels(h: HWND, boven: &str) -> Result<Vec<String>, String> {
    menu_pad(h, &[boven.to_string()])?;
    std::thread::sleep(Duration::from_millis(300));
    let r = met_limiet(15, "Reading the menu", move |st| unsafe {
        let bureau = st.auto.GetRootElement().map_err(|e| e.to_string())?;
        let w = st.auto.ControlViewWalker().map_err(|e| e.to_string())?;
        let cond = st.auto.CreateTrueCondition().map_err(|e| e.to_string())?;
        let mut regels = vec![];
        let mut kind = w.GetFirstChildElement(&bureau).ok();
        while let Some(k) = kind {
            if soort(&k) == UIA_MenuControlTypeId.0 || k.CurrentClassName().map(|c| c.to_string() == "#32768").unwrap_or(false) {
                let alle = k.FindAll(TreeScope_Descendants, &cond).map_err(|e| e.to_string())?;
                for i in 0..alle.Length().unwrap_or(0) {
                    if let Ok(e) = alle.GetElement(i) {
                        if soort(&e) == UIA_MenuItemControlTypeId.0 {
                            regels.push(naam(&e));
                        }
                    }
                }
            }
            kind = w.GetNextSiblingElement(&k).ok();
        }
        Ok(regels)
    });
    computer::druk_combinatie(&[0x1B]);
    computer::druk_combinatie(&[0x1B]);
    r
}

/// In a drop-down list (combobox) by name, choose the item that contains `bevat`, for example "Save as type" -> "wav".
pub fn kies_in_lijst(h: HWND, namen: &[&str], bevat: &[&str]) -> Result<String, String> {
    let hv = h.0 as isize;
    let namen: Vec<String> = namen.iter().map(|s| s.to_string()).collect();
    let bevat: Vec<String> = bevat.iter().map(|s| s.to_lowercase()).collect();
    met_limiet(15, "Choosing from a list", move |st| unsafe {
        let h = HWND(hv as _);
        let mut lijst = None;
        for n in &namen {
            if let Ok(e) = vind_onderdeel(st, 0, n, h, true) {
                lijst = Some(e);
                break;
            }
        }
        let lijst = lijst.ok_or("list not found")?;
        if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(&lijst, UIA_ExpandCollapsePatternId) {
            let _ = p.Expand();
            std::thread::sleep(Duration::from_millis(300));
        }
        let cond = st.auto.CreateTrueCondition().map_err(|e| e.to_string())?;
        let alle = lijst.FindAll(TreeScope_Descendants, &cond).map_err(|e| e.to_string())?;
        for i in 0..alle.Length().unwrap_or(0) {
            let Ok(e) = alle.GetElement(i) else { continue };
            if soort(&e) != UIA_ListItemControlTypeId.0 {
                continue;
            }
            let n = naam(&e);
            let kl = n.to_lowercase();
            if bevat.iter().any(|b| kl.contains(b.as_str())) {
                if let Some(p) = patroon::<IUIAutomationSelectionItemPattern>(&e, UIA_SelectionItemPatternId) {
                    p.Select().map_err(|e| e.to_string())?;
                }
                if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(&lijst, UIA_ExpandCollapsePatternId) {
                    let _ = p.Collapse();
                }
                return Ok(n);
            }
        }
        if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(&lijst, UIA_ExpandCollapsePatternId) {
            let _ = p.Collapse();
        }
        Err("item not found".into())
    })
}

/// Read a field value by name (for example the end marker in GoldWave).
pub fn lees_veld(h: HWND, namen: &[&str]) -> Option<String> {
    for n in namen {
        let hv = h.0 as isize;
        let naam_z = n.to_string();
        let r = met_limiet(10, "Reading", move |st| unsafe {
            let h = HWND(hv as _);
            let e = vind_onderdeel(st, 0, &naam_z, h, true)?;
            let p = patroon::<IUIAutomationValuePattern>(&e, UIA_ValuePatternId).ok_or("no value")?;
            p.CurrentValue().map(|b| b.to_string()).map_err(|e| e.to_string())
        });
        if let Ok(w) = r {
            if !w.trim().is_empty() {
                return Some(w.trim().to_string());
            }
        }
    }
    None
}

/// Fill a field in a window by name (for GoldWave and dialogs). Tries the names in order.
pub fn vul_veld(h: HWND, namen: &[&str], tekst: &str) -> Result<String, String> {
    let mut laatste = String::new();
    for n in namen {
        match vul_in_nu(h, 0, n.to_string(), true, tekst.to_string()) {
            Ok((naam, true)) => return Ok(naam),
            Ok((naam, false)) => {
                computer::zet_voor(h);
                computer::druk_combinatie(&[0x11, b'A' as u16]);
                computer::typ_tekst(tekst);
                return Ok(naam);
            }
            Err(e) => laatste = e,
        }
    }
    Err(laatste)
}

/// Is the focus now in a password field? (For watch-along: never remember passwords.)
pub fn focus_is_wachtwoord() -> bool {
    met_limiet(2, "Checking the focus", |st| unsafe {
        let f = st.auto.GetFocusedElement().map_err(|e| e.to_string())?;
        Ok(f.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false))
    })
    .unwrap_or(false)
}

pub fn focus() -> String {
    let d = computer::doel();
    let mut uit = format!(
        "Active window: {}",
        match d {
            Some(h) => format!("\"{}\" ({})", computer::titel(h), computer::proces_naam(computer::proces_van(h))),
            None => "(none)".into(),
        }
    );
    let eigen = std::process::id() as i32;
    if let Ok(s) = met_limiet(10, "Reading the focus", move |st| unsafe {
        let f = st.auto.GetFocusedElement().map_err(|e| e.to_string())?;
        if f.CurrentProcessId().unwrap_or(0) == eigen {
            return Ok(String::new());
        }
        let w = waarde(&f).map(|w| format!(" = \"{}\"", kort(&w, 400))).unwrap_or_default();
        Ok(format!("\nFocus: {} \"{}\"{}", soort_naam(soort(&f)), naam(&f), w))
    }) {
        uit.push_str(&s);
    }
    uit
}

/// [C04] Choose a command from the menu bar by name: ["File", "Save As"], in any language.
pub fn menu(g: &Gegevens) -> Uitkomst {
    let mut stappen: Vec<String> = vec![];
    for deel in g.l("path") {
        for d in deel.split('>') {
            let d = d.trim();
            if !d.is_empty() {
                stappen.push(d.to_string());
            }
        }
    }
    if stappen.is_empty() {
        return Err("Give \"path\", like [\"File\", \"Save As\"].".into());
    }
    let h = computer::vind_venster(&g.s("window"), true)?;
    menu_pad(h, &stappen)
}

pub fn menu_pad(h: HWND, stappen: &[String]) -> Uitkomst {
    computer::zet_voor(h);
    let menu_soorten = [UIA_MenuItemControlTypeId.0];
    for (i, stap) in stappen.iter().enumerate() {
        let laatste = i + 1 == stappen.len();
        let hv = h.0 as isize;
        let stap2 = stap.clone();
        let r = met_limiet(15, "Choosing from the menu", move |st| unsafe {
            let h = HWND(hv as _);
            // First in the window itself, then in open menus (those are separate windows on the desktop).
            let mut e = None;
            if i > 0 {
                let bureau = st.auto.GetRootElement().map_err(|e| e.to_string())?;
                let w = st.auto.ControlViewWalker().map_err(|e| e.to_string())?;
                let mut kind = w.GetFirstChildElement(&bureau).ok();
                while let Some(k) = kind {
                    let ct = soort(&k);
                    if ct == UIA_MenuControlTypeId.0 || k.CurrentClassName().map(|c| c.to_string() == "#32768").unwrap_or(false) {
                        if let Some(x) = zoek_op_naam(st, &k, &stap2, Some(&menu_soorten))? {
                            e = Some(x);
                            break;
                        }
                    }
                    kind = w.GetNextSiblingElement(&k).ok();
                }
            }
            if e.is_none() {
                let wortel = st.auto.ElementFromHandle(h).map_err(|e| e.to_string())?;
                e = zoek_op_naam(st, &wortel, &stap2, Some(&menu_soorten))?;
            }
            let Some(e) = e else {
                return Err(format!("Menu item \"{}\" not found. Use read_window to see the menu names.", stap2));
            };
            let n = naam(&e);
            if !laatste {
                if let Some(p) = patroon::<IUIAutomationExpandCollapsePattern>(&e, UIA_ExpandCollapsePatternId) {
                    p.Expand().map_err(|e| e.to_string())?;
                    return Ok(n);
                }
            }
            if let Some(p) = patroon::<IUIAutomationInvokePattern>(&e, UIA_InvokePatternId) {
                p.Invoke().map_err(|e| e.to_string())?;
                return Ok(n);
            }
            activeer(&e, h).map(|_| n)
        });
        match r {
            Ok(_) => std::thread::sleep(Duration::from_millis(400)),
            Err(e) => {
                // Close the menu again so the program does not stay stuck in an open menu.
                computer::druk_combinatie(&[0x1B]);
                computer::druk_combinatie(&[0x1B]);
                return Err(e);
            }
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    Ok(format!(
        "Chose {}. Window now in front: {}",
        stappen.join(" > "),
        computer::titel(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() })
    ))
}
