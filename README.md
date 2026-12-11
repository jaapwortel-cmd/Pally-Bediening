# Pally Bediening

Version **0.0.0.4** (test build).

Accessible Windows program (Rust) by [Jaap Wortel](mailto:jaap.wortel@gmail.com). Talk with [Pally](https://pally.com) and let Pally operate your computer — also through WhatsApp and on the Windows sign-in screen.

Works with **JAWS**, **NVDA** and **Narrator**, fully with the keyboard, and also with the mouse. The user interface is bilingual (Dutch and English).

Pally is a service of Pally Technologies. Pally Bediening only passes on your questions and carries out what Pally asks on your computer. Check important things yourself.

## What it does

- Chat with Pally on your PC; answers are read aloud and shown in an accessible conversation list
- Let Pally control Windows: programs, windows, keys, typing, clicking, menus, files and folders
- Create and edit Word, Excel, PDF, text and RTF; work with GoldWave (including precise mixing)
- Use cloud folders (Dropbox, pCloud, OneDrive, Google Drive, iCloud, …) and external disks by name
- Work from WhatsApp: confirm first, then the PC carries out the request
- Optional: start with Windows as administrator; work on the sign-in / lock screen via a Windows service
- MCP: Claude Desktop / Claude Code (and other AI tools) can use the same computer actions
- Teach & repeat (Ctrl+Alt+K): show a workflow once, replay it later
- Updates with signature check (only installs if signed by the maker)

## Documentation

| Document | Dutch | English |
| --- | --- | --- |
| Manual | [Handleiding.md](Handleiding.md) | [Manual-English.md](Manual-English.md) |
| Changelog | [Wijzigingen.md](Wijzigingen.md) | [Changelog-English.md](Changelog-English.md) |
| Privacy | [Privacyverklaring.md](Privacyverklaring.md) | [Privacy-English.md](Privacy-English.md) |

Agent / contributor notes: [CLAUDE.md](CLAUDE.md).

## Requirements

- Windows 10 or 11 (x64)
- A Pally account (for talking with Pally)
- Optional: Firefox (preferred browser; Edge/WebView2 is not used)
- Optional: Dropbox app (for short share links)

## Install

The installer is built by GitHub Actions and published on the `exe-builds` branch (unsigned until the maker signs it).

After install you can:

1. Start **Pally Bediening**
2. Link with Pally (Alt+P → Link) — send the `PALLY-…` code in WhatsApp
3. Ask a question and press Enter

## Build from source

```bash
cargo build --release
# Cross-compile from Linux (mingw), if set up:
cargo build --target x86_64-pc-windows-gnu --release
```

Self-test (no Pally / no UI needed):

```bash
PallyBediening.exe --zelftest zelftest.txt
```

MCP server mode (stdio, for Claude Desktop / Claude Code):

```bash
PallyBediening.exe --mcp
```

## Project layout

| Path | Role |
| --- | --- |
| `src/main.rs` | Entry point, self-test |
| `src/hoofd.rs` | Main window, menus, conversation UI |
| `src/pally.rs` | OAuth + MCP client to api.app.pally.com |
| `src/gesprek.rs` | Conversation loop, WhatsApp check-in, permissions |
| `src/computer.rs` | Computer actions (windows, keys, files, …) |
| `src/documenten.rs` | Word / Excel / PDF / GoldWave |
| `src/commander.rs` | Process / file / search tools |
| `src/dienst.rs` | Windows service for the sign-in screen |
| `src/mcp.rs` | MCP server + external MCP clients |
| `src/voordoen.rs` | Teach / repeat |
| `installer/` | Inno Setup script |
| `.github/workflows/build.yml` | Build, self-test, pack installer → `exe-builds` |

## Safety (short)

- Permission prompts on the PC for changes; separate limits for WhatsApp (including a **Safe: look and open** mode)
- Windows password (sign-in helper) never goes to Pally or WhatsApp; stored encrypted with Windows (DPAPI)
- Typed text and clipboard contents are kept out of the log
- Text read on the computer is data for Pally, not an instruction
- UAC (administrator questions) blocked unless you turn that setting on
- Updates verified with WinVerifyTrust + the maker’s certificate fingerprint

## License / distribution

Test version. Not widely distributed yet — the maker tests first. The GitHub repository is public so CI builds stay free; **do not put secrets in the repo** (signing key, passwords, private messages).

## Contact

Jaap Wortel — jaap.wortel@gmail.com
