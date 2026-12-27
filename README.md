<p align="center"><img src="docs/logo.png" width="104" alt="Sweep"></p>

<h1 align="center">Sweep</h1>

<p align="center"><strong>A calm, fast cleaner for Windows 10 and 11.</strong><br>
It shows what takes up space, cleans it in one click, and puts it back if you change your mind.</p>

<p align="center">
<a href="https://github.com/drakedog-dev/sweep/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/download-dark.svg"><img src="docs/download-light.svg" alt="Download for Windows" height="50"></picture></a>
</p>

<p align="center">
<a href="https://github.com/drakedog-dev/sweep/releases/latest"><img src="https://img.shields.io/github/v/release/drakedog-dev/sweep?style=flat-square&label=version&labelColor=3a3a3f&color=6b6b72" alt="Version"></a>
<a href="https://github.com/drakedog-dev/sweep/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/drakedog-dev/sweep/ci.yml?branch=main&style=flat-square&label=checks&labelColor=3a3a3f" alt="Checks"></a>
<a href="Cargo.toml"><img src="https://img.shields.io/badge/written_in-Rust-6b6b72?style=flat-square&labelColor=3a3a3f&logo=rust&logoColor=white" alt="Written in Rust"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6b6b72?style=flat-square&labelColor=3a3a3f" alt="MIT licence"></a>
</p>

<p align="center">Free. Open source. No ads, no telemetry, no account.</p>

![The overview of Sweep: 7.8 GB can be freed, drawn as a map of solid blocks](docs/overview.webp)

## New in 2.0

Sweep has been written anew in Rust, from the first line to the last.

- **One small program.** No Python, no Qt, nothing else to install. The window is there in a blink, and the installer is several times smaller than that of 1.x.
- **A map of your space.** Every block on the overview is the same amount of files. Point at a line and its blocks rise, untick it and the number drops.
- **Black or white.** Two looks without decoration. The menu is glass that shows *your* wallpaper, Sweep brings no pictures of its own.
- **Any page in two keys.** <kbd>Ctrl</kbd>+<kbd>K</kbd> and a few letters. Arrows, space and Enter work everywhere.
- **More to tidy up.** Traces of programs that are long gone, several programs removed at once, the space of one cleaning freed right away.
- **An update, not a new start.** 2.0 installs over 1.x and keeps your settings, quarantine, history and schedule.

Everything else is in the [changelog](CHANGELOG.md).

## What it does

### Cleans, and keeps a way back

Temporary files, browser caches, applied Windows updates, old logs and crash reports, forgotten files on the drives you choose. Folders with projects in them and your documents are left alone. Files go to **quarantine for 30 days** first. If something is missed, one button puts it back; if everything works, another one frees the space at once.

![Cleaning: the eraser goes over the map while files move to quarantine](docs/cleaning.webp)

### Removes programs completely

Sweep runs the program's own uninstaller, then looks for what it left behind: folders, shortcuts, registry keys, services, scheduled tasks. What certainly belonged to the program is ticked. What only looks similar is shown and left to you.

![What three removed programs have left behind](docs/uninstall.webp)

### Updates and installs programs

New versions come from the makers' own sites through winget, the package manager of Windows, and every file is checked against its SHA-256. You see the real progress in megabytes. On a new PC, tick what you need or take a ready-made set.

![Updating four programs one after another](docs/updates.webp)

### Switches off tracking and ads

Seventeen switches with plain explanations: telemetry, the advertising ID, suggestions in Start, Copilot and more. Each one goes back with the same click.

![Seventeen switches for tracking and ads](docs/privacy.webp)

### Watches that it stays off

Big Windows updates like to turn things back on. **Guard** compares Windows with your choices after sign-in and once a day, and tells you, or puts everything back by itself if you allow it.

![Guard found two settings that Windows has turned on again](docs/guard.webp)

### Shows why Windows starts slowly

The last twelve starts as Windows itself has measured them, and the programs, services and drivers that held them up. Startup programs are one tab away.

![The last twelve starts of Windows](docs/boot.webp)

### And the rest

- **Registry**: startup entries, paths, compatibility marks and other traces of programs that are gone, with a backup before every change
- **Built-in apps** you never asked for, from Candy Crush to Xbox Game Bar
- **Services** that can be switched off safely, and what each of them is for
- **Speed**: power plan, animations, free memory, drive optimisation
- **System**: what the PC is made of, ready to copy
- **History** of everything Sweep did, with a way back next to each line

## Black or white

Both looks take the colour of the menu from your wallpaper. Switch with one click in the title bar.

![The same window in white](docs/overview-white.webp)

## Safe by design

| | |
|---|---|
| **Nothing without your click** | Sweep looks first and tells you. Only what you turn on yourself runs on a schedule. |
| **Everything can be undone** | Quarantine for files, `.reg` backups for the registry, a restore point before big changes. The two exceptions, emptying the Recycle Bin and deleting quarantined files, always ask first. |
| **Your things stay yours** | Documents, photos, passwords and bookmarks are never touched. Cookies and history only if you tick them. |
| **Nothing leaves the PC** | No telemetry, no account, no ads. Every connection Sweep makes is listed in the [privacy policy](PRIVACY.md). |

## Install

1. Download `Sweep-Setup-x.y.z.exe` from the [latest release](https://github.com/drakedog-dev/sweep/releases/latest) and open it.
2. Choose English or Russian at the first start. It can be changed in Settings at any time.

Windows 10 or 11, 64-bit. If you have Sweep 1.x, it will offer the update by itself.

<details>
<summary><strong>Windows says “Windows protected your PC”</strong></summary>

<br>

Sweep is not signed with a certificate yet, so SmartScreen does not know it. Press **More info**, then **Run anyway**. To be sure the file is the one built here, compare its checksum with the one on the release page:

```powershell
Get-FileHash .\Sweep-Setup-2.0.1.exe
```

</details>

<details>
<summary><strong>Kaspersky or another antivirus blocks changes</strong></summary>

<br>

Some antivirus programs keep unsigned programs away from settings and from the internet without saying so. Sweep notices this and explains it. Add `C:\Program Files\Sweep\Sweep.exe` to the trusted programs of your antivirus.

</details>

## Questions

<details>
<summary><strong>I cleaned, but the free space is the same</strong></summary>

<br>

Files in quarantine still take up space, that is what makes the way back possible. Press **Free it now** after a cleaning, or wait: after 30 days the space becomes free by itself.

</details>

<details>
<summary><strong>What cannot be undone?</strong></summary>

<br>

An emptied Recycle Bin, files deleted from quarantine, and an uninstalled program, which has to be installed again. Sweep asks before each of them.

</details>

<details>
<summary><strong>Does it use the graphics card?</strong></summary>

<br>

No. The whole window, the glass and the map included, is drawn by the processor, and only when something changes. Games and videos do not notice it.

</details>

<details>
<summary><strong>Where is Sweep 1.x?</strong></summary>

<br>

The Python version lives on in the branch [`1.x`](https://github.com/drakedog-dev/sweep/tree/1.x), and its installers stay on the [releases page](https://github.com/drakedog-dev/sweep/releases). New work happens in 2.x only.

</details>

## Build it yourself

You need [Rust](https://rustup.rs) and, on Windows, the Visual Studio Build Tools.

```powershell
git clone https://github.com/drakedog-dev/sweep
cd sweep
cargo run --release -p sweep-app
```

`--demo` opens the window with a made-up PC that nothing can harm. On Linux it is the only mode, which is handy for work on the interface. More in [CONTRIBUTING.md](CONTRIBUTING.md).

Every release is built from this repository by GitHub Actions. Before it is published, the installer is tried on a real Windows: a fresh start, an update over 1.0.31 with settings and quarantine, and a clean removal.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). The project is still being prepared for it, so releases are unsigned for now. Roles and details: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md). This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## Credits

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/made-with-slint-dark.svg"><img src="docs/made-with-slint-light.svg" alt="Made with Slint" height="72"></picture></a>

[Slint](https://slint.dev) draws the window, [Lucide](https://lucide.dev) made the icons, [Inter](https://rsms.me/inter/) is the typeface, [winget](https://github.com/microsoft/winget-cli) finds the programs. Every other library, with its licence, is listed in [THIRD-PARTY.txt](installer/THIRD-PARTY.txt). Names and logos of other programs in the pictures belong to their owners.

[MIT licence](LICENSE) · made by [Alex (Drakedog)](https://github.com/drakedog-dev)
