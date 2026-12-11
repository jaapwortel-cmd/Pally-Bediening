//! [U01] Updating via Dropbox (like Jaap's other programs).
//! The Dropbox folder contains PallyBediening.exe (signed with Jaap's certificate) and versie.txt (for example 0.0.0.2).
//! The program downloads the folder as a zip (dl=1), compares the version, and checks the signature of the new exe:
//! it must be intact (WinVerifyTrust) and come from Jaap's certificate (SHA1 fingerprint below). Otherwise: do not update.
//! Then: the current exe becomes .vorige, the new one takes its place, and the program restarts.

use crate::basis::{self, t};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The shared Dropbox folder with updates: "Pally Bediening Update" in "/Updates van mijn programma's" (link from Jaap, 7 Dec 2026).
pub const UPDATE_ADRES: &str = "https://www.dropbox.com/scl/fo/gsa8rt2nws5uahpzs1azj/AFaHc7MaXLIamy8qDO2HcL4?rlkey=3fg3tz2hbfmqqvcrfq8lumhic&dl=0";

/// SHA1 fingerprint of Jaap's certificate "CN=Jaap Wortel".
const JAAP_SHA1: [u8; 20] = [0x5E, 0x93, 0x31, 0xC6, 0x8A, 0x1C, 0xD3, 0xA2, 0x98, 0x16, 0x74, 0x78, 0xAF, 0x06, 0xCE, 0x82, 0xF4, 0x19, 0x5A, 0xE1];

pub fn ingesteld() -> bool {
    !UPDATE_ADRES.is_empty()
}

fn als_download(url: &str) -> String {
    if url.contains("dl=0") {
        url.replace("dl=0", "dl=1")
    } else if url.contains('?') {
        format!("{}&dl=1", url)
    } else {
        format!("{}?dl=1", url)
    }
}

/// Version as numbers, for comparing.
pub fn getallen(v: &str) -> Vec<u32> {
    v.trim().split('.').map(|d| d.trim().parse().unwrap_or(0)).collect()
}

pub fn nieuwer(a: &str, b: &str) -> bool {
    let (mut x, mut y) = (getallen(a), getallen(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

pub struct Update {
    pub versie: String,
    pub wijzigingen: String,
    exe: Vec<u8>,
}

/// Looks for a newer version. Ok(None) = you already have the newest.
pub fn zoek() -> Result<Option<Update>, String> {
    if !ingesteld() {
        return Err(t("Er is nog geen plek voor updates ingesteld.", "No place for updates has been set up yet."));
    }
    let mut r = crate::pally::agent().get(&als_download(UPDATE_ADRES)).call().map_err(|e| {
        basis::fout("fetching update", e);
        t("De update kan niet worden opgehaald. Werkt je internet?", "The update cannot be downloaded. Is your internet working?")
    })?;
    if r.status().as_u16() >= 300 {
        basis::fout("fetching update", r.status());
        return Err(t("De plek voor updates is niet bereikbaar. Probeer het later nog eens.", "The update location cannot be reached. Please try again later."));
    }
    let zip = r.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
    let mut archief = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| {
        basis::fout("unpacking update", e);
        t("De update is niet goed binnengekomen. Probeer het later nog eens.", "The update did not arrive correctly. Please try again later.")
    })?;
    let mut versie = String::new();
    let mut wijzigingen = String::new();
    let mut exe = vec![];
    for i in 0..archief.len() {
        let mut f = archief.by_index(i).map_err(|e| e.to_string())?;
        let naam = Path::new(f.name()).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        match naam.as_str() {
            "versie.txt" => {
                f.read_to_string(&mut versie).map_err(|e| e.to_string())?;
            }
            "wijzigingen.txt" if !basis::engels() => {
                let _ = f.read_to_string(&mut wijzigingen);
            }
            "changelog-english.txt" if basis::engels() => {
                let _ = f.read_to_string(&mut wijzigingen);
            }
            "pallybediening.exe" => {
                f.read_to_end(&mut exe).map_err(|e| e.to_string())?;
            }
            _ => {}
        }
    }
    let versie = versie.trim_start_matches('\u{feff}').trim().to_string();
    if versie.is_empty() || exe.is_empty() {
        return Err(t("In de plek voor updates staat geen volledige update.", "The update location does not contain a complete update."));
    }
    if !nieuwer(&versie, basis::VERSIE) {
        return Ok(None);
    }
    Ok(Some(Update { versie, wijzigingen: wijzigingen.trim_start_matches('\u{feff}').to_string(), exe }))
}

/// Is this file signed with Jaap's certificate, and was it not changed in transit?
pub fn handtekening_goed(pad: &Path) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::Cryptography::{CertGetCertificateContextProperty, CERT_SHA1_HASH_PROP_ID};
    use windows::Win32::Security::WinTrust::*;
    let p = HSTRING::from(pad.as_os_str());
    let mut bestand = WINTRUST_FILE_INFO { cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(p.as_ptr()), ..Default::default() };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    data.Anonymous.pFile = &mut bestand;
    let mut actie = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let r = unsafe { WinVerifyTrust(windows::Win32::Foundation::HWND(-1isize as _), &mut actie, &mut data as *mut _ as *mut _) } as u32;
    // 0 = trusted; 0x800B0109 = self-signed certificate (not known to Windows), but the signature itself is valid.
    let mut uitkomst = match r {
        0 | 0x800B_0109 | 0x800B_010A => Ok(()),
        0x800B_0100 => Err("not signed"),
        _ => Err("signature does not match"),
    };
    if uitkomst.is_ok() {
        unsafe {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = if prov.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(prov, 0, false, 0) };
            let mut goed = false;
            if !signer.is_null() && (*signer).csCertChain > 0 && !(*signer).pasCertChain.is_null() {
                let cert = (*(*signer).pasCertChain).pCert;
                let mut afdruk = [0u8; 20];
                let mut n = 20u32;
                if CertGetCertificateContextProperty(cert, CERT_SHA1_HASH_PROP_ID, Some(afdruk.as_mut_ptr() as *mut _), &mut n).is_ok() {
                    goed = n == 20 && afdruk == JAAP_SHA1;
                }
            }
            if !goed {
                uitkomst = Err("signed by someone else");
            }
        }
    }
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        let _ = WinVerifyTrust(windows::Win32::Foundation::HWND(-1isize as _), &mut actie, &mut data as *mut _ as *mut _);
    }
    let _ = HANDLE::default();
    uitkomst.map_err(|e| {
        basis::fout("update signature", e);
        t("De update is niet echt van de maker, of is onderweg veranderd. Hij wordt NIET geïnstalleerd.", "The update is not really from the maker, or was changed on the way. It will NOT be installed.")
    })
}

/// Installs the update and restarts. Ok = the program should now quit.
pub fn installeer(u: &Update) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let nieuw: PathBuf = exe.with_extension("nieuw.exe");
    std::fs::write(&nieuw, &u.exe).map_err(|e| format!("{}{}", t("De update kan niet worden opgeslagen: ", "The update cannot be saved: "), e))?;
    if let Err(e) = handtekening_goed(&nieuw) {
        let _ = std::fs::remove_file(&nieuw);
        return Err(e);
    }
    let vorige = exe.with_extension("exe.vorige");
    let _ = std::fs::remove_file(&vorige);
    std::fs::rename(&exe, &vorige).map_err(|e| format!("{}{}", t("Het programma kan niet worden vervangen: ", "The program cannot be replaced: "), e))?;
    if let Err(e) = std::fs::rename(&nieuw, &exe) {
        let _ = std::fs::rename(&vorige, &exe);
        return Err(format!("{}{}", t("Het programma kan niet worden vervangen: ", "The program cannot be replaced: "), e));
    }
    basis::schrijf(&format!("Updated from {} to {}.", basis::VERSIE, u.versie));
    // Also update the service for the sign-in screen (one Windows prompt).
    if crate::dienst::geinstalleerd() {
        let _ = crate::beheer::als_beheerder("--installeer-dienst");
    }
    let _ = std::process::Command::new(&exe).arg("--herstart").spawn();
    Ok(())
}
