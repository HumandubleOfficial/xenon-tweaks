# Xenon Tweaks design

**Goal:** highest FPS and lowest input delay in Fortnite, from one small native Rust exe.

**Approach:** egui (pure Rust, no browser engine). Rejected: Tauri (HTML front end), Slint (second UI language).

**Drawing:** the `raster` crate draws egui's triangles on the processor, and Windows copies the picture to the window. Loading an OpenGL driver took most of the launch time and most of the memory. A test compares every page style with egui's own GPU renderer.

**How it works**
- Every setting is a `Target` (registry value, INI key, power plan, hidden power plan value, scheduled task, refresh rate, NVIDIA driver profile) with one read and one write path.
- A tweak is data: a list of choices, each a list of `Target = value`.
- The original value of a target is saved to `%APPDATA%\XenonTweaks\backup.json` before its first change. Restore writes it back, or deletes it if it did not exist.
- The app runs without admin rights. Machine-wide values go through a short-lived elevated copy that only accepts targets in the catalog.

**Rules**
- Never edit the Fortnite config while Fortnite runs.
- Never touch game files, game memory or anti-cheat.
- No preset turns off a Windows security feature. Memory Integrity is a separate switch with a warning that must be confirmed.
- A tweak with a real downside carries a warning, needs a second click, and is in no preset.
- Settings that Windows guards with its UCPD driver, such as Widgets, are not offered on PCs that run it. The driver is not worked around.
- Windows Security is never weakened. The one tweak that touches it only slows down scheduled scans, needs a second click and is in no preset.
- "Turn off all" on the startup list skips scheduled tasks, because people write those themselves.
- Animation runs only while something changes, so an idle window uses no processor time. It is off when Windows animations are off.
- The logo is one shape in `src/logo.rs`. After changing it, run `cargo test make_icon -- --ignored` to update the exe icon.
- Edge is removed with its own uninstaller, never by deleting files. Two markers that unlock it are added for the run and taken away after. Another working browser must be the default first. WebView2 and the user's Edge data stay.
- Removing Game Bar also stops games from asking for it. Those settings are backed up. Processors that need Game Bar to pick the fast cores do not offer it.
- Apps can only be removed if they are on the list in `src/bloat.rs`. The Store, Windows Security, sign-in, Start and other parts of Windows are not on it.
- Removing an app cannot be undone by Restore, so it needs a second click and no preset does it.
- Services, scheduled tasks and hidden power values are only written when Windows already has them.
- Keys that depend on the Fortnite version are only written when the config already contains them.
- Every tweak states what it does and how much to expect. Popular tweaks without evidence are marked "Gain unproven".

**Look**
- One bold element: the solid colour panel on Home with a board of every tweak. A cell is as wide as its impact. Bright means on, half-bright means the chosen preset would turn it on.
- Everything else is quiet: plain text navigation and ruled lists. No cards, glows, gradients or icons.
- Two families that ship with Windows: Bahnschrift Condensed for figures and headings, Segoe UI for text. No font is embedded.
- Crimson is the default colour and blue the option, each with a dark and a light palette. A test holds all text at a contrast of 4.5 or more.
- Motion answers an action: cells flip in a wave, numbers roll, colours cross-fade, bars glide. It stops when "Animation effects" is off in Windows.

## Updates

- `latest.json` is a file of each GitHub release, so the app finds it at `releases/latest/download/latest.json`. It holds the version, the address and checksum of the exe, and a signature over version and checksum.
- The signature matters because the app can write as admin: someone who takes over the GitHub account still cannot push a program to every user. Covering the version stops an old release from being offered as new.
- The private key is a Windows key named "XenonTweaks update key" in the developer's account. The public half is `assets/update-key.bin`. Without the private key no installed copy accepts an update, and people have to download the app again, so keep a backup of it.
- A running exe can be renamed but not overwritten. The app renames itself to `.old`, puts the new exe in its place and starts it. If that fails, the old one goes back. The next start deletes `.old`.

## Other PCs

- Tweaks for things only Windows 11 has are hidden on Windows 10 (`WINDOWS_11` in `src/tweaks.rs`).
- On screens too small for 880 by 600 the whole window is drawn smaller.
- People without admin rights type another account's password, and the elevated copy then runs in that account. It gets the ID of the user who asked, and writes to that user's registry.

## Website

- `site/` is plain HTML, CSS and JavaScript and goes online on every push to `main` that changes it. Its demo only remembers clicks. It changes nothing on the visitor's PC.
- `site/tweaks.json` comes from the app's catalog for the example PC of the tests. Names that hold IDs of the developer's own cards are replaced, and current values are left out.
- The page shows no frame rates and no savings, because none have been measured. The picture of the Benchmark page has no recordings for the same reason.
- The Defender warning stands in `docs/DEFENDER.md`, `README.md`, `site/index.html` and the release notes. Change all four together.
- Xenon is the company and Xenon Tweaks one of its products, so the logo always carries the word "Tweaks".
- The 3D logo (`site/scene.js`) is plain WebGL with the outline of `src/logo.rs`. It draws only while it is on screen, lowers its resolution on slow PCs, and falls back to the flat logo without WebGL.
- The site keeps still when the system asks for less motion. Tweakers often turn Windows animations off, so a button starts them anyway.
