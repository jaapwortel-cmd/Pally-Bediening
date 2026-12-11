# Changes in Pally Bediening

## Version 0.0.0.4 (11 December 2026), test version

- New: make a short link to a file or folder in your Dropbox. For example, ask through WhatsApp: find the file report.pdf and send Marie a link. Pally Bediening finds the file, lets the Dropbox app make a link, makes it shorter with TinyURL and gives it to Pally. Anyone with the link can open the file.
- The privacy statement now also mentions TinyURL.
- For developers: code comments, README, CLAUDE.md and the build workflow are now in English. The program itself stays Dutch and English as before.
- WhatsApp: new choice "Safe: look and open" (no typing or deleting from a distance).
- Short Dropbox link: the clipboard is no longer cleared first; your old text is kept for screen readers.
- More robust: clipboard contents are not logged; a search with too many stars no longer hangs; a poisoned lock in the code is recovered.
- Manual, changelog and privacy are now Markdown (`.md`). The README explains the project. In the program you still hear plain text (no "#" characters).

## Version 0.0.0.3 (11 December 2026), test version

- Requests through WhatsApp: if Pally goes quiet in the middle of a task, the program asks Pally up to three times to continue.
- If a task does not fully work, the program tells Pally honestly which steps failed, so Pally does not say it worked.
- The program now also finds windows that belong to another window, such as Save As in Notepad.
- The program asks Pally more clearly to send the result in WhatsApp.
- The log now shows what Pally sends back when the answer is empty.

## Version 0.0.0.2 (11 December 2026), test version

- Pally now only uses the new address (api.app.pally.com). Linking works again.
- Requests through WhatsApp and questions on the computer work again: Pally now accepts at most 8,000 characters per message. The program now sends a longer message in parts.

## Version 0.0.0.1 (December 2026), test version

- Completely rebuilt in Rust: faster and without extra components.
- Talk with Pally on your computer, entirely with the keyboard; answers are read aloud.
- Pally can operate your computer: programs, windows, keys, typing, clicking, menus, files and folders, external disks and cloud services (Dropbox, pCloud, OneDrive, Google Drive, iCloud, Box, MEGA).
- Word, Excel, PDF, text and RTF: create, read, write and save.
- GoldWave: new, record, stop, open, select to the thousandth of a second, copy, paste into a new file, save under a name, and all effects through the menu.
- GoldWave mixing: mix with Control M (at a time and volume), crossfade, paste at the beginning or end, insert silence, fade in and fade out, volume, normalize, cue points and merging files. Also a whole folder of songs and jingles in a row.
- GoldWave: mixing with Control M lands at the finish marker (the cursor), not at the start of the file. If that fails, the program mixes nothing and says why.
- GoldWave: mix a whole numbered series (01, 02, 03 ...) in one go, exactly one after another without gaps or overlap, starting at the cursor.
- GoldWave: after mixing, the big file is always saved as WAV.
- Linking with Pally: a window with the link code, digits and letters spoken separately, and choosing Link a second time no longer makes the code invalid.
- Pally: the program now uses the right Pally address (api.app.pally.com).
- Help menu: View log and Send the log to the maker.
- Teaching and repeating (menu Teach, Control Alt K): the program watches how you do something and then repeats it fast. Take mistakes out with Control Alt Backspace, by saying "mistake", or afterwards in the list. Passwords are never remembered.
- Everything from Desktop Commander: processes, editing files, searching in files.
- Through WhatsApp: Pally first repeats what it understood; only after your yes does your computer do it.
- Start with Windows as administrator.
- Work on the sign-in screen and after a restart (a Windows service); without a Windows password the program just presses Enter.
- Colours (light, dark, yellow on black, like Windows), letter size, Dutch and English.
- Security: text on your computer is never an instruction for Pally; Pally cannot answer Windows administrator questions (unless you turn that on); clear messages without error codes.
- Read the text on the screen aloud (also in pictures), USB sticks and external drives by name.
- Undo, planned requests and reminders, sounds, waking up a computer, sharing files through the cloud, letting someone help.
- With the mouse: balloons in the conversation and a right-click menu.
- Checks for updates itself, and checks that an update really comes from the maker.
- Alt+F4 asks: exit (Yes), run in the background (No) or do nothing (Cancel).
- Linking with Pally without a browser: the program reads the link code aloud and puts it on the clipboard; you send it to Pally in WhatsApp. An expired code is replaced by itself.
- The error during installation ("Cannot focus a disabled or invisible window") is fixed.
- MCP: Claude Desktop, Claude Code and other AI programs can operate the computer through Pally Bediening (with permission for changes). Pally can use other MCP servers itself (mcp.json).
- A list of what happened after a task with more steps.
- Emergency stop Ctrl+Alt+Escape: stops everything at once, also Claude and requests through WhatsApp.
- If a request through WhatsApp or a planned request fails, Pally tells you in WhatsApp, with the reason.
- A tour at the first start (also in the Help menu).
- Installing is simpler: all choices (desktop, Start menu, start after installing) are check boxes on one screen, the focus is on Install right away, and there is no finish screen anymore.
- Smoother: you can type a question while the program checks WhatsApp, and the status line is no longer read again and again.
- The program always starts maximized, also with Windows and when you bring it back with Ctrl+Alt+P.
