//! [M01] Administrator rights, like Dragon: Pally Bediening can then also operate programs that run as administrator.
//! - Once (Settings menu, Start with Windows as administrator) the program creates, with one Windows prompt, a task
//!   in Task Scheduler: "Pally Bediening", starts at logon, with the highest rights.
//! - If you start the program yourself (Start menu, desktop), it starts via that task: as administrator, without a Windows prompt.
//! - The manifest stays "asInvoker": without the task it starts normally without administrator rights.

use crate::basis;
use std::os::windows::process::CommandExt;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;

pub const TAAK: &str = "Pally Bediening";
const GEEN_VENSTER: u32 = 0x0800_0000;

pub fn is_beheerder() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

fn schtasks(args: &[&str]) -> Result<String, String> {
    let uit = std::process::Command::new("schtasks").args(args).creation_flags(GEEN_VENSTER).output().map_err(|e| e.to_string())?;
    let tekst = String::from_utf8_lossy(&uit.stdout).to_string() + &String::from_utf8_lossy(&uit.stderr);
    if uit.status.success() { Ok(tekst) } else { Err(tekst.trim().to_string()) }
}

/// Does the task exist?
pub fn taak_bestaat() -> bool {
    schtasks(&["/query", "/tn", TAAK]).is_ok()
}

/// Start the program via the task (as administrator, without a prompt). true = succeeded.
pub fn start_via_taak() -> bool {
    schtasks(&["/run", "/tn", TAAK]).is_ok()
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// --maak-taak (as administrator): create the task for this user.
pub fn maak_taak(gebruiker: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let beschrijving = basis::t(
        "Pally Bediening starten met beheerdersrechten.",
        "Start Pally Bediening with administrator rights.",
    );
    let inhoud = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{beschrijving}</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{gebruiker}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{gebruiker}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>--taak</Arguments></Exec></Actions>
</Task>"#,
        beschrijving = xml(&beschrijving),
        gebruiker = xml(gebruiker),
        exe = xml(&exe.display().to_string())
    );
    // schtasks wants the file in UTF-16.
    let mut bytes = vec![0xFF, 0xFE];
    for c in inhoud.encode_utf16() {
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    let pad = std::env::temp_dir().join("pally-bediening-taak.xml");
    std::fs::write(&pad, bytes).map_err(|e| e.to_string())?;
    let r = schtasks(&["/create", "/tn", TAAK, "/xml", &pad.display().to_string(), "/f"]);
    let _ = std::fs::remove_file(&pad);
    r.map(|_| ())
}

/// --verwijder-taak (as administrator).
pub fn verwijder_taak() -> Result<(), String> {
    schtasks(&["/delete", "/tn", TAAK, "/f"]).map(|_| ())
}

/// Start the same exe as administrator (Windows asks for permission; the user answers that prompt) and wait.
/// Returns the exit code (0 = success), or None if it did not start (for example: No was chosen).
pub fn als_beheerder(args: &str) -> Option<u32> {
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let exe = std::env::current_exe().ok()?;
    let exe = HSTRING::from(exe.as_os_str());
    let werk = HSTRING::from("runas");
    let a = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(werk.as_ptr()),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(a.as_ptr()),
        nShow: 0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).ok()?;
        if info.hProcess.is_invalid() {
            return None;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
        Some(code)
    }
}

/// The current user as DOMAIN\name.
pub fn gebruiker() -> String {
    let naam = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{}\\{}", d, naam),
        _ => naam,
    }
}

/// Turn start with Windows as administrator on or off (with one Windows prompt).
pub fn zet_opstarten(aan: bool) -> Result<(), String> {
    let args = if aan { format!("--maak-taak \"{}\"", gebruiker()) } else { "--verwijder-taak".to_string() };
    match als_beheerder(&args) {
        Some(0) => {
            basis::schrijf(if aan {
                "Task created: start with Windows as administrator."
            } else {
                "Task removed: no longer start with Windows."
            });
            Ok(())
        }
        Some(_) => Err(basis::t("Het lukte niet. Kijk in het logboek.", "It did not work. Look in the log.")),
        None => Err(basis::t("Windows gaf geen toestemming.", "Windows did not give permission.")),
    }
}
