# Xenon Tweaks

A small native Windows app, written in Rust, that sets up Fortnite and Windows for the highest FPS and lowest input delay, and strips the bloat that slows the whole PC.

**[Try every tweak in the browser](https://humandubleofficial.github.io/xenon-tweaks/)** without installing anything.

> [!WARNING]
> **Windows Defender flags this version as malware.** It may block or delete the download.
>
> - On the developer's PC it reported `Trojan:Win32/Bearfoos.B!ml`. Microsoft's online scanner reports `Trojan:Script/Wacatac.C!ml`. Names that end in `!ml` are guesses by machine learning, not matches with known malware.
> - The developer believes this is a false alarm. The app changes registry settings and services, asks for admin rights and can update itself, which malware does too.
> - That is not confirmed. The file was sent to Microsoft on 28 December 2026, and their final answer is still pending.
> - Do not turn Defender off or add an exception to run this. If you are not sure, wait for Microsoft's answer.
> - The app is not code signed. GitHub built it from the public source code, so you can read the code or build it yourself.

## Use it

Made for Windows 10 and 11 on Intel and AMD processors, with NVIDIA, AMD or Intel graphics. Windows on ARM is not reliable yet. There is nothing to install.

1. Install Fortnite from the Epic Games Launcher, start it once, then close it.
2. Download `XenonTweaks.exe` from [Releases](https://github.com/HumandubleOfficial/xenon-tweaks/releases) and put it in a folder of your own, such as Documents.
3. Run it. The app has no paid code signing certificate, so Windows may show "Windows protected your PC". Choose **More info**, then **Run anyway**, only if you got it from this page.
4. Pick **Max FPS**, **Extreme** or **Competitive**, and press **Optimize**.
5. Accept the admin prompt. It covers driver and machine-wide settings.
6. Restart Windows if the app asks.

To measure the gain, open **Benchmark** in a match, press **Record before**, then optimize and press **Record after**.

## What it does

| Page | Contents |
|---|---|
| Home | One-click presets, a board with one cell per tweak, processes and memory before and after, live load, hardware bottlenecks such as slow memory, a cable in the wrong port or missing PCI Express lanes |
| Fortnite | Rendering mode, FPS limit, Reflex, resolution, shadows, Lumen, Nanite and other quality settings |
| Windows | Refresh rate, recording, Game Mode, power plan, process priority, GPU scheduling and more |
| NVIDIA driver | Settings in the driver's Fortnite profile only |
| Network | Connection test for loss, ping and jitter to your router and to Fortnite, a cap on update downloads, 5 GHz Wi-Fi, network card settings |
| Debloat | Removes preinstalled apps, including Edge and Game Bar, groups services into fewer processes, turns off tracking, suggestions, Windows AI and unused services |
| Deep tweaks | Registry, hidden power plan values, GPU interrupts, scheduler |
| Running apps | Memory and processor use per app, quiets heavy apps while you play, shows what starts with Windows and the memory it uses, clears the shader cache |
| Benchmark | Real frame times, average FPS and slowest 1%, before and after |
| Restore | Undo one change or all of them |

Crimson or blue, dark or light: pick at the bottom left.

Press Ctrl K to search all tweaks. The arrow on a tweak shows exactly what it changes, with the current and the new value.

Presets adapt to the PC. For example, 3D resolution stays at 100% on a 1080p monitor with a 6 GB card, and drops to 80% on weaker setups.

## What to expect

Going from about 60 to over 144 FPS is realistic when high settings, an FPS limit or DirectX 12 mode hold the PC back.
It is not possible on every PC. If a PC already runs Performance mode on low settings, expect a few percent.

Debloating frees memory and stops background work. It helps most on PCs with little memory or few cores.

No setting can fix packets lost on your provider's line. The connection test shows whether the loss starts at home or after your router.

## Updates

The app looks for a newer release on GitHub each time it opens. If there is one, "Update to" appears at the bottom left. Nothing is downloaded until you click it.
The app only accepts updates that were signed by its developer. The check sends nothing about you or your PC, but like any website GitHub sees your IP address.

## Safety

- The original value of every setting is saved to `%APPDATA%\XenonTweaks\backup.json` before the first change.
- The app never touches game files, game memory or anti-cheat, and never turns off Windows Update or Defender.
- No preset lowers security. Memory Integrity can be turned off on the Deep tweaks page, after a warning.
- Tweaks marked "Gain unproven" are popular but have no reliable evidence. Benchmark them.
- Removed apps are the one thing Restore cannot bring back. Reinstall them from the Microsoft Store.
- Restore everything before deleting the app.

## Build

```
.\build.ps1 build --release
sh test.sh engine ini sys tweaks bloat net health theme ui bench background startup nvidia edge logo update window
.\build.ps1 test -p raster
```

Always build through `build.ps1`. It puts the C runtime in the exe, so the app starts on PCs without the Visual C++ package.

## Release

1. Raise `version` in `Cargo.toml`, build once so `Cargo.lock` follows, and commit.
2. Refresh the demo data of the website: `sh test.sh ui`, then `.\build.ps1 test make_site_data '--' --ignored`. A test fails if this is forgotten.
3. Run `.\release.ps1 -Publish`. It needs the GitHub command line tool, signed in once with `gh auth login`.

This builds and signs the exe, writes `latest.json` and uploads both. Every open copy of the app sees the new version at its next start.
