# Xenon Tweaks compared to other Fortnite tweakers

Checked on 27 December 2026 from each product's own pages and videos. None of the products was installed or run.
"Not stated" means the pages read did not mention it. It does not prove the feature is missing.

| | Xenon Tweaks 0.1 | Hone | Razer Cortex | GameShift | Paragon utility |
|---|---|---|---|---|---|
| Edits Fortnite's own graphics settings | Yes | Not stated | Not stated | Not stated | Not stated |
| Performance mode and Reflex in one click | Yes | Not stated | Not stated | Not stated | Not stated |
| NVIDIA driver profile | Yes, Fortnite only | General NVIDIA optimizations | Not stated | Yes | Driver reinstall |
| Built-in before/after FPS benchmark | Yes | No | No | None listed | Not stated |
| Finds hardware bottlenecks (memory speed, single channel, wrong port, PCI Express lanes) | Yes | Not stated | Not stated | Not stated | BIOS tuning in paid tier |
| Quiets background apps | Yes | Yes | Yes | Yes | Not stated |
| Startup app manager | Yes | Not stated | Not stated | Not stated | Not stated |
| Removes preinstalled apps and unused services | Yes | Not checked | Not checked | Not checked | Not checked |
| Connection test for loss, ping and jitter to Fortnite | Yes | Not checked | Not checked | Not checked | Not checked |
| Undo | Every setting, original value, except removed apps | Yes | Yes | Yes | Restore point |
| Limits | None | 10 free optimizations, more when paid | Free | Free | Free and paid tiers |
| Account needed | No | Not checked | Not checked | Not stated | Discord login |
| Timer resolution | Yes, off by default | Yes | Not stated | Yes, off by default | Not stated |
| Core pinning | No | Not stated | Not stated | Yes, off by default | Not stated |
| Hidden power plan values, GPU interrupts, scheduler registry | Yes | Interrupt tuning | Not stated | Not stated | Not stated |
| Shows the exact registry key, old value and new value | Yes | Not stated | Not stated | Not stated | Not stated |
| Presets adapt to the graphics card | Yes | Not stated | Not stated | Not stated | Not stated |
| Labels unproven tweaks | Yes | Not stated | Not stated | Not stated | Not stated |
| Built-in game profiles beyond Fortnite | No | Yes | Yes | 19 | Not checked |

## Performance

**Not measured.** Fortnite was not run while this version was built, so there is no proof that Xenon Tweaks gives more FPS than any rival.
Hone's own comparison page also says it ran no controlled FPS test.

There is a reason to expect a larger gain: the settings that guides call the biggest wins (Performance mode, no FPS limit, shadows off, Reflex) are Fortnite settings, and Xenon Tweaks changes them directly.
The Benchmark page exists to check that claim on a real PC.

## From the videos

Read as transcripts: Xilly, ParagonTweaks, Frametix and Risxn Tweaks (all 2026).

Added because of them: highest driver refresh rate, texture sample optimization, network card power saving, Store apps in the background, notification popups, the by-hand checklist, and the exception for Ryzen X3D chips with two core groups.

The priority tag for Fortnite packets is marked "Gain unproven". Windows needs the value `Do not use NLA` to apply it at home, and sources disagree on that value's type: an archived Microsoft article says text, Cisco says number. Xenon Tweaks writes text.

Added later: removing built-in apps, which early versions left out. It frees memory and disk but idle apps cost no FPS, so it is a separate button and in no preset.

Added later after reading WinUtil, Win11Debloat, PC-Tuning, NVIDIA's driver header and two Fortnite configs that players posted. Most Windows values were looked up in Windows' own policy definitions or found inside the Windows file that reads them. The Notepad AI and typing history switches come from the two debloat projects.

Added later: browser settings from the policy lists of Chrome, Edge and Firefox, processor speed limits, power settings for the second kind of core in mixed processors, and checks for PCI Express lanes, driver age, cable speed, Wi-Fi, disk space and overlays.

Added later: removing Edge, Game Bar and other apps that Windows tries to keep. The Edge method is the one WinUtil and Win11Debloat use.

Added later: startup apps with the memory each one uses, scheduled tasks that run at sign-in, entries whose program is gone, and tweaks for what Windows itself starts.

Left out on purpose:

| Common advice | Why not |
|---|---|
| Turn off Windows Update or Defender | Security risk for a negligible gain |
| Turn off Spectre and Meltdown protection | Security risk |
| `SystemResponsiveness = 0` | Windows changes it back to 20. Xenon Tweaks uses 10, the real minimum. |
| `GPU Priority`, `SFIO Priority` | Microsoft documents both as unused |
| Boot clock changes with `bcdedit` | Rated harmful by the FrameGuard project |
| Smaller mouse and keyboard buffers | Can drop input and does not lower delay |
| Power throttling off for all of Windows | Also switches off the efficiency mode that keeps background apps out of the game's way |
| Forced Resizable BAR and other unofficial NVIDIA settings | The driver does not list them, some games lose FPS, and no Fortnite test was found |
| Virtualization-based security off | Security risk beyond the Memory Integrity switch |
| Driver updates through Windows Update off | They include security fixes |
| Epic overlay off | Epic says it cannot be turned off, and players report that workarounds stop working |
| Game Bar helper process off | Windows blocks even administrators from changing it |
| Removing parts of Windows itself, such as the sign-in screen, Start or the Xbox sign-in window | Breaks Windows features or updates, and idle apps cost no FPS |
| OneDrive | Windows Settings can already uninstall it |
| "Free up memory" button | Windows gives cached memory back by itself. Emptying it makes apps load again from disk |
| Page file off | Causes stutter in some games even with free memory |
| Extra lines in `Engine.ini`, such as `r.OneFrameThreadLag` | One guide tested them and found the released game ignores them |
| TCP registry edits, DNS changes | Tier1Settings lists them as having no effect |
| Clean Windows install | Can help a cluttered PC, but an app should not do it |

## Sources

- https://chromeenterprise.google/policies/
- https://learn.microsoft.com/en-us/deployedge/microsoft-edge-policies/
- https://firefox-admin-docs.mozilla.org/reference/policies/
- https://www.tomshardware.com/pc-components/gpus/we-tested-nvidia-app-performance-problems-games-run-up-to-15-percent-slower-with-the-app
- https://www.techspot.com/news/105999-nvidia-app-hurting-performance-here-what-you-need.html
- https://techpowerup.com/review/amd-ryzen-5-8500g/28.html
- https://www.epicgames.com/help/c-202300000001639/c-202300000001731/can-i-disable-the-epic-online-services-overlay-a202300000014211
- https://github.com/ChrisTitusTech/winutil
- https://github.com/Raphire/Win11Debloat
- https://github.com/valleyofdoom/PC-Tuning
- https://github.com/INSCILYa/usergamesettings1/blob/Main/GameUserSettings.ini
- https://pastebin.com/m2c4NeXi
- https://forums.blurbusters.com/viewtopic.php?p=124451
- https://hone.gg/premium
- https://hone.gg/comparison/razer-cortex
- https://github.com/lhceist41/gameshift
- https://tier1settings.com/fortnite-tweaks/
- https://games.gg/fortnite/guides/fortnite-gameusersettings-ini-hidden-config-settings/
- https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service
- https://jinshitweaks.com/registry-tweaks-that-do-nothing/
- https://github.com/eferlin/frameguard
- https://github.com/NVIDIA/nvapi
- https://mskb.pkisolutions.com/kb/2733528
- https://www.cisco.com/c/en/us/support/docs/quality-of-service-qos/qos-configuration-monitoring/221868-enable-dscp-qos-tagging-on-windows-machi.html
- https://www.youtube.com/watch?v=8RRuruW84gs
- https://www.youtube.com/watch?v=5S8p4-GAOVc
- https://www.youtube.com/watch?v=H6Tk6vvLsSQ
- https://www.youtube.com/watch?v=43iH7nJ_2x4
