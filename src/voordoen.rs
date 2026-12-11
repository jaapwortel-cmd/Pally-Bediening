//! [V01-V06] Show and repeat (Jaap, 7 Dec 2026): the program watches how you do something (keys, program, window),
//! you remove mistakes (Ctrl+Alt+Backspace, say "foutje", or later in the list), and then the program repeats it quickly.
//! Passwords are never remembered. Everything is stored encrypted (DPAPI) in voorgedaan.dat; never in the log.

use crate::basis::{self, t};
use crate::computer::{self, Actie, Risico, Uitkomst};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyboardLayout, ToUnicodeEx};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Stuk {
    pub naam: String,
    pub gemaakt: String,
    pub stappen: Vec<Value>,
}

struct Opname {
    stappen: Vec<Value>,
    laatste_venster: isize,
    wachtwoord: bool,
}

static OPNAME: Mutex<Option<Opname>> = Mutex::new(None);
static BEZIG: AtomicBool = AtomicBool::new(false);
static HAAK_DRAAD: AtomicU32 = AtomicU32::new(0);
static ZENDER: OnceLock<Mutex<Option<mpsc::Sender<Toets>>>> = OnceLock::new();

#[derive(Clone, Copy)]
struct Toets {
    vk: u32,
    scan: u32,
    voor: isize,
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    caps: bool,
}

fn melder() -> &'static Mutex<Option<Box<dyn Fn(String) + Send>>> {
    static M: OnceLock<Mutex<Option<Box<dyn Fn(String) + Send>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(None))
}

/// What the main window announces (status line + screen reader).
pub fn zet_melder(f: impl Fn(String) + Send + 'static) {
    *melder().lock().unwrap() = Some(Box::new(f));
}

fn zeg(s: String) {
    if let Some(f) = melder().lock().unwrap().as_ref() {
        f(s);
    }
}

pub fn bezig() -> bool {
    BEZIG.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- [V01] watching

unsafe extern "system" fn haak(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && (wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN) {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        // Ignore keys we injected ourselves (and keys sent by other programs).
        if k.flags.0 & LLKHF_INJECTED.0 == 0 {
            let neer = |vk: i32| (GetAsyncKeyState(vk) as u16 & 0x8000) != 0;
            let t = Toets {
                vk: k.vkCode,
                scan: k.scanCode,
                voor: GetForegroundWindow().0 as isize,
                ctrl: neer(0x11),
                alt: neer(0x12) || k.flags.0 & LLKHF_ALTDOWN.0 != 0,
                shift: neer(0x10),
                win: neer(0x5B) || neer(0x5C),
                caps: (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x14) & 1) != 0,
            };
            if let Some(z) = ZENDER.get().and_then(|z| z.lock().ok()).and_then(|z| z.clone()) {
                let _ = z.send(t);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

/// Start watching.
pub fn start() -> Result<String, String> {
    if bezig() {
        return Ok(t("Ik kijk al mee.", "I am already watching."));
    }
    let (tx, rx) = mpsc::channel::<Toets>();
    *ZENDER.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(tx);
    *OPNAME.lock().unwrap() = Some(Opname { stappen: vec![], laatste_venster: 0, wachtwoord: false });
    BEZIG.store(true, Ordering::SeqCst);
    // The hook needs its own thread with a message loop.
    let (klaar_tx, klaar_rx) = mpsc::channel::<bool>();
    std::thread::spawn(move || unsafe {
        HAAK_DRAAD.store(windows::Win32::System::Threading::GetCurrentThreadId(), Ordering::SeqCst);
        let inst: windows::Win32::Foundation::HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default().into();
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(haak), inst, 0);
        let _ = klaar_tx.send(h.is_ok());
        let Ok(h) = h else { return };
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = UnhookWindowsHookEx(h);
    });
    if !klaar_rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false) {
        BEZIG.store(false, Ordering::SeqCst);
        *OPNAME.lock().unwrap() = None;
        basis::schrijf("Watching: the keyboard hook failed.");
        return Err(t("Meekijken lukt niet: Windows staat het niet toe.", "Watching does not work: Windows does not allow it."));
    }
    std::thread::spawn(move || {
        for k in rx {
            verwerk(k);
        }
    });
    basis::schrijf("Watching started (keys are not written to the log).");
    Ok(t(
        "Ik kijk mee. Doe het maar voor. Foutje? Druk Control Alt Backspace of zeg foutje. Klaar? Druk Control Alt K.",
        "I am watching. Go ahead and show me. A mistake? Press Control Alt Backspace or say mistake. Done? Press Control Alt K.",
    ))
}

/// Stop watching; returns the steps.
pub fn stop() -> Vec<Value> {
    BEZIG.store(false, Ordering::SeqCst);
    let d = HAAK_DRAAD.swap(0, Ordering::SeqCst);
    if d != 0 {
        unsafe {
            let _ = PostThreadMessageW(d, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    if let Some(z) = ZENDER.get() {
        *z.lock().unwrap() = None;
    }
    std::thread::sleep(Duration::from_millis(150));
    let o = OPNAME.lock().unwrap().take();
    basis::schrijf("Watching stopped.");
    let mut stappen = o.map(|o| o.stappen).unwrap_or_default();
    // A trailing window step with nothing after it is useless.
    while stappen.last().is_some_and(|s| s.get("window").is_some()) {
        stappen.pop();
    }
    stappen
}

/// [V02] Mistake: remove the last step (window steps do not count).
pub fn foutje() -> String {
    let mut o = OPNAME.lock().unwrap();
    let Some(o) = o.as_mut() else {
        return t("Ik kijk nu niet mee.", "I am not watching now.");
    };
    while o.stappen.last().is_some_and(|s| s.get("window").is_some()) {
        o.stappen.pop();
    }
    match o.stappen.pop() {
        Some(s) => {
            while o.stappen.last().is_some_and(|s| s.get("window").is_some()) {
                o.stappen.pop();
            }
            o.laatste_venster = 0;
            format!("{}{}", t("Weggehaald: ", "Removed: "), beschrijf_stap(&s))
        }
        None => t("Er is nog geen stap om weg te halen.", "There is no step to remove yet."),
    }
}

fn wachtwoord_vak(voor: HWND) -> bool {
    unsafe {
        let draad = GetWindowThreadProcessId(voor, None);
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(draad, &mut info).is_ok() && !info.hwndFocus.0.is_null() {
            let stijl = GetWindowLongW(info.hwndFocus, GWL_STYLE) as u32;
            if stijl & 0x20 != 0 && computer::klasse(info.hwndFocus).to_lowercase().contains("edit") {
                return true;
            }
        }
    }
    crate::uia::focus_is_wachtwoord()
}

fn toets_tekst(vk: u32) -> Option<String> {
    Some(match vk {
        0x0D => "enter".into(),
        0x09 => "tab".into(),
        0x1B => "esc".into(),
        0x20 => "space".into(),
        0x08 => "backspace".into(),
        0x2E => "delete".into(),
        0x2D => "insert".into(),
        0x24 => "home".into(),
        0x23 => "end".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0x26 => "up".into(),
        0x28 => "down".into(),
        0x25 => "left".into(),
        0x27 => "right".into(),
        0x5D => "apps".into(),
        0x13 => "pause".into(),
        0xBB => "plus".into(),
        0xBD => "minus".into(),
        0xBC => "comma".into(),
        0xBE => "period".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xDC => "backslash".into(),
        0xBF => "slash".into(),
        0xBA => "semicolon".into(),
        0xDE => "quote".into(),
        0xC0 => "backquote".into(),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_ascii_lowercase().to_string(),
        0x60..=0x69 => ((b'0' + (vk - 0x60) as u8) as char).to_string(),
        0x70..=0x87 => format!("f{}", vk - 0x6F),
        _ => return None,
    })
}

fn verwerk(k: Toets) {
    // Modifier-only keys are not a step.
    if matches!(k.vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x14 | 0x90 | 0x91) {
        return;
    }
    let voor = HWND(k.voor as _);
    if voor.0.is_null() || computer::is_eigen(voor) {
        return;
    }
    // Our own shortcuts (Ctrl+Alt+K, Ctrl+Alt+Backspace, Ctrl+Alt+Escape, Ctrl+Alt+P) do not belong here.
    if k.ctrl && k.alt && matches!(k.vk, 0x4B | 0x08 | 0x1B | 0x50) {
        return;
    }
    let ww = !k.ctrl && !k.alt && !k.win && wachtwoord_vak(voor);
    let mut g = OPNAME.lock().unwrap();
    let Some(o) = g.as_mut() else { return };
    // Different window: a step "wait for this window".
    if o.laatste_venster != k.voor {
        o.laatste_venster = k.voor;
        let st = json!({"window": {"program": computer::proces_naam(computer::proces_van(voor)), "title": computer::titel(voor)}});
        if o.stappen.last().is_some_and(|s| s.get("window").is_some()) {
            o.stappen.pop();
        }
        o.stappen.push(st);
    }
    if ww {
        // Never remember a password: only a place where the user must type it themselves.
        if !o.wachtwoord || !o.stappen.last().is_some_and(|s| s.get("password").is_some()) {
            o.stappen.push(json!({"password": true}));
            o.wachtwoord = true;
            drop(g);
            zeg(t("Dit is een wachtwoordvak: dat onthoud ik niet.", "This is a password field: I do not remember that."));
        }
        return;
    }
    o.wachtwoord = false;
    let gewone_letter = !k.ctrl && !k.alt && !k.win;
    // Control Z: the previous step was apparently wrong, so remove it (and Ctrl+Z itself too).
    if k.ctrl && !k.alt && !k.shift && k.vk == 0x5A {
        if let Some(i) = o.stappen.iter().rposition(|s| s.get("window").is_none()) {
            let weg = o.stappen.remove(i);
            drop(g);
            zeg(format!("{}{}", t("Ongedaan, weggehaald: ", "Undone, removed: "), beschrijf_stap(&weg)));
        }
        return;
    }
    // Backspace after typed text: remove the character.
    if gewone_letter && k.vk == 0x08 {
        if let Some(Value::String(s)) = o.stappen.last_mut().and_then(|s| s.get_mut("text")) {
            s.pop();
            if s.is_empty() {
                o.stappen.pop();
            }
            return;
        }
    }
    if gewone_letter && !matches!(k.vk, 0x08 | 0x09 | 0x0D | 0x1B) {
        if let Some(c) = teken(&k, voor) {
            if let Some(Value::String(s)) = o.stappen.last_mut().and_then(|s| s.get_mut("text")) {
                s.push_str(&c);
            } else {
                o.stappen.push(json!({"text": c}));
            }
            return;
        }
    }
    let Some(naam) = toets_tekst(k.vk) else { return };
    let mut combi = vec![];
    if k.ctrl {
        combi.push("ctrl".to_string());
    }
    if k.alt {
        combi.push("alt".into());
    }
    if k.shift {
        combi.push("shift".into());
    }
    if k.win {
        combi.push("win".into());
    }
    combi.push(naam);
    let keys = combi.join("+");
    if let Some(l) = o.stappen.last_mut() {
        if l.get("keys").and_then(|x| x.as_str()) == Some(keys.as_str()) {
            let n = l.get("times").and_then(|x| x.as_u64()).unwrap_or(1) + 1;
            l["times"] = json!(n);
            return;
        }
    }
    o.stappen.push(json!({"keys": keys}));
}

/// The character for a key (with Shift and Caps Lock), without changing the keyboard state.
fn teken(k: &Toets, voor: HWND) -> Option<String> {
    unsafe {
        let mut staat = [0u8; 256];
        if k.shift {
            staat[0x10] = 0x80;
        }
        if k.caps {
            staat[0x14] = 0x01;
        }
        let draad = GetWindowThreadProcessId(voor, None);
        let hkl = GetKeyboardLayout(draad);
        let mut buf = [0u16; 8];
        let n = ToUnicodeEx(k.vk, k.scan, &staat, &mut buf, 4, hkl);
        if n <= 0 {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n as usize]);
        if s.chars().all(|c| !c.is_control()) {
            Some(s)
        } else {
            None
        }
    }
}

pub fn beschrijf_stap(s: &Value) -> String {
    if let Some(w) = s.get("window") {
        let titel = w.get("title").and_then(|x| x.as_str()).unwrap_or("");
        let prog = w.get("program").and_then(|x| x.as_str()).unwrap_or("");
        return format!("{}{} ({})", t("Venster: ", "Window: "), titel, prog);
    }
    if let Some(k) = s.get("keys").and_then(|x| x.as_str()) {
        let n = s.get("times").and_then(|x| x.as_u64()).unwrap_or(1);
        let naam = k.replace("ctrl", "Control").replace("alt", "Alt").replace("shift", "Shift").replace('+', " ");
        return if n > 1 { format!("{} {}{}", n, t("keer ", "times "), naam) } else { format!("{}{}", t("Toets: ", "Key: "), naam) };
    }
    if let Some(x) = s.get("text").and_then(|x| x.as_str()) {
        return format!("{}\"{}\"", t("Typt: ", "Types: "), x);
    }
    if s.get("password").is_some() {
        return t("Hier typ je zelf je wachtwoord (niet onthouden)", "Here you type your password yourself (not remembered)");
    }
    s.to_string()
}

// ---------------------------------------------------------------- [V03] saving

fn pad() -> std::path::PathBuf {
    basis::eigen_map().join("voorgedaan.dat")
}

pub fn alle() -> Vec<Stuk> {
    std::fs::read(pad())
        .ok()
        .and_then(|d| basis::ontsleutel(&d))
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or_default()
}

fn bewaar_alle(l: &[Stuk]) -> Result<(), String> {
    let d = serde_json::to_vec(l).map_err(|e| e.to_string())?;
    let v = basis::versleutel(&d).ok_or("versleutelen lukte niet")?;
    std::fs::write(pad(), v).map_err(|e| e.to_string())
}

pub fn bewaar(naam: &str, stappen: Vec<Value>) -> Result<(), String> {
    let naam = naam.trim();
    if naam.is_empty() {
        return Err(t("Geef het een naam.", "Give it a name."));
    }
    if stappen.is_empty() {
        return Err(t("Er zijn geen stappen om te bewaren.", "There are no steps to save."));
    }
    let mut l = alle();
    l.retain(|s| !s.naam.eq_ignore_ascii_case(naam));
    l.push(Stuk { naam: naam.to_string(), gemaakt: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(), stappen });
    l.sort_by_key(|s| s.naam.to_lowercase());
    bewaar_alle(&l)
}

pub fn verwijder(naam: &str) -> Result<(), String> {
    let mut l = alle();
    l.retain(|s| !s.naam.eq_ignore_ascii_case(naam));
    bewaar_alle(&l)
}

fn zoek(naam: &str) -> Option<Stuk> {
    let l = alle();
    let n = naam.trim().to_lowercase();
    l.iter().find(|s| s.naam.to_lowercase() == n).or_else(|| l.iter().find(|s| s.naam.to_lowercase().contains(&n))).cloned()
}

// ---------------------------------------------------------------- [V04] repeating

/// Wait until the step's window is in front (or bring it forward). Prefer the same title; after a short wait
/// another window of the same program is also fine (for example a different file name in the title).
fn naar_venster(w: &Value) -> Result<(), String> {
    let prog = w.get("program").and_then(|x| x.as_str()).unwrap_or("").to_lowercase();
    let titel = w.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let begin = Instant::now();
    let van_prog = |h: HWND| computer::proces_naam(computer::proces_van(h)).to_lowercase() == prog;
    loop {
        let v = unsafe { GetForegroundWindow() };
        if van_prog(v) && (computer::titel(v) == titel || begin.elapsed() > Duration::from_millis(1500)) {
            return Ok(());
        }
        if begin.elapsed() > Duration::from_millis(400) {
            let vensters: Vec<HWND> = computer::alle_vensters().into_iter().filter(|&h| van_prog(h)).collect();
            if let Some(&h) = vensters.iter().find(|&&h| computer::titel(h) == titel).or(if begin.elapsed() > Duration::from_millis(1500) { vensters.first() } else { None }) {
                computer::zet_voor(h);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        if begin.elapsed() > Duration::from_secs(15) {
            return Err(format!("The window \"{}\" ({}) did not appear.", titel, prog));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn nadoen(naam: &str, vervang: &serde_json::Map<String, Value>, stop: &dyn Fn() -> bool) -> Uitkomst {
    if bezig() {
        return Err("The program is watching the user right now; stop watching first.".into());
    }
    let Some(stuk) = zoek(naam) else {
        let namen: Vec<String> = alle().into_iter().map(|s| s.naam).collect();
        return Err(format!("There is nothing shown under the name \"{}\". Known: {}", naam, if namen.is_empty() { "(none yet)".into() } else { namen.join(", ") }));
    };
    basis::schrijf(&format!("Repeating: {} ({} steps)", stuk.naam, stuk.stappen.len()));
    for (i, s) in stuk.stappen.iter().enumerate() {
        if stop() {
            return Err(format!("Stopped at step {} of {}.", i + 1, stuk.stappen.len()));
        }
        let r: Result<(), String> = if let Some(w) = s.get("window") {
            naar_venster(w)
        } else if let Some(k) = s.get("keys").and_then(|x| x.as_str()) {
            let n = s.get("times").and_then(|x| x.as_u64()).unwrap_or(1).min(500);
            let mut r = Ok(());
            for _ in 0..n {
                r = computer::druk(k);
                if r.is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
            std::thread::sleep(Duration::from_millis(60));
            r
        } else if let Some(x) = s.get("text").and_then(|x| x.as_str()) {
            let mut tekst = x.to_string();
            for (oud, nieuw) in vervang {
                if let Some(n) = nieuw.as_str() {
                    tekst = tekst.replace(oud.as_str(), n);
                }
            }
            computer::typ_tekst(&tekst);
            std::thread::sleep(Duration::from_millis(60));
            Ok(())
        } else if s.get("password").is_some() {
            Err("Here the user must type a password; the program never remembers passwords. Tell the user to type it and then continue by hand.".into())
        } else {
            Ok(())
        };
        if let Err(e) = r {
            return Err(format!("Stopped at step {} of {} ({}): {}", i + 1, stuk.stappen.len(), beschrijf_stap(s), e));
        }
    }
    Ok(format!("Done: \"{}\", {} steps.", stuk.naam, stuk.stappen.len()))
}

// ---------------------------------------------------------------- [V05] actions for Pally and MCP

fn noodstop() -> bool {
    crate::mcp::noodstop_actief()
}

pub fn voeg(l: &mut Vec<Actie>) {
    l.push(Actie {
        naam: "watch_user",
        uitleg: "Watch how the user does something, to repeat it later (the user's keys, programs and windows; passwords are never kept). {\"do\": \"start\" | \"mistake\" (remove the last step, when the user says it was a mistake) | \"stop\" (with \"name\": save it under that name; without a name the user gets the list of steps to check)}. Use this when the user says 'watch me', 'kijk mee', 'foutje', 'dat was fout', 'klaar met voordoen'.",
        risico: Risico::Wijzigen,
        beschrijf: |g| match g.s("do").to_lowercase().as_str() {
            "start" => t("meekijken hoe jij het doet", "watch how you do it"),
            "mistake" => t("de laatste stap weghalen (foutje)", "remove the last step (mistake)"),
            _ => t("stoppen met meekijken", "stop watching") + &if g.s("name").is_empty() { String::new() } else { format!(": {}", g.s("name")) },
        },
        doe: |g| match g.s("do").to_lowercase().as_str() {
            "start" => start(),
            "mistake" => Ok(foutje()),
            "stop" => {
                if !bezig() {
                    return Err("The program is not watching.".into());
                }
                let naam = g.s("name");
                if naam.trim().is_empty() {
                    crate::hoofd::stop_meekijken();
                    return Ok("Stopped watching. The user now sees the list of steps, can remove wrong steps and give it a name.".into());
                }
                let st = stop();
                let n = st.len();
                bewaar(&naam, st)?;
                Ok(format!("Saved \"{}\" with {} steps.", naam, n))
            }
            _ => Err("Give do: start, mistake or stop.".into()),
        },
    });
    l.push(Actie {
        naam: "list_shown",
        uitleg: "List what the user showed (recorded with watch_user), with all steps. {\"name\": optional}",
        risico: Risico::Lezen,
        beschrijf: |_| t("kijken wat je hebt voorgedaan", "see what you showed"),
        doe: |g| {
            let l = alle();
            if l.is_empty() {
                return Ok("Nothing shown yet.".into());
            }
            let n = g.s("name").to_lowercase();
            Ok(l.iter()
                .filter(|s| n.is_empty() || s.naam.to_lowercase().contains(&n))
                .map(|s| format!("\"{}\" ({}):\n{}", s.naam, s.gemaakt, s.stappen.iter().enumerate().map(|(i, x)| format!("  {}. {}", i + 1, beschrijf_stap(x))).collect::<Vec<_>>().join("\n")))
                .collect::<Vec<_>>()
                .join("\n\n"))
        },
    });
    l.push(Actie {
        naam: "repeat_shown",
        uitleg: "Repeat, fast, what the user showed before (see list_shown). {\"name\": the name, \"replace\": optional object {\"old text\": \"new text\"} to change typed text, like another file name}",
        risico: Risico::Wijzigen,
        beschrijf: |g| t("nadoen: ", "repeat: ") + &g.s("name"),
        doe: |g| {
            let leeg = serde_json::Map::new();
            let v = match g.0.get("replace") {
                Some(Value::Object(m)) => m.clone(),
                _ => leeg,
            };
            nadoen(&g.s("name"), &v, &noodstop)
        },
    });
}
