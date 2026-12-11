//! Everything Desktop Commander can do (Jaap's wish, 7 Dec 2026).
//! Desktop Commander (github.com/wonderwhy-er/DesktopCommanderMCP) is an MCP server that lets an AI control the
//! computer. Pally Bediening can do the same, but through Pally (and WhatsApp), and accessibly:
//! [D01] Processes: start_process (also "live" sessions such as PowerShell or Python), read_process_output,
//!       interact_with_process, force_terminate, list_sessions, list_processes, kill_process
//! [D02] Files: read_file with offset/length, read_multiple_files, edit_block (replace a snippet), get_file_info
//! [D03] Search by name or by text in files, in the background: start_search, get_more_search_results,
//!       stop_search, list_searches
//! [D04] Reading Word (.docx), Excel (.xlsx), OpenDocument (.odt, .ods), RTF and PDF (plain text)

use crate::basis::{kort, t};
use crate::computer::{self, Actie, Gegevens, Risico, Uitkomst};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub fn voeg(l: &mut Vec<Actie>) {
    use Risico::*;
    l.extend([
        // [D01] Processes
        Actie { naam: "start_process", uitleg: "Start a command-line program or shell as administrator and keep it running as a session (like powershell, cmd, python, git, winget). Returns the session pid and the first output. {\"command\": command line, \"timeout_ms\": optional wait for output, default 8000}", risico: Gevaarlijk,
            beschrijf: |g| t("Dit programma starten op de opdrachtregel, als beheerder: ", "Start this on the command line, as administrator: ") + &g.s("command"), doe: start_proces },
        Actie { naam: "interact_with_process", uitleg: "Send a line of input to a running session and get the new output. {\"pid\": number, \"input\": text, \"timeout_ms\": optional}", risico: Gevaarlijk,
            beschrijf: |g| t("Dit typen in de opdrachtregel (sessie ", "Type this in the command line (session ") + &g.s("pid") + "): " + &g.s("input"), doe: invoer },
        Actie { naam: "read_process_output", uitleg: "Read new output of a running session. {\"pid\": number, \"timeout_ms\": optional}", risico: Lezen,
            beschrijf: |g| t("De uitvoer lezen van sessie ", "Read the output of session ") + &g.s("pid"), doe: lees_uitvoer },
        Actie { naam: "force_terminate", uitleg: "Stop a session that was started with start_process. {\"pid\": number}", risico: Wijzigen,
            beschrijf: |g| t("Sessie stoppen: ", "Stop session ") + &g.s("pid"), doe: stop_sessie },
        Actie { naam: "list_sessions", uitleg: "List the sessions started with start_process.", risico: Lezen,
            beschrijf: |_| t("Kijken welke sessies lopen", "See which sessions are running"), doe: |_| Ok(sessies()) },
        Actie { naam: "list_processes", uitleg: "List running processes (name, pid, memory, window title). {\"filter\": optional part of the name}", risico: Lezen,
            beschrijf: |_| t("Kijken welke processen draaien", "See which processes are running"), doe: |g| Ok(processen(&g.s("filter"))) },
        Actie { naam: "kill_process", uitleg: "Force a process to stop (unsaved work is lost). {\"pid\": number} or {\"name\": process name}", risico: Gevaarlijk,
            beschrijf: |g| t("Dit proces geforceerd stoppen (niet opgeslagen werk gaat verloren): ", "Force this process to stop (unsaved work is lost): ") + &if g.heeft("pid") { g.s("pid") } else { g.s("name") }, doe: stop_proces },
        // [D02] Files
        Actie { naam: "read_multiple_files", uitleg: "Read several files at once. {\"paths\": [\"file1\", \"file2\"]}", risico: Lezen,
            beschrijf: |g| t("Deze bestanden lezen: ", "Read these files: ") + &g.l("paths").join(", "), doe: lees_meer },
        Actie { naam: "edit_block", uitleg: "Replace an exact piece of text in a text file by new text (small, careful edits). {\"path\": file, \"old_string\": exact text now in the file, \"new_string\": new text, \"expected_replacements\": optional, default 1}. For Word documents use the word command.", risico: Wijzigen,
            beschrijf: |g| t("In het bestand ", "In the file ") + &g.s("path") + &t(" dit stukje veranderen: ", " change this piece: ") + &kort(&g.s("old_string"), 60) + " -> " + &kort(&g.s("new_string"), 60), doe: bewerk_blok },
        Actie { naam: "get_file_info", uitleg: "Size, dates, attributes and (for text) the number of lines of a file or folder. {\"path\": path}", risico: Lezen,
            beschrijf: |g| t("Gegevens van ", "Information about ") + &g.s("path"), doe: bestand_info },
        // [D03] Search
        Actie { naam: "start_search", uitleg: "Search in the background for files by name, or for text inside files (also inside .docx). Returns a search id and the first results. {\"folder\": where, \"pattern\": text or name to find, \"search_type\": \"files\" or \"content\", \"file_pattern\": optional like *.txt, \"ignore_case\": optional, default true}", risico: Lezen,
            beschrijf: |g| if g.s("search_type") == "content" { t("Zoeken naar de tekst ", "Search for the text ") } else { t("Zoeken naar bestanden met ", "Search for files named ") } + &format!("\"{}\"", g.s("pattern")) + &t(" in ", " in ") + &g.s("folder"), doe: start_zoeken },
        Actie { naam: "get_more_search_results", uitleg: "Get more results of a search. {\"search_id\": id, \"offset\": optional number of results to skip}", risico: Lezen,
            beschrijf: |_| t("Meer zoekresultaten ophalen", "Get more search results"), doe: meer_resultaten },
        Actie { naam: "stop_search", uitleg: "Stop a search. {\"search_id\": id}", risico: Lezen,
            beschrijf: |_| t("Het zoeken stoppen", "Stop the search"), doe: |g| { let z = zoektocht(&g.s("search_id"))?; z.stop.store(true, Ordering::SeqCst); Ok(format!("Stopped search {}.", z.id)) } },
        Actie { naam: "list_searches", uitleg: "List the searches.", risico: Lezen,
            beschrijf: |_| t("Kijken welke zoekopdrachten er zijn", "See the searches"), doe: |_| Ok(zoektochten()) },
    ]);
}

// ---------------------------------------------------------------- [D01] processes

struct Sessie {
    kind: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    opdracht: String,
    begin: String,
    nieuw: Arc<Mutex<(String, Instant)>>,
}

fn sessies_map() -> &'static Mutex<HashMap<u32, Sessie>> {
    static S: OnceLock<Mutex<HashMap<u32, Sessie>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lezer(mut r: impl Read + Send + 'static, buf: Arc<Mutex<(String, Instant)>>) {
    std::thread::spawn(move || {
        let mut b = [0u8; 4096];
        loop {
            match r.read(&mut b) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut g = buf.lock().unwrap();
                    g.0.push_str(&String::from_utf8_lossy(&b[..n]));
                    g.1 = Instant::now();
                }
            }
        }
    });
}

fn start_proces(g: &Gegevens) -> Uitkomst {
    use std::os::windows::process::CommandExt;
    let opdracht = g.s("command").trim().to_string();
    if opdracht.is_empty() {
        return Err("No command given.".into());
    }
    // Everything via cmd /c, so built-in commands work too; a bare shell (powershell, cmd, python) stays open.
    let eerste = opdracht.split(' ').next().unwrap_or("").to_lowercase();
    let rest = opdracht[eerste.len()..].trim().to_string();
    let mut c;
    if matches!(eerste.as_str(), "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe") {
        c = std::process::Command::new(if eerste.starts_with("pwsh") { "pwsh.exe" } else { "powershell.exe" });
        c.raw_arg(format!("-NoLogo -NoProfile -ExecutionPolicy Bypass {}", if rest.is_empty() { "-Command -" } else { &rest }));
    } else if matches!(eerste.as_str(), "cmd" | "cmd.exe") {
        c = std::process::Command::new("cmd.exe");
        c.raw_arg(format!("/Q {}", rest));
    } else {
        c = std::process::Command::new("cmd.exe");
        c.raw_arg(format!("/S /C \"{}\"", opdracht));
    }
    c.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .current_dir(computer::thuis())
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .creation_flags(0x0800_0000);
    let mut kind = c.spawn().map_err(|e| format!("Could not start: {}", e))?;
    let pid = kind.id();
    let buf = Arc::new(Mutex::new((String::new(), Instant::now())));
    lezer(kind.stdout.take().unwrap(), buf.clone());
    lezer(kind.stderr.take().unwrap(), buf.clone());
    let stdin = kind.stdin.take();
    sessies_map().lock().unwrap().insert(pid, Sessie { kind, stdin, opdracht, begin: chrono::Local::now().format("%H:%M:%S").to_string(), nieuw: buf });
    let uit = wacht(pid, g.i("timeout_ms", 8000))?;
    Ok(format!("Session pid {}{}.\n{}", pid, klaar_tekst(pid), uit))
}

fn klaar_tekst(pid: u32) -> String {
    let mut m = sessies_map().lock().unwrap();
    match m.get_mut(&pid).and_then(|s| s.kind.try_wait().ok().flatten()) {
        Some(st) => format!(" (finished, exit code {})", st.code().unwrap_or(-1)),
        None => " (still running; use read_process_output or interact_with_process)".into(),
    }
}

/// Wait until the process finishes, stays quiet for a while, or time runs out. Returns the new output.
fn wacht(pid: u32, ms: i64) -> Result<String, String> {
    let ms = ms.clamp(200, 120_000) as u64;
    let buf = sessies_map().lock().unwrap().get(&pid).map(|s| s.nieuw.clone()).ok_or_else(|| format!("There is no session with pid {}. Use list_sessions.", pid))?;
    let grens = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < grens {
        let klaar = sessies_map().lock().unwrap().get_mut(&pid).map(|s| s.kind.try_wait().ok().flatten().is_some()).unwrap_or(true);
        if klaar {
            std::thread::sleep(Duration::from_millis(200));
            break;
        }
        {
            let g = buf.lock().unwrap();
            if !g.0.is_empty() && g.1.elapsed() > Duration::from_millis(1200) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut uit = std::mem::take(&mut buf.lock().unwrap().0);
    if uit.chars().count() > 12000 {
        let n = uit.chars().count();
        uit = format!("... (first part cut off)\n{}", uit.chars().skip(n - 12000).collect::<String>());
    }
    Ok(if uit.is_empty() { "(no new output)".into() } else { uit })
}

fn pid_van(g: &Gegevens) -> Result<u32, String> {
    let pid = g.i("pid", -1);
    if pid < 0 || !sessies_map().lock().unwrap().contains_key(&(pid as u32)) {
        return Err(format!("There is no session with pid {}. Use list_sessions.", pid));
    }
    Ok(pid as u32)
}

fn invoer(g: &Gegevens) -> Uitkomst {
    let pid = pid_van(g)?;
    {
        let mut m = sessies_map().lock().unwrap();
        let s = m.get_mut(&pid).unwrap();
        if let Ok(Some(st)) = s.kind.try_wait() {
            return Err(format!("Session {} has finished (exit code {}).", pid, st.code().unwrap_or(-1)));
        }
        let Some(i) = s.stdin.as_mut() else { return Err("This session takes no input.".into()) };
        writeln!(i, "{}", g.s("input")).map_err(|e| e.to_string())?;
        let _ = i.flush();
    }
    wacht(pid, g.i("timeout_ms", 8000))
}

fn lees_uitvoer(g: &Gegevens) -> Uitkomst {
    let pid = pid_van(g)?;
    let uit = wacht(pid, g.i("timeout_ms", 1000))?;
    let k = klaar_tekst(pid);
    Ok(format!("{}\n{}", if k.contains("finished") { format!("Finished{}.", k.replace(" (finished", " (")) } else { "Still running.".into() }, uit))
}

fn stop_sessie(g: &Gegevens) -> Uitkomst {
    let pid = pid_van(g)?;
    if let Some(mut s) = sessies_map().lock().unwrap().remove(&pid) {
        let _ = s.kind.kill();
    }
    Ok(format!("Session {} stopped.", pid))
}

pub fn stop_alles() {
    for (_, mut s) in sessies_map().lock().unwrap().drain() {
        let _ = s.kind.kill();
    }
}

fn sessies() -> String {
    let mut m = sessies_map().lock().unwrap();
    let mut s = String::new();
    for (pid, x) in m.iter_mut() {
        let klaar = x.kind.try_wait().ok().flatten().is_some();
        s.push_str(&format!("- pid {}: {}{}, started {}\n", pid, x.opdracht, if klaar { " (finished)" } else { " (running)" }, x.begin));
    }
    if s.is_empty() { "No sessions.".into() } else { s }
}

struct Proces {
    pid: u32,
    naam: String,
}

fn alle_processen() -> Vec<Proces> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut uit = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return uit };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let exe = String::from_utf16_lossy(&e.szExeFile[..n]);
                let naam = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(&exe).to_string();
                uit.push(Proces { pid: e.th32ProcessID, naam });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    uit
}

fn geheugen(pid: u32) -> u64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut m = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        let r = if GetProcessMemoryInfo(h, &mut m, m.cb).is_ok() { m.WorkingSetSize as u64 } else { 0 };
        let _ = windows::Win32::Foundation::CloseHandle(h);
        r
    }
}

fn processen(filter: &str) -> String {
    let mut titels: HashMap<u32, String> = HashMap::new();
    for h in computer::alle_vensters() {
        titels.entry(computer::proces_van(h)).or_insert_with(|| computer::titel(h));
    }
    let f = filter.to_lowercase();
    let mut lijst = alle_processen();
    lijst.sort_by_key(|p| p.naam.to_lowercase());
    let mut s = String::new();
    let mut n = 0;
    for p in lijst.iter().filter(|p| f.is_empty() || p.naam.to_lowercase().contains(&f)) {
        s.push_str(&format!("{} (pid {}, {} MB)", p.naam, p.pid, geheugen(p.pid) / 1048576));
        if let Some(t) = titels.get(&p.pid) {
            s.push_str(&format!(" window \"{}\"", t));
        }
        s.push('\n');
        n += 1;
        if n >= 400 {
            s.push_str("... (more; use a filter)\n");
            break;
        }
    }
    if n == 0 { "No processes found.".into() } else { s }
}

const NOOIT_STOPPEN: [&str; 13] = ["csrss", "wininit", "winlogon", "services", "lsass", "smss", "system", "idle", "svchost", "dwm", "fontdrvhost", "registry", "memory compression"];

fn stop_proces(g: &Gegevens) -> Uitkomst {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    let alle = alle_processen();
    let lijst: Vec<&Proces> = if g.heeft("pid") {
        let pid = g.i("pid", -1) as u32;
        let l: Vec<&Proces> = alle.iter().filter(|p| p.pid == pid).collect();
        if l.is_empty() {
            return Err(format!("No process with pid {}.", pid));
        }
        l
    } else {
        let mut naam = g.s("name").trim().to_lowercase();
        if let Some(n) = naam.strip_suffix(".exe") {
            naam = n.to_string();
        }
        let l: Vec<&Proces> = alle.iter().filter(|p| p.naam.to_lowercase() == naam).collect();
        if l.is_empty() {
            return Err(format!("No process named \"{}\".", naam));
        }
        l
    };
    let mut s = String::new();
    for p in lijst {
        if p.pid == std::process::id() {
            s.push_str("Pally Bediening itself is not stopped.\n");
            continue;
        }
        if NOOIT_STOPPEN.contains(&p.naam.to_lowercase().as_str()) || p.pid <= 4 {
            s.push_str(&format!("{} is part of Windows and is not stopped.\n", p.naam));
            continue;
        }
        unsafe {
            match OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, p.pid) {
                Ok(h) => {
                    if TerminateProcess(h, 1).is_ok() {
                        WaitForSingleObject(h, 5000);
                        s.push_str(&format!("Stopped {} (pid {}).\n", p.naam, p.pid));
                    } else {
                        s.push_str(&format!("Could not stop {} (pid {}).\n", p.naam, p.pid));
                    }
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
                Err(e) => s.push_str(&format!("Could not stop {}: {}\n", p.naam, e)),
            }
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------- [D02] reading and editing files

const TEKST_SOORTEN: [&str; 26] = [
    "txt", "csv", "md", "log", "json", "xml", "html", "htm", "ini", "cfg", "bat", "cmd", "ps1", "cs", "py", "js", "css", "srt", "reg", "yml", "yaml", "rs", "toml", "vtt", "m3u", "tsv",
];

fn is_binair(p: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(p) else { return true };
    let mut b = [0u8; 4096];
    let n = f.read(&mut b).unwrap_or(0);
    // UTF-16 with BOM is text too
    if n >= 2 && (b[..2] == [0xFF, 0xFE] || b[..2] == [0xFE, 0xFF]) {
        return false;
    }
    b[..n].contains(&0)
}

pub fn is_tekst(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    TEKST_SOORTEN.contains(&ext.as_str()) || !is_binair(p)
}

/// Read text (UTF-8 with or without BOM, UTF-16, otherwise Windows-1252).
pub fn lees_tekst(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| e.to_string())?;
    Ok(decodeer(&b))
}

fn decodeer(b: &[u8]) -> String {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    if b.starts_with(&[0xFF, 0xFE]) {
        let w: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&w);
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        let w: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&w);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| cp1252_naar(c)).collect(),
    }
}

fn cp1252_naar(c: u8) -> char {
    const HOOG: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&c) { HOOG[(c - 0x80) as usize] } else { c as char }
}

fn zip_deel(p: &Path, naam: &str) -> Result<Option<String>, String> {
    let f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Not a valid Office file: {}", e))?;
    let Ok(mut d) = z.by_name(naam) else { return Ok(None) };
    let mut s = String::new();
    d.read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(Some(s))
}

pub fn xml_tekst(s: &str) -> String {
    let mut uit = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => uit.push(c),
            _ => {}
        }
    }
    ontsnap(&uit)
}

fn ontsnap(s: &str) -> String {
    let s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    // &#123; and &#x1F;
    let mut uit = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find("&#") {
        uit.push_str(&rest[..i]);
        let na = &rest[i + 2..];
        if let Some(j) = na.find(';') {
            let code = &na[..j];
            let v = if let Some(h) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) { u32::from_str_radix(h, 16).ok() } else { code.parse().ok() };
            if let Some(c) = v.and_then(char::from_u32) {
                uit.push(c);
                rest = &na[j + 1..];
                continue;
            }
        }
        uit.push_str("&#");
        rest = na;
    }
    uit.push_str(rest);
    uit.replace("&amp;", "&")
}

fn lees_docx(p: &Path) -> Result<String, String> {
    let xml = zip_deel(p, "word/document.xml")?.ok_or("This Word file has no text.")?;
    let xml = xml.replace("</w:p>", "\n").replace("<w:tab/>", "\t").replace("<w:br/>", "\n");
    Ok(xml_tekst(&xml))
}

fn lees_odt(p: &Path) -> Result<String, String> {
    let xml = zip_deel(p, "content.xml")?.ok_or("This file has no text.")?;
    let xml = xml.replace("</text:p>", "\n").replace("</text:h>", "\n").replace("<text:tab/>", "\t").replace("<text:line-break/>", "\n").replace("</table:table-cell>", "\t").replace("</table:table-row>", "\n");
    Ok(xml_tekst(&xml))
}

fn lees_rtf(s: &str) -> String {
    // Simple: skip groups with *, \par = new line, \'xx = character, \uN = unicode, drop other control words.
    let b: Vec<char> = s.chars().collect();
    let mut uit = String::new();
    let mut i = 0;
    let mut overslaan: Vec<bool> = vec![false];
    let mut uc_over = 0;
    while i < b.len() {
        let c = b[i];
        let skip = *overslaan.last().unwrap_or(&false);
        match c {
            '{' => {
                let ster = i + 2 < b.len() && b[i + 1] == '\\' && b[i + 2] == '*';
                let kop = ["\\fonttbl", "\\colortbl", "\\stylesheet", "\\info", "\\pict"].iter().any(|k| b[i + 1..].iter().take(12).collect::<String>().starts_with(k));
                overslaan.push(skip || ster || kop);
                i += 1;
            }
            '}' => {
                if overslaan.len() > 1 {
                    overslaan.pop();
                }
                i += 1;
            }
            '\\' if i + 1 < b.len() => {
                let n = b[i + 1];
                if n == '\'' && i + 3 < b.len() {
                    if !skip {
                        if let Ok(v) = u8::from_str_radix(&b[i + 2..i + 4].iter().collect::<String>(), 16) {
                            if uc_over > 0 {
                                uc_over -= 1;
                            } else {
                                uit.push(cp1252_naar(v));
                            }
                        }
                    }
                    i += 4;
                } else if n.is_ascii_alphabetic() {
                    let mut j = i + 1;
                    while j < b.len() && b[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    let woord: String = b[i + 1..j].iter().collect();
                    let mut k = j;
                    if k < b.len() && (b[k] == '-' || b[k].is_ascii_digit()) {
                        k += 1;
                        while k < b.len() && b[k].is_ascii_digit() {
                            k += 1;
                        }
                    }
                    let getal: String = b[j..k].iter().collect();
                    if k < b.len() && b[k] == ' ' {
                        k += 1;
                    }
                    if !skip {
                        match woord.as_str() {
                            "par" | "line" | "row" => uit.push('\n'),
                            "tab" | "cell" => uit.push('\t'),
                            "u" => {
                                if let Ok(v) = getal.parse::<i32>() {
                                    if let Some(ch) = char::from_u32(if v < 0 { (v + 65536) as u32 } else { v as u32 }) {
                                        uit.push(ch);
                                    }
                                    uc_over = 1;
                                }
                            }
                            _ => {}
                        }
                    }
                    i = k;
                } else {
                    if !skip && matches!(n, '\\' | '{' | '}') {
                        uit.push(n);
                    }
                    i += 2;
                }
            }
            '\r' | '\n' => i += 1,
            _ => {
                if !skip {
                    if uc_over > 0 {
                        uc_over -= 1;
                    } else {
                        uit.push(c);
                    }
                }
                i += 1;
            }
        }
    }
    uit
}

pub fn lees_bestand(pad: &str, offset: i64, lengte: i64) -> Uitkomst {
    let p = computer::pad(pad)?;
    if !p.is_file() {
        return Err(format!("File not found: {}", p.display()));
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut tekst = match ext.as_str() {
        "docx" | "docm" => lees_docx(&p)?,
        "xlsx" | "xlsm" => lees_excel(&p)?,
        "odt" | "ods" | "odp" => lees_odt(&p)?,
        "rtf" => lees_rtf(&lees_tekst(&p)?),
        "pdf" => lees_pdf(&p)?,
        "doc" | "xls" => return Err(format!("This is an old Office file (.{}). Use the word or excel command with do read.", ext)),
        _ if is_tekst(&p) => lees_tekst(&p)?,
        _ => return Err(format!("This is not a text file (.{}); use open_file to open it in its program.", ext)),
    };
    // A slice: from line offset, length in lines (negative = from the end)
    if offset != 0 || lengte > 0 {
        let regels: Vec<&str> = tekst.split('\n').collect();
        let n = regels.len() as i64;
        let van = if offset < 0 { (n + offset).max(0) } else { offset.min(n) };
        let aantal = if lengte > 0 { lengte.min(n - van) } else { n - van };
        tekst = format!("Lines {} to {} of {}:\n{}", van + 1, van + aantal, n, regels[van as usize..(van + aantal) as usize].join("\n"));
    }
    if tekst.chars().count() > 20000 {
        tekst = tekst.chars().take(20000).collect::<String>() + "\n... (cut off after 20000 characters; use offset and length to read further)";
    }
    Ok(if tekst.trim().is_empty() { "The file is empty.".into() } else { tekst.replace('\r', "") })
}

fn lees_meer(g: &Gegevens) -> Uitkomst {
    let paden = g.l("paths");
    if paden.is_empty() {
        return Err("Give \"paths\" as a list.".into());
    }
    let mut s = String::new();
    for p in paden.iter().take(20) {
        s.push_str(&format!("===== {} =====\n", p));
        let mut t = lees_bestand(p, 0, 0).unwrap_or_else(|e| format!("ERROR: {}", e));
        if t.chars().count() > 8000 {
            t = t.chars().take(8000).collect::<String>() + "\n... (cut off; read this file alone for more)";
        }
        s.push_str(&t);
        s.push('\n');
    }
    Ok(s)
}

fn bewerk_blok(g: &Gegevens) -> Uitkomst {
    let p = computer::pad(&g.s("path"))?;
    if !p.is_file() {
        return Err(format!("File not found: {}", p.display()));
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "docx" | "doc" | "xlsx" | "xls" | "pdf" | "odt") {
        return Err("edit_block works on text files. For Word or Excel use the word or excel command.".into());
    }
    let mut oud = g.s("old_string");
    let mut nieuw = g.s("new_string");
    if oud.is_empty() {
        return Err("old_string is empty.".into());
    }
    let verwacht = g.i("expected_replacements", 1).max(1) as usize;
    let ruw = std::fs::read(&p).map_err(|e| e.to_string())?;
    let bom = ruw.starts_with(&[0xEF, 0xBB, 0xBF]);
    let utf16 = ruw.starts_with(&[0xFF, 0xFE]);
    let tekst = decodeer(&ruw);
    // Keep the file's line endings
    if tekst.contains("\r\n") {
        oud = oud.replace("\r\n", "\n").replace('\n', "\r\n");
        nieuw = nieuw.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    let aantal = tekst.matches(&oud).count();
    if aantal == 0 {
        // Maybe only a case or space difference: help Pally with the best spot.
        let laag = tekst.to_lowercase();
        let hint = match laag.find(&oud.trim().to_lowercase()) {
            Some(j) => format!(" A similar piece (other capitals or spaces) is at character {}: \"{}\"", j, kort(&tekst[j..], 200)),
            None => " Read the file again and copy the exact text.".into(),
        };
        return Err(format!("old_string was not found in the file.{}", hint));
    }
    if aantal != verwacht {
        return Err(format!("old_string was found {} times, expected {}. Give more surrounding text, or set expected_replacements to {}.", aantal, verwacht, aantal));
    }
    let vorige = p.with_extension(format!("{}.vorige", ext));
    std::fs::copy(&p, &vorige).map_err(|e| e.to_string())?;
    let uit = tekst.replace(&oud, &nieuw);
    let bytes: Vec<u8> = if utf16 {
        let mut v = vec![0xFF, 0xFE];
        v.extend(uit.encode_utf16().flat_map(|c| c.to_le_bytes()));
        v
    } else if bom {
        let mut v = vec![0xEF, 0xBB, 0xBF];
        v.extend_from_slice(uit.as_bytes());
        v
    } else {
        uit.into_bytes()
    };
    std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
    Ok(format!("Replaced {} time(s) in {}. The old version is kept as {}.", aantal, p.display(), vorige.file_name().unwrap_or_default().to_string_lossy()))
}

fn bestand_info(g: &Gegevens) -> Uitkomst {
    use std::os::windows::fs::MetadataExt;
    let p = computer::pad(&g.s("path"))?;
    let m = std::fs::metadata(&p).map_err(|_| format!("Not found: {}", p.display()))?;
    if m.is_dir() {
        let (mut mappen, mut losse) = (0, 0);
        if let Ok(l) = std::fs::read_dir(&p) {
            for e in l.flatten() {
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    mappen += 1;
                } else {
                    losse += 1;
                }
            }
        }
        return Ok(format!("Folder {}\nCreated: {}\nModified: {}\nContains: {} folders, {} files", p.display(), computer::tijd(m.created()), computer::tijd(m.modified()), mappen, losse));
    }
    let mut s = format!(
        "File {}\nSize: {} bytes ({})\nCreated: {}\nModified: {}\nLast opened: {}\nRead-only: {}\nHidden: {}",
        p.display(),
        m.len(),
        computer::grootte(m.len()),
        computer::tijd(m.created()),
        computer::tijd(m.modified()),
        computer::tijd(m.accessed()),
        if m.permissions().readonly() { "yes" } else { "no" },
        if m.file_attributes() & 2 != 0 { "yes" } else { "no" }
    );
    if m.len() < 50 * 1024 * 1024 && is_tekst(&p) {
        if let Ok(t) = lees_tekst(&p) {
            s.push_str(&format!("\nLines: {}", t.lines().count()));
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------- [D03] background search

struct Zoektocht {
    id: String,
    map: String,
    patroon: String,
    soort: &'static str,
    resultaten: Mutex<Vec<String>>,
    klaar: AtomicBool,
    stop: AtomicBool,
    doorzocht: AtomicUsize,
}

fn zoektochten_map() -> &'static Mutex<Vec<Arc<Zoektocht>>> {
    static Z: OnceLock<Mutex<Vec<Arc<Zoektocht>>>> = OnceLock::new();
    Z.get_or_init(|| Mutex::new(vec![]))
}

fn zoektocht(id: &str) -> Result<Arc<Zoektocht>, String> {
    zoektochten_map().lock().unwrap().iter().find(|z| z.id == id.trim()).cloned().ok_or_else(|| format!("There is no search \"{}\". Use list_searches.", id))
}

fn start_zoeken(g: &Gegevens) -> Uitkomst {
    static NR: AtomicU64 = AtomicU64::new(0);
    let map_naam = if g.heeft("folder") { g.s("folder") } else { "~".to_string() };
    let map = computer::pad(&map_naam)?;
    if !map.is_dir() {
        return Err(format!("Folder not found: {}", map.display()));
    }
    let patroon = g.s("pattern");
    if patroon.is_empty() {
        return Err("No pattern given.".into());
    }
    let inhoud = g.s("search_type").to_lowercase() == "content";
    let hoofdletters = g.heeft("ignore_case") && !g.b("ignore_case");
    let bp = g.s_of("file_pattern", "*");
    let z = Arc::new(Zoektocht {
        id: format!("s{}", NR.fetch_add(1, Ordering::SeqCst) + 1),
        map: map.display().to_string(),
        patroon: patroon.clone(),
        soort: if inhoud { "content" } else { "files" },
        resultaten: Mutex::new(vec![]),
        klaar: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        doorzocht: AtomicUsize::new(0),
    });
    zoektochten_map().lock().unwrap().push(z.clone());
    let z2 = z.clone();
    std::thread::spawn(move || {
        zoeken(&z2, &map, inhoud, hoofdletters, &bp);
        z2.klaar.store(true, Ordering::SeqCst);
    });
    for _ in 0..30 {
        if z.klaar.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(format!("Search id {}{}.\n{}", z.id, if z.klaar.load(Ordering::SeqCst) { " (finished)" } else { " (still searching; use get_more_search_results)" }, resultaten(&z, 0)))
}

fn zoeken(z: &Zoektocht, map: &Path, inhoud: bool, hoofdletters: bool, bp: &str) {
    let zoek = if hoofdletters { z.patroon.clone() } else { z.patroon.to_lowercase() };
    let vind = |s: &str| if hoofdletters { s.contains(&zoek) } else { s.to_lowercase().contains(&zoek) };
    let voeg = |r: String| z.resultaten.lock().unwrap().push(r);
    let mut stapel = vec![map.to_path_buf()];
    while let Some(d) = stapel.pop() {
        if z.stop.load(Ordering::SeqCst) || z.resultaten.lock().unwrap().len() >= 5000 {
            break;
        }
        let Ok(lijst) = std::fs::read_dir(&d) else { continue };
        for e in lijst.flatten() {
            if z.stop.load(Ordering::SeqCst) {
                break;
            }
            let naam = e.file_name().to_string_lossy().into_owned();
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            use std::os::windows::fs::MetadataExt;
            if m.is_dir() {
                if m.file_attributes() & (0x4 | 0x400) != 0 || matches!(naam.as_str(), "node_modules" | ".git" | "$RECYCLE.BIN") {
                    continue;
                }
                if !inhoud && vind(&naam) {
                    voeg(format!("{}\\", e.path().display()));
                }
                stapel.push(e.path());
                continue;
            }
            if !computer::past(&naam, bp) {
                continue;
            }
            z.doorzocht.fetch_add(1, Ordering::Relaxed);
            if !inhoud {
                if vind(&naam) {
                    voeg(e.path().display().to_string());
                }
                continue;
            }
            if m.len() > 20 * 1024 * 1024 {
                continue;
            }
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let tekst = match ext.as_str() {
                "docx" => lees_docx(&p).ok(),
                "odt" => lees_odt(&p).ok(),
                _ if is_tekst(&p) => lees_tekst(&p).ok(),
                _ => None,
            };
            let Some(tekst) = tekst else { continue };
            for (i, regel) in tekst.lines().enumerate() {
                if vind(regel) {
                    voeg(format!("{}:{}: {}", p.display(), i + 1, kort(regel.trim(), 200)));
                }
            }
        }
    }
}

fn resultaten(z: &Zoektocht, van: usize) -> String {
    let r = z.resultaten.lock().unwrap();
    let totaal = r.len();
    let mut s = String::new();
    for x in r.iter().skip(van).take(100) {
        s.push_str(x);
        s.push('\n');
    }
    s.push_str(&format!(
        "{} result(s) so far, {} files searched{}",
        totaal,
        z.doorzocht.load(Ordering::Relaxed),
        if z.klaar.load(Ordering::SeqCst) { ", finished." } else { ", still searching." }
    ));
    if totaal > van + 100 {
        s.push_str(&format!(" More: get_more_search_results with offset {}.", van + 100));
    }
    s
}

fn meer_resultaten(g: &Gegevens) -> Uitkomst {
    let z = zoektocht(&g.s("search_id"))?;
    if !z.klaar.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1500));
    }
    Ok(resultaten(&z, g.i("offset", 0).max(0) as usize))
}

fn zoektochten() -> String {
    let mut s = String::new();
    for z in zoektochten_map().lock().unwrap().iter() {
        s.push_str(&format!(
            "- {}: {} \"{}\" in {}, {} results, {}\n",
            z.id,
            z.soort,
            z.patroon,
            z.map,
            z.resultaten.lock().unwrap().len(),
            if z.klaar.load(Ordering::SeqCst) { "finished" } else { "searching" }
        ));
    }
    if s.is_empty() { "No searches.".into() } else { s }
}

// ---------------------------------------------------------------- [D04] Excel and PDF

fn attr(tag: &str, naam: &str) -> Option<String> {
    let zoek = format!(" {}=\"", naam);
    let i = tag.find(&zoek)? + zoek.len();
    let j = tag[i..].find('"')?;
    Some(ontsnap(&tag[i..i + j]))
}

/// Excel (.xlsx): each sheet as lines with tabs between cells (cell=value).
pub fn lees_excel(p: &Path) -> Result<String, String> {
    let f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Not a valid Excel file: {}", e))?;
    let mut lees = |naam: &str| -> Option<String> {
        let mut d = z.by_name(naam).ok()?;
        let mut s = String::new();
        d.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut gedeeld = vec![];
    if let Some(ss) = lees("xl/sharedStrings.xml") {
        for si in ss.split("<si>").skip(1) {
            let stuk = si.split("</si>").next().unwrap_or("");
            // Only the <t> texts (not the pronunciation helper <rPh>)
            let zonder: String = stuk.split("<rPh").map(|d| d.split("</rPh>").last().unwrap_or("")).collect::<Vec<_>>().join("");
            gedeeld.push(xml_tekst(&zonder));
        }
    }
    let mut rels = HashMap::new();
    if let Some(r) = lees("xl/_rels/workbook.xml.rels") {
        for tag in r.split("<Relationship ").skip(1) {
            if let (Some(id), Some(doel)) = (attr(&format!(" {}", tag), "Id"), attr(&format!(" {}", tag), "Target")) {
                let doel = doel.trim_start_matches('/').trim_start_matches("xl/").to_string();
                rels.insert(id, format!("xl/{}", doel));
            }
        }
    }
    let mut bladen: Vec<(String, String)> = vec![];
    if let Some(wb) = lees("xl/workbook.xml") {
        for tag in wb.split("<sheet ").skip(1) {
            let tag = format!(" {}", tag.split('>').next().unwrap_or(""));
            let naam = attr(&tag, "name").unwrap_or_default();
            if let Some(doel) = attr(&tag, "r:id").and_then(|id| rels.get(&id).cloned()) {
                bladen.push((naam, doel));
            }
        }
    }
    if bladen.is_empty() {
        for i in 1..=50 {
            let n = format!("xl/worksheets/sheet{}.xml", i);
            if lees(&n).is_some() {
                bladen.push((format!("Sheet{}", i), n));
            }
        }
    }
    let mut s = String::new();
    for (naam, deel) in bladen {
        let Some(x) = lees(&deel) else { continue };
        s.push_str(&format!("=== Sheet \"{}\" ===\n", naam));
        for rij in x.split("<row").skip(1) {
            let rij = rij.split("</row>").next().unwrap_or("");
            let mut cellen = vec![];
            for c in rij.split("<c ").skip(1) {
                let kop = format!(" {}", c.split('>').next().unwrap_or(""));
                let r = attr(&kop, "r").unwrap_or_default();
                let soort = attr(&kop, "t").unwrap_or_default();
                let mut waarde = String::new();
                if let Some(i) = c.find("<v>") {
                    waarde = ontsnap(c[i + 3..].split("</v>").next().unwrap_or(""));
                } else if let Some(i) = c.find("<is>") {
                    waarde = xml_tekst(c[i..].split("</is>").next().unwrap_or(""));
                }
                if soort == "s" {
                    if let Ok(i) = waarde.parse::<usize>() {
                        waarde = gedeeld.get(i).cloned().unwrap_or_default();
                    }
                }
                if !waarde.is_empty() {
                    cellen.push(format!("{}={}", r, waarde));
                }
            }
            if !cellen.is_empty() {
                s.push_str(&cellen.join("\t"));
                s.push('\n');
            }
            if s.len() > 60000 {
                s.push_str("... (cut off)\n");
                return Ok(s);
            }
        }
    }
    Ok(s)
}

fn pdf_tekst(s: &[u8]) -> String {
    let mut uit = String::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c != b'\\' || i + 1 >= s.len() {
            uit.push(cp1252_naar(c));
            i += 1;
            continue;
        }
        let n = s[i + 1];
        i += 2;
        match n {
            b'n' => uit.push('\n'),
            b'r' => {}
            b't' => uit.push('\t'),
            b'(' | b')' | b'\\' => uit.push(n as char),
            b'0'..=b'7' => {
                let mut v = (n - b'0') as u32;
                let mut k = 0;
                while k < 2 && i < s.len() && (b'0'..=b'7').contains(&s[i]) {
                    v = v * 8 + (s[i] - b'0') as u32;
                    i += 1;
                    k += 1;
                }
                uit.push(cp1252_naar(v as u8));
            }
            _ => uit.push(n as char),
        }
    }
    uit
}

/// PDF: text from simple PDFs (unpack compressed streams, text in parentheses for Tj/TJ).
/// Does not work for scanned PDFs (images only) and not always for unusual fonts.
pub fn lees_pdf(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| e.to_string())?;
    let zoek = |hooiberg: &[u8], naald: &[u8], van: usize| -> Option<usize> { hooiberg.get(van..)?.windows(naald.len()).position(|w| w == naald).map(|i| i + van) };
    let mut tekst = String::new();
    let mut van = 0;
    while let Some(s) = zoek(&b, b"stream", van) {
        let mut begin = s + 6;
        if b.get(begin) == Some(&b'\r') {
            begin += 1;
        }
        if b.get(begin) == Some(&b'\n') {
            begin += 1;
        }
        let Some(eind) = zoek(&b, b"endstream", begin) else { break };
        van = eind + 9;
        let kop = String::from_utf8_lossy(&b[s.saturating_sub(300)..s]).into_owned();
        if s >= 3 && &b[s - 3..s] == b"end" {
            continue;
        }
        if kop.contains("/Image") || (kop.contains("/XObject") && kop.contains("/Subtype")) {
            continue;
        }
        let stroom = &b[begin..eind];
        let inhoud: Option<Vec<u8>> = if kop.contains("/FlateDecode") {
            let mut d = flate2::read::ZlibDecoder::new(stroom);
            let mut v = vec![];
            if d.read_to_end(&mut v).is_ok() || !v.is_empty() { Some(v) } else { None }
        } else if !kop.contains("/Filter") {
            Some(stroom.to_vec())
        } else {
            None
        };
        let Some(inhoud) = inhoud else { continue };
        if !inhoud.windows(2).any(|w| w == b"Tj" || w == b"TJ") {
            continue;
        }
        // Text in parentheses before Tj, and in [ ... ] TJ; T*, Td, TD and ET give a new line or space.
        let mut i = 0;
        let mut laatste_haak: Vec<u8> = vec![];
        let mut in_array = false;
        let mut stukken: Vec<u8> = vec![];
        while i < inhoud.len() {
            let c = inhoud[i];
            match c {
                b'(' => {
                    let mut diepte = 1;
                    let mut j = i + 1;
                    let mut buf = vec![];
                    while j < inhoud.len() && diepte > 0 {
                        let x = inhoud[j];
                        if x == b'\\' && j + 1 < inhoud.len() {
                            buf.push(x);
                            buf.push(inhoud[j + 1]);
                            j += 2;
                            continue;
                        }
                        if x == b'(' {
                            diepte += 1;
                        } else if x == b')' {
                            diepte -= 1;
                            if diepte == 0 {
                                break;
                            }
                        }
                        buf.push(x);
                        j += 1;
                    }
                    if in_array {
                        stukken.extend_from_slice(&buf);
                    } else {
                        laatste_haak = buf;
                    }
                    i = j + 1;
                }
                b'[' => {
                    in_array = true;
                    stukken.clear();
                    i += 1;
                }
                b']' => {
                    in_array = false;
                    i += 1;
                }
                b'-' if in_array => {
                    // Large negative spacing in a TJ array = space
                    let mut j = i + 1;
                    while j < inhoud.len() && (inhoud[j].is_ascii_digit() || inhoud[j] == b'.') {
                        j += 1;
                    }
                    if let Ok(v) = String::from_utf8_lossy(&inhoud[i + 1..j]).parse::<f32>() {
                        if v > 200.0 {
                            stukken.push(b' ');
                        }
                    }
                    i = j;
                }
                b'T' if i + 1 < inhoud.len() => {
                    match inhoud[i + 1] {
                        b'j' => {
                            tekst.push_str(&pdf_tekst(&laatste_haak));
                            laatste_haak.clear();
                        }
                        b'J' => {
                            tekst.push_str(&pdf_tekst(&stukken));
                            stukken.clear();
                        }
                        b'*' => tekst.push('\n'),
                        b'd' | b'D' => {
                            if !tekst.ends_with('\n') && !tekst.ends_with(' ') && !tekst.is_empty() {
                                tekst.push(' ');
                            }
                        }
                        _ => {}
                    }
                    i += 2;
                }
                b'E' if i + 1 < inhoud.len() && inhoud[i + 1] == b'T' => {
                    tekst.push('\n');
                    i += 2;
                }
                _ => i += 1,
            }
        }
        tekst.push('\n');
        if tekst.len() > 200_000 {
            break;
        }
    }
    // Clean up
    let mut schoon = String::new();
    let mut leeg = 0;
    for r in tekst.lines() {
        let r = r.trim_end();
        if r.trim().is_empty() {
            leeg += 1;
            if leeg <= 1 {
                schoon.push('\n');
            }
        } else {
            leeg = 0;
            schoon.push_str(r);
            schoon.push('\n');
        }
    }
    let schoon = schoon.trim().to_string();
    if schoon.chars().count() < 20 {
        return Err("No readable text found in this PDF (it may be scanned images). Use open_file to open it in a PDF reader.".into());
    }
    Ok(schoon)
}
