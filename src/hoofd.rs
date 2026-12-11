//! [H01] The main window: talk with Pally, fully by keyboard.
//! Tab order: your question (Enter = send), Send, Stop, the conversation (Enter = read the whole message).
//! Shortcuts: Ctrl+Alt+P (everywhere) = go to this window, Escape = stop Pally, F1 = manual,
//! Ctrl+plus / Ctrl+minus / Ctrl+0 = larger, smaller, or normal letters.
//! [H02] Status messages sit in a live region: NVDA and Narrator read them aloud; JAWS via spraak.rs.
//! [H03] Pally runs on its own thread; asking for permission uses a window on the UI thread.

use crate::basis::{self, t};
use crate::gesprek::{self, Gesprek, Herkomst, Keuze, Wie};
use crate::pally::{self, Bron};
use crate::spraak;
use crate::venster::{self, MenuItem, Venster};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};

enum Taak {
    Vraag(String),
    Kijk,
    Gepland(String),
}

static HOOFD: AtomicIsize = AtomicIsize::new(0);
static STATUS: AtomicIsize = AtomicIsize::new(0);
static LIJST: AtomicIsize = AtomicIsize::new(0);
static INVOER: AtomicIsize = AtomicIsize::new(0);
static BEZIG: AtomicBool = AtomicBool::new(false);
static TAKEN: OnceLock<Mutex<mpsc::Sender<Taak>>> = OnceLock::new();

fn stop() -> &'static Arc<AtomicBool> {
    static S: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    S.get_or_init(|| Arc::new(AtomicBool::new(false)))
}

fn h(v: &AtomicIsize) -> HWND {
    HWND(v.load(Ordering::SeqCst) as _)
}

thread_local! {
    /// Full text of each message in the conversation (the list also shows them in full).
    static BERICHTEN: RefCell<Vec<(Wie, String)>> = const { RefCell::new(Vec::new()) };
    static VENSTER: RefCell<Option<Venster>> = const { RefCell::new(None) };
}

// ---------------------------------------------------------------- show the conversation

fn wie_naam(w: Wie) -> String {
    match w {
        Wie::Jij => t("Jij", "You"),
        Wie::Pally => "Pally".into(),
        Wie::Computer => t("Computer", "Computer"),
        Wie::WhatsApp => "WhatsApp".into(),
    }
}

/// Add a message to the conversation (on the UI thread).
fn voeg_toe(wie: Wie, tekst: &str) {
    let regel = format!("{}: {}", wie_naam(wie), tekst.replace("\r\n", " ").replace('\n', " "));
    let lijst = h(&LIJST);
    BERICHTEN.with(|b| {
        let mut b = b.borrow_mut();
        b.push((wie, tekst.to_string()));
        if b.len() > 500 {
            b.remove(0);
            unsafe {
                SendMessageW(lijst, LB_DELETESTRING, WPARAM(0), LPARAM(0));
            }
        }
    });
    unsafe {
        let s = HSTRING::from(regel.as_str());
        let i = SendMessageW(lijst, LB_ADDSTRING, WPARAM(0), LPARAM(s.as_ptr() as isize)).0;
        // Without moving focus: make the newest message visible.
        if windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() != lijst && i >= 0 {
            SendMessageW(lijst, LB_SETCURSEL, WPARAM(i as usize), LPARAM(0));
        }
    }
}

/// From any thread: show a message in the conversation.
fn toon(wie: Wie, tekst: &str) {
    let tekst = tekst.to_string();
    let voorlezen = wie == Wie::Pally && basis::aan("voorlezen", true);
    if voorlezen {
        spraak::zeg_zonder_log(&format!("Pally: {}", tekst));
    }
    venster::op_ui(move || voeg_toe(wie, &tekst));
}

/// Set the status line (live region).
fn zet_status_nu(tekst: &str) {
    let s = h(&STATUS);
    venster::zet_tekst(s, tekst);
    unsafe {
        windows::Win32::UI::Accessibility::NotifyWinEvent(EVENT_OBJECT_LIVEREGIONCHANGED, s, OBJID_CLIENT.0, CHILDID_SELF as i32);
    }
}

/// From any thread: a short notice (in the status line and via the screen reader).
fn meld(tekst: &str) {
    let tt = tekst.to_string();
    venster::op_ui(move || venster::zet_tekst(h(&STATUS), &tt));
    spraak::zeg_zonder_log(tekst);
}

fn maak_live_regio(c: HWND) {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Accessibility::{CAccPropServices, IAccPropServices, LiveSetting_Property_GUID};
    unsafe {
        if let Ok(svc) = CoCreateInstance::<_, IAccPropServices>(&CAccPropServices, None, CLSCTX_INPROC_SERVER) {
            // 1 = Polite: speak after what the screen reader is saying now.
            let _ = svc.SetHwndProp(c, OBJID_CLIENT.0 as u32, CHILDID_SELF, LiveSetting_Property_GUID, &windows::core::VARIANT::from(1i32));
        }
    }
}

// ---------------------------------------------------------------- Pally in the background

fn stuur_taak(t: Taak) -> bool {
    TAKEN.get().map(|m| m.lock().unwrap().send(t).is_ok()).unwrap_or(false)
}

fn versturen() {
    let invoer = h(&INVOER);
    let vraag = venster::tekst(invoer).trim().to_string();
    if vraag.is_empty() {
        meld(&t("Typ eerst je vraag.", "Type your question first."));
        return;
    }
    // Watch-along and mistake corrections run right away, without Pally (Jaap, 7 dec 2026).
    let kl = vraag.to_lowercase();
    let kl = kl.trim_end_matches(['.', '!']).trim();
    if crate::voordoen::bezig() && ["foutje", "fout", "dat was fout", "dit was fout", "mistake", "that was wrong"].contains(&kl) {
        venster::zet_tekst(invoer, "");
        meld(&crate::voordoen::foutje());
        return;
    }
    if crate::voordoen::bezig() && ["klaar", "klaar met voordoen", "stop met meekijken", "stop meekijken", "done", "stop watching"].contains(&kl) {
        venster::zet_tekst(invoer, "");
        stop_meekijken();
        return;
    }
    if !crate::voordoen::bezig() && ["kijk mee", "kijk even mee", "kijk met me mee", "kijk met mij mee", "watch me"].contains(&kl) {
        venster::zet_tekst(invoer, "");
        start_meekijken();
        return;
    }
    if !pally::gekoppeld() {
        meld(&t("Je bent nog niet gekoppeld met Pally. Kies in het menu Pally: Koppelen met Pally.", "You are not linked with Pally yet. Choose in the Pally menu: Link with Pally."));
        return;
    }
    if BEZIG.load(Ordering::SeqCst) {
        meld(&t("Pally is nog bezig. Wacht even, of druk Escape om te stoppen.", "Pally is still busy. Wait a moment, or press Escape to stop."));
        return;
    }
    venster::zet_tekst(invoer, "");
    voeg_toe(Wie::Jij, &vraag);
    stuur_taak(Taak::Vraag(vraag));
}

/// [H40] After a job with several steps: a short list of what Pally did on the computer.
fn samenvatting(gedaan: &[String], melden: bool) {
    if gedaan.len() < 2 {
        return;
    }
    let mut s = format!("{} {}:\n", t("Wat er op de computer gebeurde,", "What happened on the computer,"), gedaan.len());
    s = s.replacen(&format!(" {}:", gedaan.len()), &format!(" {} {}:", gedaan.len(), t("stappen", "steps")), 1);
    for g in gedaan {
        s.push_str(&format!("- {}\n", g));
    }
    toon(Wie::Computer, s.trim_end());
    if melden {
        meld(&format!("{} {}", gedaan.len(), t("stappen gedaan. Het lijstje staat onderaan in het gesprek.", "steps done. The list is at the bottom of the conversation.")));
    }
}

/// [H41] Emergency stop (Ctrl+Alt+Escape, everywhere): stop everything at once, including another AI program via MCP (nothing for 5 minutes).
pub fn noodstop() {
    stop().store(true, Ordering::SeqCst);
    crate::commander::stop_alles();
    crate::mcp::stop_alles();
    crate::mcp::zet_noodstop();
    crate::extra::speel(crate::extra::Geluid::Fout);
    basis::schrijf("Emergency stop pressed: everything stopped.");
    meld(&t(
        "Noodknop: alles is gestopt. Pally, Claude en andere AI-programma's doen nu niets meer met je computer. Een nieuwe vraag mag weer.",
        "Emergency stop: everything is stopped. Pally, Claude and other AI programs now do nothing more with your computer. You may ask something new again.",
    ));
}

fn stoppen() {
    if BEZIG.load(Ordering::SeqCst) {
        stop().store(true, Ordering::SeqCst);
        meld(&t("Ik stop.", "Stopping."));
    } else {
        meld(&t("Pally is niet bezig.", "Pally is not busy."));
    }
}

/// Ask for permission (from Pally's thread): blocks until you choose.
fn vraag_toestemming(wat: String, gevaarlijk: bool) -> Keuze {
    crate::extra::speel(crate::extra::Geluid::Vraag);
    let (tx, rx) = mpsc::channel::<Keuze>();
    venster::op_ui(move || toon_toestemming(&wat, gevaarlijk, tx));
    rx.recv().unwrap_or(Keuze::Nee)
}

fn toon_toestemming(wat: &str, gevaarlijk: bool, tx: mpsc::Sender<Keuze>) {
    let v = Venster::nieuw(&t("Pally vraagt toestemming", "Pally asks permission"), 520, Some(h(&HOOFD)), true, false);
    v.kop(&t("Mag dit?", "Is this OK?"));
    let vraag = format!("{}{}", t("Pally wil: ", "Pally wants to: "), wat);
    v.label(&vraag);
    if gevaarlijk {
        v.label(&t("Let op: dit kun je misschien niet ongedaan maken.", "Careful: this may not be undoable."));
    }
    let tx = Rc::new(RefCell::new(Some(tx)));
    let kies = |k: Keuze| -> venster::Actie {
        let tx = tx.clone();
        let hw = v.hwnd;
        Rc::new(move || {
            if let Some(tx) = tx.borrow_mut().take() {
                let _ = tx.send(k);
            }
            venster::sluit_hwnd(hw);
        })
    };
    let mut knoppen: Vec<(&str, venster::Actie)> = vec![];
    let ja = t("&Ja", "&Yes");
    let alles = t("Ja voor &alles bij deze vraag", "Yes to &all for this request");
    let nee = t("&Nee", "&No");
    let stop_t = t("&Stoppen", "&Stop");
    knoppen.push((&ja, kies(Keuze::Ja)));
    if !gevaarlijk {
        knoppen.push((&alles, kies(Keuze::JaVoorAlles)));
    }
    knoppen.push((&nee, kies(Keuze::Nee)));
    knoppen.push((&stop_t, kies(Keuze::Stop)));
    let k = v.knoppen(knoppen, false);
    v.bij_sluiten(kies(Keuze::Nee));
    v.toon(Some(if gevaarlijk { k[1] } else { k[0] }));
    spraak::zeg_zonder_log(&format!("{} {}", vraag, t("Ja of nee?", "Yes or no?")));
}

fn werker(rx: mpsc::Receiver<Taak>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let g = Gesprek {
        pally: Arc::new(pally::Pally),
        stop: stop().clone(),
        toon: Box::new(|wie, tekst| toon(wie, tekst)),
        melding: Box::new(|tekst| meld(tekst)),
        vraag: Box::new(|a, _, wat| vraag_toestemming(wat.to_string(), a.risico == crate::computer::Risico::Gevaarlijk)),
    };
    let mut recent: Vec<(String, Instant)> = vec![];
    let mut sinds: Option<chrono::DateTime<chrono::Local>> = None;
    while let Ok(taak) = rx.recv() {
        // Quiet WhatsApp checks do not count as "busy": you can still type a question (it runs after).
        let mut echt = !matches!(taak, Taak::Kijk);
        if echt {
            BEZIG.store(true, Ordering::SeqCst);
        }
        match taak {
            Taak::Gepland(o) => {
                crate::extra::speel(crate::extra::Geluid::Begin);
                toon(Wie::Computer, &format!("{}{}", t("Geplande opdracht: ", "Planned request: "), o));
                let (r, gedaan) = g.vraag(&o, Herkomst::OpAfstand);
                crate::extra::speel(if r.is_err() { crate::extra::Geluid::Fout } else { crate::extra::Geluid::Klaar });
                samenvatting(&gedaan, false);
                if let Err(e) = &r {
                    toon(Wie::Computer, &format!("{}{}", t("Dat lukte niet: ", "That did not work: "), e));
                    if gesprek::afstand_aan() {
                        let s = AtomicBool::new(false);
                        let _ = pally::Pally.stuur(&gesprek::afstand_klaar(&o, &r, &gedaan), &s, &|_| {});
                    }
                }
            }
            Taak::Vraag(v) => {
                crate::extra::speel(crate::extra::Geluid::Begin);
                let (r, gedaan) = g.vraag(&v, Herkomst::Hier);
                crate::extra::speel(if r.is_err() { crate::extra::Geluid::Fout } else { crate::extra::Geluid::Klaar });
                samenvatting(&gedaan, true);
                match r {
                    Err(e) => {
                        toon(Wie::Computer, &format!("{}{}", t("Dat lukte niet: ", "That did not work: "), e));
                        meld(&format!("{}{}", t("Dat lukte niet: ", "That did not work: "), e));
                    }
                    Ok(None) => meld(&t("Gestopt.", "Stopped.")),
                    Ok(Some(_)) => {}
                }
            }
            Taak::Kijk => {
                let nu = chrono::Local::now();
                let s = AtomicBool::new(false);
                match pally::Pally.stuur(&gesprek::afstand_vraag(sinds), &s, &|_| {}) {
                    Ok(Some(a)) => {
                        sinds = Some(nu);
                        let gelezen = gesprek::afstand_lees(&a, &mut recent);
                        if !gelezen.niet_bevestigd.is_empty() {
                            basis::schrijf("WhatsApp request not confirmed yet; Pally asks for yes first.");
                            let _ = pally::Pally.stuur(&gesprek::afstand_eerst_bevestigen(&gelezen.niet_bevestigd), &s, &|_| {});
                        }
                        for o in gelezen.bevestigd {
                            echt = true;
                            BEZIG.store(true, Ordering::SeqCst);
                            crate::extra::speel(crate::extra::Geluid::Begin);
                            toon(Wie::WhatsApp, &o);
                            spraak::zeg_zonder_log(&format!("{}{}", t("Opdracht via WhatsApp: ", "Request from WhatsApp: "), o));
                            let (r, gedaan) = g.vraag(&o, Herkomst::OpAfstand);
                            crate::extra::speel(if r.is_err() { crate::extra::Geluid::Fout } else { crate::extra::Geluid::Klaar });
                            samenvatting(&gedaan, false);
                            if let Err(e) = &r {
                                basis::schrijf(&format!("WhatsApp request failed; Pally will let you know: {}", e));
                            }
                            match pally::Pally.stuur(&gesprek::afstand_klaar(&o, &r, &gedaan), &s, &|_| {}) {
                                Ok(Some(a)) => basis::schrijf(&format!("Result given to Pally; Pally replies: {}", basis::kort(&a, 300))),
                                Ok(None) => {}
                                Err(e) => basis::schrijf(&format!("Giving result to Pally failed: {}", e)),
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(e) => basis::schrijf(&format!("WhatsApp check failed: {}", e)),
                }
            }
        }
        if echt {
            BEZIG.store(false, Ordering::SeqCst);
            venster::op_ui(|| venster::zet_tekst(h(&STATUS), &klaar_tekst()));
        }
    }
}

fn klaar_tekst() -> String {
    if !pally::gekoppeld() {
        t("Nog niet gekoppeld met Pally. Kies in het menu Pally: Koppelen met Pally.", "Not linked with Pally yet. Choose in the Pally menu: Link with Pally.")
    } else if gesprek::afstand_aan() {
        t("Klaar. Ik kijk ook elke minuut of je via WhatsApp iets vraagt.", "Ready. I also check every minute whether you ask something through WhatsApp.")
    } else {
        t("Klaar. Typ je vraag en druk Enter.", "Ready. Type your question and press Enter.")
    }
}

/// Regularly checks (setting afstandinterval) whether something was asked via WhatsApp.
fn kijk_lus() {
    let mut volgende = Instant::now() + Duration::from_secs(15);
    let mut minuut = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        // Planned requests: check every 20 seconds.
        if minuut.elapsed() >= Duration::from_secs(20) {
            minuut = Instant::now();
            for o in crate::extra::aan_de_beurt() {
                if pally::gekoppeld() {
                    stuur_taak(Taak::Gepland(o));
                }
            }
        }
        if !gesprek::afstand_aan() || !pally::gekoppeld() || BEZIG.load(Ordering::SeqCst) || Instant::now() < volgende {
            continue;
        }
        volgende = Instant::now() + Duration::from_secs(gesprek::afstand_interval());
        stuur_taak(Taak::Kijk);
    }
}

// ---------------------------------------------------------------- windows

/// Show a full text to read (manual, message, log). Escape closes.
pub fn toon_tekst(titel: &str, tekst: &str) {
    let ouder = h(&HOOFD);
    let v = Venster::nieuw(titel, 760, if ouder.0.is_null() { None } else { Some(ouder) }, !ouder.0.is_null(), ouder.0.is_null());
    // A Windows text box only accepts \r\n as a newline.
    let tekst = &tekst.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\n', "\r\n");
    let vak = v.uitleg(&t("&Tekst (lees met de pijltjes)", "&Text (read with the arrow keys)"), tekst, 22);
    let hw = v.hwnd;
    let kopie = tekst.to_string();
    let kop_t = t("&Kopiëren", "&Copy");
    let sl_t = t("&Sluiten", "C&lose");
    v.knoppen(
        vec![
            (&kop_t, Rc::new(move || {
                if crate::computer::zet_klembord(&kopie).is_ok() {
                    spraak::zeg_zonder_log(&t("Gekopieerd.", "Copied."));
                }
            })),
            (&sl_t, Rc::new(move || venster::sluit_hwnd(hw))),
        ],
        false,
    );
    v.toon(Some(vak));
    venster::naar_begin(vak);
}

fn bewaar_gesprek() {
    let tekst = BERICHTEN.with(|b| b.borrow().iter().map(|(w, t)| format!("{}:\r\n{}", wie_naam(*w), t.replace("\r\n", "\n").replace('\n', "\r\n"))).collect::<Vec<_>>().join("\r\n\r\n"));
    if tekst.is_empty() {
        meld(&t("Het gesprek is nog leeg.", "The conversation is still empty."));
        return;
    }
    let map = crate::computer::bekende_map("documents").unwrap_or_else(crate::computer::thuis);
    let naam = format!("{} {}.txt", t("Gesprek met Pally", "Conversation with Pally"), chrono::Local::now().format("%Y-%m-%d %H.%M"));
    let pad = map.join(naam);
    let mut b = vec![0xEF, 0xBB, 0xBF];
    b.extend_from_slice(tekst.as_bytes());
    match std::fs::write(&pad, b) {
        Ok(_) => meld(&format!("{}{}", t("Bewaard in Documenten: ", "Saved in Documents: "), pad.file_name().unwrap_or_default().to_string_lossy())),
        Err(e) => meld(&format!("{}{}", t("Bewaren lukte niet: ", "Saving did not work: "), e)),
    }
}

fn wis_gesprek() {
    BERICHTEN.with(|b| b.borrow_mut().clear());
    unsafe {
        SendMessageW(h(&LIJST), LB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    meld(&t("Het gesprek op het scherm is gewist.", "The conversation on screen is cleared."));
}

fn open_bericht() {
    let Some(i) = venster::lijst_keuze(h(&LIJST)) else { return };
    let tekst = BERICHTEN.with(|b| b.borrow().get(i).map(|(w, t)| format!("{}:\n{}", wie_naam(*w), t)));
    if let Some(tekst) = tekst {
        toon_tekst(&t("Bericht", "Message"), &tekst);
    }
}

static KOPPELVENSTER: AtomicIsize = AtomicIsize::new(0);

/// Speak the code clearly: digits as "digit zero", so O and 0, I and 1 are not mixed up.
fn spel_code(code: &str) -> String {
    let cijfers = [t("nul", "zero"), t("een", "one"), t("twee", "two"), t("drie", "three"), t("vier", "four"), t("vijf", "five"), t("zes", "six"), t("zeven", "seven"), t("acht", "eight"), t("negen", "nine")];
    code.trim_start_matches("PALLY-")
        .chars()
        .map(|c| match c.to_digit(10) {
            Some(d) => format!("{} {}", t("cijfer", "digit"), cijfers[d as usize]),
            None => format!("{} {}", t("letter", "letter"), c),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The window with the link code: stays open until Pally has the code (or you stop).
fn toon_koppelcode(code: String) {
    let oud = HWND(KOPPELVENSTER.swap(0, Ordering::SeqCst) as _);
    if !oud.0.is_null() {
        venster::sluit_hwnd(oud);
    }
    let v = Venster::nieuw(&t("Koppelcode voor Pally", "Link code for Pally"), 560, Some(h(&HOOFD)), false, false);
    KOPPELVENSTER.store(v.hwnd.0 as isize, Ordering::SeqCst);
    v.label(&t(
        "Stuur deze code nu in je chat met Pally (WhatsApp). Hij staat al op het klembord: plak hem met Control V en verstuur. \
Kies niet nog een keer Koppelen: dan wordt deze code ongeldig. De code is 10 minuten geldig. Dit venster gaat vanzelf dicht als Pally de code heeft.",
        "Send this code in your chat with Pally (WhatsApp) now. It is already on the clipboard: paste it with Control V and send. \
Do not choose Link again: that makes this code invalid. The code is valid for 10 minutes. This window closes by itself once Pally has the code.",
    ));
    let vak = v.uitleg(&t("&Koppelcode", "&Link code"), &format!("{}\r\n{}", code, spel_code(&code)), 3);
    let hw = v.hwnd;
    let kop = t("Code &kopiëren", "&Copy code");
    let sto = t("&Stoppen met koppelen", "&Stop linking");
    let c2 = code.clone();
    v.knoppen(
        vec![
            (&kop, Rc::new(move || {
                let _ = crate::computer::zet_klembord(&c2);
                meld(&t("De code staat op het klembord.", "The code is on the clipboard."));
            })),
            (&sto, Rc::new(move || {
                stop().store(true, Ordering::SeqCst);
                venster::sluit_hwnd(hw);
            })),
        ],
        false,
    );
    v.toon(Some(vak));
}

fn sluit_koppelvenster() {
    venster::op_ui(|| {
        let oud = HWND(KOPPELVENSTER.swap(0, Ordering::SeqCst) as _);
        if !oud.0.is_null() {
            venster::sluit_hwnd(oud);
        }
    });
}

fn koppelen() {
    if BEZIG.swap(true, Ordering::SeqCst) {
        // A second attempt would invalidate the first code.
        meld(&t(
            "Het koppelen loopt al. Stuur de code die je hebt gekregen naar Pally; kies niet nog een keer Koppelen.",
            "Linking is already running. Send the code you got to Pally; do not choose Link again.",
        ));
        return;
    }
    meld(&t("Even geduld: Pally Bediening vraagt een koppelcode aan Pally.", "One moment: Pally Bediening asks Pally for a link code."));
    std::thread::spawn(|| {
        stop().store(false, Ordering::SeqCst);
        let r = pally::koppel(stop(), &|code: &str| {
            let _ = crate::computer::zet_klembord(code);
            meld(&format!(
                "{}{}. {}",
                t("Je koppelcode is ", "Your link code is "),
                spel_code(code),
                t("Hij staat op het klembord. Stuur hem nu in WhatsApp naar Pally.", "It is on the clipboard. Send it to Pally in WhatsApp now.")
            ));
            let c = code.to_string();
            venster::op_ui(move || {
                venster::zet_tekst(h(&STATUS), &format!("{}{}", t("Koppelcode voor Pally: ", "Link code for Pally: "), c));
                toon_koppelcode(c);
            });
        });
        BEZIG.store(false, Ordering::SeqCst);
        sluit_koppelvenster();
        match r {
            Ok(s) => {
                meld(&s);
                venster::op_ui(|| venster::zet_tekst(h(&STATUS), &klaar_tekst()));
            }
            Err(e) => meld(&format!("{}{}", t("Koppelen lukte niet: ", "Linking did not work: "), e)),
        }
    });
}

fn ontkoppelen() {
    if !pally::gekoppeld() {
        meld(&t("Je bent niet gekoppeld met Pally.", "You are not linked with Pally."));
        return;
    }
    if venster::ja_nee(h(&HOOFD), &t("Wil je de koppeling met Pally weghalen? Pally kan dan niets meer op deze computer doen.", "Remove the link with Pally? Pally can then do nothing more on this computer."), basis::NAAM) {
        pally::ontkoppel();
        crate::dienst::ontkoppel();
        venster::zet_tekst(h(&STATUS), &klaar_tekst());
        meld(&t("De koppeling met Pally is weg.", "The link with Pally is removed."));
    }
}

/// Save the Windows password for the sign-in screen (only needed if you have one).
fn wachtwoord_venster() {
    if !crate::dienst::verbonden() {
        venster::melding(
            h(&HOOFD),
            &t("Zet eerst Werken op het inlogscherm aan (in dit menu). Wacht daarna een halve minuut.", "First turn on Working on the sign-in screen (in this menu). Then wait half a minute."),
            basis::NAAM,
        );
        return;
    }
    let v = Venster::nieuw(&t("Windows-wachtwoord bewaren", "Save Windows password"), 520, Some(h(&HOOFD)), true, false);
    v.label(&t(
        "Heb je geen Windows-wachtwoord of pincode? Dan hoef je hier niets te doen: het programma drukt dan op het inlogscherm alleen op Enter. \
Heb je wel een wachtwoord of pincode, typ hem dan hieronder twee keer. Hij blijft versleuteld op deze computer. Pally en WhatsApp krijgen hem nooit.",
        "No Windows password or PIN? Then you don't need to do anything: on the sign-in screen the program just presses Enter. \
If you have a password or PIN, type it twice below. It stays encrypted on this computer. Pally and WhatsApp never get it.",
    ));
    let een = v.invoer(&t("&Wachtwoord of pincode", "&Password or PIN"), "");
    let twee = v.invoer(&t("Nog &een keer", "&Again"), "");
    for c in [een, twee] {
        unsafe {
            SendMessageW(c, 0x00CC /* EM_SETPASSWORDCHAR */, WPARAM('•' as usize), LPARAM(0));
        }
    }
    let hw = v.hwnd;
    let bew = t("&Bewaren", "&Save");
    let ann = t("&Annuleren", "&Cancel");
    let k = v.knoppen(
        vec![
            (&bew, Rc::new(move || {
                let a = venster::tekst(een);
                let b = venster::tekst(twee);
                if a.is_empty() {
                    venster::melding(hw, &t("Typ eerst je wachtwoord of pincode.", "Type your password or PIN first."), basis::NAAM);
                    venster::focus(een);
                    return;
                }
                if a != b {
                    venster::melding(hw, &t("De twee zijn niet hetzelfde. Probeer het nog eens.", "The two are not the same. Please try again."), basis::NAAM);
                    venster::zet_tekst(een, "");
                    venster::zet_tekst(twee, "");
                    venster::focus(een);
                    return;
                }
                match crate::dienst::bewaar_wachtwoord(&a) {
                    Ok(_) => {
                        venster::sluit_hwnd(hw);
                        meld(&t("Je wachtwoord is versleuteld bewaard.", "Your password is saved, encrypted."));
                    }
                    Err(e) => venster::fout(hw, &e, basis::NAAM),
                }
            })),
            (&ann, Rc::new(move || venster::sluit_hwnd(hw))),
        ],
        false,
    );
    v.standaard_voor(twee, k[0]);
    v.standaard_voor(een, k[0]);
    v.toon(Some(een));
}

fn inlogscherm(aan: bool) {
    meld(&t("Windows vraagt zo om toestemming. Kies Ja met Alt+J.", "Windows will ask for permission. Choose Yes with Alt+Y."));
    std::thread::spawn(move || {
        let r = crate::beheer::als_beheerder(if aan { "--installeer-dienst" } else { "--verwijder-dienst" });
        match r {
            Some(0) => meld(&if aan {
                t("Werken op het inlogscherm staat aan. Heb je een Windows-wachtwoord? Bewaar het dan ook (in dit menu).", "Working on the sign-in screen is on. Do you have a Windows password? Then save it too (in this menu).")
            } else {
                t("Werken op het inlogscherm staat uit.", "Working on the sign-in screen is off.")
            }),
            Some(_) => meld(&t("Dat lukte niet. Kijk in het logboek (menu Bestand).", "That did not work. Look in the log (File menu).")),
            None => meld(&t("Windows gaf geen toestemming. Er is niets veranderd.", "Windows did not give permission. Nothing changed.")),
        }
    });
}

fn inlogscherm_stand() {
    let tekst = if !crate::dienst::geinstalleerd() {
        t("Werken op het inlogscherm staat uit.", "Working on the sign-in screen is off.")
    } else if !crate::dienst::verbonden() {
        t("Werken op het inlogscherm staat aan, maar dit programma praat er nog niet mee. Wacht een halve minuut, of zet het opnieuw aan.", "Working on the sign-in screen is on, but this program is not talking to it yet. Wait half a minute, or turn it on again.")
    } else {
        match crate::dienst::heeft_wachtwoord() {
            Some(true) => t("Werken op het inlogscherm staat aan. Er is een Windows-wachtwoord bewaard.", "Working on the sign-in screen is on. A Windows password is saved."),
            _ => t("Werken op het inlogscherm staat aan. Er is geen Windows-wachtwoord bewaard: het programma drukt alleen op Enter.", "Working on the sign-in screen is on. No Windows password is saved: the program just presses Enter."),
        }
    };
    meld(&tekst);
}

fn over() {
    let tekst = format!(
        "{} {}\n\n{}\n{}{}\n\n{}",
        basis::NAAM,
        basis::VERSIE,
        t("Gemaakt door Jaap Wortel.", "Made by Jaap Wortel."),
        t("Vragen, fouten of ideeën: ", "Questions, bugs or ideas: "),
        basis::MAKER_MAIL,
        pally::verklaring()
    );
    toon_tekst(&t("Over Pally Bediening", "About Pally Bediening"), &tekst);
}

/// Help, Send log to the maker: a copy on the desktop, the text on the clipboard, and a new email.
fn logboek_sturen() {
    let s = std::fs::read_to_string(basis::logboek_pad()).unwrap_or_default();
    if s.trim().is_empty() {
        meld(&t("Het logboek is nog leeg.", "The log is still empty."));
        return;
    }
    // Only the last part on the clipboard (an email cannot be endlessly long).
    let tekens: Vec<char> = s.chars().collect();
    let staart: String = tekens[tekens.len().saturating_sub(30000)..].iter().collect();
    let _ = crate::computer::zet_klembord(&staart);
    let mut op_bureaublad = false;
    if let Some(b) = std::env::var_os("USERPROFILE").map(|u| std::path::PathBuf::from(u).join("Desktop")) {
        op_bureaublad = std::fs::write(b.join(t("Pally Bediening logboek.txt", "Pally Bediening log.txt")), s.as_bytes()).is_ok();
    }
    let onderwerp = format!("Pally Bediening {} {}", basis::VERSIE, t("logboek", "log"));
    let tekst = t("Het logboek staat op het klembord. Plak het hieronder met Control V.", "The log is on the clipboard. Paste it below with Control V.");
    let enc = |x: &str| x.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{:02X}", b) }).collect::<String>();
    let url = format!("mailto:{}?subject={}&body={}", basis::MAKER_MAIL, enc(&onderwerp), enc(&tekst));
    let _ = crate::computer::shell_start(&url, "");
    meld(&if op_bureaublad {
        t(
            "Er gaat een nieuwe mail open. Het logboek staat op het klembord: plak het in de mail met Control V. Er staat ook een kopie op je bureaublad.",
            "A new email opens. The log is on the clipboard: paste it into the email with Control V. There is also a copy on your desktop.",
        )
    } else {
        t("Er gaat een nieuwe mail open. Het logboek staat op het klembord: plak het in de mail met Control V.", "A new email opens. The log is on the clipboard: paste it into the email with Control V.")
    });
}

fn mail_maker() {
    let url = format!("mailto:{}?subject={}", basis::MAKER_MAIL, "Pally%20Bediening%20".to_string() + basis::VERSIE);
    let _ = crate::computer::shell_start(&url, "");
}

fn handleiding() {
    let tekst = if basis::engels() { include_str!("../Manual-English.md") } else { include_str!("../Handleiding.md") };
    toon_tekst(&t("Handleiding", "Manual"), &basis::md_naar_tekst(tekst));
}

/// Restart (after a different letter size or language).
fn herstart() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--herstart").spawn();
    }
    unsafe {
        let _ = DestroyWindow(h(&HOOFD));
    }
}

fn letters(stap: i64) {
    let nu = basis::getal("letters", 12);
    let nieuw = if stap == 0 { 12 } else { (nu + stap).clamp(9, 28) };
    if nieuw == nu {
        meld(&t("De letters zijn al zo groot of zo klein als het kan.", "The letters are already as big or small as possible."));
        return;
    }
    basis::zet("letters", &nieuw.to_string());
    herstart();
}

fn thema_kleuren() -> Option<(u32, u32, u32)> {
    match basis::lees("thema", "licht").as_str() {
        "licht" => Some((0x00ECF1F4, 0x00202020, 0x00FFFFFF)),
        "donker" => Some((0x0027221E, 0x00F0F0F0, 0x0036302B)),
        "geel" => Some((0x00000000, 0x0000FFFF, 0x00000000)),
        _ => None,
    }
}

fn kop_kleur() -> Option<(u32, u32)> {
    match basis::lees("thema", "licht").as_str() {
        "licht" => Some((0x00636E0B, 0x00FFFFFF)),
        "donker" => Some((0x00403528, 0x00F0F0F0)),
        "geel" => Some((0x0000FFFF, 0x00000000)),
        _ => None,
    }
}

// ---------------------------------------------------------------- menus

/// A menu item with a check mark for an on/off setting.
fn schakel(v: &Venster, tekst: &str, sleutel: &'static str, standaard: bool, na: Option<Rc<dyn Fn(bool)>>) -> MenuItem {
    let id = Rc::new(Cell::new(0u16));
    let id2 = id.clone();
    let hw = v.hwnd;
    let naam = tekst.replace('&', "");
    MenuItem::Vink(
        tekst.to_string(),
        basis::aan(sleutel, standaard),
        Rc::new(move || {
            let aan = !basis::aan(sleutel, standaard);
            basis::zet_aan(sleutel, aan);
            venster::zet_menu_vinkje(hw, id2.get(), aan);
            meld(&format!("{}: {}", naam, if aan { t("aan", "on") } else { t("uit", "off") }));
            if let Some(f) = &na {
                f(aan);
            }
        }),
        id,
    )
}

/// A group of menu items of which one is chosen (check mark).
fn kies_uit(v: &Venster, sleutel: &'static str, standaard: &'static str, opties: Vec<(String, &'static str)>, na: Option<Rc<dyn Fn(&str)>>) -> Vec<MenuItem> {
    let nu = basis::lees(sleutel, standaard);
    let ids: Rc<Vec<(Rc<Cell<u16>>, &'static str)>> = Rc::new(opties.iter().map(|(_, w)| (Rc::new(Cell::new(0u16)), *w)).collect());
    let hw = v.hwnd;
    opties
        .into_iter()
        .enumerate()
        .map(|(i, (tekst, waarde))| {
            let ids2 = ids.clone();
            let na = na.clone();
            let naam = tekst.replace('&', "");
            MenuItem::Vink(
                tekst,
                nu == waarde,
                Rc::new(move || {
                    basis::zet(sleutel, waarde);
                    for (id, w) in ids2.iter() {
                        venster::zet_menu_vinkje(hw, id.get(), *w == waarde);
                    }
                    meld(&format!("{}{}", naam, t(" gekozen.", " chosen.")));
                    if let Some(f) = &na {
                        f(waarde);
                    }
                }),
                ids[i].0.clone(),
            )
        })
        .collect()
}

fn item(tekst: String, a: impl Fn() + 'static) -> MenuItem {
    MenuItem::Item(tekst, Rc::new(a))
}

fn maak_menu(v: &Venster) {
    let hw = v.hwnd;
    let thema_na: Rc<dyn Fn(&str)> = Rc::new(move |_| {
        VENSTER.with(|x| {
            if let Some(v) = x.borrow().as_ref() {
                v.thema(thema_kleuren());
            }
        });
        herstart();
    });
    let taal_na: Rc<dyn Fn(&str)> = Rc::new(move |_| herstart());
    let opstarten_na: Rc<dyn Fn(bool)> = Rc::new(move |aan| {
        std::thread::spawn(move || match crate::beheer::zet_opstarten(aan) {
            Ok(_) => meld(&if aan {
                t("Pally Bediening start voortaan met Windows, als beheerder.", "Pally Bediening now starts with Windows, as administrator.")
            } else {
                t("Pally Bediening start niet meer vanzelf.", "Pally Bediening no longer starts by itself.")
            }),
            Err(e) => {
                basis::zet_aan("opstarten", !aan);
                meld(&e);
            }
        });
    });
    v.menu(vec![
        (
            &t("&Bestand", "&File"),
            vec![
                item(t("Gesprek &bewaren in Documenten\tCtrl+S", "&Save conversation in Documents\tCtrl+S"), bewaar_gesprek),
                item(t("Gesprek &wissen", "&Clear conversation"), wis_gesprek),
                item(t("Laatste wijziging aan bestanden &ongedaan maken", "&Undo the last change to files"), || {
                    std::thread::spawn(|| match crate::extra::ongedaan_maken(1) {
                        Ok(s) => meld(&format!("{}{}", t("Ongedaan gemaakt. ", "Undone. "), s)),
                        Err(_) => meld(&t("Er is niets om ongedaan te maken.", "There is nothing to undo.")),
                    });
                }),
                item(t("&Logboek bekijken", "View &log"), || {
                    let s = std::fs::read_to_string(basis::logboek_pad()).unwrap_or_default();
                    toon_tekst(&t("Logboek", "Log"), if s.is_empty() { "-" } else { &s });
                }),
                MenuItem::Scheiding,
                item(t("Op de &achtergrond (Ctrl+Alt+P haalt het terug)", "Run in the &background (Ctrl+Alt+P brings it back)"), move || naar_achtergrond(hw)),
                item(t("A&fsluiten", "E&xit"), move || unsafe {
                    let _ = DestroyWindow(hw);
                }),
            ],
        ),
        (
            "&Pally",
            vec![
                item(t("&Koppelen met Pally", "&Link with Pally"), koppelen),
                item(t("&Ontkoppelen", "&Unlink"), ontkoppelen),
                MenuItem::Scheiding,
                item(t("&Versturen\tEnter", "&Send\tEnter"), versturen),
                item(t("&Stoppen\tEscape", "S&top\tEscape"), stoppen),
                item(t("&Geplande opdrachten bekijken", "View &planned requests"), || toon_tekst(&t("Geplande opdrachten", "Planned requests"), &crate::extra::lijst_gepland_tekst())),
                item(t("Alle geplande opdrachten &weghalen", "&Remove all planned requests"), || {
                    if venster::ja_nee(h(&HOOFD), &t("Alle geplande opdrachten weghalen?", "Remove all planned requests?"), basis::NAAM) {
                        crate::extra::wis_gepland();
                        meld(&t("Alle geplande opdrachten zijn weg.", "All planned requests are removed."));
                    }
                }),
                MenuItem::Scheiding,
                schakel(v, &t("Pally mag de computer &besturen", "Pally may &control the computer"), "besturen", true, None),
                MenuItem::Sub(
                    t("&Toestemming vragen", "Ask &permission"),
                    kies_uit(
                        v,
                        "toestemming",
                        "wijzigingen",
                        vec![
                            (t("&Altijd, ook om te kijken", "&Always, also for looking"), "altijd"),
                            (t("Bij &wijzigingen (aangeraden)", "For &changes (recommended)"), "wijzigingen"),
                            (t("Alleen bij &gevaarlijke dingen", "Only for &dangerous things"), "gevaarlijk"),
                            (t("&Nooit", "&Never"), "nooit"),
                        ],
                        None,
                    ),
                ),
                MenuItem::Scheiding,
                MenuItem::Sub(
                    t("&MCP en Claude", "&MCP and Claude"),
                    vec![
                        item(t("&Claude Desktop laten bedienen via Pally Bediening", "Let &Claude Desktop operate the computer through Pally Bediening"), || match crate::mcp::koppel_claude() {
                            Ok(s) | Err(s) => meld(&s),
                        }),
                        item(t("Opdracht voor Claude &Code kopiëren", "Copy the command for Claude &Code"), || {
                            let o = crate::mcp::claude_code_opdracht();
                            if crate::computer::zet_klembord(&o).is_ok() {
                                meld(&t("De opdracht staat op het klembord. Plak hem in een opdrachtvenster (PowerShell) en druk Enter.", "The command is on the clipboard. Paste it in a command window (PowerShell) and press Enter."));
                            }
                        }),
                        schakel(v, &t("&Toestemming vragen bij wijzigingen door een ander AI-programma (aangeraden)", "Ask &permission for changes by another AI program (recommended)"), "mcptoestemming", true, None),
                        MenuItem::Scheiding,
                        item(t("Andere &MCP-servers instellen (mcp.json in Kladblok)", "Set up other &MCP servers (mcp.json in Notepad)"), || {
                            let p = crate::mcp::maak_config();
                            crate::mcp::stop_alles();
                            let _ = std::process::Command::new("notepad.exe").arg(&p).spawn();
                        }),
                    ],
                ),
            ],
        ),
        (
            &t("&Voordoen", "&Teach"),
            vec![
                item(t("&Kijk mee (begin met voordoen)\tCtrl+Alt+K", "&Watch me (start showing)\tCtrl+Alt+K"), start_meekijken),
                item(t("&Foutje: laatste stap weghalen\tCtrl+Alt+Backspace", "&Mistake: remove the last step\tCtrl+Alt+Backspace"), || meld(&crate::voordoen::foutje())),
                item(t("&Klaar met voordoen\tCtrl+Alt+K", "&Done showing\tCtrl+Alt+K"), || {
                    if crate::voordoen::bezig() {
                        stop_meekijken();
                    } else {
                        meld(&t("Ik kijk nu niet mee.", "I am not watching now."));
                    }
                }),
                MenuItem::Scheiding,
                item(t("&Voorgedaan: nadoen, bekijken of verwijderen", "&Shown: repeat, view or delete"), beheer_voorgedaan),
            ],
        ),
        (
            "&WhatsApp",
            vec![
                schakel(v, &t("Op &afstand werken (Pally elke minuut vragen)", "Work from a &distance (ask Pally every minute)"), "afstand", false, None),
                schakel(v, &t("Eerst &bevestigen in WhatsApp (aangeraden)", "&Confirm in WhatsApp first (recommended)"), "afstandbevestigen", true, None),
                MenuItem::Sub(
                    t("Hoe &vaak kijken", "How &often to check"),
                    kies_uit(
                        v,
                        "afstandinterval",
                        "60",
                        vec![
                            (t("Elke &30 seconden", "Every &30 seconds"), "30"),
                            (t("Elke &minuut", "Every &minute"), "60"),
                            (t("Elke &2 minuten", "Every &2 minutes"), "120"),
                            (t("Elke &5 minuten", "Every &5 minutes"), "300"),
                        ],
                        None,
                    ),
                ),
                MenuItem::Sub(
                    t("Wat mag op &afstand", "What is allowed from a &distance"),
                    kies_uit(
                        v,
                        "afstandtoestemming",
                        "wijzigingen",
                        vec![
                            (t("Alleen &kijken", "Only &looking"), "lezen"),
                            (t("&Veilig: kijken en openen (geen typen of wissen)", "&Safe: look and open (no typing or deleting)"), "veilig"),
                            (t("Ook &wijzigingen, niet gevaarlijk (aangeraden)", "Also &changes, nothing dangerous (recommended)"), "wijzigingen"),
                            (t("&Alles", "&Everything"), "alles"),
                        ],
                        None,
                    ),
                ),
                MenuItem::Scheiding,
                item(t("&Nu kijken", "Check &now"), || {
                    if !pally::gekoppeld() {
                        meld(&t("Koppel eerst met Pally.", "Link with Pally first."));
                    } else if BEZIG.load(Ordering::SeqCst) {
                        meld(&t("Pally is nog bezig.", "Pally is still busy."));
                    } else {
                        meld(&t("Ik kijk of je via WhatsApp iets hebt gevraagd.", "Checking whether you asked something through WhatsApp."));
                        stuur_taak(Taak::Kijk);
                    }
                }),
                item(t("&Bericht voor Pally (één keer sturen in WhatsApp)", "&Message for Pally (send once in WhatsApp)"), || {
                    let b = gesprek::bericht_voor_pally();
                    let _ = crate::computer::zet_klembord(&b);
                    toon_tekst(
                        &t("Bericht voor Pally (staat al op het klembord)", "Message for Pally (already on the clipboard)"),
                        &format!("{}\n\n{}", t("Stuur dit één keer aan Pally in WhatsApp. Het staat al op het klembord: plak het met Ctrl+V.", "Send this once to Pally in WhatsApp. It is already on the clipboard: paste it with Ctrl+V."), b),
                    );
                }),
            ],
        ),
        (
            &t("&Instellingen", "&Settings"),
            vec![
                schakel(v, &t("Antwoorden &voorlezen", "&Read answers aloud"), "voorlezen", true, None),
                schakel(v, &t("&Geluidjes", "S&ounds"), "geluidjes", true, None),
                schakel(v, &t("&Starten met Windows, als beheerder", "&Start with Windows, as administrator"), "opstarten", false, Some(opstarten_na)),
                schakel(v, &t("Pally mag &beheerdersvragen van Windows beantwoorden (niet aangeraden)", "Pally may answer Windows &administrator questions (not recommended)"), "beheerdersvragen", false, None),
                MenuItem::Sub(
                    t("&Inlogscherm", "Sign-in &screen"),
                    vec![
                        item(t("Werken op het inlogscherm &aanzetten", "Turn &on working on the sign-in screen"), || inlogscherm(true)),
                        item(t("Werken op het inlogscherm &uitzetten", "Turn o&ff working on the sign-in screen"), || inlogscherm(false)),
                        item(t("Windows-&wachtwoord bewaren (alleen als je er een hebt)", "Save Windows &password (only if you have one)"), wachtwoord_venster),
                        item(t("Bewaard wachtwoord &weghalen", "&Remove saved password"), || match crate::dienst::bewaar_wachtwoord("") {
                            Ok(_) => meld(&t("Het bewaarde wachtwoord is weg.", "The saved password is removed.")),
                            Err(e) => meld(&e),
                        }),
                        item(t("Hoe &staat het?", "&Status"), inlogscherm_stand),
                    ],
                ),
                MenuItem::Sub(
                    t("&Kleuren", "&Colours"),
                    kies_uit(
                        v,
                        "thema",
                        "licht",
                        vec![
                            (t("&Licht", "&Light"), "licht"),
                            (t("&Donker", "&Dark"), "donker"),
                            (t("&Geel op zwart", "&Yellow on black"), "geel"),
                            (t("Zoals &Windows", "Like &Windows"), "windows"),
                        ],
                        Some(thema_na),
                    ),
                ),
                MenuItem::Sub(
                    t("&Letters", "&Letters"),
                    vec![
                        item(t("&Groter\tCtrl+plus", "&Bigger\tCtrl+plus"), || letters(2)),
                        item(t("&Kleiner\tCtrl+min", "&Smaller\tCtrl+minus"), || letters(-2)),
                        item(t("&Normaal\tCtrl+0", "&Normal\tCtrl+0"), || letters(0)),
                    ],
                ),
                MenuItem::Sub("&Taal / Language".into(), kies_uit(v, "taal", "nl", vec![("&Nederlands".into(), "nl"), ("&English".into(), "en")], Some(taal_na))),
            ],
        ),
        (
            "&Help",
            vec![
                item(t("&Handleiding\tF1", "&Manual\tF1"), handleiding),
                item(t("&Wijzigingen", "&Changes"), || {
                    let s = if basis::engels() { include_str!("../Changelog-English.md") } else { include_str!("../Wijzigingen.md") };
                    toon_tekst(&t("Wijzigingen", "Changes"), &basis::md_naar_tekst(s));
                }),
                item(t("&Privacyverklaring", "&Privacy statement"), || {
                    let s = if basis::engels() { include_str!("../Privacy-English.md") } else { include_str!("../Privacyverklaring.md") };
                    toon_tekst(&t("Privacyverklaring", "Privacy statement"), &basis::md_naar_tekst(s));
                }),
                item(t("Iemand laten &meekijken", "Let someone &help me"), || {
                    if let Err(e) = crate::extra::hulp_vragen() {
                        meld(&format!("{}{}", t("Dat lukte niet: ", "That did not work: "), e));
                    }
                }),
                item(t("Mail naar de ma&ker", "&Email the maker"), mail_maker),
                item(t("&Logboek bekijken", "View &log"), || {
                    let s = std::fs::read_to_string(basis::logboek_pad()).unwrap_or_default();
                    toon_tekst(&t("Logboek", "Log"), if s.is_empty() { "-" } else { &s });
                }),
                item(t("Logboek naar de maker &sturen", "&Send the log to the maker"), logboek_sturen),
                item(t("Zoeken naar een &update", "Check for &updates"), || zoek_update(false)),
                item(t("&Rondleiding", "&Tour"), || rondleiding(false)),
                item(t("&Over Pally Bediening", "&About Pally Bediening"), over),
            ],
        ),
    ]);
}

fn naar_achtergrond(hw: HWND) {
    spraak::zeg_zonder_log(&t("Pally Bediening werkt op de achtergrond. Druk Ctrl+Alt+P om het terug te halen.", "Pally Bediening runs in the background. Press Ctrl+Alt+P to bring it back."));
    unsafe {
        let _ = ShowWindow(hw, SW_HIDE);
    }
}

/// Bring the window to the front, with focus in your question.
pub fn haal_terug() {
    let hw = h(&HOOFD);
    unsafe {
        let _ = ShowWindow(hw, SW_MAXIMIZE);
        let _ = SetForegroundWindow(hw);
    }
    venster::focus(h(&INVOER));
}

fn bij_sluiten(hw: HWND) {
    let r = unsafe {
        MessageBoxW(
            hw,
            &HSTRING::from(t(
                "Wil je Pally Bediening afsluiten?\n\nJa: afsluiten. Pally kan dan niets meer op deze computer doen.\nNee: op de achtergrond laten werken (Ctrl+Alt+P haalt het terug).\nAnnuleren: niets doen.",
                "Do you want to exit Pally Bediening?\n\nYes: exit. Pally can then do nothing more on this computer.\nNo: keep it running in the background (Ctrl+Alt+P brings it back).\nCancel: do nothing.",
            )),
            &HSTRING::from(basis::NAAM),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        )
    };
    if r == IDYES {
        unsafe {
            let _ = DestroyWindow(hw);
        }
    } else if r == IDNO {
        naar_achtergrond(hw);
    }
}

// ---------------------------------------------------------------- [H04] chat bubbles (appearance only)

fn ballon_breedte() -> i32 {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetClientRect(h(&LIJST), &mut r);
    }
    ((r.right - r.left) as f32 * 0.78) as i32 - 24
}

fn bericht(i: usize) -> Option<(Wie, String)> {
    BERICHTEN.with(|b| b.borrow().get(i).cloned())
}

fn tekst_rechthoek(dc: windows::Win32::Graphics::Gdi::HDC, tekst: &str, breedte: i32) -> i32 {
    use windows::Win32::Graphics::Gdi::*;
    let mut w: Vec<u16> = tekst.encode_utf16().collect();
    let mut r = windows::Win32::Foundation::RECT { left: 0, top: 0, right: breedte.max(40), bottom: 0 };
    unsafe { DrawTextW(dc, &mut w, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL) };
    r.bottom - r.top
}

fn meet_ballon(i: usize) -> u32 {
    use windows::Win32::Graphics::Gdi::*;
    let Some((wie, tekst)) = bericht(i) else { return 30 };
    let l = venster::letters();
    unsafe {
        let dc = GetDC(h(&LIJST));
        let oud = SelectObject(dc, if wie == Wie::Pally || wie == Wie::Jij { l.gewoon } else { l.klein });
        let hoogte = tekst_rechthoek(dc, &format!("{}\n{}", wie_naam(wie), tekst), ballon_breedte());
        SelectObject(dc, oud);
        ReleaseDC(h(&LIJST), dc);
        // A list item may not be taller than 255 pixels; Enter opens the whole message.
        (hoogte + 26).clamp(30, 255) as u32
    }
}

fn teken_ballon(d: &DRAWITEMSTRUCT) {
    use windows::Win32::Graphics::Gdi::*;
    if d.itemID == u32::MAX {
        return;
    }
    let Some((wie, tekst)) = bericht(d.itemID as usize) else { return };
    let dc = d.hDC;
    let r = d.rcItem;
    let gekozen = (d.itemState.0 & ODS_SELECTED.0) != 0;
    let hc = venster::hoog_contrast();
    let (achter, tekstkleur, vak) = thema_kleuren().filter(|_| !hc).unwrap_or_else(|| unsafe {
        (GetSysColor(COLOR_WINDOW), GetSysColor(COLOR_WINDOWTEXT), GetSysColor(COLOR_WINDOW))
    });
    let accent = kop_kleur().filter(|_| !hc).map(|k| k.0).unwrap_or_else(|| unsafe { GetSysColor(COLOR_HIGHLIGHT) });
    let l = venster::letters();
    unsafe {
        FillRect(dc, &r, venster::pensel(achter));
        let breedte = ballon_breedte();
        let letter = if wie == Wie::Pally || wie == Wie::Jij { l.gewoon } else { l.klein };
        let oud = SelectObject(dc, letter);
        let inhoud = format!("{}\n{}", wie_naam(wie), tekst);
        let hoogte = tekst_rechthoek(dc, &inhoud, breedte).min(r.bottom - r.top - 16);
        let b = breedte + 24;
        let (links, kleur, tk) = match wie {
            Wie::Jij => (r.right - b - 10, if hc { vak } else { accent }, if hc { tekstkleur } else { 0x00FFFFFF }),
            Wie::Pally => (r.left + 10, vak, tekstkleur),
            _ => (r.left + (r.right - r.left - b) / 2, achter, tekstkleur),
        };
        let ballon = windows::Win32::Foundation::RECT { left: links, top: r.top + 4, right: links + b, bottom: r.top + 4 + hoogte + 14 };
        let pen = CreatePen(PS_SOLID, if gekozen { 4 } else { 1 }, windows::Win32::Foundation::COLORREF(if gekozen { if wie == Wie::Jij { tekstkleur } else { accent } } else { 0x00C8C8C8 }));
        let oude_pen = SelectObject(dc, pen);
        let oude_kwast = SelectObject(dc, venster::pensel(kleur));
        let _ = RoundRect(dc, ballon.left, ballon.top, ballon.right, ballon.bottom, 18, 18);
        SelectObject(dc, oude_kwast);
        SelectObject(dc, oude_pen);
        let _ = DeleteObject(pen);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, windows::Win32::Foundation::COLORREF(tk));
        let mut tr = windows::Win32::Foundation::RECT { left: ballon.left + 12, top: ballon.top + 7, right: ballon.right - 12, bottom: ballon.bottom - 7 };
        let mut w: Vec<u16> = inhoud.encode_utf16().collect();
        DrawTextW(dc, &mut w, &mut tr, DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_END_ELLIPSIS);
        SelectObject(dc, oud);
    }
}

/// Right-click (or the context-menu key, or Shift+F10) on the conversation.
fn snelmenu(hwnd: HWND, lp: LPARAM) {
    unsafe {
        let m = CreatePopupMenu().unwrap_or_default();
        let _ = AppendMenuW(m, MF_STRING, 1, &HSTRING::from(t("Bericht &openen\tEnter", "&Open message\tEnter")));
        let _ = AppendMenuW(m, MF_STRING, 2, &HSTRING::from(t("Bericht &kopiëren", "&Copy message")));
        let _ = AppendMenuW(m, MF_STRING, 3, &HSTRING::from(t("Gesprek &bewaren in Documenten", "&Save conversation in Documents")));
        let _ = AppendMenuW(m, MF_STRING, 4, &HSTRING::from(t("Gesprek &wissen", "C&lear conversation")));
        let (mut x, mut y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
        if lp.0 == -1 {
            // From the keyboard: at the selected message.
            let mut r = windows::Win32::Foundation::RECT::default();
            let _ = GetWindowRect(h(&LIJST), &mut r);
            x = r.left + 40;
            y = r.top + 40;
        }
        let keuze = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, None).0;
        let _ = DestroyMenu(m);
        match keuze {
            1 => open_bericht(),
            2 => {
                if let Some(i) = venster::lijst_keuze(h(&LIJST)) {
                    if let Some((w, tekst)) = bericht(i) {
                        if crate::computer::zet_klembord(&format!("{}: {}", wie_naam(w), tekst)).is_ok() {
                            spraak::zeg_zonder_log(&t("Gekopieerd.", "Copied."));
                        }
                    }
                }
            }
            3 => bewaar_gesprek(),
            4 => wis_gesprek(),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- [U01] updates

fn zoek_update(stil: bool) {
    if !crate::bijwerken::ingesteld() {
        if !stil {
            meld(&t("Bijwerken via internet is nog niet ingesteld in deze versie.", "Updating over the internet is not set up yet in this version."));
        }
        return;
    }
    if !stil {
        meld(&t("Ik kijk of er een nieuwe versie is.", "Checking for a new version."));
    }
    std::thread::spawn(move || match crate::bijwerken::zoek() {
        Ok(Some(u)) => venster::op_ui(move || {
            let vraag = format!(
                "{} {} {}\n\n{}\n\n{}",
                t("Er is een nieuwe versie van Pally Bediening:", "There is a new version of Pally Bediening:"),
                u.versie,
                t("(jij hebt", "(you have") .to_string() + " " + basis::VERSIE + ")",
                basis::kort_regels(&u.wijzigingen, 1500),
                t("Nu bijwerken? Het programma start daarna opnieuw.", "Update now? The program restarts afterwards.")
            );
            if venster::ja_nee(h(&HOOFD), &vraag, basis::NAAM) {
                match crate::bijwerken::installeer(&u) {
                    Ok(_) => unsafe {
                        let _ = DestroyWindow(h(&HOOFD));
                    },
                    Err(e) => venster::fout(h(&HOOFD), &e, basis::NAAM),
                }
            }
        }),
        Ok(None) => {
            if !stil {
                meld(&t("Je hebt de nieuwste versie.", "You have the latest version."));
            }
        }
        Err(e) => {
            if !stil {
                meld(&e);
            }
        }
    });
}

// ---------------------------------------------------------------- create the window

const TIMER_VORIG: usize = 7;
const SNELTOETS: i32 = 1;
const NOODKNOP: i32 = 2;
const KIJKMEE: i32 = 3;
const FOUTJE: i32 = 4;

// ---------------------------------------------------------------- [V06] show-and-repeat

pub fn start_meekijken() {
    match crate::voordoen::start() {
        Ok(s) => {
            crate::extra::speel(crate::extra::Geluid::Begin);
            meld(&s);
        }
        Err(e) => meld(&e),
    }
}

/// Stop watching (from any thread): then show the step list to review and give a name.
pub fn stop_meekijken() {
    let stappen = crate::voordoen::stop();
    venster::op_ui(move || bewaar_voorgedaan(stappen));
}

fn bewaar_voorgedaan(stappen: Vec<serde_json::Value>) {
    if stappen.is_empty() {
        meld(&t("Ik ben gestopt met meekijken. Er waren geen stappen.", "I stopped watching. There were no steps."));
        return;
    }
    haal_terug();
    let stappen = Rc::new(RefCell::new(stappen));
    let v = Venster::nieuw(&t("Wat je voordeed", "What you showed"), 640, Some(h(&HOOFD)), true, false);
    v.label(&t(
        "Lees de stappen met de pijltjes. Was een stap fout? Kies Stap weghalen. Geef het daarna een naam en kies Bewaren.",
        "Read the steps with the arrow keys. Was a step wrong? Choose Remove step. Then give it a name and choose Save.",
    ));
    let lijst = v.lijst(&t("&Stappen", "&Steps"), 12, None, None);
    let vul = {
        let stappen = stappen.clone();
        move || {
            let r: Vec<String> = stappen.borrow().iter().enumerate().map(|(i, s)| format!("{} {}: {}", t("Stap", "Step"), i + 1, crate::voordoen::beschrijf_stap(s))).collect();
            venster::lijst_vul(lijst, &r);
        }
    };
    vul();
    let naam = v.invoer(&t("&Naam (bijvoorbeeld Uitzending mixen)", "&Name (for example Mix the broadcast)"), "");
    let hw = v.hwnd;
    let weg = t("Stap &weghalen", "&Remove step");
    let bew = t("&Bewaren", "&Save");
    let niet = t("&Niet bewaren", "&Don't save");
    let st2 = stappen.clone();
    let st3 = stappen.clone();
    let k = v.knoppen(
        vec![
            (&weg, Rc::new(move || {
                let Some(i) = venster::lijst_keuze(lijst) else { return };
                let s = st2.borrow_mut().remove(i);
                vul();
                let n = st2.borrow().len();
                if n > 0 {
                    venster::lijst_zet(lijst, i.min(n - 1));
                }
                venster::focus(lijst);
                meld(&format!("{}{}", t("Weggehaald: ", "Removed: "), crate::voordoen::beschrijf_stap(&s)));
            })),
            (&bew, Rc::new(move || {
                let n = venster::tekst(naam);
                match crate::voordoen::bewaar(&n, st3.borrow().clone()) {
                    Ok(_) => {
                        venster::sluit_hwnd(hw);
                        meld(&format!("{}{}{}", t("Bewaard. Zeg later: doe ", "Saved. Later say: repeat "), n.trim(), "."));
                    }
                    Err(e) => {
                        venster::melding(hw, &e, basis::NAAM);
                        venster::focus(naam);
                    }
                }
            })),
            (&niet, Rc::new(move || {
                if venster::ja_nee(hw, &t("Weet je zeker dat je dit niet wilt bewaren?", "Are you sure you don't want to save this?"), basis::NAAM) {
                    venster::sluit_hwnd(hw);
                }
            })),
        ],
        false,
    );
    v.standaard_voor(naam, k[1]);
    v.toon(Some(lijst));
}

/// Teach menu, manage shown sequences: repeat, view steps, or delete.
fn beheer_voorgedaan() {
    let l = crate::voordoen::alle();
    if l.is_empty() {
        venster::melding(h(&HOOFD), &t("Je hebt nog niets voorgedaan. Kies Kijk mee (Control Alt K) en doe het voor.", "You have not shown anything yet. Choose Watch me (Control Alt K) and show it."), basis::NAAM);
        return;
    }
    let v = Venster::nieuw(&t("Voorgedaan", "Shown"), 560, Some(h(&HOOFD)), true, false);
    let lijst = v.lijst(&t("&Wat je hebt voorgedaan", "&What you have shown"), 10, None, None);
    let namen: Vec<String> = l.iter().map(|s| format!("{} ({} {})", s.naam, s.stappen.len(), t("stappen", "steps"))).collect();
    venster::lijst_vul(lijst, &namen);
    let hw = v.hwnd;
    let naam_van = move |i: usize| crate::voordoen::alle().get(i).map(|s| s.naam.clone());
    let doe = t("&Nadoen", "&Repeat");
    let bek = t("Stappen &bekijken", "&View steps");
    let ver = t("&Verwijderen", "&Delete");
    let slu = t("&Sluiten", "&Close");
    let k = v.knoppen(
        vec![
            (&doe, Rc::new(move || {
                let Some(n) = venster::lijst_keuze(lijst).and_then(naam_van) else { return };
                venster::sluit_hwnd(hw);
                meld(&format!("{}{}", t("Ik doe het na: ", "Repeating: "), n));
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(400));
                    let r = crate::voordoen::nadoen(&n, &serde_json::Map::new(), &crate::mcp::noodstop_actief);
                    match r {
                        Ok(_) => {
                            crate::extra::speel(crate::extra::Geluid::Klaar);
                            meld(&format!("{}{}", t("Klaar met nadoen: ", "Done repeating: "), n));
                        }
                        Err(e) => {
                            crate::extra::speel(crate::extra::Geluid::Fout);
                            basis::schrijf(&format!("Repeating stopped: {}", e));
                            meld(&t("Het nadoen is gestopt. Kijk in het logboek waar het misging.", "Repeating stopped. See the log for where it went wrong."));
                        }
                    }
                });
            })),
            (&bek, Rc::new(move || {
                let Some(i) = venster::lijst_keuze(lijst) else { return };
                if let Some(s) = crate::voordoen::alle().get(i) {
                    let tekst = s.stappen.iter().enumerate().map(|(i, x)| format!("{} {}: {}", t("Stap", "Step"), i + 1, crate::voordoen::beschrijf_stap(x))).collect::<Vec<_>>().join("\r\n");
                    toon_tekst(&s.naam, &tekst);
                }
            })),
            (&ver, Rc::new(move || {
                let Some(n) = venster::lijst_keuze(lijst).and_then(naam_van) else { return };
                if venster::ja_nee(hw, &format!("{}{}?", t("Verwijderen: ", "Delete: "), n), basis::NAAM) {
                    let _ = crate::voordoen::verwijder(&n);
                    let namen: Vec<String> = crate::voordoen::alle().iter().map(|s| format!("{} ({} {})", s.naam, s.stappen.len(), t("stappen", "steps"))).collect();
                    venster::lijst_vul(lijst, &namen);
                    crate::extra::speel(crate::extra::Geluid::Fout);
                    venster::focus(lijst);
                }
            })),
            (&slu, Rc::new(move || venster::sluit_hwnd(hw))),
        ],
        false,
    );
    v.standaard_voor(lijst, k[0]);
    v.toon(Some(lijst));
}

pub fn start(achtergrond: bool) {
    venster::zet_lettergrootte(basis::getal("letters", 12) as f32);
    let v = Venster::nieuw(basis::NAAM, 720, None, false, true);
    HOOFD.store(v.hwnd.0 as isize, Ordering::SeqCst);
    let kop = v.kop(basis::NAAM);
    v.kleur(kop, kop_kleur());
    v.label(&t(
        "Typ je vraag aan Pally en druk Enter. Pally kan ook je computer voor je bedienen. Escape stopt Pally. Ctrl+Alt+P brengt je hier vanuit elk programma.",
        "Type your question to Pally and press Enter. Pally can also operate your computer for you. Escape stops Pally. Ctrl+Alt+P brings you here from any program.",
    ));
    let invoer = v.invoer(&t("&Je vraag aan Pally", "&Your question to Pally"), "");
    INVOER.store(invoer.0 as isize, Ordering::SeqCst);
    let ver = t("&Versturen", "&Send");
    let sto = t("&Stoppen", "S&top");
    let knoppen = v.knoppen(vec![(&ver, Rc::new(versturen)), (&sto, Rc::new(stoppen))], false);
    v.standaard_voor(invoer, knoppen[0]);
    let status = v.label(&klaar_tekst());
    STATUS.store(status.0 as isize, Ordering::SeqCst);
    maak_live_regio(status);
    let lijst = v.lijst_getekend(&t("&Gesprek (Enter leest een bericht helemaal)", "&Conversation (Enter reads a whole message)"), 14, Some(Rc::new(open_bericht)));
    LIJST.store(lijst.0 as isize, Ordering::SeqCst);
    v.thema(thema_kleuren());
    maak_menu(&v);
    v.bij_escape(Rc::new(stoppen));
    let hw = v.hwnd;
    v.bij_sluiten(Rc::new(move || bij_sluiten(hw)));
    v.extra(Rc::new(move |hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM| -> Option<LRESULT> {
        match msg {
            WM_TIMER if wp.0 == TIMER_VORIG => {
                // The window you were last in (outside this program), for Pally's actions.
                let f = unsafe { GetForegroundWindow() };
                if !f.0.is_null() && !crate::computer::is_eigen(f) && crate::computer::titel(f) != "" {
                    crate::computer::VORIG.store(f.0 as isize, Ordering::SeqCst);
                }
                Some(LRESULT(0))
            }
            WM_MEASUREITEM => {
                let m = unsafe { &mut *(_lp.0 as *mut MEASUREITEMSTRUCT) };
                m.itemHeight = meet_ballon(m.itemID as usize);
                Some(LRESULT(1))
            }
            WM_DRAWITEM => {
                let d = unsafe { &*(_lp.0 as *const DRAWITEMSTRUCT) };
                if d.hwndItem == h(&LIJST) {
                    teken_ballon(d);
                    return Some(LRESULT(1));
                }
                None
            }
            WM_CONTEXTMENU if HWND(wp.0 as _) == h(&LIJST) => {
                snelmenu(hwnd, _lp);
                Some(LRESULT(0))
            }
            WM_SIZE => {
                // After a different width, remeasure the bubble heights.
                let l = h(&LIJST);
                if !l.0.is_null() {
                    let n = BERICHTEN.with(|b| b.borrow().len());
                    for i in 0..n {
                        unsafe {
                            SendMessageW(l, LB_SETITEMHEIGHT, WPARAM(i), LPARAM(meet_ballon(i) as isize));
                        }
                    }
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(l, None, true);
                    }
                }
                None
            }
            WM_HOTKEY if wp.0 as i32 == NOODKNOP => {
                noodstop();
                Some(LRESULT(0))
            }
            WM_HOTKEY if wp.0 as i32 == KIJKMEE => {
                if crate::voordoen::bezig() {
                    stop_meekijken();
                } else {
                    start_meekijken();
                }
                Some(LRESULT(0))
            }
            WM_HOTKEY if wp.0 as i32 == FOUTJE => {
                let s = crate::voordoen::foutje();
                if crate::voordoen::bezig() {
                    crate::extra::speel(crate::extra::Geluid::Fout);
                }
                meld(&s);
                Some(LRESULT(0))
            }
            WM_HOTKEY if wp.0 as i32 == SNELTOETS => {
                haal_terug();
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                unsafe {
                    let _ = KillTimer(hwnd, TIMER_VORIG);
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(hwnd, SNELTOETS);
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(hwnd, NOODKNOP);
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(hwnd, KIJKMEE);
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(hwnd, FOUTJE);
                    if crate::voordoen::bezig() {
                        let _ = crate::voordoen::stop();
                    }
                }
                None
            }
            _ => None,
        }
    }));
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
        let _ = SetTimer(hw, TIMER_VORIG, 400, None);
        if RegisterHotKey(hw, NOODKNOP, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x1B).is_err() {
            basis::schrijf("Ctrl+Alt+Escape (emergency stop) is already in use by another program.");
        }
        if RegisterHotKey(hw, KIJKMEE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'K' as u32).is_err() {
            basis::schrijf("Ctrl+Alt+K (watch me) is already in use by another program.");
        }
        if RegisterHotKey(hw, FOUTJE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x08).is_err() {
            basis::schrijf("Ctrl+Alt+Backspace (mistake) is already in use by another program.");
        }
        if RegisterHotKey(hw, SNELTOETS, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'P' as u32).is_err() {
            basis::schrijf("Ctrl+Alt+P is already in use by another program.");
        }
        // A second start (without admin rights) may send a command to this window.
        let _ = ChangeWindowMessageFilterEx(hw, WM_COPYDATA, MSGFLT_ALLOW, None);
    }
    venster::bij_opdracht(Rc::new(|o: String| {
        if o == "toon" {
            haal_terug();
        }
    }));
    VENSTER.with(|x| *x.borrow_mut() = Some(v.clone()));
    crate::voordoen::zet_melder(|s| meld(&s));
    spraak::zet_ui_melder(|tekst| venster::op_ui(move || zet_status_nu(&tekst)));

    let (tx, rx) = mpsc::channel::<Taak>();
    let _ = TAKEN.set(Mutex::new(tx));
    std::thread::Builder::new().name("pally".into()).spawn(move || werker(rx)).expect("draad");
    std::thread::Builder::new().name("whatsapp".into()).spawn(kijk_lus).expect("draad");
    crate::dienst::start_koppeling();

    // Jaap's wish (7 dec 2026): always start maximized, also when the program starts with Windows.
    let _ = achtergrond;
    {
        v.toon(Some(invoer));
        unsafe {
            let _ = ShowWindow(hw, SW_MAXIMIZE);
        }
        venster::focus(invoer);
        let demo = std::env::args().any(|a| a.eq_ignore_ascii_case("--demo"));
        if !demo && !basis::aan("rondleidinggehad", false) {
            // First time: the tour (after start, so the window is already there).
            venster::op_ui(|| rondleiding(true));
        } else if !pally::gekoppeld() {
            spraak::zeg_zonder_log(&klaar_tekst());
        }
    }
    // Once a day, quietly check whether there is an update.
    let vandaag = chrono::Local::now().format("%Y-%m-%d").to_string();
    if basis::aan("updates", true) && basis::lees("updategezocht", "") != vandaag {
        basis::zet("updategezocht", &vandaag);
        zoek_update(true);
    }
    venster::lus(|msg, _wortel| {
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let vk = msg.wParam.0 as u32;
        let ctrl = venster::is_ctrl();
        if vk == 0x70 {
            handleiding();
            return true;
        }
        if msg.hwnd == h(&LIJST) && vk == 0x0D {
            open_bericht();
            return true;
        }
        if ctrl && (vk == 0xBB || vk == 0x6B) {
            letters(2);
            return true;
        }
        if ctrl && (vk == 0xBD || vk == 0x6D) {
            letters(-2);
            return true;
        }
        if ctrl && vk == 0x30 {
            letters(0);
            return true;
        }
        if ctrl && vk == 0x53 && unsafe { GetAncestor(msg.hwnd, GA_ROOT) } == h(&HOOFD) {
            bewaar_gesprek();
            return true;
        }
        false
    });
    stop().store(true, Ordering::SeqCst);
    crate::commander::stop_alles();
    crate::mcp::stop_alles();
}

// ---------------------------------------------------------------- [H42] tour

/// On first start (and via Help, Tour): step-by-step explanation; OK continues, Cancel stops.
pub fn rondleiding(eerste: bool) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_ICONINFORMATION, MB_OKCANCEL};
    basis::zet("rondleidinggehad", "aan");
    let stappen: Vec<String> = vec![
        t("Welkom bij Pally Bediening. Deze rondleiding duurt een minuut. Druk Enter voor de volgende stap, of Escape om te stoppen. Je kunt hem later terugvinden in het menu Help, Rondleiding.",
          "Welcome to Pally Bediening. This tour takes a minute. Press Enter for the next step, or Escape to stop. You can find it again later in the Help menu, Tour."),
        t("Stap 1: koppelen. De eerste keer koppel je het programma met je eigen Pally. Het programma geeft een code, bijvoorbeeld PALLY-AB12CD, en zet die op het klembord. Die plak je in WhatsApp in je chat met Pally en verstuur je. Dat hoeft maar één keer.",
          "Step 1: linking. The first time, you link the program with your own Pally. The program gives a code, for example PALLY-AB12CD, and puts it on the clipboard. You paste it in WhatsApp in your chat with Pally and send it. You only do this once."),
        t("Stap 2: vragen. Typ je vraag in het vak Je vraag aan Pally en druk Enter. Bijvoorbeeld: open Word en schrijf een brief aan Marie. Het antwoord wordt voorgelezen en komt in de lijst Gesprek. Met Tab ga je naar die lijst.",
          "Step 2: asking. Type your question in the box Your question to Pally and press Enter. For example: open Word and write a letter to Marie. The answer is read aloud and appears in the list Conversation. Press Tab to get to that list."),
        t("Stap 3: toestemming. Voordat Pally iets op je computer verandert, vraagt het programma of het mag. Kies Ja, Ja voor alles, Nee of Stoppen.",
          "Step 3: permission. Before Pally changes something on your computer, the program asks whether that is OK. Choose Yes, Yes to all, No or Stop."),
        t("Stap 4: belangrijke toetsen. Ctrl+Alt+P brengt je vanuit elk programma hier. Escape stopt Pally. Ctrl+Alt+Escape is de noodknop: die stopt alles meteen, ook Claude en opdrachten via WhatsApp. F1 opent de handleiding.",
          "Step 4: important keys. Ctrl+Alt+P brings you here from any program. Escape stops Pally. Ctrl+Alt+Escape is the emergency stop: it stops everything at once, also Claude and requests through WhatsApp. F1 opens the manual."),
        t("Stap 5: via WhatsApp. Wil je Pally ook iets op je computer laten doen als je er niet achter zit? Zet dan in het menu WhatsApp Op afstand werken aan. Pally herhaalt eerst wat Pally begrepen heeft; pas na jouw ja gebeurt het.",
          "Step 5: through WhatsApp. Do you want Pally to do things on your computer when you are not sitting at it? Then turn on Work from a distance in the WhatsApp menu. Pally first repeats what Pally understood; only after your yes does it happen."),
    ];
    let titel = HSTRING::from(t("Rondleiding", "Tour"));
    for s in &stappen {
        if unsafe { MessageBoxW(h(&HOOFD), &HSTRING::from(s.as_str()), &titel, MB_OKCANCEL | MB_ICONINFORMATION) } != IDOK {
            return;
        }
    }
    if eerste && !pally::gekoppeld() && venster::ja_nee(h(&HOOFD), &t("Wil je nu koppelen met Pally?", "Do you want to link with Pally now?"), &t("Rondleiding", "Tour")) {
        koppelen();
    }
}
