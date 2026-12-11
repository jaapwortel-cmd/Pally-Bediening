//! The link with Pally.
//! [P01] Pally (pally.com) is a personal assistant from Pally Technologies, Inc.
//! This program talks to Pally itself, without Claude or ChatGPT in between:
//! - Sign-in: OAuth 2.1 with its own registration (dynamic client registration) and PKCE.
//!   The browser (Firefox) returns to 127.0.0.1 (a free port), where the program listens briefly.
//! - Talking: Pally's MCP server (https://api.app.pally.com/mcp, Streamable HTTP),
//!   with the tools message_pally (send a question) and check_pally (fetch the answer if Pally was still busy).
//! - The key is encrypted with Windows (DPAPI, only for this user) in pally.dat.
//! Pally sometimes appends an English note for AI programs ("Relay note"): that is stripped.

use crate::basis::{self, t};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const BASIS: &str = "https://api.app.pally.com";
const MCP: &str = "https://api.app.pally.com/mcp";
const PROTOCOL: &str = "2025-06-18";

/// Something you send a message to and get a reply from: Pally itself, or the trial Pally.
pub trait Bron: Send + Sync {
    /// Sends a message and waits for the reply. None = stopped.
    fn stuur(&self, tekst: &str, stop: &AtomicBool, bezig: &dyn Fn(&str)) -> Result<Option<String>, String>;
}

/// Jaap's wish: clearly say that Pally is from other makers.
pub fn verklaring() -> String {
    t(
        "Let op: Pally is gemaakt door Pally Technologies, niet door de maker van Pally Bediening. Dit programma geeft je vragen alleen door, en doet op je computer wat Pally vraagt. \
De maker van Pally Bediening is niet verantwoordelijk voor de antwoorden van Pally of voor wat Pally voor je doet. \
Je vragen, en wat Pally op je computer leest, gaan naar Pally, op internet. Controleer belangrijke dingen zelf. Meer staat in de privacyverklaring, in het menu Help.",
        "Please note: Pally is made by Pally Technologies, not by the maker of Pally Bediening. This program only passes on your questions, and does on your computer what Pally asks. \
The maker of Pally Bediening is not responsible for Pally's answers or for what Pally does for you. \
Your questions, and what Pally reads on your computer, go to Pally, over the internet. Check important things yourself. More in the privacy statement, in the Help menu.",
    )
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Koppeling {
    client_id: String,
    redirect_uri: String,
    access_token: String,
    refresh_token: String,
    /// Unix time in seconds
    verloopt: i64,
}

fn pad() -> std::path::PathBuf {
    basis::eigen_map().join("pally.dat")
}

pub fn gekoppeld() -> bool {
    pad().exists()
}

fn laad() -> Option<Koppeling> {
    let b = std::fs::read(pad()).ok()?;
    let b = basis::ontsleutel(&b)?;
    serde_json::from_slice(&b).ok()
}

fn bewaar(k: &Koppeling) {
    let s = serde_json::to_vec(k).unwrap_or_default();
    if let Some(v) = basis::versleutel(&s) {
        if let Err(e) = basis::veilig_schrijven(&pad(), &v) {
            basis::fout("saving Pally key", e);
        }
    }
}

/// [P05] For the service: the link as text (goes only through the secure pipe, never into the log).
pub fn als_tekst() -> Option<String> {
    laad().and_then(|k| serde_json::to_string(&k).ok())
}

/// Take over the link from the other side (service or program), if it is newer.
pub fn neem_over(tekst: &str) -> bool {
    let Ok(nieuw) = serde_json::from_str::<Koppeling>(tekst) else { return false };
    if nieuw.refresh_token.is_empty() && nieuw.access_token.is_empty() {
        return false;
    }
    let nu_k = laad();
    let anders = nu_k.as_ref().map(|k| k.refresh_token != nieuw.refresh_token || k.access_token != nieuw.access_token).unwrap_or(true);
    let nieuwer = nu_k.as_ref().map(|k| nieuw.verloopt >= k.verloopt).unwrap_or(true);
    if anders && nieuwer {
        bewaar(&nieuw);
        *SESSIE.lock().unwrap() = None;
        return true;
    }
    false
}

pub fn ontkoppel() {
    let _ = std::fs::remove_file(pad());
    let _ = std::fs::remove_file(pad().with_extension("vorige"));
    *SESSIE.lock().unwrap() = None;
    basis::schrijf("Unlinked from Pally.");
}

fn nu() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------------------------------------------------------------- internet

/// The internet connection (ureq with rustls and ring; the Windows proxy is followed).
pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(180)))
            .user_agent(format!("PallyBediening/{}", basis::VERSIE))
            .build()
            .new_agent()
    })
}

/// [P06] A Pally error code in plain words (the code itself goes into the log).
fn fout_tekst(code: u16) -> String {
    match code {
        401 | 403 => t("Pally geeft dit programma geen toegang. Kies in het menu Pally: Koppelen met Pally.", "Pally does not give this program access. In the Pally menu, choose Link with Pally."),
        404 | 410 => t("Pally kon dit niet vinden. Misschien is Pally net veranderd. Probeer het later nog eens.", "Pally could not find this. Maybe Pally has just changed. Please try again later."),
        408 | 504 => t("Pally deed er te lang over. Probeer het nog een keer.", "Pally took too long. Please try again."),
        429 => t("Pally krijgt nu te veel vragen. Wacht een paar minuten en probeer het dan nog eens.", "Pally is getting too many questions right now. Wait a few minutes and try again."),
        500..=599 => t("Pally heeft even een storing. Probeer het over een paar minuten nog eens.", "Pally has a problem right now. Please try again in a few minutes."),
        _ => format!("{} ({})", t("Pally begreep de vraag van dit programma niet. Probeer het nog een keer; lukt het dan nog niet, mail dan de maker", "Pally did not understand this program's request. Please try again; if it still fails, email the maker"), code),
    }
}

fn geen_internet(e: impl std::fmt::Display) -> String {
    basis::fout("internet", &e);
    t("Pally is niet bereikbaar. Werkt je internet?", "Pally can't be reached. Is your internet working?")
}

fn post(adres: &str, inhoud: &str, soort: &str) -> Result<String, String> {
    let mut r = agent().post(adres).header("Content-Type", soort).header("Accept", "application/json").send(inhoud).map_err(geen_internet)?;
    let code = r.status().as_u16();
    let tekst = r.body_mut().read_to_string().unwrap_or_default();
    if code >= 300 {
        basis::fout("Pally", format!("{} {}", code, basis::kort(&tekst, 200)));
        return Err(fout_tekst(code));
    }
    Ok(tekst)
}

fn url_enc(s: &str) -> String {
    let mut uit = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => uit.push(b as char),
            _ => uit.push_str(&format!("%{:02X}", b)),
        }
    }
    uit
}

fn url_dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut uit = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                uit.push(v);
                i += 3;
                continue;
            }
        }
        uit.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&uit).into_owned()
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

fn willekeurig(n: usize) -> String {
    use ring::rand::SecureRandom;
    let mut b = vec![0u8; n];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b64url(&b)
}

// ---------------------------------------------------------------- link

/// Link: opens the browser (Firefox) and waits until Pally replies. Returns a text for the user.
pub fn koppel(stop: &AtomicBool, toon_code: &dyn Fn(&str)) -> Result<String, String> {
    let luisteraar = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let poort = luisteraar.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{}/callback", poort);

    // 1. The program registers with Pally
    let aanmelding = json!({
        "client_name": basis::NAAM,
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": "pally"
    });
    let antw = post(&format!("{}/mcp/oauth/register", BASIS), &aanmelding.to_string(), "application/json")?;
    let v: Value = serde_json::from_str(&antw).map_err(|e| e.to_string())?;
    let client_id = v["client_id"].as_str().ok_or_else(|| t("Pally gaf geen aanmelding terug.", "Pally didn't return a registration."))?.to_string();

    // 2. Open the browser
    let verifier = willekeurig(32);
    let challenge = b64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
    let staat = willekeurig(16);
    let url = format!(
        "{}/mcp/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&scope=pally&state={}&resource={}",
        BASIS,
        url_enc(&client_id),
        url_enc(&redirect),
        challenge,
        staat,
        url_enc(MCP)
    );
    // 3. Pally gives a code (for example PALLY-AJSN44). You send that yourself in your chat with Pally (WhatsApp).
    //    The program fetches the page itself (no browser needed), reads the code aloud and checks every 2 seconds
    //    whether Pally has it. If the code expires, it fetches a new one automatically.
    let grens = Instant::now() + Duration::from_secs(15 * 60);
    let mut code = String::new();
    'buiten: loop {
        let pagina_tekst = {
            let mut r = agent().get(&url).header("Accept", "text/html").call().map_err(geen_internet)?;
            if r.status().as_u16() >= 300 {
                basis::fout("Pally link page", r.status());
                return Err(fout_tekst(r.status().as_u16()));
            }
            r.body_mut().with_config().limit(2 * 1024 * 1024).read_to_string().map_err(geen_internet)?
        };
        let sessie = regex::Regex::new(r#"const session="([^"]+)""#).unwrap().captures(&pagina_tekst).map(|c| c[1].to_string());
        let pally_code = regex::Regex::new(r"PALLY-[A-Z0-9]{4,12}").unwrap().find(&pagina_tekst).map(|m| m.as_str().to_string());
        let (Some(sessie), Some(pally_code)) = (sessie, pally_code) else {
            basis::fout("Pally link page", basis::kort(&pagina_tekst, 300));
            return Err(t("Pally gaf geen koppelcode. Probeer het later nog eens.", "Pally did not give a link code. Please try again later."));
        };
        basis::schrijf("Linking: Pally gave a link code (the code itself is not in the log); waiting until Pally has it.");
        toon_code(&pally_code);
        let status_url = format!("{}/mcp/oauth/authorize/status?session={}", BASIS, url_enc(&sessie));
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(t("Gestopt met koppelen.", "Linking stopped."));
            }
            if Instant::now() > grens {
                return Err(t("Het duurde langer dan 15 minuten. Kies nog een keer Koppelen.", "It took longer than 15 minutes. Choose Link again."));
            }
            std::thread::sleep(Duration::from_secs(2));
            let antw = match agent().get(&status_url).header("Accept", "application/json").call() {
                Ok(mut r) => r.body_mut().read_to_string().unwrap_or_default(),
                Err(_) => continue,
            };
            let v: Value = serde_json::from_str(&antw).unwrap_or(Value::Null);
            match v["status"].as_str().unwrap_or("") {
                "completed" => {
                    let terug = v["redirect_url"].as_str().unwrap_or("").to_string();
                    let q = terug.split_once('?').map(|x| x.1).unwrap_or("");
                    let mut st = String::new();
                    for paar in q.split('&') {
                        if let Some((a, b)) = paar.split_once('=') {
                            match a {
                                "code" => code = url_dec(b),
                                "state" => st = url_dec(b),
                                "error" => return Err(t("Pally gaf geen toestemming.", "Pally didn't give permission.")),
                                _ => {}
                            }
                        }
                    }
                    if code.is_empty() || st != staat {
                        basis::fout("Pally linking", "no code or wrong state in redirect_url");
                        return Err(t("Pally stuurde een onbekend antwoord. Kies nog een keer Koppelen.", "Pally sent an unknown answer. Choose Link again."));
                    }
                    basis::schrijf("Linking: Pally received the code.");
                    break 'buiten;
                }
                "expired" => {
                    basis::schrijf("Linking: the code expired (Pally did not get it within 10 minutes); a new one is coming.");
                    continue 'buiten;
                }
                "pending" => {}
                ander => basis::schrijf(&format!("Linking: unknown status from Pally: {}", basis::kort(ander, 60))),
            }
        }
    }
    drop(luisteraar);

    // 4. Exchange the code for the key
    let mut k = Koppeling { client_id: client_id.clone(), redirect_uri: redirect.clone(), ..Default::default() };
    haal_sleutel(
        &format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}&resource={}",
            url_enc(&code),
            url_enc(&redirect),
            url_enc(&client_id),
            verifier,
            url_enc(MCP)
        ),
        &mut k,
    )?;
    *SESSIE.lock().unwrap() = None;
    basis::schrijf("Linked with Pally.");
    Ok(t(
        "Gelukt: Pally Bediening is gekoppeld met Pally. Typ je vraag in het vak Bericht aan Pally en druk op Enter.",
        "Done: Pally Bediening is linked to Pally. Type your question in the Message to Pally box and press Enter.",
    ))
}

fn haal_sleutel(formulier: &str, k: &mut Koppeling) -> Result<(), String> {
    let antw = post(&format!("{}/mcp/oauth/token", BASIS), formulier, "application/x-www-form-urlencoded")?;
    let d: Value = serde_json::from_str(&antw).map_err(|e| e.to_string())?;
    k.access_token = d["access_token"].as_str().ok_or_else(|| t("Pally gaf geen sleutel terug.", "Pally didn't return a key."))?.to_string();
    if let Some(r) = d["refresh_token"].as_str() {
        k.refresh_token = r.to_string();
    }
    let sec = d["expires_in"].as_i64().unwrap_or(3600);
    k.verloopt = nu() + sec - 60;
    bewaar(k);
    Ok(())
}

fn vernieuw(k: &mut Koppeling) -> bool {
    if k.refresh_token.is_empty() {
        return false;
    }
    let f = format!("grant_type=refresh_token&refresh_token={}&client_id={}&resource={}", url_enc(&k.refresh_token), url_enc(&k.client_id), url_enc(MCP));
    match haal_sleutel(&f, k) {
        Ok(()) => true,
        Err(e) => {
            basis::fout("refreshing Pally key", e);
            false
        }
    }
}

// ---------------------------------------------------------------- MCP

static SESSIE: Mutex<Option<String>> = Mutex::new(None);
static VOLG: AtomicU64 = AtomicU64::new(0);

enum McpFout {
    GeenToegang,
    SessieWeg,
    Anders(String),
}

/// From an event stream: all data blocks, each on its own line.
fn uit_stroom(tekst: &str) -> Vec<String> {
    let mut uit = vec![];
    let mut data = String::new();
    for regel in tekst.replace('\r', "").split('\n') {
        if let Some(d) = regel.strip_prefix("data:") {
            data.push_str(d.trim_start());
        } else if regel.is_empty() && !data.is_empty() {
            uit.push(std::mem::take(&mut data));
        }
    }
    if !data.is_empty() {
        uit.push(data);
    }
    uit
}

fn post_mcp(k: &Koppeling, inhoud: &str) -> Result<Vec<String>, McpFout> {
    let sessie = SESSIE.lock().unwrap().clone();
    let mut req = agent()
        .post(MCP)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("Authorization", &format!("Bearer {}", k.access_token))
        .header("MCP-Protocol-Version", PROTOCOL);
    if let Some(s) = &sessie {
        req = req.header("Mcp-Session-Id", s);
    }
    let mut r = req.send(inhoud).map_err(|e| McpFout::Anders(geen_internet(e)))?;
    let code = r.status().as_u16();
    if code == 401 {
        return Err(McpFout::GeenToegang);
    }
    if code == 404 && sessie.is_some() {
        return Err(McpFout::SessieWeg);
    }
    if let Some(s) = r.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        *SESSIE.lock().unwrap() = Some(s.to_string());
    }
    let soort = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let tekst = r.body_mut().with_config().limit(50 * 1024 * 1024).read_to_string().unwrap_or_default();
    if code >= 300 {
        return Err(McpFout::Anders(fout_tekst(code)));
    }
    if soort.starts_with("text/event-stream") {
        Ok(uit_stroom(&tekst))
    } else {
        Ok(vec![tekst])
    }
}

fn verzoek(k: &mut Koppeling, methode: &str, params: Option<Value>, melding: bool, opnieuw: bool) -> Result<Value, McpFout> {
    if nu() > k.verloopt {
        vernieuw(k);
    }
    let mut inhoud = json!({"jsonrpc": "2.0", "method": methode});
    if let Some(p) = &params {
        inhoud["params"] = p.clone();
    }
    let id = VOLG.fetch_add(1, Ordering::SeqCst) + 1;
    if !melding {
        inhoud["id"] = json!(id);
    }
    let stukken = match post_mcp(k, &inhoud.to_string()) {
        Ok(s) => s,
        Err(McpFout::GeenToegang) if opnieuw && vernieuw(k) => return verzoek(k, methode, params, melding, false),
        Err(McpFout::SessieWeg) if opnieuw => {
            *SESSIE.lock().unwrap() = None;
            begin(k)?;
            return verzoek(k, methode, params, melding, false);
        }
        Err(McpFout::SessieWeg) => return Err(McpFout::Anders(t("De verbinding met Pally viel weg. Probeer het nog een keer.", "The connection with Pally was lost. Please try again."))),
        Err(e) => return Err(e),
    };
    if melding {
        return Ok(Value::Null);
    }
    for stuk in stukken {
        let Ok(d) = serde_json::from_str::<Value>(stuk.trim()) else { continue };
        if d["id"].as_u64() != Some(id) {
            continue;
        }
        if !d["error"].is_null() {
            return Err(McpFout::Anders({
                basis::fout("Pally", d["error"]["message"].as_str().unwrap_or(""));
                t("Pally kon de vraag niet verwerken. Probeer het nog een keer.", "Pally could not handle the request. Please try again.")
            }));
        }
        return Ok(d["result"].clone());
    }
    Err(McpFout::Anders(t("Pally gaf een antwoord dat ik niet begrijp.", "Pally gave an answer I don't understand.")))
}

fn begin(k: &mut Koppeling) -> Result<(), McpFout> {
    let p = json!({
        "protocolVersion": PROTOCOL,
        "capabilities": {},
        "clientInfo": {"name": basis::NAAM, "version": basis::VERSIE}
    });
    verzoek(k, "initialize", Some(p), false, true)?;
    verzoek(k, "notifications/initialized", None, true, true)?;
    Ok(())
}

/// The names of Pally's tools (and their input) are asked from the server: the new server (api.app.pally.com)
/// may name them differently from the old one (message_pally with text, check_pally with turn_id).
#[derive(Clone)]
struct Namen {
    stuur: String,
    stuur_arg: String,
    check: String,
    check_arg: String,
}

static NAMEN: Mutex<Option<Namen>> = Mutex::new(None);

fn kies_arg(tool: &Value, voorkeur: &[&str], standaard: &str) -> String {
    let props = tool["inputSchema"]["properties"].as_object();
    let verplicht: Vec<String> = tool["inputSchema"]["required"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if let Some(p) = props {
        for v in voorkeur {
            if p.contains_key(*v) {
                return v.to_string();
            }
        }
        for v in voorkeur {
            if let Some(k) = p.keys().find(|k| k.to_lowercase().contains(v)) {
                return k.clone();
            }
        }
        if let Some(r) = verplicht.first() {
            return r.clone();
        }
        if let Some(k) = p.keys().next() {
            return k.clone();
        }
    }
    standaard.to_string()
}

fn namen(k: &mut Koppeling) -> Namen {
    if let Some(n) = NAMEN.lock().unwrap().clone() {
        return n;
    }
    let mut n = Namen { stuur: "message_pally".into(), stuur_arg: "text".into(), check: "check_pally".into(), check_arg: "turn_id".into() };
    if let Ok(r) = verzoek(k, "tools/list", Some(json!({})), false, true) {
        let tools: Vec<Value> = r["tools"].as_array().cloned().unwrap_or_default();
        let lijst: Vec<String> = tools.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect();
        basis::schrijf(&format!("Pally tools: {}", lijst.join(", ")));
        let zoek = |woorden: &[&str]| -> Option<&Value> {
            for w in woorden {
                if let Some(t) = tools.iter().find(|t| t["name"].as_str().map(|x| x.to_lowercase() == *w).unwrap_or(false)) {
                    return Some(t);
                }
            }
            for w in woorden {
                if let Some(t) = tools.iter().find(|t| t["name"].as_str().map(|x| x.to_lowercase().contains(w)).unwrap_or(false)) {
                    return Some(t);
                }
            }
            None
        };
        if let Some(t) = zoek(&["message_pally", "message", "send", "ask", "chat", "talk"]) {
            n.stuur = t["name"].as_str().unwrap_or("message_pally").to_string();
            n.stuur_arg = kies_arg(t, &["text", "message", "prompt", "content", "question"], "text");
        }
        if let Some(t) = zoek(&["check_pally", "check", "status", "poll", "result", "wait"]) {
            n.check = t["name"].as_str().unwrap_or("check_pally").to_string();
            n.check_arg = kies_arg(t, &["turn_id", "turn", "id"], "turn_id");
        }
        basis::schrijf(&format!("Pally: send with {}({}), fetch with {}({})", n.stuur, n.stuur_arg, n.check, n.check_arg));
    }
    *NAMEN.lock().unwrap() = Some(n.clone());
    n
}

pub struct Antwoord {
    pub klaar: bool,
    pub turn_id: Option<String>,
    pub tekst: String,
}

fn tool(k: &mut Koppeling, naam: &str, args: Value) -> Result<Antwoord, McpFout> {
    if SESSIE.lock().unwrap().is_none() {
        begin(k)?;
    }
    let r = verzoek(k, "tools/call", Some(json!({"name": naam, "arguments": args})), false, true)?;
    let mut tekst = String::new();
    if let Some(a) = r["content"].as_array() {
        for item in a {
            if let Some(s) = item["text"].as_str() {
                tekst.push_str(s);
            }
        }
    }
    if r["isError"].as_bool() == Some(true) {
        return Err(McpFout::Anders(format!("{}{}", t("Pally zegt: ", "Pally says: "), zonder_briefje(&tekst))));
    }
    let a = lees_antwoord(r.get("structuredContent"), &tekst);
    // [P08] Empty reply: log exactly what Pally sent (11 Dec 2026, to understand empty replies).
    if a.klaar && a.tekst.trim().is_empty() {
        basis::schrijf(&format!("Pally gave an empty reply ({}). What Pally sent: {}", naam, basis::kort(&r.to_string(), 1500)));
    }
    Ok(a)
}

/// Pally gives the reply in three ways (seen in Maatje on 4 Dec 2026):
/// 1. as structured data (structuredContent) with status, turn_id and reply;
/// 2. as JSON text with the same fields;
/// 3. as plain text, for example "Pally is still working. Call check_pally with turn_id <id>."
pub fn lees_antwoord(gestructureerd: Option<&Value>, tekst: &str) -> Antwoord {
    let mut pj = gestructureerd.filter(|v| !v["status"].is_null()).cloned();
    if pj.is_none() {
        pj = serde_json::from_str::<Value>(tekst).ok().filter(|v| !v["status"].is_null());
    }
    let Some(pj) = pj else {
        static BEZIG: OnceLock<regex::Regex> = OnceLock::new();
        let re = BEZIG.get_or_init(|| regex::Regex::new(r"(?is)still\s+working.*?(?:turn_id|turn|id)\W+([A-Za-z0-9_\-]+)").unwrap());
        if let Some(m) = re.captures(tekst) {
            return Antwoord { klaar: false, turn_id: Some(m[1].to_string()), tekst: String::new() };
        }
        return Antwoord { klaar: true, turn_id: None, tekst: zonder_briefje(tekst) };
    };
    let status = match &pj["status"] {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let mut tb = String::new();
    if let Some(r) = pj["reply"].as_str() {
        tb.push_str(r);
    }
    let mut eerste = true;
    if let Some(a) = pj["other_messages"].as_array() {
        for m in a {
            let s = match m {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => m["text"].as_str().or(m["reply"].as_str()).map(|s| s.to_string()),
                _ => None,
            };
            let Some(s) = s.filter(|s| !s.trim().is_empty()) else { continue };
            if eerste {
                tb.push_str(&t("\n\nAndere berichten van Pally:", "\n\nOther messages from Pally:"));
                eerste = false;
            }
            tb.push_str("\n- ");
            tb.push_str(&s);
        }
    }
    Antwoord { klaar: status != "working", turn_id: pj["turn_id"].as_str().map(|s| s.to_string()), tekst: zonder_briefje(&tb) }
}

/// Pally sometimes appends an English note for AI programs ("Relay note (not for display): ...").
pub fn zonder_briefje(tekst: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    // Without look-ahead (the regex crate does not support it): until a blank line, or until the end.
    let re = RE.get_or_init(|| regex::Regex::new(r"(?is)\s*Relay note\s*\(not for display\):.*?(\r?\n[ \t]*\r?\n|\z)").unwrap());
    re.replace_all(tekst, "\n\n").trim().to_string()
}

/// [P07] How many characters one part may be (Pally: 1 to 8000; room for a part header).
const DEEL_MAX: usize = 7000;

/// Split a long text into parts of at most DEEL_MAX characters, preferably at the end of a line. Never an empty part.
fn in_delen(tekst: &str) -> Vec<String> {
    let tekst = if tekst.trim().is_empty() { "(empty)" } else { tekst };
    if tekst.chars().count() <= 7900 {
        return vec![tekst.to_string()];
    }
    let mut delen = vec![];
    let mut huidig = String::new();
    let mut lengte = 0;
    for regel in tekst.split_inclusive('\n') {
        let mut regel = regel;
        let mut rl = regel.chars().count();
        // A line that is itself too long, in pieces.
        while rl > DEEL_MAX {
            if lengte > 0 {
                delen.push(std::mem::take(&mut huidig));
                lengte = 0;
            }
            let knip = regel.char_indices().nth(DEEL_MAX).map(|(i, _)| i).unwrap_or(regel.len());
            delen.push(regel[..knip].to_string());
            regel = &regel[knip..];
            rl = regel.chars().count();
        }
        if lengte + rl > DEEL_MAX && lengte > 0 {
            delen.push(std::mem::take(&mut huidig));
            lengte = 0;
        }
        huidig.push_str(regel);
        lengte += rl;
    }
    if !huidig.trim().is_empty() {
        delen.push(huidig);
    }
    delen.retain(|d| !d.trim().is_empty());
    delen
}

/// Send one message to Pally and wait for the reply (None = stopped).
fn een_bericht(k: &mut Koppeling, nm: &Namen, tekst: &str, stop: &AtomicBool, bezig: &dyn Fn(&str)) -> Result<Option<String>, McpFout> {
    let mut a = tool(k, &nm.stuur, json!({ nm.stuur_arg.clone(): tekst }))?;
    let begin = Instant::now();
    let mut gemeld = false;
    while !a.klaar {
        let Some(id) = a.turn_id.clone() else { break };
        for _ in 0..25 {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if !gemeld && begin.elapsed() > Duration::from_secs(20) {
            bezig(&t("Pally is nog bezig. Ik zeg het als het antwoord er is.", "Pally is still working on it. I'll tell you when the answer is in."));
            gemeld = true;
        }
        if begin.elapsed() > Duration::from_secs(600) {
            return Err(McpFout::Anders(t(
                "Pally heeft na 10 minuten nog geen antwoord. Misschien stuurt Pally het later in je Pally-chat.",
                "Pally still has no answer after 10 minutes. Pally may send it to your Pally chat later.",
            )));
        }
        a = tool(k, &nm.check, json!({ nm.check_arg.clone(): id }))?;
    }
    Ok(Some(a.tekst.trim().to_string()))
}

/// Pally itself.
pub struct Pally;

impl Bron for Pally {
    fn stuur(&self, tekst: &str, stop: &AtomicBool, bezig: &dyn Fn(&str)) -> Result<Option<String>, String> {
        let Some(mut k) = laad() else {
            return Err(t("Pally is nog niet gekoppeld. Kies in het menu Pally: Koppelen.", "Pally isn't linked yet. In the Pally menu, choose Link."));
        };
        let res = (|| -> Result<Option<String>, McpFout> {
            if SESSIE.lock().unwrap().is_none() {
                begin(&mut k)?;
            }
            let nm = namen(&mut k);
            // [P07] Pally accepts at most 8000 characters per message (11 Dec 2026). Longer: send in parts.
            let delen = in_delen(tekst);
            let n = delen.len();
            let mut laatste = None;
            for (i, deel) in delen.iter().enumerate() {
                let bericht = if n == 1 {
                    deel.clone()
                } else if i + 1 < n {
                    format!("[Pally Bediening] PART {} OF {} of one long message. Do not act on it yet and do not message the user. Reply with just: OK\n\n{}", i + 1, n, deel)
                } else {
                    format!("[Pally Bediening] PART {} OF {} (the last part). The earlier parts are in my previous messages. Now handle the whole message.\n\n{}", n, n, deel)
                };
                if n > 1 {
                    basis::schrijf(&format!("Long message: part {} of {} to Pally.", i + 1, n));
                }
                match een_bericht(&mut k, &nm, &bericht, stop, bezig)? {
                    None => return Ok(None),
                    Some(a) => laatste = Some(a),
                }
            }
            Ok(laatste)
        })();
        match res {
            Ok(x) => Ok(x),
            Err(McpFout::GeenToegang) => {
                ontkoppel();
                Err(t("Pally geeft dit programma geen toegang meer. Kies in het menu Pally: Koppelen.", "Pally no longer gives this program access. In the Pally menu, choose Link."))
            }
            Err(McpFout::SessieWeg) => Err(t("De verbinding met Pally viel weg. Probeer het nog een keer.", "The connection with Pally was lost. Please try again.")),
            Err(McpFout::Anders(s)) => Err(s),
        }
    }
}

#[cfg(test)]
mod proef {
    use super::*;
    #[test]
    fn briefje() {
        assert_eq!(zonder_briefje("Hallo.\n\nRelay note (not for display): pass it on.\n\nDoei"), "Hallo.\n\nDoei");
        assert_eq!(zonder_briefje("Hallo. Relay note (not for display): x"), "Hallo.");
        let a = lees_antwoord(None, "Pally is still working. Call check_pally with turn_id abc-12.");
        assert!(!a.klaar);
        assert_eq!(a.turn_id.as_deref(), Some("abc-12"));
        let a = lees_antwoord(None, r#"{"status":"done","reply":"Hoi","other_messages":["x"]}"#);
        assert!(a.klaar && a.tekst.starts_with("Hoi"));
        assert_eq!(url_dec("a%20b+c"), "a b c");
    }

    #[test]
    fn delen() {
        assert_eq!(in_delen("kort"), vec!["kort".to_string()]);
        assert_eq!(in_delen("  "), vec!["(empty)".to_string()]);
        let lang: String = (0..600).map(|i| format!("regel {} met wat tekst erin é\n", i)).collect();
        let d = in_delen(&lang);
        assert!(d.len() > 1);
        assert!(d.iter().all(|x| x.chars().count() <= DEEL_MAX && !x.trim().is_empty()));
        assert_eq!(d.concat(), lang);
        let een_regel = "é".repeat(20000);
        let d = in_delen(&een_regel);
        assert!(d.iter().all(|x| x.chars().count() <= DEEL_MAX));
        assert_eq!(d.concat(), een_regel);
    }
}
