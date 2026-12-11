//! Extra features (Jaap's choice, 7 Dec 2026: "put all the ideas in").
//! [X01] Read text on the screen with Windows text recognition (OCR): also images and inaccessible programs.
//! [X02] Sounds: Pally starts, Pally is done, permission needed, error. Custom sounds: Geluiden\<name>.wav in the
//!       settings folder (begin.wav, klaar.wav, vraag.wav, fout.wav).
//! [X03] Undo: reverse the last changes to files and folders.
//! [X04] Planned requests: "every morning at 8 ...", stored in gepland.json.
//! [X05] Wake another computer (Wake-on-LAN).
//! [X06] Let someone look along: Computer Afstandsbediening if present, otherwise Windows Quick Assist.
//! [X07] Share a file: copy into a cloud folder (Pally itself cannot send files in WhatsApp).
//! [X08] Speak something aloud (for reminders).

use crate::basis::{self, t};
use crate::computer::{self, Actie, Gegevens, Risico, Uitkomst};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::HWND;

pub fn voeg(l: &mut Vec<Actie>) {
    use Risico::*;
    l.push(Actie { naam: "read_screen_text", uitleg: "Read the text that is visible in a window (or the whole screen) with the text recognition of Windows (OCR). Use this when read_window finds little or nothing, for example in pictures, scanned letters, PDFs that are images, or programs that are not accessible. {\"window\": optional part of the title; \"whole_screen\": optional true}", risico: Lezen,
        beschrijf: |g| t("Tekst op het scherm lezen: ", "Read text on the screen: ") + &if g.b("whole_screen") { t("hele scherm", "whole screen") } else { computer::venster_naam(g) }, doe: lees_scherm });
    l.push(Actie { naam: "undo_last", uitleg: "Undo the last change to files or folders made by Pally Bediening (created, copied, moved, overwritten or deleted). {\"count\": optional number of steps, default 1}", risico: Wijzigen,
        beschrijf: |_| t("De laatste wijziging ongedaan maken", "Undo the last change"), doe: |g| ongedaan_maken(g.i("count", 1).clamp(1, 20) as usize) });
    l.push(Actie { naam: "list_undo", uitleg: "List the changes that can be undone, newest first.", risico: Lezen,
        beschrijf: |_| t("Kijken wat ongedaan kan", "See what can be undone"), doe: |_| Ok(lijst_ongedaan()) });
    l.push(Actie { naam: "schedule", uitleg: "Plan a request for later, once or repeating. At that time the program gives the request to you, as if the user asked it. {\"time\": \"HH:MM\" (today, or tomorrow if past) or \"YYYY-MM-DD HH:MM\", \"repeat\": none|daily|weekdays|weekly, \"request\": the user's request in their own words, for example \"read my agenda for today aloud\" or \"say: time for your medicine\"}", risico: Wijzigen,
        beschrijf: |g| t("Plannen: ", "Schedule: ") + &g.s("request") + " (" + &g.s("time") + ")", doe: plan });
    l.push(Actie { naam: "list_scheduled", uitleg: "List the planned requests with their numbers.", risico: Lezen,
        beschrijf: |_| t("Geplande opdrachten bekijken", "See planned requests"), doe: |_| Ok(lijst_gepland()) });
    l.push(Actie { naam: "cancel_scheduled", uitleg: "Cancel a planned request. {\"number\": number from list_scheduled, or \"all\": true}", risico: Wijzigen,
        beschrijf: |g| t("Geplande opdracht weghalen: ", "Cancel planned request: ") + &if g.b("all") { t("alle", "all") } else { g.i("number", 0).to_string() }, doe: annuleer });
    l.push(Actie { naam: "say", uitleg: "Speak a short text aloud on the computer (screen reader or the Windows voice), for example a reminder. {\"text\": text}", risico: Lezen,
        beschrijf: |g| t("Uitspreken: ", "Say: ") + &basis::kort(&g.s("text"), 60), doe: |g| { crate::spraak::zeg_zonder_log(&g.s("text")); Ok("Spoken.".into()) } });
    l.push(Actie { naam: "wake_computer", uitleg: "Wake up another computer in the same network (Wake-on-LAN; it must be turned on in that computer's settings). {\"mac\": network address like 1C:69:7A:12:34:56}", risico: Wijzigen,
        beschrijf: |g| t("Een computer wakker maken: ", "Wake up a computer: ") + &g.s("mac"), doe: |g| maak_wakker(&g.s("mac")) });
    l.push(Actie { naam: "ask_for_help", uitleg: "Let a trusted person help the user on this computer: starts Computer Afstandsbediening if it is installed, otherwise Quick Assist of Windows. The user then gives the other person access themself.", risico: Wijzigen,
        beschrijf: |_| t("Iemand laten meekijken", "Let someone help"), doe: |_| hulp_vragen() });
    l.push(Actie { naam: "share_file", uitleg: "Put a copy of a file in a cloud folder (folder \"Pally Bediening gedeeld\" in Dropbox, OneDrive, pCloud or Google Drive), so the user can open or share it from their phone. You cannot send files in WhatsApp yourself. {\"path\": file, \"cloud\": optional Dropbox|OneDrive|pCloud|Google Drive}", risico: Wijzigen,
        beschrijf: |g| t("Een bestand delen via de cloud: ", "Share a file through the cloud: ") + &g.s("path"), doe: deel });
    l.push(Actie { naam: "share_link", uitleg: "Make a short download link (TinyURL) to a file or folder in the user's Dropbox, so you can send the link in WhatsApp to the user or to someone else. Anyone with the link can open it. Use find_files first if you do not know where it is. A file outside Dropbox: first copy it with share_file (cloud Dropbox), then make the link to the copy. {\"path\": file or folder in Dropbox}", risico: Wijzigen,
        beschrijf: |g| t("Een link maken naar: ", "Make a link to: ") + &g.s("path"), doe: maak_link });
}

// ---------------------------------------------------------------- [X09] make a link (11 Dec 2026, Jaap's wish)
// With the Dropbox app "Copy link" option (via the Explorer menu), then shorten with TinyURL.
// TinyURL only sees the Dropbox link (stated in the privacy notice). pCloud has no Explorer option: Dropbox only.

fn maak_link(g: &Gegevens) -> Uitkomst {
    use std::os::windows::process::CommandExt;
    let p = computer::pad(&g.s("path"))?;
    if !p.exists() {
        return Err(format!("Not found: {}. Use find_files to find it.", p.display()));
    }
    let dropbox = computer::cloudmappen().into_iter().find(|(n, _)| *n == "Dropbox").map(|(_, m)| m);
    let Some(dropbox) = dropbox else {
        return Err("Dropbox is not installed on this computer, so I cannot make a link.".into());
    };
    let binnen = p.to_string_lossy().to_lowercase().starts_with(&dropbox.to_string_lossy().to_lowercase());
    if !binnen {
        return Err(format!(
            "{} is not in the Dropbox folder ({}). First copy it with share_file (cloud Dropbox), then make the link to the copy.",
            p.display(),
            dropbox.display()
        ));
    }
    let map = p.parent().map(|m| m.to_string_lossy().to_string()).unwrap_or_default();
    let naam = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // Save the user's clipboard text and restore it afterwards. Do not Clear first: that
    // would erase non-text clipboard data and disturb screen readers that use the clipboard.
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$oud = ''
try { $oud = [System.Windows.Forms.Clipboard]::GetText() } catch {}
$sh = New-Object -ComObject Shell.Application
$i = $sh.Namespace($env:PB_MAP).ParseName($env:PB_NAAM)
if ($i -eq $null) { 'FOUT: niet gevonden'; exit }
$v = $i.Verbs() | Where-Object { $n = $_.Name.Replace('&','').ToLower(); $n -match 'link' -and ($n -match 'kopi' -or $n -match 'copy') -and $n -notmatch 'pad' -and $n -notmatch 'path' } | Select-Object -First 1
if ($v -eq $null) { 'FOUT: geen optie'; exit }
$v.DoIt()
$t = ''
for ($k = 0; $k -lt 40; $k++) {
  Start-Sleep -Milliseconds 500
  try { $t = [System.Windows.Forms.Clipboard]::GetText() } catch { $t = '' }
  if ($t -like 'http*' -and $t -ne $oud) { break }
}
try {
  if ($oud) { [System.Windows.Forms.Clipboard]::SetText($oud) }
  elseif ($t -like 'http*') { [System.Windows.Forms.Clipboard]::Clear() }
} catch {}
'LINK: ' + $t
"#;
    let uit = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("PB_MAP", &map)
        .env("PB_NAAM", &naam)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    let tekst = String::from_utf8_lossy(&uit.stdout).to_string();
    let lang = tekst.lines().find_map(|r| r.trim().strip_prefix("LINK: ").map(|s| s.trim().to_string())).unwrap_or_default();
    if !lang.starts_with("http") {
        basis::fout("make link", basis::kort(&tekst, 200));
        return Err("Dropbox did not make a link. Is the Dropbox app running and signed in? The file may also still be syncing; try again in a minute.".into());
    }
    let kort = verkort(&lang).unwrap_or_else(|| lang.clone());
    Ok(format!("Link to {}: {}\n(Anyone with this link can open it. Send the link itself in WhatsApp.)", naam, kort))
}

/// Shorten a long link with TinyURL. None if it fails (then use the long link).
fn verkort(lang: &str) -> Option<String> {
    let mut enc = String::new();
    for b in lang.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => enc.push(b as char),
            _ => enc.push_str(&format!("%{:02X}", b)),
        }
    }
    let mut r = crate::pally::agent().get(&format!("https://tinyurl.com/api-create.php?url={}", enc)).call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let s = r.body_mut().read_to_string().ok()?.trim().to_string();
    if s.starts_with("https://tinyurl.com/") { Some(s) } else { None }
}

// ---------------------------------------------------------------- [X01] text on the screen (OCR)

fn foto(h: HWND) -> Result<(i32, i32, Vec<u8>), String> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let (x, y, b, hg) = if h.0.is_null() {
            (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN))
        } else {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).map_err(|e| e.to_string())?;
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        if b <= 0 || hg <= 0 {
            return Err("The window is not visible (minimized?). Use focus_window first.".into());
        }
        let scherm = GetDC(None);
        let mem = CreateCompatibleDC(scherm);
        let bmp = CreateCompatibleBitmap(scherm, b, hg);
        let oud = SelectObject(mem, bmp);
        let _ = BitBlt(mem, 0, 0, b, hg, scherm, x, y, SRCCOPY);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: b, biHeight: -hg, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut buf = vec![0u8; (b * hg * 4) as usize];
        let n = GetDIBits(mem, bmp, 0, hg as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        SelectObject(mem, oud);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(None, scherm);
        if n == 0 {
            return Err("Could not take a picture of the screen.".into());
        }
        for p in buf.chunks_mut(4) {
            p[3] = 255;
        }
        Ok((b, hg, buf))
    }
}

pub fn herken(b: i32, h: i32, bgra: &[u8]) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    let f = |e: windows::core::Error| e.message().to_string();
    let w = DataWriter::new().map_err(f)?;
    w.WriteBytes(bgra).map_err(f)?;
    let buffer = w.DetachBuffer().map_err(f)?;
    let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, b, h, BitmapAlphaMode::Premultiplied).map_err(f)?;
    let motor = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| "The text recognition of Windows is not available. In Windows Settings, Time & language, Language, the language needs the optical character recognition feature.".to_string())?;
    let uitkomst = motor.RecognizeAsync(&bmp).map_err(f)?.get().map_err(f)?;
    let mut s = String::new();
    for regel in uitkomst.Lines().map_err(f)? {
        s.push_str(&regel.Text().map_err(f)?.to_string());
        s.push('\n');
    }
    Ok(s)
}

fn lees_scherm(g: &Gegevens) -> Uitkomst {
    let h = if g.b("whole_screen") {
        HWND::default()
    } else {
        let h = computer::vind_venster(&g.s("window"), false)?;
        if !h.0.is_null() {
            computer::zet_voor(h);
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        h
    };
    let (b, hg, buf) = foto(h)?;
    let tekst = herken(b, hg, &buf)?;
    if tekst.trim().is_empty() {
        return Ok("No text found on the screen.".into());
    }
    Ok(basis::kort_regels(&tekst, 20000))
}

// ---------------------------------------------------------------- [X02] sounds

#[derive(Clone, Copy)]
pub enum Geluid {
    Begin,
    Klaar,
    Vraag,
    Fout,
}

fn wav(tonen: &[(f32, f32)]) -> Vec<u8> {
    let rate = 22050u32;
    let mut data: Vec<i16> = vec![];
    for &(hz, sec) in tonen {
        let n = (rate as f32 * sec) as usize;
        for i in 0..n {
            let tijd = i as f32 / rate as f32;
            // soft fade in and out, no click
            let rand = (i.min(n - i) as f32 / (rate as f32 * 0.01)).min(1.0);
            let v = (tijd * hz * std::f32::consts::TAU).sin() * 0.25 * rand;
            data.push((v * i16::MAX as f32) as i16);
        }
    }
    let mut b = vec![];
    let lengte = (data.len() * 2) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + lengte).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&lengte.to_le_bytes());
    for s in data {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

pub fn speel(g: Geluid) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_MEMORY, SND_NODEFAULT};
    if !basis::aan("geluidjes", true) {
        return;
    }
    static GELUIDEN: OnceLock<[Vec<u8>; 4]> = OnceLock::new();
    let (i, naam) = match g {
        Geluid::Begin => (0, "begin"),
        Geluid::Klaar => (1, "klaar"),
        Geluid::Vraag => (2, "vraag"),
        Geluid::Fout => (3, "fout"),
    };
    let eigen = basis::eigen_map().join("Geluiden").join(format!("{}.wav", naam));
    unsafe {
        if eigen.exists() {
            let _ = PlaySoundW(&windows::core::HSTRING::from(eigen.as_os_str()), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
            return;
        }
        let g = GELUIDEN.get_or_init(|| {
            [
                wav(&[(660.0, 0.07), (880.0, 0.09)]),
                wav(&[(880.0, 0.07), (660.0, 0.11)]),
                wav(&[(990.0, 0.08), (0.0, 0.05), (990.0, 0.08)]),
                wav(&[(330.0, 0.12), (262.0, 0.18)]),
            ]
        });
        let _ = PlaySoundW(windows::core::PCWSTR(g[i].as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

// ---------------------------------------------------------------- [X03] undo

#[derive(Clone, Debug)]
pub enum Stap {
    MapGemaakt(PathBuf),
    Gemaakt(PathBuf),
    Overschreven { pad: PathBuf, kopie: PathBuf },
    Verplaatst { van: PathBuf, naar: PathBuf },
    Verwijderd(PathBuf),
}

static STAPPEN: Mutex<Vec<Stap>> = Mutex::new(Vec::new());

fn reserve_map() -> PathBuf {
    basis::eigen_map().join("Ongedaan")
}

pub fn onthoud(s: Stap) {
    let mut v = STAPPEN.lock().unwrap();
    v.push(s);
    if v.len() > 50 {
        if let Stap::Overschreven { kopie, .. } = v.remove(0) {
            let _ = std::fs::remove_file(kopie);
        }
    }
}

/// Before overwriting a file: first keep a copy (up to 100 MB).
pub fn bewaar_voor_overschrijven(p: &Path) {
    let Ok(m) = std::fs::metadata(p) else { return };
    if !m.is_file() || m.len() > 100 * 1024 * 1024 {
        return;
    }
    let map = reserve_map();
    let _ = std::fs::create_dir_all(&map);
    let kopie = map.join(format!("{}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S%3f"), p.file_name().unwrap_or_default().to_string_lossy()));
    if std::fs::copy(p, &kopie).is_ok() {
        onthoud(Stap::Overschreven { pad: p.to_path_buf(), kopie });
    }
}

fn beschrijf_stap(s: &Stap) -> String {
    match s {
        Stap::MapGemaakt(p) => format!("folder created: {}", p.display()),
        Stap::Gemaakt(p) => format!("file created or copied: {}", p.display()),
        Stap::Overschreven { pad, .. } => format!("file changed: {}", pad.display()),
        Stap::Verplaatst { van, naar } => format!("moved: {} to {}", van.display(), naar.display()),
        Stap::Verwijderd(p) => format!("deleted (in the Recycle Bin): {}", p.display()),
    }
}

fn lijst_ongedaan() -> String {
    let v = STAPPEN.lock().unwrap();
    if v.is_empty() {
        return "Nothing to undo (only changes since Pally Bediening started can be undone).".into();
    }
    v.iter().rev().enumerate().map(|(i, s)| format!("{}. {}", i + 1, beschrijf_stap(s))).collect::<Vec<_>>().join("\n")
}

fn draai_terug(s: &Stap) -> Result<String, String> {
    match s {
        Stap::MapGemaakt(p) => {
            if std::fs::remove_dir(p).is_ok() {
                Ok(format!("Removed the empty folder {}", p.display()))
            } else {
                computer::naar_prullenbak(p)?;
                Ok(format!("Moved the folder {} to the Recycle Bin", p.display()))
            }
        }
        Stap::Gemaakt(p) => {
            computer::naar_prullenbak(p)?;
            Ok(format!("Moved {} to the Recycle Bin", p.display()))
        }
        Stap::Overschreven { pad, kopie } => {
            std::fs::copy(kopie, pad).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(kopie);
            Ok(format!("Put back the earlier version of {}", pad.display()))
        }
        Stap::Verplaatst { van, naar } => {
            if van.exists() {
                return Err(format!("Cannot move back: {} exists again.", van.display()));
            }
            std::fs::rename(naar, van).map_err(|e| e.to_string())?;
            Ok(format!("Moved back to {}", van.display()))
        }
        Stap::Verwijderd(p) => {
            let map = p.parent().map(|m| m.display().to_string()).unwrap_or_default();
            let naam = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            let script = "$sh = New-Object -ComObject Shell.Application; $rb = $sh.Namespace(10); $gedaan = $false; \
foreach ($i in @($rb.Items())) { $van = $i.ExtendedProperty('System.Recycle.DeletedFrom'); \
if (-not $gedaan -and $van -eq $env:PB_MAP -and ($i.Name -eq $env:PB_NAAM -or [IO.Path]::GetFileName($i.Path) -eq $env:PB_NAAM -or $i.Name -eq [IO.Path]::GetFileNameWithoutExtension($env:PB_NAAM))) { $i.InvokeVerb('undelete'); $gedaan = $true } }; \
if ($gedaan) { 'OK' } else { 'NIET' }";
            let r = computer::powershell(script, &[("PB_MAP", &map), ("PB_NAAM", &naam)], 30)?;
            std::thread::sleep(std::time::Duration::from_millis(500));
            if r.contains("OK") && p.exists() {
                Ok(format!("Put back from the Recycle Bin: {}", p.display()))
            } else {
                Err(format!("Could not find {} in the Recycle Bin. Maybe it was emptied.", p.display()))
            }
        }
    }
}

pub fn ongedaan_maken(aantal: usize) -> Uitkomst {
    let mut uit = vec![];
    for _ in 0..aantal {
        let s = STAPPEN.lock().unwrap().pop();
        let Some(s) = s else {
            if uit.is_empty() {
                return Err("Nothing to undo.".into());
            }
            break;
        };
        match draai_terug(&s) {
            Ok(t) => uit.push(t),
            Err(e) => {
                uit.push(format!("Not undone: {}", e));
                break;
            }
        }
    }
    Ok(uit.join("\n"))
}

// ---------------------------------------------------------------- [X04] planned requests

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Gepland {
    pub nummer: u32,
    /// "YYYY-MM-DD HH:MM", computer time
    pub wanneer: String,
    /// none, daily, weekdays, weekly
    pub herhaal: String,
    pub opdracht: String,
}

fn gepland_pad() -> PathBuf {
    basis::eigen_map().join("gepland.json")
}

fn laad_gepland() -> Vec<Gepland> {
    std::fs::read_to_string(gepland_pad()).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
}

fn bewaar_gepland(l: &[Gepland]) {
    let _ = basis::veilig_schrijven(&gepland_pad(), serde_json::to_string_pretty(l).unwrap_or_default().as_bytes());
}

const FORMAAT: &str = "%Y-%m-%d %H:%M";

pub fn lees_tijd(s: &str) -> Result<chrono::NaiveDateTime, String> {
    use chrono::{Local, NaiveDateTime, NaiveTime};
    let s = s.trim().replace('.', ":").replace('T', " ");
    if let Ok(d) = NaiveDateTime::parse_from_str(&s, FORMAAT) {
        return Ok(d);
    }
    let tijd = NaiveTime::parse_from_str(&s, "%H:%M").map_err(|_| format!("Unknown time \"{}\". Use HH:MM or YYYY-MM-DD HH:MM.", s))?;
    let nu = Local::now().naive_local();
    let mut d = nu.date().and_time(tijd);
    if d <= nu {
        d += chrono::Duration::days(1);
    }
    Ok(d)
}

fn plan(g: &Gegevens) -> Uitkomst {
    let opdracht = g.s("request");
    if opdracht.trim().is_empty() {
        return Err("No request given.".into());
    }
    let herhaal = match g.s_of("repeat", "none").to_lowercase().as_str() {
        "daily" | "dagelijks" | "every day" => "daily",
        "weekdays" | "werkdagen" => "weekdays",
        "weekly" | "wekelijks" => "weekly",
        _ => "none",
    };
    let mut d = lees_tijd(&g.s("time"))?;
    if herhaal == "weekdays" {
        while matches!(chrono::Datelike::weekday(&d), chrono::Weekday::Sat | chrono::Weekday::Sun) {
            d += chrono::Duration::days(1);
        }
    }
    let mut l = laad_gepland();
    let nummer = l.iter().map(|x| x.nummer).max().unwrap_or(0) + 1;
    let wanneer = d.format(FORMAAT).to_string();
    l.push(Gepland { nummer, wanneer: wanneer.clone(), herhaal: herhaal.into(), opdracht });
    bewaar_gepland(&l);
    Ok(format!("Planned as number {}: {} ({}). The computer must be on and Pally Bediening running at that time.", nummer, wanneer, herhaal))
}

pub fn lijst_gepland() -> String {
    let l = laad_gepland();
    if l.is_empty() {
        return "Nothing planned.".into();
    }
    l.iter().map(|g| format!("{}. {} ({}): {}", g.nummer, g.wanneer, g.herhaal, g.opdracht)).collect::<Vec<_>>().join("\n")
}

/// For the menu: in plain words.
pub fn lijst_gepland_tekst() -> String {
    let l = laad_gepland();
    if l.is_empty() {
        return t("Er staat niets gepland. Vraag Pally bijvoorbeeld: plan elke ochtend om 8 uur: lees mijn agenda voor.", "Nothing is planned. Ask Pally for example: every morning at 8, read my agenda aloud.");
    }
    l.iter()
        .map(|g| {
            let h = match g.herhaal.as_str() {
                "daily" => t("elke dag", "every day"),
                "weekdays" => t("op werkdagen", "on weekdays"),
                "weekly" => t("elke week", "every week"),
                _ => t("één keer", "once"),
            };
            format!("{} {}: {} ({}). {}", t("Nummer", "Number"), g.nummer, g.wanneer, h, g.opdracht)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn annuleer(g: &Gegevens) -> Uitkomst {
    let mut l = laad_gepland();
    if g.b("all") {
        let n = l.len();
        bewaar_gepland(&[]);
        return Ok(format!("Cancelled {} planned requests.", n));
    }
    let nr = g.i("number", 0) as u32;
    let voor = l.len();
    l.retain(|x| x.nummer != nr);
    if l.len() == voor {
        return Err(format!("There is no planned request number {}.", nr));
    }
    bewaar_gepland(&l);
    Ok(format!("Cancelled planned request {}.", nr))
}

pub fn wis_gepland() {
    bewaar_gepland(&[]);
}

/// Which requests are due now? (Repeating ones advance to the next time.)
pub fn aan_de_beurt() -> Vec<String> {
    use chrono::{Datelike, Weekday};
    let mut l = laad_gepland();
    if l.is_empty() {
        return vec![];
    }
    let nu = chrono::Local::now().naive_local();
    let mut uit = vec![];
    let mut veranderd = false;
    l.retain_mut(|g| {
        let Ok(mut d) = chrono::NaiveDateTime::parse_from_str(&g.wanneer, FORMAAT) else { return false };
        if d > nu {
            return true;
        }
        veranderd = true;
        // Too late (for example the computer was off)? Only run if it was less than an hour ago.
        if nu - d < chrono::Duration::hours(1) {
            uit.push(g.opdracht.clone());
        }
        match g.herhaal.as_str() {
            "daily" | "weekdays" | "weekly" => {
                let stap = if g.herhaal == "weekly" { 7 } else { 1 };
                while d <= nu {
                    d += chrono::Duration::days(stap);
                    if g.herhaal == "weekdays" {
                        while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                            d += chrono::Duration::days(1);
                        }
                    }
                }
                g.wanneer = d.format(FORMAAT).to_string();
                true
            }
            _ => false,
        }
    });
    if veranderd {
        bewaar_gepland(&l);
    }
    uit
}

// ---------------------------------------------------------------- [X05] wake up

pub fn maak_wakker(mac: &str) -> Uitkomst {
    let hex: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return Err(format!("\"{}\" is not a network (MAC) address. It looks like 1C:69:7A:12:34:56.", mac));
    }
    let mut adres = [0u8; 6];
    for i in 0..6 {
        adres[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    let mut pakket = vec![0xFFu8; 6];
    for _ in 0..16 {
        pakket.extend_from_slice(&adres);
    }
    let s = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    s.set_broadcast(true).map_err(|e| e.to_string())?;
    for poort in [9, 7] {
        s.send_to(&pakket, ("255.255.255.255", poort)).map_err(|e| e.to_string())?;
    }
    Ok("Wake-up signal sent. If Wake-on-LAN is on in that computer, it starts within a minute.".into())
}

// ---------------------------------------------------------------- [X06] let someone look along

pub fn hulp_vragen() -> Uitkomst {
    for naam in ["Computer Afstandsbediening", "ComputerAfstandsbediening"] {
        if let Some(exe) = computer::vind_exe(naam) {
            computer::shell_start(&exe.display().to_string(), "")?;
            return Ok("Computer Afstandsbediening is started. The user can ask a trusted person to connect.".into());
        }
    }
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let snel = Path::new(&windir).join("System32").join("quickassist.exe");
    if snel.exists() {
        computer::shell_start(&snel.display().to_string(), "")?;
    } else {
        computer::shell_start("ms-quick-assist:", "")?;
    }
    Ok("Quick Assist of Windows is started. The helper gives the user a code; the user types it there.".into())
}

// ---------------------------------------------------------------- [X07] share a file through the cloud

fn deel(g: &Gegevens) -> Uitkomst {
    let bron = computer::pad(&g.s("path"))?;
    if !bron.is_file() {
        return Err(format!("Not found: {}", bron.display()));
    }
    let wolk = computer::cloudmappen();
    let keuze = g.s("cloud").to_lowercase().replace(' ', "");
    let doel = wolk
        .iter()
        .find(|(n, _)| keuze.is_empty() || n.to_lowercase().replace(' ', "") == keuze)
        .map(|(n, p)| (n.to_string(), p.clone()))
        .ok_or_else(|| "No cloud folder found on this computer (Dropbox, OneDrive, pCloud or Google Drive).".to_string())?;
    let map = doel.1.join("Pally Bediening gedeeld");
    std::fs::create_dir_all(&map).map_err(|e| e.to_string())?;
    let mut naar = map.join(bron.file_name().unwrap_or_default());
    let mut i = 2;
    while naar.exists() {
        let stam = bron.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let ext = bron.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        naar = map.join(format!("{} ({}){}", stam, i, ext));
        i += 1;
    }
    std::fs::copy(&bron, &naar).map_err(|e| e.to_string())?;
    onthoud(Stap::Gemaakt(naar.clone()));
    Ok(format!("Copied to {} ({}). After syncing, the user finds it in the {} app, folder \"Pally Bediening gedeeld\", and can share it from there.", naar.display(), doel.0, doel.0))
}
