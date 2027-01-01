<p align="center"><img src="docs/logo.png" width="96" alt="Sweep"></p>

<h1 align="center">Sweep</h1>

<p align="center"><strong>A calm, fast cleaner for Windows 10 and 11.</strong><br>
Frees up space, removes programs down to the last trace, keeps the rest up to date.<br>
And puts everything back if you change your mind.</p>

<p align="center">
<a href="https://github.com/drakedog-dev/sweep/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/download-dark.svg"><img src="docs/download-light.svg" alt="Download for Windows" height="50"></picture></a>
</p>

<p align="center">
<a href="https://github.com/drakedog-dev/sweep/actions/workflows/ci.yml"><img src="https://github.com/drakedog-dev/sweep/actions/workflows/ci.yml/badge.svg?branch=main" alt="Checks"></a>
<a href="#install"><img src="docs/badge-windows.svg" alt="Windows 10 and 11"></a>
<a href="Cargo.toml"><img src="docs/badge-rust.svg" alt="Written in Rust"></a>
<a href="LICENSE"><img src="docs/badge-license.svg" alt="MIT licence"></a>
</p>

<p align="center">
<a href="#what-it-does">What it does</a> ·
<a href="#news">What is new</a> ·
<a href="#safe-by-design">Safety</a> ·
<a href="#install">Install</a> ·
<a href="#questions">Questions</a> ·
<a href="CHANGELOG.md">Changelog</a>
</p>

![The overview of Sweep: 7.8 GB can be freed, drawn as a map of solid blocks](docs/overview.webp)

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/facts-dark.svg"><img src="docs/facts-light.svg" alt="0.1 seconds to open the window. 8 MB, the whole installer. 30 days to change your mind. 0 telemetry, ads and accounts." width="820"></picture></p>

<a name="news"></a>

<!-- news: made by tools/readme_news.py from CHANGELOG.md -->
## What is new in 2.4

See what takes the room on your drives, and get every setting back exactly the way it was.

- **A map of the drive.** The new page Space shows a drive as tiles, and the size of a tile is the size of a folder. Press a folder twice to go into it, Back or Escape leads out again.
- **What a folder is for.** Windows, WinSxS, the page file, AppData, a Steam library: a few words next to the map say what it is, whether Windows needs it, and where it can be cleaned or removed safely.
- **The largest files.** One button lists the two hundred largest files of the drive, wherever they lie, and shows each of them in Explorer.
- **2.4.1:** Programs are updated only from addresses that are proven to be their makers'. Fewer updates, and every one the right one.

![Sweep 2.4.0: See what takes the room on your drives, and get every setting back exactly the way it was.](docs/news.webp)

| Before that | |
|---|---|
| **2.3.2** | Games are left alone: Sweep looks for no junk in their folders, and their saves are yours to decide about. |
| **2.3.1** | A notification about a new version is no longer lost while "Do not disturb" is on. |
| **2.3.0** | Sweep tells about a new version by itself, and its window can wait next to the clock. |
| **2.2.0** | See every file before it goes, take back a single one, and tell Sweep what it must never touch. |

Everything that was added, improved and fixed in every version stands in the [changelog](CHANGELOG.md).
<!-- /news -->

## What it does

### Cleans, and keeps a way back

Temporary files, browser caches, applied Windows updates, old logs and crash reports, forgotten files on the drives you choose. Everything goes to **quarantine for 30 days** first: one button puts it back, another frees the space at once. Every row opens into a list of its files, a single file can come back alone, and a folder you name is **never touched**.

**Your work is never junk.** Folders with a project in them and your documents are left alone, wherever they lie.

**Neither are your games.** Sweep does not enter the folders of programs and games: World of Warcraft, a Steam library or an old game in `D:\Games` keep their caches, add-ons and saves.

![Cleaning: the eraser goes over the map while files move to quarantine](docs/cleaning.webp)

### Removes programs down to the last trace

Sweep runs the program's own uninstaller, then finds what it left behind: folders, shortcuts, registry keys, services, scheduled tasks. What certainly belonged to the program is ticked. What only looks similar, or may hold recordings and saved games of yours, is shown and left to you.

![What three removed programs have left behind](docs/uninstall.webp)

### Even those that hang

The program is frozen, its uninstaller does not answer or is broken? Sweep notices, stops both together with their services, and removes the program without its help. That can be put back too.

![The uninstaller does not answer: Sweep offers to remove the program by force](docs/stuck.webp)

### Updates and installs programs

An update is offered only when Sweep can prove that it is the same program and that the file comes from its maker; otherwise the program is left alone, and you read why. The catalogue is that of winget, the package manager of Windows, every file is checked against its SHA-256, and you see the real progress in megabytes. On a new PC, tick what you need or take a ready-made set.

![Updating four programs one after another](docs/updates.webp)

### Shows what takes the room

A drive as a map: the larger the tile, the larger the folder. Sweep reads it out of the file table of the drive, a million files in seconds. Go into it with two presses, or list the two hundred largest files of the drive. Well-known folders say what they are for, so nobody deletes half of Windows by mistake. The page only shows, nothing can be deleted there.

![The map of a drive: folders as tiles, a list and an explanation](docs/space.webp)

### Switches off tracking and ads, and watches that they stay off

Seventeen switches with plain explanations: telemetry, the advertising ID, suggestions in Start, Copilot and more. Big Windows updates like to turn things back on, so **Guard** compares Windows with your choices once a day and tells you, or puts everything back by itself if you allow it.

![Guard found two settings that Windows has turned on again](docs/guard.webp)

### Shows why Windows starts slowly

The last twelve starts as Windows itself has measured them, and the programs, services and drivers that held them up. Startup programs are one tab away.

![The last twelve starts of Windows](docs/boot.webp)

### And the rest

| | |
|---|---|
| **Registry** | Startup entries, paths, compatibility marks and other traces of programs that are gone, with a backup before every change |
| **Built-in apps** | Those you never asked for, from Candy Crush to Xbox Game Bar |
| **System** | Services that can be switched off safely, power and animations, and what the PC is made of |
| **History** | Everything Sweep did, with a way back next to each line |
| **Next to the clock** | An icon in the tray if you like it there, with a word when long work is over. Nothing is cleaned on its own |
| **Search** | <kbd>Ctrl</kbd>+<kbd>K</kbd> and a few letters lead to any page. Arrows, space and Enter work everywhere |

<details>
<summary><strong>More pictures</strong></summary>

<br>

| | |
|---|---|
| ![Kinds of junk and their size](docs/junk.webp) | ![The catalogue of programs to install](docs/install.webp) |
| ![Seventeen switches for tracking and ads](docs/privacy.webp) | ![Quarantine and what lies in it](docs/quarantine.webp) |

</details>

## Black or white

Two looks without decoration. The menu is glass that takes its colour from *your* wallpaper, Sweep brings no pictures of its own.

![The same window in white](docs/overview-white.webp)

## Safe by design

| | |
|---|---|
| **Nothing without your click** | Sweep looks first and tells you. Only what you turn on yourself runs on a schedule. |
| **Everything can be undone** | Quarantine for files, `.reg` backups for the registry, a restore point before big changes. A switch brings back exactly the setting that was there before. The two exceptions, emptying the Recycle Bin and deleting quarantined files, always ask first. |
| **Your things stay yours** | Projects, documents, photos, passwords and bookmarks are never junk. Cookies and history go only if you tick them. |
| **Checked twice** | A last look before every move stops anything that lies among your files, whatever a rule has chosen. Each version is tried on a PC full of projects, documents, games and their saves, and all of them have to be there afterwards. |
| **Nothing leaves the PC** | No telemetry, no account, no ads. Every connection Sweep makes is listed in the [privacy policy](PRIVACY.md). |

## Install

1. Download `Sweep-Setup-x.y.z.exe` from the [latest release](https://github.com/drakedog-dev/sweep/releases/latest) and open it.
2. Choose English or Russian at the first start. It can be changed at any time.

Windows 10 or 11, 64-bit. Nothing else to install. A notification tells about new versions, and an update keeps your settings, quarantine and history.

<details>
<summary><strong>Windows says “Windows protected your PC”</strong></summary>

<br>

Sweep is not signed with a certificate yet, so SmartScreen does not know it. Press **More info**, then **Run anyway**. To be sure the file is the one built here, compare its checksum with the one on the release page:

```powershell
Get-FileHash .\Sweep-Setup-*.exe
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

An emptied Recycle Bin, files deleted from quarantine, and a program removed by its own uninstaller, which has to be installed again. Sweep asks before each of them.

</details>

<details>
<summary><strong>How does Sweep know that a folder is a project?</strong></summary>

<br>

By what lies in it: `.git`, `.vscode`, a Visual Studio solution, `package.json`, `Cargo.toml` and many others, or documents such as `.docx`, `.xlsx` and `.psd`. Nothing in Documents, on the Desktop, in Pictures or in OneDrive is ever taken for the folder of a program.

</details>

<details>
<summary><strong>Can it break a game?</strong></summary>

<br>

The search for junk never enters the folder of a game, and the caches of shaders that Windows and the graphics driver keep stay too. Remove a launcher, and the games in its folder are not ticked. Remove a game, and its saves, mods and settings are shown for you to decide. The services that Xbox games and controllers need are switched off only by your own hand. And while a game takes the whole screen, Sweep starts nothing by itself.

</details>

<details>
<summary><strong>Does it slow the PC down?</strong></summary>

<br>

No. Closed, Sweep does not stay in memory, unless you choose to keep it next to the clock: there it takes about 50 MB and no processor time. It does not start with Windows. Open, it takes about 60 MB, and the processor draws the window only when something changes. The graphics card is not used, so games and videos do not notice it.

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

Every release is built from this repository by GitHub Actions. Before it is published, the installer is tried on a real Windows: a fresh start, an update over an old version with settings and quarantine, and a clean removal.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). The project is still being prepared for it, so releases are unsigned for now. Roles and details: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md). This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## Credits

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/made-with-slint-dark.svg"><img src="docs/made-with-slint-light.svg" alt="Made with Slint" height="72"></picture></a>

[Slint](https://slint.dev) draws the window, [Lucide](https://lucide.dev) made the icons, [Inter](https://rsms.me/inter/) is the typeface, [winget](https://github.com/microsoft/winget-cli) finds the programs. Every other library, with its licence, is listed in [THIRD-PARTY.txt](installer/THIRD-PARTY.txt). Names and logos of other programs in the pictures belong to their owners.

[MIT licence](LICENSE)
