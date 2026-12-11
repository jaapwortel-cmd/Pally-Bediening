//! Taken from Computer Afstandsbediening (app/src/venster.rs, 0.5.1) and extended for Pally Bediening:
//! theme colors, font size, checkmarks and submenus in the menu, and a custom handler per window.
//!
//! A small framework for ordinary Windows windows: real buttons, edit fields, lists, checkboxes,
//! groups and menus (Win32). Screen readers know these controls well. Tab moves through everything in the
//! order it was added, Enter presses the default button, Escape closes the window.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, GetDC, GetSysColor, GetSysColorBrush, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkColor,
    SetTextColor, COLOR_WINDOW, COLOR_WINDOWTEXT, HBRUSH, HDC, HFONT, LOGFONTW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;

pub type Actie = Rc<dyn Fn()>;
pub const WM_KERN: u32 = WM_APP + 1;
const DM_GETDEFID: u32 = WM_USER;
const DC_HASDEFID: usize = 0x534B;

#[derive(Default)]
struct Data {
    acties: HashMap<u16, Actie>,
    dubbel: HashMap<u16, Actie>,
    keuze: HashMap<u16, Actie>,
    bij_sluiten: Option<Actie>,
    bij_escape: Option<Actie>,
    standaard_voor: HashMap<isize, u16>,
    standaard: u16,
    kleuren: HashMap<isize, (u32, u32)>,
    laatste_focus: isize,
    eerste: isize,
    ouder: isize,
    modaal: bool,
    hoofd: bool,
    // Pally Bediening: (background, text, fields) as 0x00BBGGRR; None = Windows colors
    thema: Option<(u32, u32, u32)>,
    extra: Option<Extra>,
}

/// A custom message handler for a window (main window): Some = handled.
pub type Extra = Rc<dyn Fn(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>>;

thread_local! {
    static DATA: RefCell<HashMap<isize, Data>> = RefCell::new(HashMap::new());
    static PENSELEN: RefCell<HashMap<u32, isize>> = RefCell::new(HashMap::new());
    static LETTERS: RefCell<Option<Letters>> = const { RefCell::new(None) };
    static PUNTEN: Cell<f32> = const { Cell::new(12.0) };
    static OPDRACHT: RefCell<Option<Rc<dyn Fn(String)>>> = const { RefCell::new(None) };
    static OPDRACHTEN: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

const WM_OPDRACHT: u32 = WM_APP + 2;

/// What happens when another program sends a command (WM_COPYDATA).
pub fn bij_opdracht(f: Rc<dyn Fn(String)>) {
    OPDRACHT.with(|o| *o.borrow_mut() = Some(f));
}

pub const KLASSE: &str = "PallyBedieningVenster";

/// Sends a command to a program that is already running. true = succeeded.
pub fn stuur_opdracht(profiel: &str, opdracht: &str) -> bool {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT as CDS;
    struct Zoek {
        profiel: String,
        gevonden: HWND,
    }
    unsafe extern "system" fn elk(h: HWND, l: LPARAM) -> windows::Win32::Foundation::BOOL {
        let z = &mut *(l.0 as *mut Zoek);
        let mut klasse = [0u16; 64];
        let n = GetClassNameW(h, &mut klasse);
        if String::from_utf16_lossy(&klasse[..n as usize]) != KLASSE {
            return true.into();
        }
        let mut titel = [0u16; 512];
        let n = GetWindowTextW(h, &mut titel);
        let t = String::from_utf16_lossy(&titel[..n as usize]);
        let _ = &z.profiel;
        let past = t.starts_with("Pally Bediening");
        if past {
            z.gevonden = h;
            return false.into();
        }
        true.into()
    }
    let mut z = Zoek { profiel: profiel.to_string(), gevonden: HWND::default() };
    unsafe {
        let _ = EnumWindows(Some(elk), LPARAM(&mut z as *mut Zoek as isize));
        if z.gevonden.0.is_null() {
            return false;
        }
        let tekst: Vec<u16> = opdracht.encode_utf16().collect();
        let cds = CDS { dwData: 0x484F41, cbData: (tekst.len() * 2) as u32, lpData: tekst.as_ptr() as *mut _ };
        SendMessageW(z.gevonden, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize)).0 == 1
    }
}

#[derive(Clone, Copy)]
pub struct Letters {
    pub gewoon: HFONT,
    pub kop: HFONT,
    pub groot: HFONT,
    pub vet: HFONT,
    pub klein: HFONT,
    pub schaal: f32,
}

/// A different font size (in points). New windows get it right away; the main window applies it again itself.
pub fn zet_lettergrootte(pt: f32) {
    PUNTEN.with(|p| p.set(pt));
    LETTERS.with(|l| *l.borrow_mut() = None);
}

// Tasks from other threads that must run on the window thread.
type Taak = Box<dyn FnOnce() + Send>;
static WACHTRIJ: Mutex<VecDeque<Taak>> = Mutex::new(VecDeque::new());
static HOOFD: AtomicIsize = AtomicIsize::new(0);

/// What should happen when Windows shuts down or restarts (once).
pub static BIJ_AFMELDEN: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

/// Run something on the window thread (safe from any thread).
pub fn op_ui(f: impl FnOnce() + Send + 'static) {
    WACHTRIJ.lock().unwrap().push_back(Box::new(f));
    let h = HOOFD.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as _), WM_KERN, WPARAM(0), LPARAM(0));
        }
    }
}

fn voer_wachtrij_uit() {
    loop {
        let t = WACHTRIJ.lock().unwrap().pop_front();
        match t {
            Some(t) => t(),
            None => break,
        }
    }
}

fn sleutel(h: HWND) -> isize {
    h.0 as isize
}

pub fn instantie() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0) }
}

pub fn hoog_contrast() -> bool {
    unsafe {
        let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok()
            && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
    }
}

pub fn letters() -> Letters {
    LETTERS.with(|l| {
        if let Some(x) = *l.borrow() {
            return x;
        }
        let schaal = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let maak = |pt: f32, vet: bool| unsafe {
            let mut lf = LOGFONTW { lfHeight: -((pt * 96.0 / 72.0 * schaal) as i32), lfWeight: if vet { 600 } else { 400 }, ..Default::default() };
            let naam: Vec<u16> = "Segoe UI".encode_utf16().collect();
            lf.lfFaceName[..naam.len()].copy_from_slice(&naam);
            CreateFontIndirectW(&lf)
        };
        let pt = PUNTEN.with(|p| p.get());
        let x = Letters { gewoon: maak(pt, false), kop: maak(pt * 1.5, true), groot: maak(pt * 2.0, true), vet: maak(pt, true), klein: maak((pt * 0.85).max(9.0), false), schaal };
        *l.borrow_mut() = Some(x);
        x
    })
}

fn registreer_klasse() {
    thread_local!(static KLAAR: Cell<bool> = const { Cell::new(false) });
    if KLAAR.with(|k| k.get()) {
        return;
    }
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(venster_proc),
            hInstance: instantie(),
            hIcon: LoadIconW(instantie(), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as _),
            lpszClassName: w!("PallyBedieningVenster"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
    KLAAR.with(|k| k.set(true));
}

pub fn pensel(kleur: u32) -> HBRUSH {
    PENSELEN.with(|p| {
        let mut p = p.borrow_mut();
        let h = *p.entry(kleur).or_insert_with(|| unsafe { CreateSolidBrush(COLORREF(kleur)).0 as isize });
        HBRUSH(h as _)
    })
}

unsafe extern "system" fn venster_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let k = sleutel(hwnd);
    let extra = DATA.with(|d| d.borrow().get(&k).and_then(|x| x.extra.clone()));
    if let Some(e) = extra {
        if let Some(r) = e(hwnd, msg, wparam, lparam) {
            return r;
        }
    }
    match msg {
        WM_KERN => {
            voer_wachtrij_uit();
            LRESULT(0)
        }
        WM_OPDRACHT => {
            let f = OPDRACHT.with(|o| o.borrow().clone());
            while let Some(t) = OPDRACHTEN.with(|o| o.borrow_mut().pop_front()) {
                if let Some(f) = &f {
                    f(t);
                }
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            // A command from another program (for example Computerhulp Maatje).
            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
            if cds.dwData == 0x484F41 && !cds.lpData.is_null() {
                let n = cds.cbData as usize / 2;
                let tekst = String::from_utf16_lossy(std::slice::from_raw_parts(cds.lpData as *const u16, n));
                // Run only after this message, so the other program does not have to wait.
                OPDRACHTEN.with(|o| o.borrow_mut().push_back(tekst));
                let _ = PostMessageW(hwnd, WM_OPDRACHT, WPARAM(0), LPARAM(0));
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let actie = DATA.with(|d| {
                let d = d.borrow();
                let data = d.get(&k)?;
                if lparam.0 != 0 && code == LBN_DBLCLK {
                    if let Some(a) = data.dubbel.get(&id) {
                        return Some(a.clone());
                    }
                }
                if lparam.0 != 0 && (code == LBN_SELCHANGE || code == CBN_SELCHANGE) {
                    if let Some(a) = data.keuze.get(&id) {
                        return Some(a.clone());
                    }
                }
                if code == 0 || code == 1 {
                    return data.acties.get(&id).cloned();
                }
                None
            });
            if let Some(a) = actie {
                a();
            }
            LRESULT(0)
        }
        DM_GETDEFID => {
            let id = DATA.with(|d| {
                let d = d.borrow();
                let data = d.get(&k)?;
                let f = sleutel(GetFocus());
                Some(*data.standaard_voor.get(&f).unwrap_or(&data.standaard))
            });
            match id {
                Some(id) if id != 0 => LRESULT(((DC_HASDEFID << 16) | id as usize) as isize),
                _ => LRESULT(0),
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as _);
            let kleur = DATA.with(|d| {
                let d = d.borrow();
                let x = d.get(&k)?;
                x.kleuren.get(&(lparam.0)).copied().or(x.thema.map(|(achter, tekst, vak)| {
                    if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX { (vak, tekst) } else { (achter, tekst) }
                }))
            });
            match kleur {
                Some((bk, tekst)) if !hoog_contrast() => {
                    SetBkColor(hdc, COLORREF(bk));
                    SetTextColor(hdc, COLORREF(tekst));
                    LRESULT(pensel(bk).0 as isize)
                }
                _ if msg == WM_CTLCOLORSTATIC || msg == WM_CTLCOLORBTN => {
                    SetBkColor(hdc, COLORREF(GetSysColor(COLOR_WINDOW)));
                    SetTextColor(hdc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
                    LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let f = GetFocus();
                if !f.0.is_null() && IsChild(hwnd, f).as_bool() {
                    DATA.with(|d| {
                        if let Some(x) = d.borrow_mut().get_mut(&k) {
                            x.laatste_focus = sleutel(f);
                        }
                    });
                }
            } else {
                let doel = DATA.with(|d| d.borrow().get(&k).map(|x| if x.laatste_focus != 0 { x.laatste_focus } else { x.eerste }));
                if let Some(doel) = doel {
                    if doel != 0 && IsWindow(HWND(doel as _)).as_bool() {
                        let _ = SetFocus(HWND(doel as _));
                        return LRESULT(0);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => {
            let thema = DATA.with(|d| d.borrow().get(&k).and_then(|x| x.thema));
            match thema {
                Some((achter, _, _)) if !hoog_contrast() => {
                    let mut r = RECT::default();
                    let _ = GetClientRect(hwnd, &mut r);
                    windows::Win32::Graphics::Gdi::FillRect(HDC(wparam.0 as _), &r, pensel(achter));
                    LRESULT(1)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_QUERYENDSESSION => {
            // Windows is shutting down or restarting: tell the other side that we will be back soon.
            if let Some(f) = BIJ_AFMELDEN.lock().unwrap().take() {
                f();
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            let a = DATA.with(|d| d.borrow().get(&k).and_then(|x| x.bij_sluiten.clone()));
            match a {
                Some(a) => a(),
                None => sluit_hwnd(hwnd),
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let hoofd = DATA.with(|d| d.borrow_mut().remove(&k).map(|x| x.hoofd).unwrap_or(false));
            if hoofd {
                HOOFD.store(0, Ordering::SeqCst);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Closes a window; for a modal window the main window becomes usable again.
pub fn sluit_hwnd(hwnd: HWND) {
    let (modaal, ouder) = DATA.with(|d| d.borrow().get(&sleutel(hwnd)).map(|x| (x.modaal, x.ouder)).unwrap_or((false, 0)));
    unsafe {
        if modaal && ouder != 0 {
            let _ = EnableWindow(HWND(ouder as _), true);
            let _ = SetForegroundWindow(HWND(ouder as _));
        }
        let _ = DestroyWindow(hwnd);
    }
}

pub enum MenuItem {
    Item(String, Actie),
    /// A menu item with a checkmark; the id is returned so you can set the checkmark later (zet_menu_vinkje).
    Vink(String, bool, Actie, Rc<Cell<u16>>),
    Sub(String, Vec<MenuItem>),
    Scheiding,
}

pub fn zet_menu_vinkje(hwnd: HWND, id: u16, aan: bool) {
    unsafe {
        let m = GetMenu(hwnd);
        let _ = CheckMenuItem(m, id as u32, (MF_BYCOMMAND | if aan { MF_CHECKED } else { MF_UNCHECKED }).0);
    }
}

struct Opmaak {
    y: Cell<i32>,
    x: Cell<i32>,
    breedte: i32,
    volgend: Cell<u16>,
    groepen: RefCell<Vec<(HWND, i32)>>,
}

#[derive(Clone)]
pub struct Venster {
    pub hwnd: HWND,
    o: Rc<Opmaak>,
}

impl Venster {
    /// New window (still invisible). width in points; ouder = the parent window this belongs to.
    pub fn nieuw(titel: &str, breedte: i32, ouder: Option<HWND>, modaal: bool, hoofd: bool) -> Venster {
        registreer_klasse();
        let l = letters();
        let b = (breedte as f32 * l.schaal) as i32;
        let stijl = if hoofd { WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN } else { WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU };
        let ex = if ouder.is_none() && !hoofd { WS_EX_APPWINDOW | WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
        let hwnd = unsafe {
            CreateWindowExW(
                ex | WS_EX_CONTROLPARENT,
                w!("PallyBedieningVenster"),
                &HSTRING::from(titel),
                stijl,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                b,
                400,
                ouder.unwrap_or_default(),
                None,
                instantie(),
                None,
            )
            .unwrap_or_default()
        };
        DATA.with(|d| {
            d.borrow_mut().insert(
                sleutel(hwnd),
                Data { ouder: ouder.map(sleutel).unwrap_or(0), modaal, hoofd, ..Default::default() },
            )
        });
        if hoofd {
            HOOFD.store(sleutel(hwnd), Ordering::SeqCst);
        }
        let marge = (16.0 * l.schaal) as i32;
        Venster { hwnd, o: Rc::new(Opmaak { y: Cell::new(marge), x: Cell::new(marge), breedte: b, volgend: Cell::new(100), groepen: RefCell::new(vec![]) }) }
    }

    pub fn px(&self, p: i32) -> i32 {
        (p as f32 * letters().schaal) as i32
    }

    fn binnen_breedte(&self) -> i32 {
        self.o.breedte - self.o.x.get() * 2 - self.px(18)
    }

    fn nieuw_id(&self) -> u16 {
        let id = self.o.volgend.get();
        self.o.volgend.set(id + 1);
        id
    }

    fn maak(&self, klasse: PCWSTR, tekst: &str, stijl: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, b: i32, h: i32, id: u16, letter: HFONT) -> HWND {
        let c = unsafe {
            CreateWindowExW(ex, klasse, &HSTRING::from(tekst), WS_CHILD | WS_VISIBLE | stijl, x, y, b, h, self.hwnd, HMENU(id as usize as _), instantie(), None)
                .unwrap_or_default()
        };
        unsafe {
            SendMessageW(c, WM_SETFONT, WPARAM(letter.0 as usize), LPARAM(1));
        }
        if stijl.contains(WS_TABSTOP) {
            DATA.with(|d| {
                if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                    if x.eerste == 0 {
                        x.eerste = sleutel(c);
                    }
                }
            });
        }
        c
    }

    fn regel_hoogte(&self) -> i32 {
        self.px(22)
    }

    /// Large heading at the top.
    pub fn kop(&self, tekst: &str) -> HWND {
        let h = self.px(36);
        let c = self.maak(w!("STATIC"), tekst, WINDOW_STYLE(0), WINDOW_EX_STYLE(0), self.o.x.get(), self.o.y.get(), self.binnen_breedte(), h, 0, letters().kop);
        self.o.y.set(self.o.y.get() + h + self.px(6));
        c
    }

    /// An ordinary text line (can wrap over multiple lines).
    pub fn label(&self, tekst: &str) -> HWND {
        let breedte = self.binnen_breedte();
        let regels = (meet(tekst, letters().gewoon) / breedte.max(1)) + 1 + tekst.matches('\n').count() as i32;
        let h = self.regel_hoogte() * regels;
        let c = self.maak(w!("STATIC"), tekst, WINDOW_STYLE(0), WINDOW_EX_STYLE(0), self.o.x.get(), self.o.y.get(), breedte, h, 0, letters().gewoon);
        self.o.y.set(self.o.y.get() + h + self.px(2));
        c
    }

    /// Label with an edit field below it. The screen reader uses the label as the field name.
    pub fn invoer(&self, label: &str, waarde: &str) -> HWND {
        self.label(label);
        let h = self.px(30);
        let c = self.maak(w!("EDIT"), waarde, WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32), WS_EX_CLIENTEDGE, self.o.x.get(), self.o.y.get(), self.binnen_breedte(), h, self.nieuw_id(), letters().gewoon);
        self.o.y.set(self.o.y.get() + h + self.px(8));
        c
    }

    /// Read-only text box, reachable with Tab and readable line by line with the arrow keys.
    pub fn uitleg(&self, label: &str, tekst: &str, regels: i32) -> HWND {
        if !label.is_empty() {
            self.label(label);
        }
        let h = self.regel_hoogte() * regels + self.px(10);
        let c = self.maak(
            w!("EDIT"),
            &tekst.replace("\r\n", "\n").replace('\n', "\r\n"),
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
            WS_EX_CLIENTEDGE,
            self.o.x.get(),
            self.o.y.get(),
            self.binnen_breedte(),
            h,
            self.nieuw_id(),
            letters().gewoon,
        );
        self.o.y.set(self.o.y.get() + h + self.px(8));
        c
    }

    /// Large read-only box (for example for a code).
    pub fn groot_vak(&self, label: &str, tekst: &str) -> HWND {
        self.label(label);
        let h = self.px(48);
        let c = self.maak(w!("EDIT"), tekst, WS_TABSTOP | WINDOW_STYLE((ES_READONLY | ES_CENTER) as u32), WS_EX_CLIENTEDGE, self.o.x.get(), self.o.y.get(), self.binnen_breedte(), h, self.nieuw_id(), letters().groot);
        self.o.y.set(self.o.y.get() + h + self.px(8));
        c
    }

    /// A row of buttons. groot = the large buttons of the start screen.
    pub fn knoppen(&self, lijst: Vec<(&str, Actie)>, groot: bool) -> Vec<HWND> {
        let l = letters();
        let h = if groot { self.px(56) } else { self.px(34) };
        let tussen = self.px(10);
        let max_x = self.o.x.get() + self.binnen_breedte();
        let mut x = self.o.x.get();
        let mut y = self.o.y.get();
        let mut uit = vec![];
        let n = lijst.len() as i32;
        let gelijk = if groot { (self.binnen_breedte() - tussen * (n - 1)) / n.max(1) } else { 0 };
        for (tekst, actie) in lijst {
            let b = if groot { gelijk } else { meet(&tekst.replace('&', ""), l.gewoon) + self.px(36) };
            if x + b > max_x && x > self.o.x.get() {
                x = self.o.x.get();
                y += h + tussen;
            }
            let id = self.nieuw_id();
            let c = self.maak(w!("BUTTON"), tekst, WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), WINDOW_EX_STYLE(0), x, y, b, h, id, if groot { l.kop } else { l.gewoon });
            DATA.with(|d| {
                if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                    x.acties.insert(id, actie);
                }
            });
            x += b + tussen;
            uit.push(c);
        }
        self.o.y.set(y + h + self.px(12));
        uit
    }

    pub fn vinkje(&self, tekst: &str, aan: bool, actie: Option<Actie>) -> HWND {
        let h = self.px(28);
        let id = self.nieuw_id();
        let c = self.maak(w!("BUTTON"), tekst, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), WINDOW_EX_STYLE(0), self.o.x.get(), self.o.y.get(), self.binnen_breedte(), h, id, letters().gewoon);
        zet_vinkje(c, aan);
        if let Some(a) = actie {
            DATA.with(|d| {
                if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                    x.acties.insert(id, a);
                }
            });
        }
        self.o.y.set(self.o.y.get() + h + self.px(4));
        c
    }

    /// List with a label. bij_dubbel = what happens on double-click.
    pub fn lijst(&self, label: &str, regels: i32, bij_dubbel: Option<Actie>, bij_keuze: Option<Actie>) -> HWND {
        self.lijst_stijl(label, regels, bij_dubbel, bij_keuze, 0)
    }

    /// Owner-drawn list (LBS_OWNERDRAWVARIABLE | LBS_HASSTRINGS): the screen reader still reads the text.
    pub fn lijst_getekend(&self, label: &str, regels: i32, bij_dubbel: Option<Actie>) -> HWND {
        self.lijst_stijl(label, regels, bij_dubbel, None, (LBS_OWNERDRAWVARIABLE | LBS_HASSTRINGS) as u32)
    }

    fn lijst_stijl(&self, label: &str, regels: i32, bij_dubbel: Option<Actie>, bij_keuze: Option<Actie>, extra: u32) -> HWND {
        self.label(label);
        let h = self.px(24) * regels + self.px(6);
        let id = self.nieuw_id();
        let c = self.maak(
            w!("LISTBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WS_BORDER | WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | extra),
            WS_EX_CLIENTEDGE,
            self.o.x.get(),
            self.o.y.get(),
            self.binnen_breedte(),
            h,
            id,
            letters().gewoon,
        );
        DATA.with(|d| {
            if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                if let Some(a) = bij_dubbel {
                    x.dubbel.insert(id, a);
                }
                if let Some(a) = bij_keuze {
                    x.keuze.insert(id, a);
                }
            }
        });
        self.o.y.set(self.o.y.get() + h + self.px(8));
        c
    }

    /// Dropdown combo box with a label.
    pub fn keuze(&self, label: &str, opties: &[String], gekozen: usize, bij_keuze: Option<Actie>) -> HWND {
        self.label(label);
        let id = self.nieuw_id();
        let c = self.maak(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            self.o.x.get(),
            self.o.y.get(),
            self.binnen_breedte(),
            self.px(300),
            id,
            letters().gewoon,
        );
        for o in opties {
            let s = HSTRING::from(o.as_str());
            unsafe {
                SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(s.as_ptr() as isize));
            }
        }
        unsafe {
            SendMessageW(c, CB_SETCURSEL, WPARAM(gekozen), LPARAM(0));
        }
        if let Some(a) = bij_keuze {
            DATA.with(|d| {
                if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                    x.keuze.insert(id, a);
                }
            });
        }
        self.o.y.set(self.o.y.get() + self.px(34) + self.px(8));
        c
    }

    /// Starts a group with a frame and a title. The screen reader announces the group.
    pub fn groep(&self, titel: &str) {
        let c = self.maak(w!("BUTTON"), titel, WINDOW_STYLE(BS_GROUPBOX as u32), WINDOW_EX_STYLE(0), self.o.x.get(), self.o.y.get(), self.binnen_breedte(), self.px(40), 0, letters().gewoon);
        self.o.groepen.borrow_mut().push((c, self.o.y.get()));
        self.o.y.set(self.o.y.get() + self.px(28));
        self.o.x.set(self.o.x.get() + self.px(14));
    }

    pub fn einde_groep(&self) {
        if let Some((c, begin)) = self.o.groepen.borrow_mut().pop() {
            self.o.x.set(self.o.x.get() - self.px(14));
            let h = self.o.y.get() - begin + self.px(4);
            unsafe {
                let _ = SetWindowPos(c, None, self.o.x.get(), begin, self.binnen_breedte(), h, SWP_NOZORDER);
            }
            self.o.y.set(self.o.y.get() + self.px(14));
        }
    }

    pub fn ruimte(&self, p: i32) {
        self.o.y.set(self.o.y.get() + self.px(p));
    }

    fn data(&self, f: impl FnOnce(&mut Data)) {
        DATA.with(|d| {
            if let Some(x) = d.borrow_mut().get_mut(&sleutel(self.hwnd)) {
                f(x);
            }
        });
    }

    /// The button that Enter presses.
    pub fn standaard(&self, knop: HWND) {
        let id = unsafe { GetDlgCtrlID(knop) } as u16;
        self.data(|d| d.standaard = id);
    }

    /// Enter in this field presses this button.
    pub fn standaard_voor(&self, veld: HWND, knop: HWND) {
        let id = unsafe { GetDlgCtrlID(knop) } as u16;
        self.data(|d| {
            d.standaard_voor.insert(sleutel(veld), id);
        });
    }

    pub fn bij_sluiten(&self, a: Actie) {
        self.data(|d| d.bij_sluiten = Some(a));
    }

    pub fn bij_escape(&self, a: Actie) {
        self.data(|d| d.bij_escape = Some(a));
    }

    /// Color of a control (background, text as 0x00BBGGRR). Not used in high contrast.
    pub fn kleur(&self, c: HWND, kleur: Option<(u32, u32)>) {
        self.data(|d| match kleur {
            Some(k) => {
                d.kleuren.insert(sleutel(c), k);
            }
            None => {
                d.kleuren.remove(&sleutel(c));
            }
        });
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(c, None, true);
        }
    }

    pub fn menu(&self, menus: Vec<(&str, Vec<MenuItem>)>) {
        unsafe {
            let balk = CreateMenu().unwrap_or_default();
            for (titel, items) in menus {
                let sub = self.maak_menu(items);
                let _ = AppendMenuW(balk, MF_POPUP, sub.0 as usize, &HSTRING::from(titel));
            }
            let _ = SetMenu(self.hwnd, balk);
        }
    }

    fn maak_menu(&self, items: Vec<MenuItem>) -> HMENU {
        unsafe {
            let sub = CreatePopupMenu().unwrap_or_default();
            for item in items {
                match item {
                    MenuItem::Item(tekst, actie) => {
                        let id = self.nieuw_id();
                        let _ = AppendMenuW(sub, MF_STRING, id as usize, &HSTRING::from(tekst));
                        self.data(|d| {
                            d.acties.insert(id, actie);
                        });
                    }
                    MenuItem::Vink(tekst, aan, actie, terug) => {
                        let id = self.nieuw_id();
                        let _ = AppendMenuW(sub, MF_STRING | if aan { MF_CHECKED } else { MF_UNCHECKED }, id as usize, &HSTRING::from(tekst));
                        terug.set(id);
                        self.data(|d| {
                            d.acties.insert(id, actie);
                        });
                    }
                    MenuItem::Sub(tekst, items) => {
                        let m = self.maak_menu(items);
                        let _ = AppendMenuW(sub, MF_POPUP, m.0 as usize, &HSTRING::from(tekst));
                    }
                    MenuItem::Scheiding => {
                        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
                    }
                }
            }
            sub
        }
    }

    /// Colors for the whole window: background, text and edit fields (0x00BBGGRR). Not used in high contrast.
    pub fn thema(&self, kleuren: Option<(u32, u32, u32)>) {
        self.data(|d| d.thema = kleuren);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, true);
        }
    }

    /// A custom message handler (for the main window).
    pub fn extra(&self, e: Extra) {
        self.data(|d| d.extra = Some(e));
    }

    /// A new id for a control or menu item that you create yourself.
    pub fn id(&self) -> u16 {
        self.nieuw_id()
    }

    /// An action for an id (button or menu), for controls that you create yourself.
    pub fn bij(&self, id: u16, a: Actie) {
        self.data(|d| {
            d.acties.insert(id, a);
        });
    }

    /// The first place for focus (when the window is activated).
    pub fn eerste_focus(&self, c: HWND) {
        self.data(|d| {
            d.eerste = sleutel(c);
            d.laatste_focus = sleutel(c);
        });
    }

    /// Sizes the window to fit, centers it, and shows it.
    pub fn toon(&self, focus: Option<HWND>) {
        unsafe {
            let heeft_menu = !GetMenu(self.hwnd).0.is_null();
            let mut r = RECT { left: 0, top: 0, right: self.o.breedte, bottom: self.o.y.get() + self.px(8) };
            let stijl = WINDOW_STYLE(GetWindowLongW(self.hwnd, GWL_STYLE) as u32);
            let ex = WINDOW_EX_STYLE(GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32);
            let _ = AdjustWindowRectEx(&mut r, stijl, heeft_menu, ex);
            let b = r.right - r.left;
            let h = (r.bottom - r.top).min(GetSystemMetrics(SM_CYMAXIMIZED).max(600) - self.px(20));
            let x = (GetSystemMetrics(SM_CXSCREEN) - b) / 2;
            let y = ((GetSystemMetrics(SM_CYSCREEN) - h) / 2).max(0);
            let _ = SetWindowPos(self.hwnd, None, x, y, b, h, SWP_NOZORDER);
            let (modaal, ouder) = DATA.with(|d| d.borrow().get(&sleutel(self.hwnd)).map(|x| (x.modaal, x.ouder)).unwrap_or((false, 0)));
            if modaal && ouder != 0 {
                let _ = EnableWindow(HWND(ouder as _), false);
            }
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            if let Some(f) = focus {
                self.data(|d| d.laatste_focus = sleutel(f));
                let _ = SetFocus(f);
            } else {
                let e = DATA.with(|d| d.borrow().get(&sleutel(self.hwnd)).map(|x| x.eerste).unwrap_or(0));
                if e != 0 {
                    let _ = SetFocus(HWND(e as _));
                }
            }
        }
    }

    pub fn sluit(&self) {
        sluit_hwnd(self.hwnd);
    }

    pub fn bestaat(&self) -> bool {
        unsafe { IsWindow(self.hwnd).as_bool() }
    }

    pub fn zet_titel(&self, t: &str) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(t));
        }
    }
}

/// Width of a text string in pixels.
pub fn meet(tekst: &str, letter: HFONT) -> i32 {
    unsafe {
        let dc = GetDC(None);
        let oud = SelectObject(dc, letter);
        let t: Vec<u16> = tekst.encode_utf16().collect();
        let mut s = windows::Win32::Foundation::SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &t, &mut s);
        SelectObject(dc, oud);
        ReleaseDC(None, dc);
        s.cx
    }
}

// ---------------------------------------------------------------- helpers for controls

pub fn tekst(c: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(c);
        let mut buf = vec![0u16; n as usize + 1];
        let m = GetWindowTextW(c, &mut buf);
        String::from_utf16_lossy(&buf[..m as usize])
    }
}

pub fn zet_tekst(c: HWND, t: &str) {
    let nieuw = t.replace("\r\n", "\n").replace('\n', "\r\n");
    // Same text: do nothing (otherwise the screen reader keeps reading a status line again).
    if tekst(c) == nieuw {
        return;
    }
    unsafe {
        let _ = SetWindowTextW(c, &HSTRING::from(nieuw));
    }
}

pub fn focus(c: HWND) {
    unsafe {
        let _ = SetFocus(c);
    }
}

pub fn aangevinkt(c: HWND) -> bool {
    unsafe { SendMessageW(c, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
}

pub fn zet_vinkje(c: HWND, aan: bool) {
    unsafe {
        SendMessageW(c, BM_SETCHECK, WPARAM(aan as usize), LPARAM(0));
    }
}

pub fn lijst_vul(c: HWND, items: &[String]) {
    unsafe {
        SendMessageW(c, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for i in items {
            let s = HSTRING::from(i.as_str());
            SendMessageW(c, LB_ADDSTRING, WPARAM(0), LPARAM(s.as_ptr() as isize));
        }
        if !items.is_empty() {
            SendMessageW(c, LB_SETCURSEL, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn lijst_keuze(c: HWND) -> Option<usize> {
    let r = unsafe { SendMessageW(c, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    if r < 0 { None } else { Some(r as usize) }
}

pub fn lijst_zet(c: HWND, i: usize) {
    unsafe {
        SendMessageW(c, LB_SETCURSEL, WPARAM(i), LPARAM(0));
    }
}

pub fn keuze_index(c: HWND) -> Option<usize> {
    let r = unsafe { SendMessageW(c, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    if r < 0 { None } else { Some(r as usize) }
}

pub fn keuze_vul(c: HWND, opties: &[String], gekozen: usize) {
    unsafe {
        SendMessageW(c, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for o in opties {
            let s = HSTRING::from(o.as_str());
            SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(s.as_ptr() as isize));
        }
        SendMessageW(c, CB_SETCURSEL, WPARAM(gekozen), LPARAM(0));
    }
}

pub fn selecteer_alles(c: HWND) {
    unsafe {
        SendMessageW(c, 0x00B1 /* EM_SETSEL */, WPARAM(0), LPARAM(-1));
    }
}

pub fn naar_begin(c: HWND) {
    unsafe {
        SendMessageW(c, 0x00B1, WPARAM(0), LPARAM(0));
    }
}

pub fn melding(ouder: HWND, tekst: &str, titel: &str) {
    unsafe {
        MessageBoxW(ouder, &HSTRING::from(tekst), &HSTRING::from(titel), MB_OK | MB_ICONINFORMATION);
    }
}

pub fn fout(ouder: HWND, tekst: &str, titel: &str) {
    unsafe {
        MessageBoxW(ouder, &HSTRING::from(tekst), &HSTRING::from(titel), MB_OK | MB_ICONERROR);
    }
}

pub fn ja_nee(ouder: HWND, tekst: &str, titel: &str) -> bool {
    unsafe { MessageBoxW(ouder, &HSTRING::from(tekst), &HSTRING::from(titel), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES }
}

/// The message loop. voor = look at each key first (F1, Escape, shortcuts); true = handled.
pub fn lus(voor: impl Fn(&MSG, HWND) -> bool) {
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let wortel = GetAncestor(msg.hwnd, GA_ROOT);
            if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
                if msg.message == WM_KEYDOWN && msg.wParam.0 == 0x1B {
                    // Escape: close the window (or the custom Escape action).
                    let a = DATA.with(|d| d.borrow().get(&sleutel(wortel)).map(|x| (x.bij_escape.clone(), x.hoofd)));
                    match a {
                        Some((Some(a), _)) => {
                            a();
                            continue;
                        }
                        Some((None, false)) => {
                            let _ = PostMessageW(wortel, WM_CLOSE, WPARAM(0), LPARAM(0));
                            continue;
                        }
                        _ => {}
                    }
                }
                if voor(&msg, wortel) {
                    continue;
                }
            }
            if !wortel.0.is_null() && IsDialogMessageW(wortel, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn is_ctrl() -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0 }
}

