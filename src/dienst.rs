//! [D01] Working on the sign-in screen and after a restart (Jaap's wish, 7 Dec 2026).
//! Same setup as the service in Jaap's own Computer Afstandsbediening (and how AnyDesk and TeamViewer do it):
//! - The "PallyBediening" service runs as SYSTEM and starts with Windows, before anyone signs in.
//!   The program is in Program Files for that, so a normal user cannot replace it.
//! - The service starts a helper (the same exe with --beveiligd) as SYSTEM in the session of whoever is at the
//!   computer, on the secure desktop (winsta0\winlogon). Only such a helper may send keys on the sign-in screen,
//!   the lock screen, and for admin prompts (UAC).
//! - If the normal program is not running (nobody signed in, or just restarted), the helper asks Pally every minute
//!   whether something was requested via WhatsApp, with only a few actions (see gesprek::OP_INLOGSCHERM). With sign_in
//!   the helper types the Windows password that Jaap saved on the computer; Pally never sees that password.
//! - The normal program talks to the service through a named pipe: it passes the Pally link, the settings
//!   and the password, and asks for keys on a secure screen. The service accepts only the same exe
//!   (same SHA-256 as the one in Program Files).
//! - Everything for the service is in C:\ProgramData\Pally Bediening, only for SYSTEM and admins, encrypted
//!   with SYSTEM's DPAPI.

use crate::basis::{self, t};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HWND, INVALID_HANDLE_VALUE};

pub const DIENST_NAAM: &str = "PallyBediening";
const DIENST_TITEL: &str = "Pally Bediening (inlogscherm)";
const PIJP: &str = r"\\.\pipe\PallyBediening-dienst";

/// One JSON line per message, between program, service and helper.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Bericht {
    pub t: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tekst: String,
}

impl Bericht {
    fn nieuw(t: &str, tekst: &str) -> Bericht {
        Bericht { t: t.into(), tekst: tekst.into() }
    }
    fn regel(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_default();
        s.push('\n');
        s
    }
}

// ==================================================================== folders

/// Where the service lives: C:\Program Files\Pally Bediening.
pub fn programma_map() -> PathBuf {
    PathBuf::from(std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).unwrap_or_else(|_| r"C:\Program Files".into())).join("Pally Bediening")
}

pub fn dienst_exe() -> PathBuf {
    programma_map().join("PallyBediening.exe")
}

/// C:\ProgramData\Pally Bediening (SYSTEM and admins only).
pub fn data_map() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join("Pally Bediening")
}

fn hash_bestand(p: &std::path::Path) -> Option<Vec<u8>> {
    let b = std::fs::read(p).ok()?;
    Some(ring::digest::digest(&ring::digest::SHA256, &b).as_ref().to_vec())
}

fn wachtwoord_pad() -> PathBuf {
    data_map().join("inlog.dat")
}

/// Only in the service and the helper (SYSTEM): the saved Windows password.
fn lees_wachtwoord() -> Option<String> {
    let b = std::fs::read(wachtwoord_pad()).ok()?;
    let b = basis::ontsleutel(&b)?;
    String::from_utf8(b).ok().filter(|s| !s.is_empty())
}

// ==================================================================== install (as administrator)

mod scm {
    use super::*;
    use windows::Win32::System::Services::*;

    pub struct Sc(pub SC_HANDLE);
    impl Drop for Sc {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }

    pub fn beheer(toegang: u32) -> Result<Sc, String> {
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), toegang).map(Sc).map_err(|e| format!("Servicebeheer kan niet worden geopend: {e}")) }
    }

    pub fn open(toegang: u32) -> Result<Sc, String> {
        let m = beheer(SC_MANAGER_CONNECT)?;
        unsafe { OpenServiceW(m.0, &HSTRING::from(DIENST_NAAM), toegang).map(Sc).map_err(|e| e.to_string()) }
    }

    pub fn status(s: &Sc) -> Option<SERVICE_STATUS_CURRENT_STATE> {
        let mut st = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(s.0, &mut st).ok()? };
        Some(st.dwCurrentState)
    }

    pub fn stop(s: &Sc) {
        let mut st = SERVICE_STATUS::default();
        unsafe {
            let _ = ControlService(s.0, SERVICE_CONTROL_STOP, &mut st);
        }
        for _ in 0..50 {
            if status(s) == Some(SERVICE_STOPPED) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Is the service installed?
pub fn geinstalleerd() -> bool {
    use windows::Win32::System::Services::SERVICE_QUERY_STATUS;
    scm::open(SERVICE_QUERY_STATUS).is_ok()
}

/// Asks Windows for admin rights (Jaap answers that prompt himself) and installs or removes the service.
pub fn vraag_installeren(installeren: bool) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let Ok(exe) = std::env::current_exe() else { return false };
    let opdracht = if installeren { "--installeer-dienst" } else { "--verwijder-dienst" };
    let r = unsafe { ShellExecuteW(HWND::default(), &HSTRING::from("runas"), &HSTRING::from(exe.as_os_str()), &HSTRING::from(opdracht), PCWSTR::null(), SW_HIDE) };
    r.0 as isize > 32
}

fn verborgen(programma: &str, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(programma).args(args).creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false)
}

/// --installeer-dienst (as administrator): exe to Program Files, lock down data folder, create and start service.
pub fn installeer() -> Result<(), String> {
    use windows::Win32::System::Services::*;
    let bron = std::env::current_exe().map_err(|e| e.to_string())?;
    let doel = dienst_exe();
    let bestaand = scm::open(SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_START).ok();
    if let Some(s) = &bestaand {
        scm::stop(s);
        stop_hulpjes();
    }
    std::fs::create_dir_all(programma_map()).map_err(|e| format!("De map {} kan niet worden gemaakt: {e}", programma_map().display()))?;
    if bron != doel {
        let mut laatste = None;
        for _ in 0..20 {
            match std::fs::copy(&bron, &doel) {
                Ok(_) => {
                    laatste = None;
                    break;
                }
                Err(e) => {
                    laatste = Some(e);
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        }
        if let Some(e) = laatste {
            return Err(format!("Het programma kan niet naar {} worden gekopieerd: {e}", doel.display()));
        }
    }
    // The data folder: SYSTEM (S-1-5-18) and admins (S-1-5-32-544) only.
    let data = data_map();
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let d = data.display().to_string();
    if !verborgen("icacls", &[&d, "/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"]) {
        return Err(format!("De map {} kan niet worden afgeschermd.", d));
    }
    let s = match bestaand {
        Some(s) => s,
        None => {
            let m = scm::beheer(SC_MANAGER_CREATE_SERVICE | SC_MANAGER_CONNECT)?;
            let pad = format!("\"{}\" --dienst", doel.display());
            let h = unsafe {
                CreateServiceW(
                    m.0,
                    &HSTRING::from(DIENST_NAAM),
                    &HSTRING::from(DIENST_TITEL),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    &HSTRING::from(pad),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            }
            .map_err(|e| format!("De service kan niet worden aangemaakt: {e}"))?;
            scm::Sc(h)
        }
    };
    // After a failure, restart automatically (after 10 seconds, again and again).
    verborgen("sc", &["failure", DIENST_NAAM, "reset=", "86400", "actions=", "restart/10000/restart/10000/restart/60000"]);
    unsafe { StartServiceW(s.0, None) }.map_err(|e| format!("De service start niet: {e}"))?;
    Ok(())
}

/// --verwijder-dienst (as administrator): the saved password and the link are removed too.
pub fn verwijder() -> Result<(), String> {
    use windows::Win32::System::Services::*;
    let s = scm::open(SERVICE_STOP | SERVICE_QUERY_STATUS | 0x10000 /* DELETE */)?;
    scm::stop(&s);
    stop_hulpjes();
    unsafe { DeleteService(s.0) }.map_err(|e| format!("De service kan niet worden verwijderd: {e}"))?;
    drop(s);
    std::thread::sleep(Duration::from_millis(500));
    let _ = std::fs::remove_file(dienst_exe());
    let _ = std::fs::remove_dir(programma_map());
    let _ = std::fs::remove_dir_all(data_map());
    Ok(())
}

/// Stop helpers that are still running (from Program Files), so the file can be replaced.
fn stop_hulpjes() {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};
    let doel = dienst_exe().to_string_lossy().to_lowercase();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, e.th32ProcessID) {
                let mut buf = [0u16; 1024];
                let mut n = buf.len() as u32;
                if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok()
                    && String::from_utf16_lossy(&buf[..n as usize]).to_lowercase() == doel
                    && e.th32ProcessID != std::process::id()
                {
                    let _ = TerminateProcess(p, 0);
                }
                let _ = CloseHandle(p);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
}

// ==================================================================== the service itself (--dienst)

static STOPPEN: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<isize> = Mutex::new(0);

/// Started by Windows with --dienst.
pub fn draai_dienst() {
    use windows::Win32::System::Services::*;
    let mut naam: Vec<u16> = DIENST_NAAM.encode_utf16().chain(std::iter::once(0)).collect();
    let tabel = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(naam.as_mut_ptr()), lpServiceProc: Some(dienst_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR::null(), lpServiceProc: None },
    ];
    unsafe {
        let _ = StartServiceCtrlDispatcherW(tabel.as_ptr());
    }
}

fn zet_status(toestand: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE) {
    use windows::Win32::System::Services::*;
    let h = *STATUS.lock().unwrap();
    if h == 0 {
        return;
    }
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: toestand,
        dwControlsAccepted: if toestand == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 3000,
    };
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(h as _), &st);
    }
}

unsafe extern "system" fn dienst_handler(control: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    use windows::Win32::System::Services::*;
    if control == SERVICE_CONTROL_STOP || control == SERVICE_CONTROL_SHUTDOWN {
        STOPPEN.store(true, Ordering::SeqCst);
        zet_status(SERVICE_STOP_PENDING);
    }
    0
}

/// Folder for the service and the helper: link, settings and SYSTEM log.
fn gebruik_data_map() {
    let _ = std::fs::create_dir_all(data_map());
    basis::zet_eigen_map(data_map());
}

unsafe extern "system" fn dienst_main(_: u32, _: *mut PWSTR) {
    use windows::Win32::System::Services::*;
    match RegisterServiceCtrlHandlerExW(&HSTRING::from(DIENST_NAAM), Some(dienst_handler), None) {
        Ok(h) => *STATUS.lock().unwrap() = h.0 as isize,
        Err(_) => return,
    }
    zet_status(SERVICE_RUNNING);
    gebruik_data_map();
    basis::schrijf(&format!("Service started (version {}).", basis::VERSIE));
    let dienst = Arc::new(Dienst::nieuw());
    {
        let d = dienst.clone();
        std::thread::spawn(move || d.pijp_lus());
    }
    dienst.hulpje_lus();
    dienst.stop_hulpje();
    basis::schrijf("Service stopped.");
    zet_status(SERVICE_STOPPED);
}

struct Hulpje {
    proces: HANDLE,
    sessie: u32,
    invoer: std::fs::File,
}

struct Dienst {
    hulpje: Mutex<Option<Hulpje>>,
    /// How many normal programs are connected (so someone is signed in and the program is running).
    programma_aanwezig: AtomicU32,
    /// What the helper should do now: ask Pally (true) or wait.
    hulpje_vraagt: AtomicBool,
    eigen_hash: Option<Vec<u8>>,
}

// HANDLE is a raw pointer; the service only uses it behind a Mutex.
unsafe impl Send for Dienst {}
unsafe impl Sync for Dienst {}

impl Dienst {
    fn nieuw() -> Dienst {
        Dienst {
            hulpje: Mutex::new(None),
            programma_aanwezig: AtomicU32::new(0),
            hulpje_vraagt: AtomicBool::new(false),
            eigen_hash: std::env::current_exe().ok().and_then(|p| hash_bestand(&p)),
        }
    }

    fn naar_hulpje(&self, b: &Bericht) -> bool {
        let mut h = self.hulpje.lock().unwrap();
        match h.as_mut() {
            Some(h) => h.invoer.write_all(b.regel().as_bytes()).and_then(|_| h.invoer.flush()).is_ok(),
            None => false,
        }
    }

    /// Makes sure the helper runs in the session of whoever is at the computer, and says whether it should ask Pally.
    fn hulpje_lus(&self) {
        use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
        use windows::Win32::System::Threading::GetExitCodeProcess;
        let mut laatst_gezegd = Instant::now();
        while !STOPPEN.load(Ordering::SeqCst) {
            let sessie = unsafe { WTSGetActiveConsoleSessionId() };
            let opnieuw = {
                let h = self.hulpje.lock().unwrap();
                match h.as_ref() {
                    None => true,
                    Some(h) => {
                        let mut code = 0u32;
                        let leeft = unsafe { GetExitCodeProcess(h.proces, &mut code) }.is_ok() && code == 259;
                        !leeft || h.sessie != sessie
                    }
                }
            };
            if opnieuw && sessie != 0xFFFF_FFFF {
                self.stop_hulpje();
                match start_hulpje(sessie) {
                    Ok(h) => {
                        basis::schrijf(&format!("Helper started in session {sessie}."));
                        *self.hulpje.lock().unwrap() = Some(h);
                    }
                    Err(e) => basis::fout("Service: starting helper", e),
                }
            }
            // Ask Pally when the normal program is not there, Pally is linked, and remote access is on.
            basis::zet_eigen_map(data_map()); // instellingen opnieuw lezen
            let moet = self.programma_aanwezig.load(Ordering::SeqCst) == 0 && crate::pally::gekoppeld() && crate::gesprek::afstand_aan();
            if moet != self.hulpje_vraagt.load(Ordering::SeqCst) || laatst_gezegd.elapsed() > Duration::from_secs(60) {
                if self.naar_hulpje(&Bericht::nieuw("rol", if moet { "vragen" } else { "wachten" })) {
                    if moet != self.hulpje_vraagt.swap(moet, Ordering::SeqCst) {
                        basis::schrijf(if moet {
                            "The normal program is not running: the helper now asks Pally for actions itself."
                        } else {
                            "The normal program is running (or Pally is not linked): the helper waits."
                        });
                    }
                    laatst_gezegd = Instant::now();
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn stop_hulpje(&self) {
        use windows::Win32::System::Threading::TerminateProcess;
        if let Some(h) = self.hulpje.lock().unwrap().take() {
            unsafe {
                let _ = TerminateProcess(h.proces, 0);
                let _ = CloseHandle(h.proces);
            }
        }
        self.hulpje_vraagt.store(false, Ordering::SeqCst);
    }

    fn pijp_lus(self: Arc<Self>) {
        while !STOPPEN.load(Ordering::SeqCst) {
            match maak_pijp() {
                Ok(h) => {
                    let d = self.clone();
                    let ruw = h.0 as isize;
                    std::thread::spawn(move || d.behandel_programma(HANDLE(ruw as _)));
                }
                Err(e) => {
                    basis::fout("Service: waiting for the program", e);
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        }
    }

    fn behandel_programma(&self, h: HANDLE) {
        use std::os::windows::io::FromRawHandle;
        let client = client_exe(h);
        let goed = match (&client, &self.eigen_hash) {
            (Some(p), Some(eigen)) => hash_bestand(p).as_ref() == Some(eigen),
            _ => false,
        };
        let bestand = unsafe { std::fs::File::from_raw_handle(h.0) };
        if !goed {
            basis::schrijf("Service: a program that is not the same version tried to talk to the service; refused.");
            let mut b = bestand;
            let _ = b.write_all(Bericht::nieuw("andere_versie", "").regel().as_bytes());
            return;
        }
        let Ok(mut schrijver) = bestand.try_clone() else { return };
        self.programma_aanwezig.fetch_add(1, Ordering::SeqCst);
        let _ = schrijver.write_all(Bericht::nieuw("welkom", "").regel().as_bytes());
        for regel in BufReader::new(bestand).lines() {
            let Ok(regel) = regel else { break };
            let Ok(b) = serde_json::from_str::<Bericht>(&regel) else { continue };
            let antwoord = self.behandel(&b);
            if schrijver.write_all(antwoord.regel().as_bytes()).is_err() {
                break;
            }
        }
        self.programma_aanwezig.fetch_sub(1, Ordering::SeqCst);
    }

    /// One request from the normal program. What comes in (password, key, text) never goes in the log.
    fn behandel(&self, b: &Bericht) -> Bericht {
        let ok = |tekst: &str| Bericht::nieuw("ok", tekst);
        let fout = |tekst: &str| Bericht::nieuw("fout", tekst);
        match b.t.as_str() {
            "sleutel" => {
                // The link with Pally: the newest wins (the helper may have refreshed it too).
                crate::pally::neem_over(&b.tekst);
                match crate::pally::als_tekst() {
                    Some(s) if s != b.tekst => ok(&s),
                    _ => ok(""),
                }
            }
            "ontkoppel" => {
                crate::pally::ontkoppel();
                ok("")
            }
            "instellingen" => {
                let pad = data_map().join("instellingen.txt");
                match basis::veilig_schrijven(&pad, b.tekst.as_bytes()) {
                    Ok(_) => {
                        basis::zet_eigen_map(data_map());
                        ok("")
                    }
                    Err(e) => fout(&e.to_string()),
                }
            }
            "wachtwoord" => {
                if b.tekst.is_empty() {
                    let _ = std::fs::remove_file(wachtwoord_pad());
                    basis::schrijf("Service: the saved Windows password was removed.");
                    return ok("");
                }
                match basis::versleutel(b.tekst.as_bytes()) {
                    Some(v) => match basis::veilig_schrijven(&wachtwoord_pad(), &v) {
                        Ok(_) => {
                            basis::schrijf("Service: a Windows password was saved (encrypted).");
                            ok("")
                        }
                        Err(e) => fout(&e.to_string()),
                    },
                    None => fout("encryption failed"),
                }
            }
            "status" => ok(if lees_wachtwoord().is_some() { "wachtwoord" } else { "" }),
            "toetsen" | "typ" | "inloggen" => {
                if self.naar_hulpje(b) {
                    ok("")
                } else {
                    fout("The helper on the secure screen is not running.")
                }
            }
            _ => fout("unknown"),
        }
    }
}

/// A named pipe that only SYSTEM and signed-in users can open; waits until someone connects.
fn maak_pijp() -> Result<HANDLE, String> {
    use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from("D:(A;;GA;;;SY)(A;;GRGW;;;IU)"), 1, &mut sd, None).map_err(|e| e.to_string())?;
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
        let h = CreateNamedPipeW(&HSTRING::from(PIJP), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 65536, 65536, 0, Some(&sa));
        if h == INVALID_HANDLE_VALUE || h.is_invalid() {
            return Err("De pijp kan niet worden gemaakt.".into());
        }
        if let Err(e) = ConnectNamedPipe(h, None) {
            // ERROR_PIPE_CONNECTED (535): someone was already there; that is fine.
            if e.code().0 as u32 & 0xFFFF != 535 {
                let _ = CloseHandle(h);
                return Err(e.to_string());
            }
        }
        Ok(h)
    }
}

/// The program on the other end of the pipe.
fn client_exe(h: HANDLE) -> Option<PathBuf> {
    use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let mut pid = 0u32;
        GetNamedPipeClientProcessId(h, &mut pid).ok()?;
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
    }
}

/// Start the helper as SYSTEM in the given session, on the secure desktop, with a pipe as input.
fn start_hulpje(sessie: u32) -> Result<Hulpje, String> {
    use std::os::windows::io::FromRawHandle;
    use windows::Win32::Foundation::{SetHandleInformation, HANDLE_FLAGS};
    use windows::Win32::Security::{DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId, SECURITY_ATTRIBUTES, TOKEN_ALL_ACCESS};
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW};
    unsafe {
        let mut eigen = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut eigen).map_err(|e| format!("token: {e}"))?;
        let mut token = HANDLE::default();
        let r = DuplicateTokenEx(eigen, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut token);
        let _ = CloseHandle(eigen);
        r.map_err(|e| format!("token kopiëren: {e}"))?;
        let mut s = sessie;
        SetTokenInformation(token, TokenSessionId, &mut s as *mut u32 as *const _, 4).map_err(|e| format!("sessie: {e}"))?;

        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: true.into() };
        let mut lees = HANDLE::default();
        let mut schrijf = HANDLE::default();
        CreatePipe(&mut lees, &mut schrijf, Some(&sa), 0).map_err(|e| format!("pijp: {e}"))?;
        let _ = SetHandleInformation(schrijf, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));

        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut opdracht: Vec<u16> = format!("\"{}\" --beveiligd", exe.display()).encode_utf16().chain(std::iter::once(0)).collect();
        let mut bureaublad: Vec<u16> = "winsta0\\winlogon".encode_utf16().chain(std::iter::once(0)).collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(bureaublad.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: lees,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(token, PCWSTR::null(), PWSTR(opdracht.as_mut_ptr()), None, None, true, CREATE_NO_WINDOW, None, PCWSTR::null(), &si, &mut pi);
        let _ = CloseHandle(lees);
        let _ = CloseHandle(token);
        if let Err(e) = r {
            let _ = CloseHandle(schrijf);
            return Err(format!("starten: {e}"));
        }
        let _ = CloseHandle(pi.hThread);
        Ok(Hulpje { proces: pi.hProcess, sessie, invoer: std::fs::File::from_raw_handle(schrijf.0) })
    }
}

// ==================================================================== in the normal program: talking to the service

struct Verbinding {
    schrijver: std::fs::File,
    lezer: BufReader<std::fs::File>,
}

static VERBINDING: Mutex<Option<Verbinding>> = Mutex::new(None);
static MET_DIENST: AtomicBool = AtomicBool::new(false);

/// Is the service there and may this program talk to it?
pub fn verbonden() -> bool {
    MET_DIENST.load(Ordering::SeqCst)
}

/// One request to the service; the reply comes back right away.
fn vraag_dienst(b: &Bericht) -> Result<Bericht, String> {
    let mut g = VERBINDING.lock().unwrap();
    let Some(v) = g.as_mut() else { return Err(t("De service voor het inlogscherm draait niet.", "The sign-in screen service is not running.")) };
    let mut regel = String::new();
    let r = v.schrijver.write_all(b.regel().as_bytes()).and_then(|_| v.lezer.read_line(&mut regel));
    match r {
        Ok(n) if n > 0 => serde_json::from_str::<Bericht>(&regel).map_err(|e| e.to_string()),
        _ => {
            *g = None;
            MET_DIENST.store(false, Ordering::SeqCst);
            Err(t("De verbinding met de service is weg.", "The connection to the service is lost."))
        }
    }
}

/// Sends keys ("toetsen"), text ("typ") or "inloggen" to the helper on the secure screen.
pub fn stuur(soort: &str, tekst: &str) -> Result<(), String> {
    let a = vraag_dienst(&Bericht::nieuw(soort, tekst))?;
    if a.t == "ok" {
        Ok(())
    } else if a.tekst == "no_password" {
        Err("No Windows password is saved on this computer. The user can save it in Pally Bediening: menu Settings, Sign-in screen.".into())
    } else {
        Err(a.tekst)
    }
}

/// Save the Windows password in the service (empty = remove). Goes only through the secure pipe.
pub fn bewaar_wachtwoord(wachtwoord: &str) -> Result<(), String> {
    let a = vraag_dienst(&Bericht::nieuw("wachtwoord", wachtwoord))?;
    if a.t == "ok" { Ok(()) } else { Err(a.tekst) }
}

/// Does the service have a saved password? (None = do not know, no service)
pub fn heeft_wachtwoord() -> Option<bool> {
    vraag_dienst(&Bericht::nieuw("status", "")).ok().map(|a| a.tekst == "wachtwoord")
}

/// After unlinking in the program: in the service too.
pub fn ontkoppel() {
    let _ = vraag_dienst(&Bericht::nieuw("ontkoppel", ""));
}

/// Gives the link and settings to the service, and takes a newer link back.
fn deel_alles() -> Result<(), String> {
    if let Some(s) = crate::pally::als_tekst() {
        let a = vraag_dienst(&Bericht::nieuw("sleutel", &s))?;
        if a.t == "ok" && !a.tekst.is_empty() && crate::pally::neem_over(&a.tekst) {
            basis::schrijf("Took over the newer Pally link from the service.");
        }
    }
    let inst = std::fs::read_to_string(basis::eigen_map().join("instellingen.txt")).unwrap_or_default();
    vraag_dienst(&Bericht::nieuw("instellingen", &inst))?;
    Ok(())
}

/// Start talking to the service (in the background): pass the link and settings every 20 seconds.
pub fn start_koppeling() {
    std::thread::Builder::new()
        .name("service".into())
        .spawn(move || {
            let mut andere_versie_gemeld = false;
            loop {
                if !verbonden() {
                    if !geinstalleerd() {
                        std::thread::sleep(Duration::from_secs(30));
                        continue;
                    }
                    let Ok(pijp) = std::fs::OpenOptions::new().read(true).write(true).open(PIJP) else {
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    };
                    let Ok(schrijver) = pijp.try_clone() else { continue };
                    let mut lezer = BufReader::new(pijp);
                    let mut eerste = String::new();
                    if lezer.read_line(&mut eerste).is_err() || eerste.contains("andere_versie") {
                        if !andere_versie_gemeld && eerste.contains("andere_versie") {
                            andere_versie_gemeld = true;
                            basis::schrijf("The service belongs to another version. Turn Working on the sign-in screen on again.");
                        }
                        std::thread::sleep(Duration::from_secs(60));
                        continue;
                    }
                    *VERBINDING.lock().unwrap() = Some(Verbinding { schrijver, lezer });
                    MET_DIENST.store(true, Ordering::SeqCst);
                    basis::schrijf("Connected to the service: the sign-in screen, lock screen and admin prompts can be controlled.");
                }
                if let Err(e) = deel_alles() {
                    basis::schrijf(&format!("Service: {}", e));
                }
                std::thread::sleep(Duration::from_secs(20));
            }
        })
        .ok();
}

/// Is a secure screen in front (sign-in screen, lock screen or an admin prompt)?
pub fn beveiligd_scherm() -> bool {
    use windows::Win32::System::StationsAndDesktops::{CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, UOI_NAME};
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
        let mut buf = [0u16; 64];
        let mut n = 0u32;
        let ok = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(buf.as_mut_ptr() as *mut _), (buf.len() * 2) as u32, Some(&mut n)).is_ok();
        let _ = CloseDesktop(d);
        if !ok {
            return true;
        }
        let naam = String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1).min(buf.len())]);
        !naam.eq_ignore_ascii_case("Default")
    }
}

/// The sign_in action. In the helper: sign in itself. In the normal program: through the service, if the screen is locked.
pub fn log_in() -> Result<String, String> {
    if crate::gesprek::INLOGSCHERM.load(Ordering::SeqCst) {
        // No saved password: then this user (like Jaap) has no Windows password; just Enter.
        let w = lees_wachtwoord().unwrap_or_default();
        typ_wachtwoord(&w);
        return Ok(if w.is_empty() {
            "Pressed Enter on the sign-in screen (no Windows password is saved, so the account has none). Wait about 30 seconds, then read_window: if the sign-in screen asks for a password, tell the user to save it in Pally Bediening (menu Settings, Sign-in screen)."
        } else {
            "Typed the saved password and pressed Enter. Wait about 30 seconds, then the user is signed in and the normal program starts."
        }
        .into());
    }
    if !beveiligd_scherm() {
        return Ok("The user is already signed in and the computer is not locked.".into());
    }
    if !verbonden() {
        return Err("The computer is locked, and the sign-in screen service is not on. The user must sign in themself.".into());
    }
    stuur("inloggen", "")?;
    Ok("Typed the saved password on the lock screen and pressed Enter.".into())
}

/// On the sign-in screen: dismiss the curtain (Ctrl), clear the field, type the password (empty = no password), Enter.
fn typ_wachtwoord(w: &str) {
    volg_invoer();
    let _ = crate::computer::druk("ctrl");
    std::thread::sleep(Duration::from_millis(1500));
    volg_invoer();
    if !w.is_empty() {
        let _ = crate::computer::druk("ctrl+a");
        crate::computer::typ_tekst(w);
    }
    std::thread::sleep(Duration::from_millis(200));
    let _ = crate::computer::druk("enter");
}

/// Switch this thread to the desktop that currently gets input (sign-in screen, lock screen or admin prompt).
fn volg_invoer() {
    use windows::Win32::System::StationsAndDesktops::{OpenInputDesktop, SetThreadDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS};
    unsafe {
        // GENERIC_ALL: needed to send keys on the secure desktop. The handle stays open while the thread uses it.
        if let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0x1000_0000)) {
            let _ = SetThreadDesktop(d);
        }
    }
}

// ==================================================================== the helper (--beveiligd)

/// The helper: SYSTEM, on the secure desktop. Runs keys from the normal program, and asks Pally
/// itself for actions when the service says so (nobody signed in).
pub fn draai_hulpje() {
    gebruik_data_map();
    crate::gesprek::INLOGSCHERM.store(true, Ordering::SeqCst);
    basis::schrijf("Helper started on the secure desktop.");
    let vragen = Arc::new(AtomicBool::new(false));
    // Keys and text from the normal program, on their own thread (no windows, so it can switch desktops).
    let (tx, rx) = mpsc::channel::<Bericht>();
    std::thread::spawn(move || {
        while let Ok(b) = rx.recv() {
            volg_invoer();
            if matches!(b.t.as_str(), "toetsen" | "typ") && crate::computer::uac_open() && !basis::aan("beheerdersvragen", false) {
                basis::schrijf("Helper: keys for an admin prompt refused (setting is off).");
                continue;
            }
            match b.t.as_str() {
                "toetsen" => {
                    let _ = crate::computer::druk(&b.tekst);
                }
                "typ" => crate::computer::typ_tekst(&b.tekst),
                "inloggen" => {
                    typ_wachtwoord(&lees_wachtwoord().unwrap_or_default());
                    basis::schrijf("Helper: signing in on the lock screen (requested by the program).");
                }
                _ => {}
            }
        }
    });
    {
        let vragen = vragen.clone();
        std::thread::spawn(move || vraag_lus(vragen));
    }
    let stdin = std::io::stdin();
    for regel in stdin.lock().lines() {
        let Ok(regel) = regel else { break };
        let Ok(b) = serde_json::from_str::<Bericht>(&regel) else { continue };
        if b.t == "rol" {
            vragen.store(b.tekst == "vragen", Ordering::SeqCst);
        } else {
            let _ = tx.send(b);
        }
    }
    basis::schrijf("Helper stopped.");
}

/// While nobody is signed in: regularly ask Pally whether something was requested via WhatsApp.
fn vraag_lus(vragen: Arc<AtomicBool>) {
    use crate::gesprek::{self, Gesprek, Herkomst, Keuze, Wie};
    let mut recent: Vec<(String, Instant)> = vec![];
    let mut sinds: Option<chrono::DateTime<chrono::Local>> = None;
    let mut volgende = Instant::now() + Duration::from_secs(20);
    let g = Gesprek {
        pally: Arc::new(crate::pally::Pally),
        stop: Arc::new(AtomicBool::new(false)),
        toon: Box::new(|wie: Wie, tekst: &str| {
            if wie == Wie::Computer {
                basis::schrijf(&format!("Helper: {}", basis::kort(tekst, 200)));
            }
        }),
        melding: Box::new(|_: &str| {}),
        // Remotely nobody asks for permission on screen: the afstandtoestemming setting decides.
        vraag: Box::new(|_, _, _| Keuze::Nee),
    };
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if !vragen.load(Ordering::SeqCst) {
            sinds = None;
            continue;
        }
        if Instant::now() < volgende {
            continue;
        }
        basis::zet_eigen_map(data_map());
        volgende = Instant::now() + Duration::from_secs(gesprek::afstand_interval());
        let nu = chrono::Local::now();
        let stop = AtomicBool::new(false);
        let antwoord = match crate::pally::Bron::stuur(&crate::pally::Pally, &gesprek::afstand_vraag(sinds), &stop, &|_| {}) {
            Ok(Some(a)) => a,
            Ok(None) => continue,
            Err(e) => {
                basis::schrijf(&format!("Helper: asking Pally failed: {}", e));
                continue;
            }
        };
        sinds = Some(nu);
        let gelezen = gesprek::afstand_lees(&antwoord, &mut recent);
        if !gelezen.niet_bevestigd.is_empty() {
            basis::schrijf("Helper: WhatsApp request not confirmed yet; Pally will ask for yes first.");
            let _ = crate::pally::Bron::stuur(&crate::pally::Pally, &gesprek::afstand_eerst_bevestigen(&gelezen.niet_bevestigd), &stop, &|_| {});
        }
        for opdracht in gelezen.bevestigd {
            volg_invoer();
            basis::schrijf("Helper: WhatsApp request on the sign-in screen.");
            let (r, gedaan) = g.vraag(&opdracht, Herkomst::OpAfstand);
            let _ = crate::pally::Bron::stuur(&crate::pally::Pally, &gesprek::afstand_klaar(&opdracht, &r, &gedaan), &stop, &|_| {});
        }
    }
}
