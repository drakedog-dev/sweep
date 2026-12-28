# Privacy policy

*Applies to Sweep 2.0 and later. Last updated: 28 December 2026.*

**In short:** Sweep has no accounts, no analytics, no ads and no telemetry. It does not collect, store or send personal data.

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## Network connections

Sweep makes exactly these connections, and no others:

| When | Who connects | Where | What is sent |
|---|---|---|---|
| When Sweep is opened (once an hour at most), once a day while it stays open or next to the clock, and when you press **Check for a new version** in Settings → About. To switch it off: Settings → **Tell about new versions of Sweep** | Sweep | `api.github.com`, or `github.com` when the first does not answer | An ordinary request for the latest release |
| When you press **Update Sweep** | Sweep | `github.com` and GitHub's download servers | A request for the installer |
| When you open **Updates** or press **Check again** there, and once a day, while Sweep is open or next to the clock, if you switch on **Check once a day** | winget, the package manager of Windows | The winget catalogue of Microsoft (`cdn.winget.microsoft.com`) | A request for the catalogue |
| When you open **Install**, and when you search the whole catalogue there | winget | The winget catalogue of Microsoft | A request for the catalogue. Your search words are compared with it on your PC |
| When you update or install a program | winget | The download address of its maker, for example `7-zip.org` | A request for that installer |

Sweep uses only this catalogue. Other sources of winget, Microsoft Store included, are not asked.

GitHub, Microsoft and the makers of programs receive what every web server receives with a request, such as your IP address. Their own privacy policies apply. Sweep adds no identifiers, no statistics and nothing about your computer.

The wallpaper behind the menu is read from your disk to draw the glass. It is kept in memory only.

## What is stored on your computer

Everything stays in `C:\ProgramData\Sweep`:

- `settings.json`: your choices, such as the language, the look, ticked kinds of junk, folders never to be touched, what the cross of the window does, Guard, hidden updates, the version of Sweep that was open last;
- `log.txt`: a technical log of actions and errors. You can open its folder from Settings → About and share the file yourself when you report a problem;
- `history.json`: what Sweep did and when, shown on the Quarantine page under History, where it can be cleared;
- `Quarantine` and `RegBackup`: removed files and registry backups, so changes can be undone.

Uninstalling Sweep removes the program and its scheduled tasks. This folder stays, so that nothing in quarantine is lost. Delete it yourself when you do not need it any more.

## Contact

Questions about privacy: [open an issue](https://github.com/drakedog-dev/sweep/issues/new/choose).
