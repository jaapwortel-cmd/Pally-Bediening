//! Pally Bediening: talk with Pally and let Pally operate your computer, including from WhatsApp and on the sign-in screen.
//! Made by Jaap Wortel. Works with JAWS, NVDA and Narrator.
//!
//! Command line:
//!   (nothing)                normal start
//!   --taak                   started by Task Scheduler (with Windows, as administrator): in the background
//!   --herstart               after a different font size, colour or language: wait until the old window is gone
//!   --dienst                 (by Windows) the service for the sign-in screen
//!   --beveiligd              (by the service) the helper on the secure desktop
//!   --installeer-dienst      (as administrator) install the service
//!   --verwijder-dienst       (as administrator) remove the service
//!   --maak-taak <user>       (as administrator) create the "start with Windows as administrator" task
//!   --verwijder-taak         (as administrator) remove that task
//!   --zelftest <output>      build-pipeline self-test; writes GESLAAGD or MISLUKT
//!   --demo                   show the window without Pally (for screenshots)

#![windows_subsystem = "windows"]

mod basis;
mod beheer;
mod bijwerken;
mod commander;
mod computer;
mod dienst;
mod documenten;
mod extra;
mod gesprek;
mod hoofd;
mod mcp;
mod pally;
mod spraak;
mod uia;
mod venster;
mod voordoen;

use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let heeft = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    let na = |a: &str| args.iter().position(|x| x.eq_ignore_ascii_case(a)).and_then(|i| args.get(i + 1)).cloned();

    if heeft("--dienst") {
        dienst::draai_dienst();
        return;
    }
    if heeft("--mcp") {
        // For Claude Desktop, Claude Code and other AI programs: MCP over stdio.
        com();
        basis::kies_taal();
        mcp::server();
        return;
    }
    if heeft("--beveiligd") {
        com();
        dienst::draai_hulpje();
        return;
    }
    if heeft("--verwijder-alles") {
        // When uninstalling the program: remove service and startup task (one Windows prompt, only if they exist).
        if dienst::geinstalleerd() || beheer::taak_bestaat() {
            if beheer::is_beheerder() {
                let _ = dienst::verwijder();
                let _ = beheer::verwijder_taak();
            } else {
                let _ = beheer::als_beheerder("--verwijder-alles");
            }
        }
        std::process::exit(0);
    }
    if heeft("--installeer-dienst") || heeft("--verwijder-dienst") || heeft("--maak-taak") || heeft("--verwijder-taak") {
        let r = if heeft("--installeer-dienst") {
            dienst::installeer()
        } else if heeft("--verwijder-dienst") {
            dienst::verwijder()
        } else if heeft("--maak-taak") {
            beheer::maak_taak(&na("--maak-taak").unwrap_or_else(beheer::gebruiker))
        } else {
            beheer::verwijder_taak()
        };
        if let Err(e) = &r {
            basis::fout(&args.join(" "), e);
        }
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
    if heeft("--zelftest") {
        let uit = na("--zelftest").unwrap_or_else(|| "zelftest.txt".into());
        let ok = zelftest(&uit);
        std::process::exit(if ok { 0 } else { 1 });
    }

    com();
    basis::kies_taal();

    if heeft("--herstart") {
        // Wait until the old window is gone.
        let begin = Instant::now();
        while venster_bestaat() && begin.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(200));
        }
    } else if venster::stuur_opdracht("", "toon") {
        // Already running: bring that window to the front.
        return;
    }
    // Started by the user, and there is a task to start as administrator: start via the task (no Windows prompt).
    if !heeft("--taak") && !heeft("--demo") && !beheer::is_beheerder() && beheer::taak_bestaat() && beheer::start_via_taak() {
        return;
    }
    basis::schrijf(&format!(
        "{} {} started{}{}.",
        basis::NAAM,
        basis::VERSIE,
        if beheer::is_beheerder() { ", as administrator" } else { "" },
        if heeft("--taak") { ", with Windows" } else { "" }
    ));
    std::panic::set_hook(Box::new(|p| basis::fout("program error", p)));
    hoofd::start(heeft("--taak"));
    basis::schrijf("Closed.");
}

fn com() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
}

fn venster_bestaat() -> bool {
    unsafe { !windows::Win32::UI::WindowsAndMessaging::FindWindowW(&windows::core::HSTRING::from(venster::KLASSE), None).map(|h| h.0.is_null()).unwrap_or(true) }
}

/// Build-pipeline self-test: everything that can be tested without Pally and without a screen.
fn zelftest(uit: &str) -> bool {
    let map = std::env::temp_dir().join(format!("pally-bediening-zelftest-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&map);
    basis::zet_eigen_map(map.clone());
    let mut verslag = String::new();
    let mut goed = true;
    let mut check = |naam: &str, ok: bool, extra: String| {
        verslag.push_str(&format!("{} {}{}\r\n", if ok { "OK    " } else { "FOUT  " }, naam, if extra.is_empty() { String::new() } else { format!(": {}", extra) }));
        if !ok {
            goed = false;
        }
    };

    // Read commands from a Pally reply
    let r = gesprek::lees("Ik open Word.\n<computer>{\"action\": \"open_program\", \"name\": \"Word\"}</computer>\n<computer>{\"actie\":\"wait\",\"seconds\":2}</computer>");
    check("read reply", r.opdrachten.len() == 2 && r.opdrachten.iter().all(|o| o.fout.is_none()) && r.tekst == "Ik open Word.", format!("{} commands", r.opdrachten.len()));
    let r = gesprek::lees("<computer>{\"action\": \"bestaat_niet\"}</computer>");
    check("unknown command", r.opdrachten.len() == 1 && r.opdrachten[0].fout.is_some(), String::new());

    // WhatsApp: only confirmed commands
    basis::zet_aan("afstandbevestigen", true);
    let mut recent = vec![];
    let a = gesprek::afstand_lees("<task confirmed=\"yes\">open Word</task><task confirmed=\"no\">zet muziek aan</task><task>sluit alles</task>", &mut recent);
    check("WhatsApp confirm", a.bevestigd == vec!["open Word".to_string()] && a.niet_bevestigd == vec!["sluit alles".to_string()], format!("{:?}", a));
    let a = gesprek::afstand_lees("<task confirmed=\"yes\">open Word</task>", &mut recent);
    check("WhatsApp not twice", a.bevestigd.is_empty(), String::new());

    // Safe remote mode: open yes, delete no
    basis::zet("afstandtoestemming", "veilig");
    let open = computer::zoek("open_program").expect("open_program");
    let del = computer::zoek("delete").expect("delete");
    let wait = computer::zoek("wait").expect("wait");
    check("remote safe open", gesprek::mag_op_afstand(open), String::new());
    check("remote safe wait", gesprek::mag_op_afstand(wait), String::new());
    check("remote safe no delete", !gesprek::mag_op_afstand(del), String::new());
    basis::zet("afstandtoestemming", "wijzigingen");
    check("remote changes allow delete", gesprek::mag_op_afstand(del), String::new());
    check("remote changes block power", !gesprek::mag_op_afstand(computer::zoek("power").expect("power")), String::new());

    // File name patterns must not hang on many stars
    check("pattern match", computer::past("brief.docx", "*.docx"), String::new());
    check("pattern too many stars", !computer::past("bestand.txt", &"*".repeat(20)), String::new());

    // On the sign-in screen only a few commands
    gesprek::INLOGSCHERM.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = gesprek::lees("<computer>{\"action\": \"delete\", \"path\": \"C:\\\\x\"}</computer><computer>{\"action\": \"sign_in\"}</computer>");
    check("sign-in screen limited", r.opdrachten.len() == 2 && r.opdrachten[0].fout.is_some() && r.opdrachten[1].fout.is_none(), String::new());
    gesprek::INLOGSCHERM.store(false, std::sync::atomic::Ordering::SeqCst);

    // Pally: strip the relay note
    let s = pally::zonder_briefje("Hallo Jaap.\n\nRelay note (not for display): iets\n");
    check("relay note gone", s.trim() == "Hallo Jaap.", s);

    // GoldWave times
    check("GoldWave time", documenten::gw_tijd("83.5").map(|t| t == "0:01:23.500").unwrap_or(false), documenten::gw_tijd("83.5").unwrap_or_default());

    // Create and read a Word, Excel and PDF file
    for soort in ["docx", "xlsx", "pdf", "txt", "rtf"] {
        let pad = map.join(format!("proef.{}", soort));
        let g = computer::Gegevens(serde_json::json!({"path": pad.display().to_string(), "title": "Proef", "text": "Hallo wereld\nTweede regel"}).as_object().unwrap().clone());
        let gemaakt = computer::zoek("create_document").map(|a| (a.doe)(&g));
        let gelezen = commander::lees_bestand(&pad.display().to_string(), 0, 100000);
        let ok = matches!(gemaakt, Some(Ok(_))) && gelezen.as_ref().map(|t| t.contains("Hallo wereld")).unwrap_or(false);
        check(&format!("{} create and read", soort), ok, format!("{:?} / {:?}", gemaakt.map(|r| r.map(|s| basis::kort(&s, 80))), gelezen.map(|s| basis::kort(&s, 80))));
    }

    // The explanation for Pally
    let u = gesprek::uitleg(gesprek::Herkomst::OpAfstand);
    check("explanation for Pally", u.contains("sign_in") && u.contains("goldwave") && u.contains("create_document"), format!("{} characters", u.len()));

    // Texts in the program
    for (naam, s) in [
        ("Handleiding", include_str!("../Handleiding.md")),
        ("Manual", include_str!("../Manual-English.md")),
        ("Privacy", include_str!("../Privacyverklaring.md")),
        ("Privacy EN", include_str!("../Privacy-English.md")),
    ] {
        check(naam, s.len() > 500 && s.contains("Pally") && s.contains('#'), String::new());
    }
    check(
        "markdown to plain text",
        basis::md_naar_tekst("# Title\n\n> **Note:** hi\n\n## 1. Section\n\n- item").contains("Title")
            && !basis::md_naar_tekst("# Title").contains('#'),
        String::new(),
    );

    verslag.push_str(if goed { "GESLAAGD\r\n" } else { "MISLUKT\r\n" });
    let _ = std::fs::write(uit, &verslag);
    let _ = std::fs::remove_dir_all(&map);
    goed
}
