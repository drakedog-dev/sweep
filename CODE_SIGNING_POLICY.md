# Code signing policy

Windows releases of Sweep (`Sweep.exe` and `Sweep-Setup-x.y.z.exe`) are being prepared for free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). Until the project is approved, releases are published unsigned.

## How releases are built and signed

- Every release is built from the source code in this repository by GitHub Actions on GitHub-hosted runners (`.github/workflows/release.yml`): the Rust compiler produces `Sweep.exe`, Inno Setup produces the installer.
- Only these CI-built files are submitted to SignPath. Nothing built on a personal computer is ever signed.
- Each signing request is approved manually by an approver listed below.
- Only Sweep's own executables are signed. There are no other executables or libraries in the installer.

## Team roles

| Role | Members |
|---|---|
| Committers and reviewers | [Alex (Drakedog), GitHub: drakedog-dev](https://github.com/drakedog-dev) |
| Approvers | [Alex (Drakedog), GitHub: drakedog-dev](https://github.com/drakedog-dev) |

Multi-factor authentication is enabled for all team members on GitHub and SignPath.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Sweep collects no personal data and no telemetry. The connections it makes (GitHub for new versions of Sweep, the winget catalogue of Microsoft and the makers' download sites when you check, update or install programs) are listed in [PRIVACY.md](PRIVACY.md).

## System changes

Sweep changes Windows settings only when you press a button or flip a switch, and every change is described next to that switch. Deleted files go to a quarantine folder and can be restored; registry keys are backed up before cleaning; privacy switches and services can be switched back. Sweep is removed with the standard uninstaller (Settings → Apps in Windows), which also deletes the scheduled tasks Sweep created.
