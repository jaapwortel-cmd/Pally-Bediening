# Pally Bediening

Accessible Windows program (Rust) by Jaap Wortel: talk with Pally (MCP from pally.com) and let Pally operate the computer.
For everyone (not only Jaap). Works with JAWS, NVDA and Narrator, fully with the keyboard, and also with the mouse.

## Talking with Jaap

- Dutch, simple language, "je" and "jij". Jaap is blind: short step-by-step explanations, no visual references. Jaap does not write code.
- When the user asks for English, answer in English. The program UI stays bilingual via `t("nl", "en")`.

## Agreements

- Version is in `src/basis.rs` (VERSIE), `app.manifest` and `Cargo.toml`. Currently 0.0.0.4 (Jaap approved on 11 Dec 2026). Do NOT bump until Jaap says so.
- Jaap is not distributing the program yet: he tests it himself first.
- On every change: update `Handleiding.md`, `Manual-English.md`, `Wijzigingen.md`, `Changelog-English.md` (both languages).
  New user-facing strings in code always with `t("nl", "en")`. No error codes or the word "error" in user messages: plain language (technical detail goes to the log).
  In-app Help shows Markdown as plain text via `basis::md_naar_tekst` (no "#" spoken by the screen reader).
- Log: never keys, passwords or typed text. The Windows password never goes to Pally or WhatsApp.
- No Edge/WebView2; browser = Firefox. Never bypass Defender or Windows security prompts.
- Save build minutes: batch changes, one push. No PR unless Jaap asks (or the current task explicitly requests a PR for review).
- Code signing (see CLAUDE.md of Jaap's other programs): key from Dropbox `/Certificaat Jaap Wortel`, never on GitHub.
  Flow: push -> build puts unsigned `PallyBediening.exe` on `exe-builds`; sign that exe with osslsigncode,
  put it back on `exe-builds`, then Run workflow with `inpakken: true` (builds nothing, checks the fingerprint, makes the installer);
  then sign the installer too and put it on `exe-builds`.
  Dropbox download links (*.dl.dropboxusercontent.com) are blocked in the cloud. Jaap (7 Dec 2026): the key may
  then be read with the Dropbox tool `fetch`, put in the scratchpad, and deleted right after signing.

## Build and test

- Here: `cargo build --target x86_64-pc-windows-gnu --release` (mingw). Wine 9 crashes here ("free(): invalid pointer"): cannot
  start locally. Testing happens in the build workflow (`--zelftest <file>`, trial start, tools/Toegankelijkheid.ps1) and with Jaap.
- `target/` is in .gitignore (an rlib is > 100 MB; never commit it).
- Packages: windows 0.58, ureq 3 (rustls, ring), serde_json, chrono, zip, regex, ring, base64, embed-resource 2.
  windows features: for WinVerifyTrust + WTHelper* also Win32_Security_Cryptography_Catalog and _Sip; OCR via
  Media_Ocr + Graphics_Imaging + Storage_Streams (DataWriter -> SoftwareBitmap::CreateCopyWithAlphaFromBuffer).
  DRAWITEMSTRUCT/MEASUREITEMSTRUCT/ODS_SELECTED are in Win32::UI::Controls.

## How it works

- `pally.rs`: MCP (Streamable HTTP), OAuth 2.1 + PKCE, key with DPAPI in pally.dat. Pally replies with
  `<computer>{json}</computer>` blocks; the program runs them (computer.rs, documenten.rs, commander.rs, extra.rs) and reports back.
- WhatsApp: every minute check_pally. Commands only after confirmation (`<task confirmed="yes">`); without confirmation the
  program asks Pally to repeat first and ask "is that right?".
- `dienst.rs`: Windows service PallyBediening (SYSTEM, Program Files + ProgramData with icacls) starts `--beveiligd` on
  winsta0\winlogon; named pipe with SDDL, only the same exe (SHA-256). On the sign-in screen only a few actions (OP_INLOGSCHERM).
  Without a Windows password: Enter only. Admin prompts (consent.exe) only if the setting `beheerdersvragen` is on.
- `beheer.rs`: task "Pally Bediening" (HighestAvailable) to start as administrator; `--verwijder-alles` on uninstall.
- `bijwerken.rs`: UPDATE_ADRES = Jaap's Dropbox folder "/Updates van mijn programma's/Pally Bediening Update" (link given 7 Dec 2026; do not copy or rename the folder). Contains PallyBediening.exe (signed), versie.txt, Wijzigingen.txt, Changelog-English.txt (update package still uses those .txt names on Dropbox; the repo docs for the app/installer are the `.md` files).
  Update only if WinVerifyTrust succeeds and the signer's SHA1 is Jaap's.
- `hoofd.rs`: main window, owner-drawn chat bubbles (LBS_OWNERDRAWVARIABLE + LBS_HASSTRINGS, the screen reader reads the text),
  context menu, status as live region, Alt+F4 = Yes/No/Cancel, Ctrl+Alt+P.

- `mcp.rs`: `--mcp` = MCP server over stdio for Claude Desktop/Code (every Action is a tool, except mcp_*; Yes/No on changes,
  setting mcptoestemming). Client: mcp.json in eigen_map, actions mcp_list_tools/mcp_call (stdio or url without login). Own JSON-RPC, no rmcp.
- Linking with Pally (7 Dec 2026): the authorize page shows a code PALLY-XXXXXX that the user sends in their Pally chat (WhatsApp);
  the page polls /mcp/oauth/authorize/status?session=... ({status: pending|completed|expired, redirect_url}). The program does that itself
  without a browser (session and code from the HTML with regex).
- Address (Jaap, 7 Dec 2026): https://api.app.pally.com/mcp (scope "pally", client_id mcc_...), NOT agent.pally.com anymore.
  Tool names are fetched with tools/list (Namen in pally.rs; fallback message_pally/text and check_pally/turn_id) and logged.
  api.app.pally.com, app.pally.com and agent.pally.com are in the cloud network settings.

- `voordoen.rs` [V01-V06] (Jaap, 7 Dec 2026): watch with WH_KEYBOARD_LL (only after Ctrl+Alt+K / "kijk mee" / action watch_user),
  steps {window}/{keys,times}/{text}/{password}; mistakes: Ctrl+Alt+Backspace, "foutje" (typed or via Pally), list afterwards;
  Backspace and Ctrl+Z clean up themselves. Encrypted in voorgedaan.dat. Replay: repeat_shown (with replace), wait per window (max 15 s).
  Password fields (ES_PASSWORD or UIA IsPassword) are never stored. Keyboard hook may alert virus scanners: do not bypass Defender.

## Status

- 7 Dec 2026: 0.0.0.1 compiles; first GitHub build. The repo stays PUBLIC (Jaap, 7 Dec 2026): a public repo builds for free,
  a private repo costs build minutes. So no secrets in the repo (key, passwords, the message to Pally).
  The message to Pally's makers (permission) is local, not in the repo.
