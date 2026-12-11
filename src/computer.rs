//! Control the computer.
//! [C01] The actions Pally may give, with their risk:
//!       Read       = look only (windows, screen, read files, system)
//!       Change     = do something (start a program, type, click, write files)
//!       Dangerous  = PowerShell commands, shut down, restart, sign out
//! [C02] Windows: list, bring to front, close, minimize and maximize
//! [C03] Keys and typing (SendInput); click, fill in and menus via UI Automation (uia.rs)
//! [C05] Programs (all Start menu apps, including Store apps) and websites (always Firefox, never Edge)
//! [C06] Files and folders (delete goes to the Recycle Bin), including cloud service folders
//!       (Dropbox, pCloud, OneDrive, Google Drive, iCloud, Box)
//! [C07] Sound, media, clipboard, system, PowerShell and power on/off
//! The program runs as administrator (like Dragon), so it can also control windows of other administrator programs.
//! Only the secure User Account Control (UAC) screen and the lock screen cannot be controlled by any program.

use crate::basis::{kort, t};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- [C01] actions

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Risico {
    Lezen = 0,
    Wijzigen = 1,
    Gevaarlijk = 2,
}

/// The data for an action (from Pally's JSON).
#[derive(Clone, Default)]
pub struct Gegevens(pub serde_json::Map<String, Value>);

impl Gegevens {
    pub fn s(&self, naam: &str) -> String {
        match self.0.get(naam) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => v.to_string(),
        }
    }
    pub fn s_of(&self, naam: &str, standaard: &str) -> String {
        let s = self.s(naam);
        if s.is_empty() { standaard.to_string() } else { s }
    }
    pub fn i(&self, naam: &str, standaard: i64) -> i64 {
        match self.0.get(naam) {
            Some(Value::Number(n)) => n.as_i64().or(n.as_f64().map(|f| f as i64)).unwrap_or(standaard),
            Some(Value::String(s)) => s.trim().parse().unwrap_or(standaard),
            _ => standaard,
        }
    }
    pub fn f(&self, naam: &str) -> Option<f64> {
        match self.0.get(naam) {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.trim().replace(',', ".").parse().ok(),
            _ => None,
        }
    }
    pub fn b(&self, naam: &str) -> bool {
        match self.0.get(naam) {
            Some(Value::Bool(b)) => *b,
            Some(v) => matches!(Gegevens::waarde(v).to_lowercase().as_str(), "true" | "1" | "yes" | "ja"),
            None => false,
        }
    }
    fn waarde(v: &Value) -> String {
        match v {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        }
    }
    pub fn heeft(&self, naam: &str) -> bool {
        !self.s(naam).is_empty()
    }
    /// A list (["a", "b"]), or one text with semicolons or line breaks between items.
    pub fn l(&self, naam: &str) -> Vec<String> {
        match self.0.get(naam) {
            Some(Value::Array(a)) => a.iter().filter(|v| !v.is_null()).map(Gegevens::waarde).collect(),
            Some(Value::Null) | None => vec![],
            Some(v) => Gegevens::waarde(v).split(['\n', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        }
    }
    pub fn ruw(&self, naam: &str) -> Option<&Value> {
        self.0.get(naam)
    }
}

/// The result for Pally. Err = an error that Pally must hear.
pub type Uitkomst = Result<String, String>;

pub struct Actie {
    /// for Pally, for example "open_program"
    pub naam: &'static str,
    /// for Pally (English), with the data
    pub uitleg: &'static str,
    pub risico: Risico,
    /// for you, in your own language
    pub beschrijf: fn(&Gegevens) -> String,
    pub doe: fn(&Gegevens) -> Uitkomst,
}

pub fn alle() -> &'static Vec<Actie> {
    static A: OnceLock<Vec<Actie>> = OnceLock::new();
    A.get_or_init(maak)
}

pub fn zoek(naam: &str) -> Option<&'static Actie> {
    alle().iter().find(|a| a.naam.eq_ignore_ascii_case(naam.trim()))
}

fn maak() -> Vec<Actie> {
    use Risico::*;
    let mut l: Vec<Actie> = vec![
        // ----- Look -----
        Actie { naam: "list_windows", uitleg: "List all open windows (title and program).", risico: Lezen,
            beschrijf: |_| t("Kijken welke vensters er open zijn", "See which windows are open"), doe: |_| Ok(vensters()) },
        Actie { naam: "read_window", uitleg: "Read all controls of a window, numbered, with their values (like a screen reader). {\"window\": optional part of the title or program name; default the window the user was last in}. Use the numbers with click and set_field.", risico: Lezen,
            beschrijf: |g| t("Het venster lezen: ", "Read the window: ") + &venster_naam(g), doe: crate::uia::lees_venster },
        Actie { naam: "read_focus", uitleg: "Tell which window and which control have the keyboard focus right now.", risico: Lezen,
            beschrijf: |_| t("Kijken waar de focus staat", "See where the focus is"), doe: |_| Ok(crate::uia::focus()) },
        Actie { naam: "list_programs", uitleg: "List the installed programs and apps (Start menu). {\"filter\": optional part of the name}", risico: Lezen,
            beschrijf: |_| t("Kijken welke programma's er zijn", "See which programs are installed"), doe: |g| programmas(&g.s("filter")) },
        Actie { naam: "list_files", uitleg: "List a folder. {\"folder\": path, \"pattern\": optional, like *.docx}", risico: Lezen,
            beschrijf: |g| t("De map bekijken: ", "Look in the folder: ") + &g.s("folder"), doe: |g| bestanden(&g.s("folder"), &g.s_of("pattern", "*")) },
        Actie { naam: "find_files", uitleg: "Search files by name, including subfolders. {\"folder\": where to start, \"name\": part of the file name}", risico: Lezen,
            beschrijf: |g| t("Bestanden zoeken met ", "Search files named ") + &g.s("name") + &t(" in ", " in ") + &g.s("folder"), doe: |g| zoek_bestanden(&g.s("folder"), &g.s("name")) },
        Actie { naam: "read_file", uitleg: "Read a text file, Word document (.docx), Excel workbook (.xlsx), OpenDocument (.odt), RTF or PDF. For long files read part of it: {\"path\": file, \"offset\": optional first line (0 = start, negative = from the end, like -20 for the last 20 lines), \"length\": optional number of lines}", risico: Lezen,
            beschrijf: |g| t("Het bestand lezen: ", "Read the file: ") + &g.s("path"), doe: |g| crate::commander::lees_bestand(&g.s("path"), g.i("offset", 0), g.i("length", 0)) },
        Actie { naam: "system_info", uitleg: "Date, time, Windows version, battery, memory, disks and the active window.", risico: Lezen,
            beschrijf: |_| t("Gegevens van de computer bekijken", "Look at computer information"), doe: |_| Ok(systeem()) },
        Actie { naam: "read_clipboard", uitleg: "Read the text on the clipboard.", risico: Lezen,
            beschrijf: |_| t("Het klembord lezen", "Read the clipboard"), doe: |_| Ok(lees_klembord().map(|s| if s.chars().count() > 20000 { kort(&s, 20000) } else { s }).unwrap_or_else(|| "There is no text on the clipboard.".into())) },
        Actie { naam: "wait", uitleg: "Wait a number of seconds (max 30), for example after starting a program. {\"seconds\": number}", risico: Lezen,
            beschrijf: |_| t("Even wachten", "Wait a moment"), doe: |g| { let s = g.i("seconds", 2).clamp(1, 30); std::thread::sleep(Duration::from_secs(s as u64)); Ok(format!("Waited {} s.", s)) } },

        // ----- Do -----
        Actie { naam: "open_program", uitleg: "Start a program or app by name (as in the Start menu, like Word, Excel, GoldWave), or a command like notepad, calc or ms-settings:display. {\"name\": name, \"arguments\": optional}", risico: Wijzigen,
            beschrijf: |g| t("Het programma starten: ", "Start the program: ") + &g.s("name") + &if g.heeft("arguments") { format!(" {}", g.s("arguments")) } else { String::new() }, doe: |g| start_programma(&g.s("name"), &g.s("arguments")) },
        Actie { naam: "open_website", uitleg: "Open a web address in Firefox. {\"url\": address}", risico: Wijzigen,
            beschrijf: |g| t("Deze website openen in Firefox: ", "Open this website in Firefox: ") + &g.s("url"), doe: |g| open_website(&g.s("url")) },
        Actie { naam: "open_file", uitleg: "Open a file or folder with its normal program, or with a program you name. {\"path\": file or folder, \"program\": optional, like GoldWave or Word}", risico: Wijzigen,
            beschrijf: |g| t("Openen: ", "Open: ") + &g.s("path") + &if g.heeft("program") { t(" met ", " with ") + &g.s("program") } else { String::new() }, doe: |g| open_bestand(&g.s("path"), &g.s("program")) },
        Actie { naam: "focus_window", uitleg: "Bring a window to the front. {\"window\": part of the title or program name}", risico: Wijzigen,
            beschrijf: |g| t("Dit venster voor zetten: ", "Bring this window to the front: ") + &g.s("window"), doe: |g| { let h = vind_venster(&g.s("window"), true)?; zet_voor(h); Ok(format!("Now in front: {}", titel(h))) } },
        Actie { naam: "window", uitleg: "Close, minimize, maximize or restore a window. {\"window\": part of the title, \"do\": close|minimize|maximize|restore}", risico: Wijzigen,
            beschrijf: venster_doe_tekst, doe: venster_doe },
        Actie { naam: "press_keys", uitleg: "Press keys or shortcuts in the window. Several separated by spaces: \"ctrl+s\", \"alt+f4\", \"win+d\", \"tab tab enter\", \"down down space\", \"ctrl+f9\". {\"keys\": keys, \"window\": optional, \"repeat\": optional}", risico: Wijzigen,
            beschrijf: |g| t("Toetsen indrukken: ", "Press keys: ") + &g.s("keys") + &if g.i("repeat", 1) > 1 { format!(" ({}x)", g.i("repeat", 1)) } else { String::new() } + &venster_erbij(g), doe: druk_toetsen },
        Actie { naam: "type_text", uitleg: "Type text at the cursor in the window (new lines become Enter). {\"text\": text, \"window\": optional}", risico: Wijzigen,
            beschrijf: |g| t("Deze tekst typen: ", "Type this text: ") + &kort(&g.s("text"), 80) + &venster_erbij(g), doe: typ },
        Actie { naam: "click", uitleg: "Activate a control: press a button, open a menu, check a box, select a list item or a link. {\"id\": number from read_window, or \"name\": the name, \"window\": optional}", risico: Wijzigen,
            beschrijf: |g| t("Klikken op: ", "Click: ") + &crate::uia::onderdeel_naam(g) + &venster_erbij(g), doe: crate::uia::klik },
        Actie { naam: "set_field", uitleg: "Fill in a text field, replacing its text. {\"id\": number from read_window, or \"name\": the name, \"text\": text, \"window\": optional}", risico: Wijzigen,
            beschrijf: |g| t("Invullen in ", "Fill in ") + &crate::uia::onderdeel_naam(g) + ": " + &kort(&g.s("text"), 80) + &venster_erbij(g), doe: crate::uia::vul_in },
        Actie { naam: "menu", uitleg: "Choose a command from the menu bar of a program, by the names of the menu items, in any language. {\"path\": [\"File\", \"Save As\"] or \"Effect > Volume > Fade In\", \"window\": optional}. Use read_window first if you don't know the names.", risico: Wijzigen,
            beschrijf: |g| t("In het menu kiezen: ", "Choose from the menu: ") + &g.l("path").join(" > ").replace(" > > ", " > ") + &venster_erbij(g), doe: crate::uia::menu },
        Actie { naam: "write_clipboard", uitleg: "Put text on the clipboard. {\"text\": text}", risico: Wijzigen,
            beschrijf: |g| t("Op het klembord zetten: ", "Put on the clipboard: ") + &kort(&g.s("text"), 80), doe: |g| { let s = g.s("text"); if s.is_empty() { return Err("No text given.".into()); } zet_klembord(&s)?; Ok("Text is on the clipboard.".into()) } },
        Actie { naam: "volume", uitleg: "Change the sound volume. {\"do\": up|down|mute, \"steps\": optional, each step 2 percent}", risico: Wijzigen,
            beschrijf: |g| t("Het geluid: ", "Sound: ") + &g.s("do") + &if g.heeft("steps") { format!(" {}", g.s("steps")) } else { String::new() }, doe: volume },
        Actie { naam: "media", uitleg: "Control the music or video player. {\"do\": play_pause|next|previous|stop}", risico: Wijzigen,
            beschrijf: |g| t("Muziek of video: ", "Music or video: ") + &g.s("do"), doe: |g| media(&g.s("do")) },
        Actie { naam: "write_file", uitleg: "Write a plain text file (UTF-8). For Word, Excel or PDF use create_document. {\"path\": file, \"text\": text, \"append\": optional true to add at the end}", risico: Wijzigen,
            beschrijf: |g| if g.b("append") { t("Tekst toevoegen aan ", "Add text to ") } else { t("Het bestand schrijven: ", "Write the file: ") } + &g.s("path"), doe: schrijf_bestand },
        Actie { naam: "show_in_explorer", uitleg: "Open File Explorer (Verkenner) at a folder, or at the folder of a file with that file selected, so the user can work there. {\"path\": folder or file}", risico: Wijzigen,
            beschrijf: |g| t("De Verkenner openen bij: ", "Open File Explorer at: ") + &g.s("path"), doe: |g| verkenner(&g.s("path")) },
        Actie { naam: "list_drives", uitleg: "List all drives: internal disks, external hard disks, USB sticks, network and cloud drives, with their names and free space.", risico: Lezen,
            beschrijf: |_| t("Kijken welke schijven er zijn", "See which drives there are"), doe: |_| Ok(schijven()) },
        Actie { naam: "create_folder", uitleg: "Create a folder. {\"path\": folder}", risico: Wijzigen,
            beschrijf: |g| t("Een map maken: ", "Create a folder: ") + &g.s("path"), doe: |g| { let p = pad(&g.s("path"))?; let nieuw = !p.exists(); std::fs::create_dir_all(&p).map_err(|e| e.to_string())?; if nieuw { crate::extra::onthoud(crate::extra::Stap::MapGemaakt(p.clone())); } Ok(format!("Created: {}", p.display())) } },
        Actie { naam: "copy", uitleg: "Copy a file or folder. {\"from\": path, \"to\": path or folder}", risico: Wijzigen,
            beschrijf: |g| t("Kopiëren: ", "Copy: ") + &g.s("from") + &t(" naar ", " to ") + &g.s("to"), doe: |g| kopieer(&g.s("from"), &g.s("to"), false) },
        Actie { naam: "move", uitleg: "Move or rename a file or folder. {\"from\": path, \"to\": path or folder}", risico: Wijzigen,
            beschrijf: |g| t("Verplaatsen of hernoemen: ", "Move or rename: ") + &g.s("from") + &t(" naar ", " to ") + &g.s("to"), doe: |g| kopieer(&g.s("from"), &g.s("to"), true) },
        Actie { naam: "delete", uitleg: "Move a file or folder to the Recycle Bin. {\"path\": path}", risico: Wijzigen,
            beschrijf: |g| t("Naar de prullenbak: ", "To the Recycle Bin: ") + &g.s("path"), doe: |g| verwijder(&g.s("path")) },

        // ----- Dangerous -----
        Actie { naam: "run_command", uitleg: "Run a PowerShell command as administrator and get its output (max 2 minutes). Only when nothing else works. {\"command\": PowerShell}", risico: Gevaarlijk,
            beschrijf: |g| t("Deze PowerShell-opdracht uitvoeren als beheerder: ", "Run this PowerShell command as administrator: ") + &g.s("command"), doe: |g| { let c = g.s("command"); if c.trim().is_empty() { return Err("No command given.".into()); } powershell(&c, &[], 120) } },
        Actie { naam: "power", uitleg: "Lock, sign out, sleep, restart or shut down the computer. {\"do\": lock|sign_out|sleep|restart|shutdown}", risico: Gevaarlijk,
            beschrijf: |g| aan_uit_tekst(&g.s("do")), doe: |g| aan_uit(&g.s("do")) },
        Actie { naam: "sign_in", uitleg: "Sign in to Windows on the sign-in screen or lock screen: the program types the Windows password (or PIN) that the user saved on this computer, or just presses Enter when the account has no password. You never see the password. {}", risico: Wijzigen,
            beschrijf: |_| t("Inloggen bij Windows", "Sign in to Windows"), doe: |_| crate::dienst::log_in() },
    ];
    // Documents (Word, Excel, PDF, text), Office and GoldWave
    crate::documenten::voeg(&mut l);
    // Everything Desktop Commander can do
    crate::commander::voeg(&mut l);
    crate::extra::voeg(&mut l);
    crate::mcp::voeg(&mut l);
    crate::voordoen::voeg(&mut l);
    l
}

// ---------------------------------------------------------------- [C02] windows

/// The window you were last in, outside this program (tracked by the main window).
pub static VORIG: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd(v: isize) -> HWND {
    HWND(v as _)
}

pub fn titel(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

pub fn klasse(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

pub fn proces_van(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

pub fn is_eigen(h: HWND) -> bool {
    proces_van(h) == std::process::id()
}

/// The name of a process (without .exe).
pub fn proces_naam(pid: u32) -> String {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return "?".into() };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if !ok {
            return "?".into();
        }
        let p = String::from_utf16_lossy(&b[..n as usize]);
        Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(p)
    }
}

fn is_gewoon_venster(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        if GetWindow(h, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false) {
            return false;
        }
        if (GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) != 0 {
            return false;
        }
    }
    if titel(h).is_empty() {
        return false;
    }
    !matches!(klasse(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
}

pub fn alle_vensters() -> Vec<HWND> {
    unsafe extern "system" fn elk(h: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<HWND>);
        if is_gewoon_venster(h) && !is_eigen(h) {
            v.push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(elk), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Visible windows with a title that belong to another window: dialogs such as "Save As".
fn dialoogvensters() -> Vec<HWND> {
    unsafe extern "system" fn elk(h: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<HWND>);
        let eigenaar = GetWindow(h, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false);
        if eigenaar && IsWindowVisible(h).as_bool() && !titel(h).is_empty() && !is_eigen(h) {
            v.push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(elk), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn vensters() -> String {
    let voor = doel();
    let mut s = String::new();
    for h in alle_vensters() {
        s.push_str(&format!(
            "- \"{}\" ({}){}{}\n",
            titel(h),
            proces_naam(proces_van(h)),
            if Some(h) == voor { " [user's window]" } else { "" },
            if unsafe { IsIconic(h).as_bool() } { " [minimized]" } else { "" }
        ));
    }
    if s.is_empty() { "No open windows.".into() } else { s }
}

/// The window the action is for: the one in front, or (if this program is in front) the previous window.
pub fn doel() -> Option<HWND> {
    unsafe {
        let h = GetForegroundWindow();
        if !h.0.is_null() && !is_eigen(h) {
            return Some(h);
        }
        let v = hwnd(VORIG.load(Ordering::SeqCst));
        if !v.0.is_null() && IsWindow(v).as_bool() {
            return Some(v);
        }
    }
    None
}

pub fn vind_venster(naam: &str, verplicht: bool) -> Result<HWND, String> {
    let geen = || "No window is active. Use focus_window or open_program first.".to_string();
    // On the sign-in screen: the window that is in front there (the sign-in screen itself).
    if crate::gesprek::INLOGSCHERM.load(std::sync::atomic::Ordering::SeqCst) {
        let h = unsafe { GetForegroundWindow() };
        return if h.0.is_null() && verplicht { Err("The sign-in screen has no window yet. Wait a few seconds.".into()) } else { Ok(h) };
    }
    if naam.trim().is_empty() {
        return match doel() {
            Some(h) => Ok(h),
            None if verplicht => Err(geen()),
            None => Ok(HWND::default()),
        };
    }
    let z = naam.trim().to_lowercase();
    let mut beste = (0, HWND::default());
    // Also windows that belong to another window (such as Notepad's "Save As"), 11 Dec 2026.
    for h in alle_vensters().into_iter().chain(dialoogvensters()) {
        let tt = titel(h).to_lowercase();
        let p = proces_naam(proces_van(h)).to_lowercase();
        let score = if tt == z {
            4
        } else if p == z {
            3
        } else if tt.starts_with(&z) {
            2
        } else if tt.contains(&z) || p.contains(&z) {
            1
        } else {
            0
        };
        if score > beste.0 {
            beste = (score, h);
        }
    }
    if beste.0 == 0 {
        if verplicht {
            return Err(format!("No window found with \"{}\". Use list_windows to see the open windows.", naam));
        }
        return Ok(HWND::default());
    }
    Ok(beste.1)
}

pub fn zet_voor(h: HWND) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    if h.0.is_null() {
        return;
    }
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let nu = GetForegroundWindow();
        if nu == h {
            return;
        }
        let draad_nu = GetWindowThreadProcessId(nu, None);
        let ik = GetCurrentThreadId();
        let vast = draad_nu != ik && windows::Win32::System::Threading::AttachThreadInput(ik, draad_nu, true).as_bool();
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if vast {
            let _ = windows::Win32::System::Threading::AttachThreadInput(ik, draad_nu, false);
        }
        for _ in 0..10 {
            if GetForegroundWindow() == h {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    std::thread::sleep(Duration::from_millis(150));
}

pub fn venster_naam(g: &Gegevens) -> String {
    if g.heeft("window") {
        return g.s("window");
    }
    match doel() {
        Some(h) => titel(h),
        None => t("(geen venster)", "(no window)"),
    }
}

pub fn venster_erbij(g: &Gegevens) -> String {
    format!(" (in {})", venster_naam(g))
}

fn venster_doe_tekst(g: &Gegevens) -> String {
    let w = g.s("window");
    match g.s("do").to_lowercase().as_str() {
        "close" => t("Dit venster sluiten: ", "Close this window: ") + &w,
        "minimize" => t("Dit venster klein maken: ", "Minimize this window: ") + &w,
        "maximize" => t("Dit venster groot maken: ", "Maximize this window: ") + &w,
        _ => t("Dit venster herstellen: ", "Restore this window: ") + &w,
    }
}

fn venster_doe(g: &Gegevens) -> Uitkomst {
    let h = vind_venster(&g.s("window"), true)?;
    let tt = titel(h);
    unsafe {
        match g.s("do").to_lowercase().as_str() {
            "close" => {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                std::thread::sleep(Duration::from_millis(700));
                if IsWindow(h).as_bool() && IsWindowVisible(h).as_bool() {
                    Ok(format!("Asked \"{}\" to close; it is still open (maybe it asks to save: use read_window).", tt))
                } else {
                    Ok(format!("Closed: {}", tt))
                }
            }
            "minimize" => {
                let _ = ShowWindow(h, SW_MINIMIZE);
                Ok(format!("Minimized: {}", tt))
            }
            "maximize" => {
                let _ = ShowWindow(h, SW_MAXIMIZE);
                Ok(format!("Maximized: {}", tt))
            }
            "restore" => {
                let _ = ShowWindow(h, SW_RESTORE);
                Ok(format!("Restored: {}", tt))
            }
            _ => Err("\"do\" must be close, minimize, maximize or restore.".into()),
        }
    }
}

// ---------------------------------------------------------------- [C03] keys and typing

fn toets_naam(s: &str) -> Option<u16> {
    let s = s.to_lowercase();
    Some(match s.as_str() {
        "ctrl" | "control" | "ctl" => 0x11,
        "alt" => 0x12,
        "shift" => 0x10,
        "win" | "windows" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" | "spatie" | "spacebar" => 0x20,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "apps" | "menu" | "contextmenu" => 0x5D,
        "printscreen" => 0x2C,
        "capslock" => 0x14,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "pause" => 0x13,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "volumemute" => 0xAD,
        "playpause" => 0xB3,
        "nexttrack" => 0xB0,
        "prevtrack" => 0xB1,
        "stop" | "mediastop" => 0xB2,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "comma" => 0xBC,
        "period" => 0xBE,
        "[" | "leftbracket" => 0xDB,
        "]" | "rightbracket" => 0xDD,
        "\\" | "backslash" => 0xDC,
        "/" | "slash" => 0xBF,
        ";" | "semicolon" => 0xBA,
        "'" | "quote" => 0xDE,
        "`" | "backquote" => 0xC0,
        "=" | "equals" => 0xBB,
        "-" => 0xBD,
        "." => 0xBE,
        "numpadplus" | "add" => 0x6B,
        "numpadminus" | "subtract" => 0x6D,
        _ => {
            let c: Vec<char> = s.chars().collect();
            if c.len() == 1 && c[0].is_ascii_alphanumeric() {
                return Some(c[0].to_ascii_uppercase() as u16);
            }
            if let Some(n) = s.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
                if (1..=24).contains(&n) {
                    return Some(0x70 + n - 1);
                }
            }
            if let Some(n) = s.strip_prefix("numpad").and_then(|n| n.parse::<u16>().ok()) {
                if n <= 9 {
                    return Some(0x60 + n);
                }
            }
            return None;
        }
    })
}

/// "ctrl+shift+s" -> list of virtual keys. None if a name is unknown.
pub fn lees_combinatie(c: &str) -> Option<Vec<u16>> {
    let mut uit = vec![];
    for deel in c.split('+') {
        let d = deel.trim();
        if d.is_empty() {
            continue;
        }
        uit.push(toets_naam(d)?);
    }
    if uit.is_empty() { None } else { Some(uit) }
}

pub fn lees_toetsen(toetsen: &str) -> Result<Vec<Vec<u16>>, String> {
    let mut uit = vec![];
    for c in toetsen.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        if c.is_empty() {
            continue;
        }
        match lees_combinatie(c) {
            Some(x) => uit.push(x),
            None => return Err(format!("Unknown key: \"{}\". Use names like ctrl, alt, shift, win, enter, tab, esc, space, up, down, f1, a, 1.", c)),
        }
    }
    if uit.is_empty() {
        return Err("No keys given.".into());
    }
    Ok(uit)
}

fn uitgebreid(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5D | 0x90 | 0xAD..=0xB3 | 0x2C)
}

fn toets(vk: u16, los: bool) -> INPUT {
    let mut f = KEYBD_EVENT_FLAGS(0);
    if los {
        f |= KEYEVENTF_KEYUP;
    }
    if uitgebreid(vk) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: f, time: 0, dwExtraInfo: 0 } } }
}

fn teken(c: u16, los: bool) -> INPUT {
    let mut f = KEYEVENTF_UNICODE;
    if los {
        f |= KEYEVENTF_KEYUP;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: f, time: 0, dwExtraInfo: 0 } } }
}

fn stuur(invoer: &[INPUT]) {
    if invoer.is_empty() {
        return;
    }
    unsafe {
        SendInput(invoer, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn druk_combinatie(combi: &[u16]) {
    let mut v: Vec<INPUT> = combi.iter().map(|&k| toets(k, false)).collect();
    v.extend(combi.iter().rev().map(|&k| toets(k, true)));
    stuur(&v);
    std::thread::sleep(Duration::from_millis(60));
}

/// Press keys such as "ctrl+n" or "alt+e s" (without choosing a window).
pub fn druk(toetsen: &str) -> Result<(), String> {
    for c in lees_toetsen(toetsen)? {
        druk_combinatie(&c);
    }
    Ok(())
}

pub fn naar_doel(g: &Gegevens) -> Result<HWND, String> {
    let h = vind_venster(&g.s("window"), false)?;
    if h.0.is_null() {
        return Err("No window is active. Use focus_window or open_program first.".into());
    }
    zet_voor(h);
    Ok(h)
}

fn voorop_titel() -> String {
    titel(unsafe { GetForegroundWindow() })
}

/// Is the lock screen or an administrator prompt in front? Then only the service helper can send keys there.
fn via_dienst() -> bool {
    !crate::gesprek::INLOGSCHERM.load(std::sync::atomic::Ordering::SeqCst) && crate::dienst::verbonden() && crate::dienst::beveiligd_scherm()
}

/// [C09] Is a Windows administrator prompt (UAC) open? Pally may answer it only if the user
/// has turned that on (setting "beheerdersvragen"). Otherwise something remote could grant itself admin rights.
pub fn uac_open() -> bool {
    crate::spraak::proces_draait("consent.exe")
}

fn mag_bij_uac() -> Result<(), String> {
    if uac_open() && !crate::basis::aan("beheerdersvragen", false) {
        return Err("A Windows administrator question (UAC) is open. For safety Pally may not answer it (setting on the computer). Tell the user to answer it themself, or to turn on \"Pally may answer administrator questions\" in Pally Bediening.".into());
    }
    Ok(())
}

fn druk_toetsen(g: &Gegevens) -> Uitkomst {
    let reeks = lees_toetsen(&g.s("keys"))?;
    mag_bij_uac()?;
    if via_dienst() {
        let keer = g.i("repeat", 1).clamp(1, 50);
        for _ in 0..keer {
            crate::dienst::stuur("toetsen", &g.s("keys"))?;
        }
        return Ok(format!("Pressed {} on the secure screen (sign-in, lock screen or administrator question).", g.s("keys")));
    }
    naar_doel(g)?;
    let keer = g.i("repeat", 1).clamp(1, 50);
    for _ in 0..keer {
        for c in &reeks {
            druk_combinatie(c);
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    Ok(format!("Pressed {}{}. Window now: {}", g.s("keys"), if keer > 1 { format!(" {} times", keer) } else { String::new() }, voorop_titel()))
}

fn typ(g: &Gegevens) -> Uitkomst {
    let tekst = g.s("text");
    if tekst.is_empty() {
        return Err("No text given.".into());
    }
    mag_bij_uac()?;
    if via_dienst() {
        crate::dienst::stuur("typ", &tekst)?;
        return Ok(format!("Typed {} characters on the secure screen.", tekst.chars().count()));
    }
    naar_doel(g)?;
    typ_tekst(&tekst);
    Ok(format!("Typed {} characters in {}.", tekst.chars().count(), voorop_titel()))
}

pub fn typ_tekst(tekst: &str) {
    let tekst = tekst.replace("\r\n", "\n").replace('\r', "\n");
    let mut v: Vec<INPUT> = vec![];
    for c in tekst.encode_utf16() {
        match c {
            0x0A => {
                v.push(toets(0x0D, false));
                v.push(toets(0x0D, true));
            }
            0x09 => {
                v.push(toets(0x09, false));
                v.push(toets(0x09, true));
            }
            _ => {
                v.push(teken(c, false));
                v.push(teken(c, true));
            }
        }
        if v.len() >= 200 {
            stuur(&v);
            v.clear();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    stuur(&v);
    std::thread::sleep(Duration::from_millis(100));
}

/// Click with the mouse on a spot on the screen.
pub fn muisklik(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
        let neer = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_LEFTDOWN, ..Default::default() } } };
        let op = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_LEFTUP, ..Default::default() } } };
        SendInput(&[neer, op], std::mem::size_of::<INPUT>() as i32);
    }
}

// ---------------------------------------------------------------- [C05] programs and websites

#[derive(Clone)]
pub struct App {
    pub naam: String,
    /// AppUserModelID or path, for shell:AppsFolder\...
    pub id: String,
}

/// All Start menu apps (including Store apps), via the shell:AppsFolder folder (on its own STA thread).
pub fn apps() -> Vec<App> {
    let d = std::thread::spawn(|| unsafe { apps_nu() });
    d.join().unwrap_or_default()
}

unsafe fn apps_nu() -> Vec<App> {
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_DESKTOPABSOLUTEPARSING};
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let mut uit = vec![];
    if let Ok(map) = SHCreateItemFromParsingName::<_, Option<&IBindCtx>, IShellItem>(&HSTRING::from("shell:AppsFolder"), None) {
        if let Ok(lijst) = map.BindToHandler::<Option<&IBindCtx>, IEnumShellItems>(None, &BHID_EnumItems) {
            loop {
                let mut items: [Option<IShellItem>; 1] = [None];
                let mut n = 0u32;
                if lijst.Next(&mut items, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(it) = items[0].take() else { break };
                let naam = it.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                });
                let id = it.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                });
                if let (Some(naam), Some(id)) = (naam, id) {
                    if !naam.is_empty() && !id.is_empty() {
                        uit.push(App { naam, id });
                    }
                }
            }
        }
    }
    CoUninitialize();
    uit
}

fn programmas(filter: &str) -> Uitkomst {
    let mut a = apps();
    a.sort_by_key(|x| x.naam.to_lowercase());
    let f = filter.to_lowercase();
    let mut s = String::new();
    let mut n = 0;
    for x in a.iter().filter(|x| f.is_empty() || x.naam.to_lowercase().contains(&f)) {
        s.push_str(&format!("- {}\n", x.naam));
        n += 1;
        if n >= 400 {
            s.push_str("... (more; use a filter)\n");
            break;
        }
    }
    if n == 0 {
        return Ok(format!("No programs found{}.", if f.is_empty() { String::new() } else { format!(" with \"{}\"", filter) }));
    }
    Ok(s)
}

/// The best app for a name (exact, starts with, contains), or None.
pub fn vind_app(naam: &str) -> Option<(App, i32)> {
    let z = naam.trim().to_lowercase();
    let mut beste: Option<(App, i32)> = None;
    for a in apps() {
        let n = a.naam.to_lowercase();
        let score = if n == z {
            3
        } else if n.starts_with(&z) {
            2
        } else if n.contains(&z) {
            1
        } else {
            0
        };
        if score == 0 {
            continue;
        }
        let beter = match &beste {
            None => true,
            Some((b, s)) => score > *s || (score == *s && a.naam.len() < b.naam.len()),
        };
        if beter {
            beste = Some((a, score));
        }
    }
    beste
}

/// Start via the Windows shell (like double-clicking). Also for apps: "shell:AppsFolder\<id>".
pub fn shell_start(bestand: &str, argumenten: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let r = unsafe {
        ShellExecuteW(
            HWND::default(),
            &HSTRING::from("open"),
            &HSTRING::from(bestand),
            &HSTRING::from(argumenten),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize <= 32 {
        return Err(format!("Windows could not start \"{}\" (code {}).", bestand, r.0 as isize));
    }
    Ok(())
}

fn lijkt_op_opdracht(naam: &str) -> bool {
    naam == naam.to_lowercase() && naam.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.') && !naam.contains(' ')
}

pub fn start_programma(naam: &str, argumenten: &str) -> Uitkomst {
    let naam = naam.trim();
    if naam.is_empty() {
        return Err("No program name given.".into());
    }
    // First the Start menu apps, by name.
    if !naam.contains('\\') && !naam.contains(':') {
        if let Some((a, score)) = vind_app(naam) {
            if score >= 2 || !lijkt_op_opdracht(naam) {
                if argumenten.is_empty() {
                    shell_start(&format!("shell:AppsFolder\\{}", a.id), "")?;
                } else if Path::new(&a.id).exists() {
                    shell_start(&a.id, argumenten)?;
                } else {
                    shell_start(&format!("shell:AppsFolder\\{}", a.id), argumenten)?;
                }
                return Ok(format!("Started {}. It may take a few seconds; use wait and then list_windows or read_window.", a.naam));
            }
        }
    }
    // Otherwise: a command or path (notepad, calc, ms-settings:display, C:\...\x.exe)
    let uitgebreid = vervang_omgeving(naam);
    shell_start(&uitgebreid, argumenten).map_err(|e| format!("{} Use list_programs to see the exact names.", e))?;
    Ok(format!("Started {}{}.", naam, if argumenten.is_empty() { String::new() } else { format!(" {}", argumenten) }))
}

/// Replace %VARIABLE% in a text.
pub fn vervang_omgeving(s: &str) -> String {
    let mut uit = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        uit.push_str(&rest[..i]);
        let na = &rest[i + 1..];
        if let Some(j) = na.find('%') {
            let naam = &na[..j];
            match std::env::var(naam) {
                Ok(v) if !naam.is_empty() => uit.push_str(&v),
                _ => {
                    uit.push('%');
                    uit.push_str(naam);
                    uit.push('%');
                }
            }
            rest = &na[j + 1..];
        } else {
            uit.push('%');
            rest = na;
        }
    }
    uit.push_str(rest);
    uit
}

pub fn register_tekst(hoofd: windows::Win32::System::Registry::HKEY, sleutel: &str, waarde: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};
    let mut b = vec![0u16; 2048];
    let mut grootte = (b.len() * 2) as u32;
    let w = HSTRING::from(waarde);
    let r = unsafe {
        RegGetValueW(
            hoofd,
            &HSTRING::from(sleutel),
            if waarde.is_empty() { PCWSTR::null() } else { PCWSTR(w.as_ptr()) },
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(b.as_mut_ptr() as _),
            Some(&mut grootte),
        )
    };
    if r.is_err() {
        return None;
    }
    let n = (grootte as usize / 2).saturating_sub(1).min(b.len());
    Some(String::from_utf16_lossy(&b[..n]).trim_end_matches('\0').to_string())
}

/// Find Firefox (Jaap does not want Edge).
pub fn firefox() -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    for h in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some(p) = register_tekst(h, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\firefox.exe", "") {
            let p = PathBuf::from(p.trim_matches('"'));
            if p.exists() {
                return Some(p);
            }
        }
    }
    for v in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(m) = std::env::var(v) {
            let p = Path::new(&m).join("Mozilla Firefox").join("firefox.exe");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

pub fn open_website(url: &str) -> Uitkomst {
    let mut url = url.trim().to_string();
    if url.is_empty() {
        return Err("No address given.".into());
    }
    let heeft_schema = url.find(':').map(|i| i > 1 && url[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))).unwrap_or(false);
    if !heeft_schema {
        url = format!("https://{}", url);
    }
    let l = url.to_lowercase();
    if !(l.starts_with("http:") || l.starts_with("https:") || l.starts_with("mailto:")) {
        return Err("Only http and https addresses.".into());
    }
    if let Some(ff) = firefox() {
        std::process::Command::new(ff).arg(&url).spawn().map_err(|e| e.to_string())?;
        return Ok(format!("Opened in Firefox: {}", url));
    }
    shell_start(&url, "")?;
    Ok(format!("Firefox was not found; opened in the default browser: {}", url))
}

fn open_bestand(p: &str, programma: &str) -> Uitkomst {
    let p = pad(p)?;
    if !p.exists() {
        return Err(format!("Not found: {}", p.display()));
    }
    let ps = p.display().to_string();
    if programma.trim().is_empty() {
        shell_start(&ps, "")?;
        return Ok(format!("Opened: {}", ps));
    }
    // With a chosen program: find the program path (exe in the Start menu, or known places).
    let exe = vind_exe(programma).ok_or_else(|| format!("Program \"{}\" not found. Use list_programs, or open_program and then the program's Open dialog.", programma))?;
    shell_start(&exe.display().to_string(), &format!("\"{}\"", ps))?;
    Ok(format!("Opened {} with {}.", ps, exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()))
}

/// Find a program's exe: App Paths in the registry, the Start menu, Program Files.
pub fn vind_exe(naam: &str) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let naam = naam.trim();
    let p = PathBuf::from(vervang_omgeving(naam));
    if p.is_absolute() && p.exists() {
        return Some(p);
    }
    let kaal = naam.trim_end_matches(".exe").trim_end_matches(".EXE");
    let bekend = match kaal.to_lowercase().as_str() {
        "word" => "winword",
        "excel" => "excel",
        "powerpoint" => "powerpnt",
        "outlook" => "outlook",
        "goldwave" => "GoldWave",
        _ => kaal,
    };
    for h in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some(p) = register_tekst(h, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}.exe", bekend), "") {
            let p = PathBuf::from(p.trim_matches('"'));
            if p.exists() {
                return Some(p);
            }
        }
    }
    if let Some((a, _)) = vind_app(naam) {
        let p = PathBuf::from(&a.id);
        if p.is_absolute() && p.exists() && p.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false) {
            return Some(p);
        }
    }
    for v in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(m) = std::env::var(v) {
            for sub in [kaal.to_string(), format!("{}\\{}", kaal, kaal)] {
                let p = Path::new(&m).join(&sub).join(format!("{}.exe", bekend));
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------- [C06] files and folders

fn bekende_map_windows(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

pub fn thuis() -> PathBuf {
    std::env::var("USERPROFILE").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("C:\\"))
}

fn volume_naam(stam: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    let mut naam = [0u16; 261];
    unsafe {
        let _ = GetVolumeInformationW(&HSTRING::from(stam), Some(&mut naam), None, None, None, None);
    }
    let n = naam.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&naam[..n])
}

/// The first ready drive of a type (2 = USB stick or card, 3 = fixed or external disk, not the Windows one).
fn schijf_van_soort(soort: u32) -> Option<PathBuf> {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
    let systeem = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    stations().into_iter().find(|st| {
        let h = HSTRING::from(st.as_str());
        let mut vrij = 0u64;
        (unsafe { GetDriveTypeW(&h) }) == soort
            && !st.to_uppercase().starts_with(&systeem)
            && unsafe { GetDiskFreeSpaceExW(&h, Some(&mut vrij), None, None) }.is_ok()
            && !cloudmappen().iter().any(|(_, p)| p.display().to_string().to_uppercase().starts_with(&st.to_uppercase()))
    }).map(PathBuf::from)
}

pub fn stations() -> Vec<String> {
    use windows::Win32::Storage::FileSystem::GetLogicalDriveStringsW;
    let mut b = [0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut b)) } as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())]).split('\0').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

/// The cloud service folders on this computer (name, folder). Only what really exists.
pub fn cloudmappen() -> Vec<(&'static str, PathBuf)> {
    let mut uit: Vec<(&'static str, PathBuf)> = vec![];
    let th = thuis();
    // Dropbox: info.json says where the folder is
    let mut dropbox: Option<PathBuf> = None;
    for basis in ["APPDATA", "LOCALAPPDATA"] {
        if let Ok(m) = std::env::var(basis) {
            if let Ok(s) = std::fs::read_to_string(Path::new(&m).join("Dropbox").join("info.json")) {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    for soort in ["personal", "business"] {
                        if let Some(p) = v[soort]["path"].as_str() {
                            if dropbox.is_none() {
                                dropbox = Some(PathBuf::from(p));
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(p) = dropbox.or_else(|| Some(th.join("Dropbox"))).filter(|p| p.exists()) {
        uit.push(("Dropbox", p));
    }
    // OneDrive
    for v in ["OneDriveConsumer", "OneDrive", "OneDriveCommercial"] {
        if let Ok(p) = std::env::var(v) {
            let p = PathBuf::from(p);
            if p.exists() && !uit.iter().any(|(_, x)| x == &p) {
                uit.push(("OneDrive", p));
                break;
            }
        }
    }
    // pCloud Drive and Google Drive: their own drive letter (usually P: and G:), recognized by the name
    for st in stations() {
        let naam = volume_naam(&st).to_lowercase();
        if naam.contains("pcloud") {
            uit.push(("pCloud", PathBuf::from(&st)));
        } else if naam.contains("google drive") {
            let mijn = ["My Drive", "Mijn Drive"].iter().map(|m| Path::new(&st).join(m)).find(|p| p.exists());
            uit.push(("Google Drive", mijn.unwrap_or_else(|| PathBuf::from(&st))));
        }
    }
    if !uit.iter().any(|(n, _)| *n == "pCloud") {
        for p in [th.join("pCloud Drive"), th.join("pCloudDrive"), PathBuf::from("P:\\")] {
            if p.exists() && (p != Path::new("P:\\") || volume_naam("P:\\").to_lowercase().contains("pcloud")) {
                uit.push(("pCloud", p));
                break;
            }
        }
    }
    if !uit.iter().any(|(n, _)| *n == "Google Drive") {
        let p = th.join("Google Drive");
        if p.exists() {
            uit.push(("Google Drive", p));
        }
    }
    for (n, p) in [("iCloud", th.join("iCloudDrive")), ("Box", th.join("Box")), ("MEGA", th.join("MEGA"))] {
        if p.exists() {
            uit.push((n, p));
        }
    }
    uit
}

pub fn bekende_map(naam: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::*;
    let n = naam.to_lowercase();
    let w = |id: &windows::core::GUID| bekende_map_windows(id);
    match n.as_str() {
        "desktop" | "bureaublad" => w(&FOLDERID_Desktop),
        "documents" | "documenten" | "mijn documenten" | "my documents" => w(&FOLDERID_Documents),
        "downloads" => w(&FOLDERID_Downloads),
        "music" | "muziek" => w(&FOLDERID_Music),
        "pictures" | "afbeeldingen" | "foto's" | "fotos" => w(&FOLDERID_Pictures),
        "videos" | "video's" => w(&FOLDERID_Videos),
        "usb" | "usb-stick" | "usbstick" | "usb stick" | "stick" | "geheugenstick" | "memory stick" | "flash drive" => schijf_van_soort(2),
        "externe schijf" | "externe harde schijf" | "external disk" | "external drive" | "external hard disk" => schijf_van_soort(2).or_else(|| schijf_van_soort(3)),
        _ => {
            // The name of a drive (for example KINGSTON or My stick)
            if let Some(st) = stations().into_iter().find(|st| !volume_naam(st).is_empty() && volume_naam(st).to_lowercase() == n) {
                return Some(PathBuf::from(st));
            }
            let z = n.replace(' ', "");
            cloudmappen().into_iter().find(|(c, _)| c.to_lowercase().replace(' ', "") == z || (z == "icloud" || z == "iclouddrive") && *c == "iCloud").map(|(_, p)| p)
        }
    }
}

fn verkenner(p: &str) -> Uitkomst {
    use std::os::windows::process::CommandExt;
    let p = pad(p)?;
    if !p.exists() {
        return Err(format!("Not found: {}", p.display()));
    }
    let arg = if p.is_dir() { format!("\"{}\"", p.display()) } else { format!("/select,\"{}\"", p.display()) };
    std::process::Command::new("explorer.exe").raw_arg(&arg).spawn().map_err(|e| e.to_string())?;
    Ok(format!("File Explorer opened at {}{}", p.display(), if p.is_dir() { "" } else { " (file selected)" }))
}

/// All drives, with name, type and free space (including external disks and USB sticks).
pub fn schijven() -> String {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
    let systeem = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    let wolk = cloudmappen();
    let mut s = String::new();
    for st in stations() {
        let h = HSTRING::from(st.as_str());
        let soort = match unsafe { GetDriveTypeW(&h) } {
            2 => "removable (USB stick or card)",
            3 if st.to_uppercase().starts_with(&systeem) => "internal, Windows",
            3 => "fixed or external hard disk",
            4 => "network drive",
            5 => "CD/DVD",
            _ => "other",
        };
        let naam = volume_naam(&st);
        let cloud = wolk.iter().find(|(_, p)| p.display().to_string().to_uppercase().starts_with(&st.to_uppercase())).map(|(n, _)| format!(", cloud: {}", n)).unwrap_or_default();
        let mut vrij = 0u64;
        let mut totaal = 0u64;
        let ruimte = if unsafe { GetDiskFreeSpaceExW(&h, Some(&mut vrij), Some(&mut totaal), None) }.is_ok() { format!(", {} free of {}", grootte(vrij), grootte(totaal)) } else { ", not ready".into() };
        s.push_str(&format!("{} \"{}\" ({}{}){}\n", st, naam, soort, cloud, ruimte));
    }
    if s.is_empty() { "No drives found.".into() } else { s }
}

pub fn bekende_mappen() -> String {
    let mut s = String::new();
    for (en, nl) in [("Desktop", "desktop"), ("Documents", "documents"), ("Downloads", "downloads"), ("Music", "music"), ("Pictures", "pictures"), ("Videos", "videos")] {
        if let Some(p) = bekende_map(nl) {
            s.push_str(&format!("{}: {}\n", en, p.display()));
        }
    }
    s.push_str(&format!("User folder: {}\n", thuis().display()));
    let c = cloudmappen();
    if c.is_empty() {
        s.push_str("Cloud folders: none found (no Dropbox, pCloud, OneDrive, Google Drive or iCloud folder on this computer).\n");
    }
    for (n, p) in c {
        s.push_str(&format!("{} (cloud): {}\n", n, p.display()));
    }
    s.push_str("Paths can also start with USB-stick\\ (the first USB stick), external disk\\ or the name of a drive.\n");
    s.push_str("Drives:\n");
    s.push_str(&schijven());
    s.push_str("You may also start a path with these names, like \"Dropbox\\Letters\\letter.docx\" or \"Documents\\note.txt\".\n");
    s
}

/// A path: environment variables, ~ and known folders (Desktop, Documents, Dropbox, pCloud, ...). Otherwise from your own folder.
pub fn pad(p: &str) -> Result<PathBuf, String> {
    let p = vervang_omgeving(p.trim().trim_matches('"'));
    if p.is_empty() {
        return Err("No path given.".into());
    }
    let th = thuis();
    let mut pb = if p == "~" {
        th.clone()
    } else if let Some(r) = p.strip_prefix("~\\").or_else(|| p.strip_prefix("~/")) {
        th.join(r)
    } else {
        PathBuf::from(&p)
    };
    if !pb.is_absolute() && !p.starts_with('\\') {
        let mut delen = p.splitn(2, ['\\', '/']);
        let eerste = delen.next().unwrap_or("");
        let rest = delen.next().unwrap_or("");
        pb = match bekende_map(eerste) {
            Some(b) if rest.is_empty() => b,
            Some(b) => b.join(rest),
            None => th.join(&p),
        };
    }
    // Clean up: remove . and ..
    let mut uit = PathBuf::new();
    for c in pb.components() {
        match c {
            std::path::Component::ParentDir => {
                uit.pop();
            }
            std::path::Component::CurDir => {}
            c => uit.push(c),
        }
    }
    Ok(uit)
}

pub fn grootte(b: u64) -> String {
    let f = b as f64;
    if b < 1024 {
        format!("{} B", b)
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", f / 1024.0)
    } else if b < 1024 * 1024 * 1024 {
        format!("{:.1} MB", f / 1048576.0)
    } else {
        format!("{:.2} GB", f / 1073741824.0)
    }
}

pub fn is_verborgen(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x2 != 0
}

pub fn tijd(t: std::io::Result<std::time::SystemTime>) -> String {
    t.ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// A simple pattern with * and ? (case does not matter).
/// Limits length and stars so a pathological pattern cannot hang the program.
pub fn past(naam: &str, patroon: &str) -> bool {
    if naam.len() > 1000 || patroon.len() > 200 {
        return false;
    }
    if patroon.chars().filter(|c| *c == '*').count() > 8 {
        return false;
    }
    fn p(n: &[char], q: &[char], diepte: usize) -> bool {
        if diepte > 64 {
            return false;
        }
        match q.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| p(&n[i..], &q[1..], diepte + 1)),
            Some('?') => !n.is_empty() && p(&n[1..], &q[1..], diepte + 1),
            Some(c) => !n.is_empty() && n[0] == *c && p(&n[1..], &q[1..], diepte + 1),
        }
    }
    let n: Vec<char> = naam.to_lowercase().chars().collect();
    let q: Vec<char> = patroon.to_lowercase().chars().collect();
    p(&n, &q, 0)
}

fn bestanden(map: &str, patroon: &str) -> Uitkomst {
    let p = pad(map)?;
    if !p.is_dir() {
        return Err(format!("Folder not found: {}", p.display()));
    }
    let mut mappen = vec![];
    let mut losse = vec![];
    for e in std::fs::read_dir(&p).map_err(|e| e.to_string())?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if is_verborgen(&m) {
            continue;
        }
        let naam = e.file_name().to_string_lossy().into_owned();
        if m.is_dir() {
            mappen.push(naam);
        } else if past(&naam, if patroon.is_empty() { "*" } else { patroon }) {
            losse.push((naam, m));
        }
    }
    mappen.sort_by_key(|s| s.to_lowercase());
    losse.sort_by_key(|s| s.0.to_lowercase());
    let mut s = format!("Folder {}\n", p.display());
    let mut n = 0;
    for m in mappen.iter().take(300) {
        s.push_str(&format!("[folder] {}\n", m));
        n += 1;
    }
    for (naam, m) in &losse {
        if n >= 300 {
            s.push_str("... (more)\n");
            break;
        }
        s.push_str(&format!("{}  ({}, {})\n", naam, grootte(m.len()), tijd(m.modified())));
        n += 1;
    }
    if n == 0 {
        return Ok(format!("The folder {} is empty.", p.display()));
    }
    Ok(s)
}

fn zoek_bestanden(map: &str, naam: &str) -> Uitkomst {
    let p = pad(if map.trim().is_empty() { "~" } else { map })?;
    if !p.is_dir() {
        return Err(format!("Folder not found: {}", p.display()));
    }
    if naam.trim().is_empty() {
        return Err("No name given.".into());
    }
    let z = naam.to_lowercase();
    let mut gevonden = vec![];
    let mut stapel = vec![p.clone()];
    let grens = Instant::now() + Duration::from_secs(25);
    while let Some(d) = stapel.pop() {
        if gevonden.len() >= 100 || Instant::now() > grens {
            break;
        }
        let Ok(lijst) = std::fs::read_dir(&d) else { continue };
        for e in lijst.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains(&z) {
                gevonden.push(e.path().display().to_string());
            }
            if let Ok(m) = std::fs::symlink_metadata(e.path()) {
                use std::os::windows::fs::MetadataExt;
                if m.is_dir() && m.file_attributes() & (0x2 | 0x4 | 0x400) == 0 {
                    stapel.push(e.path());
                }
            }
        }
    }
    let gestopt = Instant::now() > grens;
    if gevonden.is_empty() {
        return Ok(format!("Nothing found with \"{}\" in {}{}.", naam, p.display(), if gestopt { " (stopped after 25 seconds)" } else { "" }));
    }
    Ok(gevonden.join("\n") + if gestopt { "\n(stopped after 25 seconds)" } else { "" })
}

fn schrijf_bestand(g: &Gegevens) -> Uitkomst {
    use std::io::Write;
    let p = pad(&g.s("path"))?;
    if let Some(m) = p.parent() {
        std::fs::create_dir_all(m).map_err(|e| e.to_string())?;
    }
    let tekst = g.s("text").replace("\r\n", "\n").replace('\n', "\r\n");
    if p.exists() {
        crate::extra::bewaar_voor_overschrijven(&p);
    } else {
        crate::extra::onthoud(crate::extra::Stap::Gemaakt(p.clone()));
    }
    if g.b("append") {
        let nieuw = !p.exists();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).map_err(|e| e.to_string())?;
        if nieuw {
            let _ = f.write_all("\u{feff}".as_bytes());
        }
        f.write_all(tekst.as_bytes()).map_err(|e| e.to_string())?;
        return Ok(format!("Added to {}", p.display()));
    }
    std::fs::write(&p, format!("\u{feff}{}", tekst)).map_err(|e| e.to_string())?;
    Ok(format!("Written: {}", p.display()))
}

fn kopieer_map(a: &Path, b: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(b)?;
    for e in std::fs::read_dir(a)? {
        let e = e?;
        let doel = b.join(e.file_name());
        if e.file_type()?.is_dir() {
            kopieer_map(&e.path(), &doel)?;
        } else {
            std::fs::copy(e.path(), doel)?;
        }
    }
    Ok(())
}

fn kopieer(van: &str, naar: &str, verplaats: bool) -> Uitkomst {
    let a = pad(van)?;
    let mut b = pad(naar)?;
    let is_map = a.is_dir();
    if !is_map && !a.is_file() {
        return Err(format!("Not found: {}", a.display()));
    }
    if b.is_dir() {
        b = b.join(a.file_name().unwrap_or_default());
    }
    if b.exists() {
        return Err(format!("Already exists: {}. Choose another name, or delete it first.", b.display()));
    }
    if let Some(m) = b.parent() {
        let _ = std::fs::create_dir_all(m);
    }
    let r = if verplaats {
        std::fs::rename(&a, &b).or_else(|_| {
            if is_map {
                kopieer_map(&a, &b).and_then(|_| std::fs::remove_dir_all(&a))
            } else {
                std::fs::copy(&a, &b).and_then(|_| std::fs::remove_file(&a))
            }
        })
    } else if is_map {
        kopieer_map(&a, &b)
    } else {
        std::fs::copy(&a, &b).map(|_| ())
    };
    r.map_err(|e| e.to_string())?;
    crate::extra::onthoud(if verplaats { crate::extra::Stap::Verplaatst { van: a.clone(), naar: b.clone() } } else { crate::extra::Stap::Gemaakt(b.clone()) });
    Ok(format!("{} {}", if verplaats { "Moved to" } else { "Copied to" }, b.display()))
}

/// To the Recycle Bin (for undo), without the checks of delete.
pub fn naar_prullenbak(p: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    let mut van: Vec<u16> = p.display().to_string().encode_utf16().collect();
    van.push(0);
    van.push(0);
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(van.as_ptr()), fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16, ..Default::default() };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || p.exists() {
        return Err(format!("Could not move {} to the Recycle Bin.", p.display()));
    }
    Ok(())
}

fn verwijder(p: &str) -> Uitkomst {
    use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    use windows::Win32::UI::Shell::*;
    let p = pad(p)?;
    let s = p.display().to_string();
    if s.trim_end_matches('\\').len() <= 3 {
        return Err("A whole drive cannot be deleted.".into());
    }
    let verboden: Vec<Option<PathBuf>> = vec![
        std::env::var("SystemRoot").ok().map(PathBuf::from),
        Some(thuis()),
        std::env::var("ProgramFiles").ok().map(PathBuf::from),
        std::env::var("ProgramFiles(x86)").ok().map(PathBuf::from),
        bekende_map_windows(&FOLDERID_Desktop),
        bekende_map_windows(&FOLDERID_Documents),
    ];
    for v in verboden.into_iter().flatten() {
        if v.display().to_string().trim_end_matches('\\').eq_ignore_ascii_case(s.trim_end_matches('\\')) {
            return Err(format!("This folder may not be deleted: {}", s));
        }
    }
    if cloudmappen().iter().any(|(_, c)| c.display().to_string().trim_end_matches('\\').eq_ignore_ascii_case(s.trim_end_matches('\\'))) {
        return Err(format!("A whole cloud folder may not be deleted: {}", s));
    }
    if !p.exists() {
        return Err(format!("Not found: {}", s));
    }
    let mut van: Vec<u16> = s.encode_utf16().collect();
    van.push(0);
    van.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(van.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || p.exists() {
        return Err(format!("Could not move {} to the Recycle Bin (code {}).", s, r));
    }
    crate::extra::onthoud(crate::extra::Stap::Verwijderd(p.clone()));
    Ok(format!("Moved to the Recycle Bin: {}", s))
}

// ---------------------------------------------------------------- [C07] sound, media, clipboard, system, PowerShell, power

fn volume(g: &Gegevens) -> Uitkomst {
    let doe = g.s("do").to_lowercase();
    let vk = match doe.as_str() {
        "up" => 0xAF,
        "down" => 0xAE,
        "mute" => 0xAD,
        _ => return Err("\"do\" must be up, down or mute.".into()),
    };
    let keer = if vk == 0xAD { 1 } else { g.i("steps", 5).clamp(1, 50) };
    for _ in 0..keer {
        stuur(&[toets(vk, false), toets(vk, true)]);
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(if vk == 0xAD { "Mute switched.".into() } else { format!("Volume {} {} percent.", doe, keer * 2) })
}

fn media(doe: &str) -> Uitkomst {
    let vk = match doe.to_lowercase().as_str() {
        "play_pause" | "play" | "pause" => 0xB3,
        "next" => 0xB0,
        "previous" => 0xB1,
        "stop" => 0xB2,
        _ => return Err("\"do\" must be play_pause, next, previous or stop.".into()),
    };
    stuur(&[toets(vk, false), toets(vk, true)]);
    Ok(format!("Media key sent: {}", doe))
}

pub fn lees_klembord() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock, GlobalSize};
    use windows::Win32::Foundation::HGLOBAL;
    unsafe {
        let mut gelukt = false;
        for _ in 0..10 {
            if OpenClipboard(HWND::default()).is_ok() {
                gelukt = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !gelukt {
            return None;
        }
        let mut uit = None;
        if let Ok(h) = GetClipboardData(13) {
            let g = HGLOBAL(h.0 as _);
            let p = GlobalLock(g) as *const u16;
            if !p.is_null() {
                let max = GlobalSize(g) / 2;
                let mut n = 0;
                while n < max && *p.add(n) != 0 {
                    n += 1;
                }
                uit = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                let _ = GlobalUnlock(g);
            }
        }
        let _ = CloseClipboard();
        uit
    }
}

pub fn zet_klembord(tekst: &str) -> Result<(), String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let w: Vec<u16> = tekst.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut gelukt = false;
        for _ in 0..10 {
            if OpenClipboard(HWND::default()).is_ok() {
                gelukt = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !gelukt {
            return Err("The clipboard is busy.".into());
        }
        let _ = EmptyClipboard();
        let r = (|| -> Result<(), String> {
            let g = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2).map_err(|e| e.to_string())?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return Err("No memory for the clipboard.".into());
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(13, HANDLE(g.0 as _)).map_err(|e| e.to_string())?;
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    }
}

fn systeem() -> String {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = String::new();
    s.push_str(&format!("Now: {}\n", chrono::Local::now().format("%A %-d %B %Y %H:%M")));
    s.push_str(&format!("Windows: {}\n", windows_naam()));
    s.push_str(&format!("Computer: {}, user {}\n", std::env::var("COMPUTERNAME").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default()));
    let ms = unsafe { GetTickCount64() };
    let min = ms / 60000;
    s.push_str(&format!("Running for: {} days {} hours {} minutes\n", min / 1440, (min / 60) % 24, min % 60));
    unsafe {
        let mut ps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut ps).is_ok() && ps.BatteryFlag != 128 && ps.BatteryLifePercent != 255 {
            s.push_str(&format!("Battery: {}%{}\n", ps.BatteryLifePercent, if ps.ACLineStatus == 1 { ", charger connected" } else { ", on battery" }));
        }
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            s.push_str(&format!("Memory: {} free of {}\n", grootte(m.ullAvailPhys), grootte(m.ullTotalPhys)));
        }
        for st in stations() {
            let h = HSTRING::from(st.as_str());
            let soort = match GetDriveTypeW(&h) {
                2 => "removable",
                3 => "fixed",
                4 => "network",
                5 => "CD/DVD",
                _ => "other",
            };
            let mut vrij = 0u64;
            let mut totaal = 0u64;
            if GetDiskFreeSpaceExW(&h, Some(&mut vrij), Some(&mut totaal), None).is_ok() {
                s.push_str(&format!("Drive {} {}: {} free of {} ({})\n", st, volume_naam(&st), grootte(vrij), grootte(totaal), soort));
            }
        }
    }
    s.push_str(&format!("User's window: {}\n", doel().map(titel).unwrap_or_else(|| "(none)".into())));
    s.push_str(&format!("Pally Bediening runs as administrator: {}\n", if crate::beheer::is_beheerder() { "yes" } else { "no" }));
    s
}

pub fn windows_naam() -> String {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let k = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let mut naam = register_tekst(HKEY_LOCAL_MACHINE, k, "ProductName").unwrap_or_else(|| "Windows".into());
    let bouw: u32 = register_tekst(HKEY_LOCAL_MACHINE, k, "CurrentBuildNumber").and_then(|s| s.parse().ok()).unwrap_or(0);
    if bouw >= 22000 {
        naam = naam.replace("Windows 10", "Windows 11");
    }
    format!("{} {} (build {})", naam, register_tekst(HKEY_LOCAL_MACHINE, k, "DisplayVersion").unwrap_or_default(), bouw)
}

/// Run a PowerShell command (hidden), with custom environment variables. Returns the output.
pub fn powershell(opdracht: &str, omgeving: &[(&str, &str)], seconden: u64) -> Uitkomst {
    use base64::Engine;
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    let volledig = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ProgressPreference = 'SilentlyContinue'; {}", opdracht);
    let utf16: Vec<u8> = volledig.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    let gecodeerd = base64::engine::general_purpose::STANDARD.encode(utf16);
    let mut c = std::process::Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &gecodeerd])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .creation_flags(0x0800_0000);
    for (k, v) in omgeving {
        c.env(k, v);
    }
    let mut kind = c.spawn().map_err(|e| format!("PowerShell could not start: {}", e))?;
    let mut uit = kind.stdout.take().unwrap();
    let mut fout = kind.stderr.take().unwrap();
    let a = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = uit.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let b = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = fout.read_to_end(&mut v);
        String::from_utf8_lossy(&v).into_owned()
    });
    let grens = Instant::now() + Duration::from_secs(seconden);
    let mut gestopt = false;
    let code = loop {
        if let Ok(Some(s)) = kind.try_wait() {
            break s.code().unwrap_or(-1);
        }
        if Instant::now() > grens {
            let _ = kind.kill();
            gestopt = true;
            break -1;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let uit = a.join().unwrap_or_default();
    let fout = b.join().unwrap_or_default();
    let k = |s: &str| if s.chars().count() > 10000 { kort(s, 10000) } else { s.to_string() };
    let mut r = if gestopt { format!("Stopped after {} seconds. Output so far:\n{}", seconden, k(&uit)) } else { format!("Exit code {}.\n{}", code, k(&uit)) };
    if !fout.trim().is_empty() {
        r.push_str("\nErrors:\n");
        r.push_str(&k(&fout));
    }
    Ok(r)
}

fn aan_uit_tekst(doe: &str) -> String {
    match doe.to_lowercase().as_str() {
        "lock" => t("De computer vergrendelen", "Lock the computer"),
        "sign_out" => t("Afmelden (niet opgeslagen werk gaat verloren)", "Sign out (unsaved work is lost)"),
        "sleep" => t("De computer in slaapstand zetten", "Put the computer to sleep"),
        "restart" => t("De computer opnieuw opstarten (niet opgeslagen werk gaat verloren)", "Restart the computer (unsaved work is lost)"),
        "shutdown" => t("De computer uitzetten (niet opgeslagen werk gaat verloren)", "Shut down the computer (unsaved work is lost)"),
        _ => t("Aan/uit: ", "Power: ") + doe,
    }
}

fn shutdown(args: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("shutdown.exe").args(args.split(' ')).creation_flags(0x0800_0000).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn aan_uit(doe: &str) -> Uitkomst {
    match doe.to_lowercase().as_str() {
        "lock" => {
            unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.map_err(|e| e.to_string())?;
            Ok("Locked.".into())
        }
        "sign_out" => {
            shutdown("/l")?;
            Ok("Signing out.".into())
        }
        "sleep" => {
            unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) };
            Ok("The computer went to sleep and woke up again.".into())
        }
        "restart" => {
            shutdown("/r /t 10")?;
            Ok("Restarting in 10 seconds.".into())
        }
        "shutdown" => {
            shutdown("/s /t 10")?;
            Ok("Shutting down in 10 seconds.".into())
        }
        _ => Err("\"do\" must be lock, sign_out, sleep, restart or shutdown.".into()),
    }
}
