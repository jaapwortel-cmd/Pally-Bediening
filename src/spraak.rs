//! Taken from Computer Afstandsbediening (app/src/spraak.rs, 0.5.1).
//! Speaking announcements:
//! - JAWS via the JAWS COM API (FreedomSci.JawsApi, SayString) if JAWS is running;
//! - otherwise via the window (a live region that NVDA and Narrator read) if the program is in front;
//! - otherwise with the Windows voice (SAPI), so an announcement is always audible.
//! Every announcement also goes into the log.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{BSTR, GUID, HSTRING, PCWSTR, VARIANT};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Media::Speech::{ISpVoice, SpVoice};
use windows::Win32::System::Com::{
    CLSIDFromProgID, CoCreateInstance, CoInitializeEx, IDispatch, CLSCTX_ALL, COINIT_APARTMENTTHREADED, DISPATCH_METHOD, DISPPARAMS,
};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

pub static STIL: AtomicBool = AtomicBool::new(false);
static TX: OnceLock<Mutex<mpsc::Sender<String>>> = OnceLock::new();
type UiMelder = Box<dyn Fn(String) + Send + Sync>;
static UI: OnceLock<UiMelder> = OnceLock::new();

/// The window speaks an announcement via a live region (only if it is in front).
pub fn zet_ui_melder(f: impl Fn(String) + Send + Sync + 'static) {
    let _ = UI.set(Box::new(f));
}

pub fn zeg(tekst: &str) {
    crate::basis::schrijf(&format!("Announcement: {}", tekst));
    zeg_zonder_log(tekst);
}

pub fn zeg_zonder_log(tekst: &str) {
    if STIL.load(Ordering::SeqCst) || tekst.trim().is_empty() {
        return;
    }
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::Builder::new().name("spraak".into()).spawn(move || spraak_draad(rx)).expect("spraakdraad");
        Mutex::new(tx)
    });
    let _ = crate::basis::slot(tx).send(tekst.to_string());
}

/// Is a window of this program in front?
pub fn wij_vooraan() -> bool {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == std::process::id()
    }
}

pub fn proces_draait(naam: &str) -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut gevonden = false;
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
                if exe.eq_ignore_ascii_case(naam) {
                    gevonden = true;
                    break;
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        gevonden
    }
}

fn spraak_draad(rx: mpsc::Receiver<String>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut jaws: Option<IDispatch> = None;
    let mut sapi: Option<ISpVoice> = None;
    let mut jaws_draait = false;
    let mut laatste_check = Instant::now() - Duration::from_secs(60);
    while let Ok(tekst) = rx.recv() {
        if laatste_check.elapsed() > Duration::from_secs(5) {
            jaws_draait = proces_draait("jfw.exe");
            laatste_check = Instant::now();
        }
        if jaws_draait {
            if jaws.is_none() {
                jaws = maak_jaws();
            }
            if let Some(j) = &jaws {
                if unsafe { jaws_zeg(j, &tekst) }.is_ok() {
                    continue;
                }
                jaws = None;
            }
        }
        if wij_vooraan() {
            if let Some(ui) = UI.get() {
                ui(tekst.clone());
                continue;
            }
        }
        if sapi.is_none() {
            sapi = unsafe { CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL) }.ok();
        }
        if let Some(v) = &sapi {
            let h = HSTRING::from(tekst.as_str());
            unsafe {
                let _ = v.Speak(PCWSTR(h.as_ptr()), 1, None); // 1 = asynchronous
            }
        }
    }
}

fn maak_jaws() -> Option<IDispatch> {
    unsafe {
        let clsid = CLSIDFromProgID(&HSTRING::from("FreedomSci.JawsApi")).ok()?;
        CoCreateInstance::<_, IDispatch>(&clsid, None, CLSCTX_ALL).ok()
    }
}

unsafe fn jaws_zeg(disp: &IDispatch, tekst: &str) -> windows::core::Result<()> {
    let naam = HSTRING::from("SayString");
    let namen = [PCWSTR(naam.as_ptr())];
    let mut id = 0i32;
    disp.GetIDsOfNames(&GUID::zeroed(), namen.as_ptr(), 1, 0x0409, &mut id)?;
    // Arguments in reverse order: first bFlush (false), then the text.
    let mut args = [VARIANT::from(false), VARIANT::from(BSTR::from(tekst))];
    let params = DISPPARAMS { rgvarg: args.as_mut_ptr(), rgdispidNamedArgs: std::ptr::null_mut(), cArgs: 2, cNamedArgs: 0 };
    disp.Invoke(id, &GUID::zeroed(), 0, DISPATCH_METHOD, &params, None, None, None)
}
