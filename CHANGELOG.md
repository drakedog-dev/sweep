# Changelog

All notable changes to Sweep. The newest version is at the top; every version has its date, a line about what matters most, and what is new, better, fixed and removed. The release notes on GitHub and the ones inside Sweep are made from this file. Versions up to 1.0.31 were written in Python, their code is in the branch [`1.x`](https://github.com/drakedog-dev/sweep/tree/1.x).

## 2.4.1 - 2027-01-02
Programs are updated only from addresses that are proven to be their makers'. Fewer updates, and every one the right one.

### Better
- Before an update is offered, Sweep makes sure that it is the same program, by the same author, in the same edition and language, and that the file comes from its maker: the address is on a list kept in the code, or the installed program names the same site itself
- What cannot be proven is no longer updated. Such programs stand below the others with the reason, and lead to their own site or to Microsoft Store. The button "It is the same program" is gone
- Trial versions are not offered in place of finished ones. Microsoft Edge, OneDrive, Teams, Steam and others that update themselves are left alone
- The address is checked once more right before the download, and exactly the version that was checked is installed
- "Update all" leaves out major updates of less known programs: tick them yourself
- The same check stands before every installation from the catalogue, also for programs found by the search

### Fixed
- Programs that are up to date were offered again and again when winget could not read their version

## 2.4.0 - 2027-01-01
See what takes the room on your drives, and get every setting back exactly the way it was.

### New
- **A map of the drive.** The new page Space shows a drive as tiles, and the size of a tile is the size of a folder. Press a folder twice to go into it, Back or Escape leads out again. Sweep reads the file table of the drive, so a million files take seconds. The page only shows: nothing can be deleted there
- **What a folder is for.** Windows, WinSxS, the page file, AppData, a Steam library: a few words next to the map say what it is, whether Windows needs it, and where it can be cleaned or removed safely
- **The largest files.** One button lists the two hundred largest files of the drive, wherever they lie, and shows each of them in Explorer

### Better
- Text is easier to read, in black and in white: the pale shades are stronger and the smallest letters are larger. It keeps a contrast of 4.5 to 1 and more, whatever wallpaper lies behind the glass
- "Less animation and transparency", "Full power" and every switch under Tracking and ads bring back exactly what was there before, also your own power plan or a setting made by an administrator. Until now they came back with the values of a new Windows
- "Set Windows up" leaves the index of Windows Search on, also on a modest PC: Start and Outlook search through it
- Guard no longer removes an app that you have installed again yourself: it asks. "Leave it" ends the question, and one question is asked once, not every day
- Install Xbox Game Bar again after removing it here, and recording of games works the way it did before
- While a game, a film or a presentation takes the whole screen, whatever Sweep does by itself waits: the look of Guard, the weekly cleaning, the search for updates
- An update asks Sweep itself to close. Until now Windows did that, and it closed everything that had the file of Sweep open at that moment, be it only to look at it
- The uninstaller closes Sweep first when it is open or waits next to the clock

### Fixed
- After "Less animation and transparency" was switched off again, windows stayed without transparency
- Some programs unpack themselves into the Temp folder and run from there. After a day their folder counted as junk, and Windows lets go of it even while the program is running. Now the folder of a running program stays

## 2.3.2 - 2027-01-01
Games are left alone: Sweep looks for no junk in their folders, and their saves are yours to decide about.

### Better
- The search for junk on a drive no longer enters the folders of programs and games, wherever they are installed. World of Warcraft in `D:\World of Warcraft`, a Steam library, Epic Games, Xbox or an old game without a launcher: caches, logs, add-ons and downloads at work stay as they are
- The cache of shaders that NVIDIA keeps in the Temp folder is not junk. Without it games stutter until it is made again
- After a game is removed, its saves, mods and settings are shown and not ticked, in its folder, in AppData and in the registry
- A game that only Steam, Ubisoft Connect or another launcher can remove: Sweep waits until it is really gone. It used to say that the game is still here while Steam was asking. A launcher that was closed is started with your rights, not as administrator
- Before a launcher is removed, Sweep names the games in its folder: the uninstaller of Steam takes them along
- The search over all pages (Ctrl+K) understands words of both languages, and letters typed with the wrong keyboard layout

### Fixed
- Together with Epic Games Launcher the folder with all its games could be ticked as a leftover, and together with Battle.net the tool that updates and removes World of Warcraft
- "Set Windows up" switched off the services of Xbox on a modest PC. Game Pass, Minecraft, some games on Steam and the Xbox controller need them, so they are left to you now. If you miss them, they are switched on again under System, Services
- A program on an external disk was taken for a removed one while another disk had its letter
- When the power went off in the middle of a move from another disk to quarantine, the file stayed there under a strange name. Now it gets its name back at the next start

## 2.3.1 - 2026-12-28
A notification about a new version is no longer lost while "Do not disturb" is on.

### Fixed
- While "Do not disturb" is on or a game takes the whole screen, Windows throws notifications away, and its list does not have them later. Sweep now notices that and says the same again when it can be seen
- The icon next to the clock could stay there after a notification that Windows never showed

## 2.3.0 - 2026-12-28
Sweep tells about a new version by itself, and its window can wait next to the clock.

### New
- **Notifications about new versions.** You open Sweep, a newer one is out, and a notification of Windows says so. Press it to read what is new and to update with one button. A version can be skipped, and the notifications can be switched off in Settings
- **An icon next to the clock.** The cross asks once: close Sweep, or keep it in the tray. From there the window opens at once, and the icon has a short menu. The choice is in Settings under "When the window is closed". If you kept Sweep 1.x in the tray, this version does the same
- **A word when the work is over.** Hide the window while programs are cleaned, updated or removed, and a notification tells when it is done
- **What is new, in your language.** After an update the About page tells in Russian or English what has changed

### Better
- Started once more, Sweep opens the window that is there already, on the page it was meant for. A press on a notification of Guard could leave you on another page
- The daily look for updates of programs also works while Sweep waits next to the clock
- Next to the clock Sweep draws and measures nothing until you open it

### Fixed
- A new version that was found was forgotten when Sweep was closed, and came back only the next day
- GitHub that cannot be reached when Sweep opens, for example because a VPN is still connecting, is asked again in an hour
- An update of Sweep could be started during a cleaning. The installer then waited for the window and gave up. Now the button comes when the work is over
- Closing the window could get stuck in rare cases, and an installer waited for it in vain

## 2.2.0 - 2026-12-28
See every file before it goes, take back a single one, and tell Sweep what it must never touch.

### New
- **Show the files.** Every kind of junk, on the Junk page and on the drives, opens into a list: what would go, where it lies and how much it takes. A search finds a file by its name or folder, and a button shows it in Explorer
- **Never touch.** A file or a folder from that list, or any folder you choose in Settings, is left alone for good: Sweep does not look into it and takes nothing from it, whatever the rules say. That goes for junk, drives, leftovers of programs and the weekly cleaning alike
- **One file out of quarantine.** A cleaning in quarantine opens into the same list: tick what should go back, the rest stays where it is. What was taken back this way is never junk again

### Better
- While Windows makes a restore point before a removal, the page says so, and the removal can still be cancelled
- Leftovers go in the right order: services and tasks first, their folders after them, so nothing holds the files
- Quarantine counts only what really lies in it, not the files that were open and stayed in their places
- The Recycle Bin opens from its row, to look into it before it is emptied

### Fixed
- "Skip this one", pressed at the last moment, could skip the next program as well
- A shortcut to a program in Downloads could be named after the folder of the user in the list of leftovers
- On some PCs Windows names the Temp folder in a short form (`ANNSMI~1`), and Sweep took it for another folder than the full one
- The installer of an update stayed on the drive after its work was done
- Settings changed while Windows makes a restore point are kept

## 2.1.0 - 2026-12-27
A program that hangs is no longer a dead end, your own files are guarded twice, and the menu is shorter.

### New
- **A last look before anything is moved.** Whatever a rule has chosen, Sweep checks it once more: documents, folders among your own files, and the places where Windows and programs keep everything never go. Every version is now tried on a PC full of projects, documents and saved games, and all of them must be there after the cleaning, byte for byte
- **Programs that do not want to go.** Sweep notices when an uninstaller stops answering and offers to go on without it: it ends the uninstaller, stops the program with its services, finds its folders, registry entries, tasks and shortcuts, and removes what you leave ticked. Everything can be put back
- Removing several programs at once no longer waits a quarter of an hour for one that is stuck: it is left out after two minutes, and you decide about it at the end. "Skip this one" does the same at once
- Broken programs of Windows Installer can be removed and installed again: Sweep clears what the installer remembers about them
- Quarantine tells what lies in every cleaning, traces of programs first

### Better
- A folder of a program that holds recordings, saved games, mail or bookmarks is not ticked any more: the page says "check it", and you decide
- A program that lives in a folder with another name, such as `D:\Work`, does not get that folder ticked
- Among your documents Sweep takes only what Office leaves there, not every `.tmp` or `.part`
- Many programs do not say where they live. Sweep now finds the folder by the way to their uninstaller, so their leftovers are found completely
- A shorter menu: speed, services and details of the PC share one page, history stands next to quarantine
- A program that was removed is no longer offered on the Updates page, and can be installed again at once
- A file that comes back from quarantine never replaces a newer one with the same name, it goes next to it

### Fixed
- A program that names a shared folder, such as Program Files, as its own can no longer make Sweep close other programs before the removal

### Removed
- "Free the memory". It made programs slower for a minute and gave nothing: Windows manages memory better by itself

## 2.0.1 - 2026-12-27
Your own work is never taken for junk, and you choose the drives to look at.

### Safer
- **Your work is never junk.** A folder with a project in it (Git, Visual Studio, VS Code and many others) is left alone everywhere: in Temp, on the drives and among the traces of removed programs. So are documents in Temp, and everything in Documents, on the Desktop, in Downloads, Pictures and OneDrive is never taken for a program's folder
- Temp: a folder stays when anything inside it changed today, however deep
- Files on drives: .dmp files are offered only when they really are crash dumps (databases use the same ending), .chk files only when a disk check made them, and unfinished downloads only after a week

### New
- **Choose the drives.** Boxes on the Drives page say where forgotten files are looked for. A drive can be left out or added at any moment, also during a check, and Sweep remembers it
- Registry: 32-bit programs are checked too, and there are two new safe groups: compatibility marks and counters of shared libraries for files that no longer exist

### Fixed
- 2.0.0 could not read a path with letters other than English ones in some shortcuts. It took a shortcut to a folder of yours for a trace of a removed program and moved it to quarantine; the folder itself stayed where it was. To get such a shortcut back, open Quarantine, choose the cleaning by its date and press "Put the files back"
- 2.0.0 could take a startup entry for a dead one when its path had ".com" inside the name of a folder, or spaces and no quotes. The copy is on the Quarantine page under Registry backups
- While Windows makes a restore point, which takes up to a minute, the page says so instead of seeming to do nothing
- When no file could be cleaned, the Overview tells why instead of "Freed 0 B", and a cleaning that was stopped leaves the rest in the list
- Settings changed during a long task are kept

## 2.0.0 - 2026-12-27
Sweep is written anew in Rust, with a new look. It installs over 1.x and keeps your settings, quarantine, history and schedule.

### New
- **One small program** instead of a folder of Python and Qt files: the window is there at once, and the installer is several times smaller
- **A new look, black or white.** The menu is glass that shows the wallpaper of your desktop, larger letters are easy to read, and the window never opens larger than the screen
- **A map of your space.** One number and solid blocks, each of them the same amount of files. Point at a line to see its share, untick it to leave it out, and watch the files move to quarantine
- Search over every page with Ctrl+K. Arrows, the space bar, Enter, F5 and Ctrl+F work on every page
- Leftovers: traces of programs that were removed long ago, not only of those Sweep removes itself
- Uninstall several programs in a row, then clear what all of them left behind in one step
- Free the space of one cleaning at once, without waiting for 30 days and without emptying the whole quarantine

### Better
- Updates and installs stand in a queue with the real progress in megabytes. You can go on using Sweep meanwhile, and stop after the current program
- Guard shows its last 14 days, and what Windows has brought back stands on the Overview too
- Pages that belong together share one section with tabs
- The language is chosen at the first start, and the language and the look can be changed at any time without a restart

### Removed
- The tray icon and the health score. Guard, the weekly cleaning and update checks work without a window in the tray

## 1.0.31 - 2026-11-14
- History: the Quarantine page is now History. It lists what Sweep did and when (clean-ups, registry fixes, programs updated, installed or removed, privacy, startup and service switches) and, while the copies exist, puts files or registry entries back with one button. The list is kept on your PC only and can be cleared; the quarantine itself is below it, as before

## 1.0.30 - 2026-11-11
- Program updates: a Store-style package that is open (ChatGPT, for one) is updated in the background by Windows and switches to the new version when the program is closed. Sweep now says "The update is installed. Close the program and open it again" instead of "the version stayed the same, press Update again"
- After updating or installing programs Sweep checks whether an installer left work for a restart of Windows (files to be replaced at the next start, or winget saying so) and shows a calm "Restart the PC when it suits you" note. Sweep never restarts the PC itself
- Store-style packages show their progress in percent while they install; the bar used to stand still
- On a big or maximised window the pages keep a comfortable width in the middle instead of stretching from edge to edge, so switches and buttons stay next to what they belong to
- Overview: the health and PC profile cards are the same height
- The line that kept running across the bottom of the window while Sweep worked is gone: the status dot is amber while Sweep works and green when it is done

## 1.0.29 - 2026-11-10
- Starting Sweep while it is already open (hidden in the tray, for one) now brings the open window to the front instead of opening a second copy; two copies used to overwrite each other's settings
- Install tab: programs you have from Microsoft Store are now really marked "From Store". In 1.0.28 Windows' package names (SpotifyAB.SpotifyMusic) were not recognised, so the mark never appeared
- Light theme: status texts (what can be freed, warnings, sizes, percentages) are drawn in deeper colours and are easy to read on white
- README: new screenshots and a "What's new" section

## 1.0.28 - 2026-11-08
- Smooth edges everywhere: the program icon is redrawn with antialiasing at every size Windows uses (title bar, taskbar, Start, Explorer), so it is no longer stair-stepped
- Rounded shapes with a colour gradient (the Sweep logo, page headers, buttons, switches, progress bars) now have smooth corners; the CPU renderer used to draw their corners in visible steps
- Icons inside the app are drawn without font hinting, so thin lines stay smooth instead of snapping into blocky pixels
- Programs installed from Microsoft Store are kept apart from programs installed from websites. A Store app (Spotify, for one) is no longer "updated" with the vendor's website installer, which used to put a second, separate copy next to it: its row says it comes from Microsoft Store and opens the Store's updates page instead
- Install tab: a program you already have from Microsoft Store is marked "From Store", in the categories and in search results, so the website version is not installed on top of it
- When winget's package source is damaged ("Failed when opening source(s)", 0x8A15000F), Sweep repairs it by itself, gentlest step first: refreshes the source, registers its package again, resets the winget source alone, then repeats the check. Sources you added are not touched. If nothing helps, it says so and offers to update winget

## 1.0.27 - 2026-11-08
- Antivirus hints name the folder Sweep is really installed in (it can be changed during setup) and the exact Kaspersky options: Do not monitor application activity, Do not inherit restrictions of the parent process, Do not monitor child application activity, Do not scan encrypted traffic
- Privacy: the Error reporting switch says that with it off, a crashing program may show a bare "Unknown Hard Error" box

## 1.0.26 - 2026-11-08
- The window opens where you left it, as big as it was and maximised if it was
- Closing the window can send Sweep to the tray instead: Sweep asks once (with "Remember my choice"), and Settings has Ask, Minimise to tray and Quit. From the tray it still checks for updates once a day and says when there are some
- Program icons are drawn from larger pictures at the screen's real pixel size, so they stay sharp at 125-200 % scaling instead of looking blocky
- Programs whose installer refuses administrator rights (Spotify, for one) are now updated and installed: Sweep runs winget for them as the signed-in user
- When the connection to GitHub is cut and a third-party antivirus is installed, Sweep explains how to add itself to the antivirus's trusted programs (Kaspersky keeps unsigned programs, and the winget they start, offline)
- Program updates: when winget cannot check (an old winget on Windows 10, a source that cannot be opened), Sweep says so and offers to check again, instead of reporting that every program is up to date
- Older winget versions work: flags they do not know are left out, and Sweep suggests updating App Installer from Microsoft Store

## 1.0.25 - 2026-11-08
- Checking for a new Sweep version works on networks that cut the connection to api.github.com or share one address among many users (GitHub allows 60 API checks an hour per address): Sweep then reads the latest release from github.com itself and takes the installer's SHA-256 from SHA256SUMS.txt

## 1.0.24 - 2026-11-08
- Sweep's own update no longer pops up or starts while programs are updating or installing, or while Sweep cleans: it waits until the task is done. "Update" pressed meanwhile installs Sweep right after it
- The download of a new Sweep version survives a dropped connection: it continues where it stopped, up to five tries, instead of failing with "connection closed"
- The downloaded installer is started only when its SHA-256 matches the one published with the release
- Clear messages instead of raw errors when GitHub cannot be reached or limits update checks, with the download progress in percent
- Program updates and installs: a dropped connection or a busy vendor server (for example HTTP 504 from GitHub, where 7-Zip and many others are hosted) gets one more try a few seconds later, and is then reported as a connection or server problem instead of "Installer error"

## 1.0.23 - 2026-11-01
- Program updates: the ticks next to "Catalogue" and "Sources" no longer stand crooked after the check moves on
- Temp files are cleaned only when older than a day, so an installer or program that is running keeps what it unpacked today
- Files Windows will replace at the next restart are never moved, and the Windows Update cache stays while an update is installing or waits for a restart
- Junk on drives: temp files and unfinished downloads from today are kept, and program data (AppData, browser and app databases) is no longer searched, so a database journal is never taken for an old log
- Recent-file lists are your history, not errors: they are not ticked on the Registry page and "Clean what was found" leaves them alone
- Removing Xbox Game Bar also switches game capture off, so Windows no longer asks for an app to open "ms-gamingoverlay" links
- Built-in Windows apps: an app set to open links (new Outlook for mail, say) is marked too; Teams, Xbox and Outlook say when to keep them

## 1.0.22 - 2026-11-01
- Overview: one "Analyze" button checks junk, junk on every drive, the registry, startup, privacy and program updates, with a result row for each that opens its page. Nothing runs until you press it
- "Clean what was found" moves the ticked junk and drive junk to quarantine and fixes the registry problems with a backup and a restore point; startup, privacy and updates are only shown, never changed by it
- Cleaning keeps the programs you chose to open videos, photos and documents. The thumbnail cache no longer takes the icon cache with it, so file icons do not turn blank or wrong until a restart
- MuiCache loses only the names of programs that are gone, so "Open with" and Default apps keep their program names
- Microsoft Store app aliases and plain commands such as rundll32.exe are no longer taken for missing files in App Paths and startup entries
- Built-in Windows apps: an app that opens some file types now (Media Player for videos, say) is marked with those types, because removing it makes Windows forget that choice
- Guard never removes an app you picked again to open files, and stops watching it
- Disks: a drive's Recycle Bin is no longer ticked by default, like the Recycle Bin on the Junk page
- Registry page: backup labels show the date instead of "{0}"

## 1.0.21 - 2026-11-01
- Startup is read again every time you open the page, come back to Sweep's window or press "Scan again": programs that add themselves while Sweep is open now show up, marked "new"
- Startup shows everything Task Manager shows: Microsoft Store apps (new Teams, Spotify and others) and the all-users Startup folder join the Run keys and your own Startup folder
- Startup states are read like Task Manager reads them, so items switched off elsewhere no longer look switched on; entries whose name starts with "PS" are no longer dropped
- Nothing is checked by itself at start: system facts are read quietly in the background and junk is measured only when you press Check
- Quarantine and registry backups can be deleted one by one; "Delete everything" also removes registry, task and service backups
- After an uninstall, "All works, delete the copies" removes the program's last traces; copies older than 30 days go by themselves (can be turned off in Settings)
- Leftover registry keys that an installer locked against deletion are unlocked, backed up in full and removed; system keys are never touched
- Read-only files in quarantine are deleted too
- Started from a PowerShell 7 window, Sweep no longer loses PowerShell features such as scheduled tasks and permissions

## 1.0.20 - 2026-10-25
Bug fixes and polish, nothing new.
- Russian Windows: startup entries, folders and program paths with Cyrillic names are read correctly, so their switches work (PowerShell answered in the console code page)
- Quarantine: restoring never deletes what could not be put back; such files stay in the quarantine
- Uninstall leftovers that are locked keep a copy in quarantine before they are removed at the next restart
- Scheduled tasks removed with a program come back with the rest of its backup on the Registry page
- Junk cleaning never reaches outside known folders, even when a Windows folder variable is empty
- The drive scan no longer follows links into other folders and drives
- One task at a time: a second click while Sweep works shows a hint instead of starting a parallel job
- Numbers in Russian use a decimal comma (4,7 ГБ, 29,4 с); big sizes have no ".0"
- Nothing is cut or runs out of its card in a narrow window: Programs tabs, Overview, Boost buttons, Disks, About buttons, Boot chart labels
- Settings and About describe correctly when Sweep goes online
- Restore points: the Windows frequency limit is always put back
- No console window flashes while leftovers are removed

## 1.0.19 - 2026-10-25
- Store apps (App Installer, Teams, ChatGPT, Claude and others) show their own logo in the updates list
- An "open" badge on programs that are running right now: an open program often cannot be replaced by its installer
- When an update leaves the version unchanged, the row says why (for example, the program was open), stays in the list and can be updated again with one click
- The update counter and the badges count only updates that surely belong to your programs; look-alikes are shown but not counted
- Look-alikes are named without the version: "FlClashX" instead of "FlClashX, версия 0.4.2"

## 1.0.18 - 2026-10-25
- Program updates: nothing is ticked by itself any more. Tick what you want and press "Update selected", or take everything with "Update all"
- A progress bar with a percentage while Sweep looks for updates, in three steps: the winget catalogue, the sources, the final check
- Every update shows a percentage for its download and install, and the queue shows an overall one
- Correct versions: winget's tables are read in full, so no name, id or version is cut short; where winget only knows "older than 3.14.7", Sweep shows the real version from Windows
- After an update Sweep reads the installed version again and shows "Updated to x.y"; if the version did not change, it says so
- Forks and look-alikes are caught: when the catalogue entry is another program (FlClash X was offered FlClash by another author), the row is marked and cannot be ticked; "Same program" overrides it if you are sure
- "Package not found" fixed: when winget lists an update but then does not see the program installed, Sweep installs the new version over the old one, as long as Windows still lists the program
- What's new: the release notes of each update, straight from the catalogue
- New Install tab on the Programs page: 45 popular free programs by category, ready-made sets (fresh Windows, gaming, work) and a search through the whole winget catalogue, with the same live progress and SHA-256 check
- Terms of use and the privacy policy describe catalogue search and installs, so they are shown once more for your consent

## 1.0.17 - 2026-10-25
- Program updates: a selection bar above the list with a select-all checkbox, "All", "All but major" and "None", and a counter of selected programs
- Click anywhere on a program's row to tick or untick it
- "Update selected" installs the ticked programs one after another, and each waiting program shows its place in the queue
- Live progress for every update: a bar with the megabytes downloaded, the total size and the speed, then an installing stage, so it is always clear that Sweep is working. winget now runs inside a hidden pseudo console, the only way it reports its download as it happens
- The window title bar follows Sweep's theme: dark in the dark theme and light in the light one (exact colours on Windows 11, a dark frame on Windows 10)
- The project moved to github.com/drakedog-dev/sweep; Sweep checks for its own updates at the new address
- Build tools updated (GitHub Actions on Node 24)

## 1.0.16 - 2026-10-25
- Program updates: a new Updates tab on the Programs page finds installed programs that have a newer version, using winget, the package manager built into Windows 10 and 11
- Every update shows where the installer comes from (7-zip.org, videolan.org, github.com/notepad-plus-plus and so on) and is checked against its SHA-256 before it runs
- Update the ticked programs one by one or a single program with its own button; major upgrades are not ticked by default, any program can be hidden, and a restore point is created first
- Optional daily check with a counter on the Programs item in the sidebar and a tip on the Overview; nothing is installed without your click
- Uninstalling Sweep now also removes its scheduled tasks (Guard and the weekly clean)
- Terms of use and the privacy policy describe the new winget connections, so they are shown once more for your consent
- New repository look: redesigned README, privacy policy, security policy, contribution guide, issue forms, and a Linux pipeline with lint, unit tests and an interface test next to the Windows self-test
- Release pages now list the SHA-256 of the installer

## 1.0.15 - 2026-10-25
- Programs: a thorough uninstaller that lists every installed program with its real icon, size, publisher and install date, with search and sorting
- Runs the program's own uninstaller (quietly when it supports it), waits for it to finish, then finds what it left behind in program folders, AppData, ProgramData, the registry, shortcuts, Run entries, scheduled tasks and services
- Force mode for programs whose uninstaller is broken, missing or refuses to work; locked files are removed at the next restart
- Only items that surely belong to the program are ticked; files go to quarantine, registry keys, tasks and services are backed up, and a restore point is created first
- Built-in Windows apps moved to a second tab of the same page
- Every page of the released build is opened automatically before publishing, and the Windows self-test uninstalls a test program end to end

## 1.0.14 - 2026-10-25
- Boot X-ray: how long Windows takes to start, split into "until the desktop" and "after sign-in", a chart of recent boots and what slows them down in seconds, straight from Windows' own diagnostics log
- Remove a boot culprit from startup in one click, then restart and watch the new bar show the seconds you saved
- Guard: big Windows updates often switch tracking back on and reinstall promoted apps; Guard checks after sign-in and once a day, notifies you or puts everything back by itself, and keeps a history
- A Windows restore point is created before big changes (at most once a day; can be turned off in Settings)
- Overview shows the last boot time; confirmation before restarting the PC

## 1.0.13 - 2026-10-25
- Privacy switches now work like Windows Settings: on means the Windows feature (tracking, ads, suggestions) is active, off means it is disabled
- New version reminder that lists what changed, with Update, Remind me later and Skip this version
- Settings: choose how new versions arrive (ask me, install automatically or do not check)
- What's new window after every update
- Terms of use on first start and in the installer
- Release notes are now published from this changelog

## 1.0.12 - 2026-10-25
- One consistent icon set across the menu, tiles and lists
- Cleaner light theme with a light status bar and clearly visible switches
- Overview: tiles of equal height with disk and startup bars, quick actions for tracking, memory and drives
- Real video memory size for modern graphics cards (Windows reports at most 4 GB)
- Complete Russian translation of startup sources, CPU details and accent colours

## 1.0.11 - 2026-10-25
- Prepared for free code signing by SignPath Foundation; product name and version in file properties
- The privacy warning appears only when an item really stayed on

## 1.0.10 - 2026-10-25
- Recognises an antivirus blocking privacy changes and explains how to add Sweep to Kaspersky trusted applications

## 1.0.9 - 2026-10-25
- Open log button on the Privacy and Settings pages

## 1.0.8 - 2026-10-25
- Every privacy change is verified after writing; the log records what was written, what was read back and the installed antivirus

## 1.0.7 - 2026-10-25
- Asks for administrator rights when needed and continues the action after the UAC prompt
- Privacy items are applied one by one and the real state is read back afterwards
- Browser history cleaning for Chrome, Edge, Yandex, Brave, Vivaldi, Opera and Firefox; passwords, bookmarks, autofill and open tabs are kept
- The interface is always drawn by the CPU, so the mouse cursor and games stay smooth

## 1.0.6 - 2026-10-25
- Automatic update check on start

## 1.0.0 - 2026-10-25
- Full rewrite in Python and Qt Quick: new interface, PC profile with adaptive recommendations, live monitors, quarantine, English and Russian
