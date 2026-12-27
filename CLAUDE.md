# Sweep: working notes for Claude

Sweep is a free, open-source (MIT) Windows 10/11 cleaner and optimiser: Python 3.12, PySide6 6.8 with a QML interface drawn by the CPU (`QT_QUICK_BACKEND=software`). Maintainer: Alex (Drakedog), GitHub `drakedog-dev`.

## Talking to the maintainer

- Reply in Russian. Be direct and concrete; give copy-paste-ready results.
- No em dashes in any text written for him or for users (UI strings, README, changelog, messages).
- The changelog, release notes and code comments are in English.

## Where things are

| Path | What |
|---|---|
| `app/main.py` | Entry point: UAC, `--auto`, `--guard`, `--ui-test`, themed title bar |
| `app/sweep/bridge.py` | `App` QObject: every property and slot QML uses; `_run` (busy) and `_bg` (not busy) workers |
| `app/sweep/*.py` | One module per feature: `cleaner`, `tweaks` (privacy, services, startup), `uninstall`, `updates` (winget: scan, look-alike check, upgrade, install, search), `catalog` (programs offered on the Install tab), `selfupdate` (Sweep's own release check and resumable, checksum-verified download), `conpty` (pseudo console for live winget progress), `history` (what Sweep did and when, for the History page), `guard`, `boot`, `extras`, `winframe` |
| `app/sweep/i18n.py` | All UI strings, `ru` and `en` |
| `app/qml/` | `Main.qml`, `pages/`, `components/`, `Sweep/Theme.qml` (colours, Lucide icon map) |
| `app/tests/` | `test_updates.py`, `test_selfupdate.py` and `test_history.py` (run anywhere), `selftest.py` (Windows only, changes and restores real settings) |
| `tools/` | `make_icon_font.py` (Lucide subset), `make_app_icon.py` (draws `app/sweep.ico` and `docs/logo.png` smoothly at every size), `ci_report.py` (CI reports as git notes) |

## Run and check

```bash
pip install -r app/requirements.txt ruff
python app/main.py                                # Linux/macOS: demo mode with sample data
QT_QPA_PLATFORM=offscreen python app/main.py --ui-test --no-elevate   # every page, fails on any QML warning
python app/tests/test_updates.py
python app/tests/test_selfupdate.py
python app/tests/test_history.py
ruff check app tools
```

## Rules for every change

- Nothing happens without the user's click; everything is reversible (quarantine, `.reg` backups, restore point before big changes).
- No telemetry. A new network connection must be described in `PRIVACY.md`, `app/installer/terms-*.txt` and `terms.4`, and `TERMS_VERSION` in `bridge.py` is raised so users accept again.
- Never touch Windows activation or licensing.
- New strings go to `i18n.py` in both languages; new icons go to the `icons` map in `Theme.qml`, then run `tools/make_icon_font.py`.
- Every Windows call needs demo data for non-Windows systems.
- Rounded shapes with a gradient use `GradRect` (a Canvas), never a `Rectangle` with `gradient:`: the software renderer draws those corners stair-stepped.

## Releases

- A release is built when `APP_VERSION` in `app/sweep/platform.py` changes on `main` (keep `pyproject.toml` in step). Release notes come from the matching `## x.y.z` section of `CHANGELOG.md`.
- Push code changes first without a version bump, let the Windows self-test pass, then bump the version in a second commit.
- Code signing through SignPath Foundation is prepared in `release.yml` and switches on once `SIGNPATH_API_TOKEN` and `SIGNPATH_ORGANIZATION_ID` exist. The application has not been sent yet.

## Reading CI results

Every workflow attaches a report to the tested commit as a git note, so results can be read with git alone:

```bash
git fetch origin "+refs/notes/*:refs/notes/*"
git notes --ref=selftest show HEAD     # Windows self-test: all checks, winget, title bar, log tail
git notes --ref=build show HEAD        # release build: version, release notes, smoke test
git notes --ref=lint show HEAD         # Linux: ruff, unit tests, demo UI test
```

## The Rust version (branch `rust-core`, folder `rust/`)

Sweep 2.0 is written anew in Rust next to 1.x; 1.0.x on `main` stays as it is and gets only fixes. Interface: Slint, by the
designer's mock-up. Details in `rust/README.md`.

- `rust/core` has no interface; every function takes a `Ctx` with the folders to work in. Decisions are plain code tested on
  any system, calls to Windows live only in `rust/core/src/win/`.
- Data folder `%ProgramData%\Sweep Beta`, never `Sweep`. The formats of the quarantine manifest, `.reg` backup names and
  `history.json` are those of 1.x, so 2.0 can take them over.
- Everything 1.x does is ported to the core. `rust/app` is the window (Slint, software renderer): one page frame
  (`ui/page.slint`) that `src/pages.rs` fills, glass made on the processor from the user's own wallpaper (`src/glass.rs`,
  `src/wall.rs`; Sweep has no background of its own). Colours and glass curves are the designer's. All twenty sections are there. `installed.rs` is the list of
  programs with the removal in six steps, `market.rs` updates, installs and their queue, `watch.rs` Guard, `own.rs` Sweep's own new versions, `pc/` everything the
  window asks the PC for, with a made-up PC next to it (`--demo`). New in 2.0:
  `uninstall::leftovers::of_gone` (traces of programs that are long gone), `uninstall::run_all` (several programs at once),
  `quarantine::free_now` (free the space of one cleaning at once). `actions.rs` holds what one click does in several steps.
- Services, scheduled tasks and built-in apps go through the `Host` trait (`ThisPc` on a real PC, `FakeHost` in tests).
- Checks: `cargo test`, `cargo clippy --all-targets -- -D warnings`, and for the Windows code on Linux
  `cargo clippy -p sweep-core --all-targets --features wincheck -- -D warnings`.
- CI (`rust.yml`, only this branch) runs on real Windows and compares every scan with 1.x (`rust/tools/compare.py`). Reports:
  `git notes --ref=rust-windows show HEAD`, `--ref=rust-linux`, `--ref=rust-window`. The last one opens the real window; the
  program and the pictures (it installs and removes two programs with the mouse): `git fetch origin +refs/builds/window:refs/builds/window`.
- `rust/installer/Sweep.iss` installs it as "Sweep Beta" next to 1.x; CI builds it, installs, updates and uninstalls it.
- Nothing is released from this branch. Do not merge it into `main` and do not push anything as `beta`: `release.yml` would act.

## Good to know

- The repository was renamed from `pabloescobarbl-ops/sweep`. Versions up to 1.0.16 check for updates at the old address and rely on GitHub's redirect, so that name must never be used again.
- Kaspersky puts unsigned programs into a restricted group and silently blocks their registry writes; Sweep detects this and shows a hint.
- winget holds back its progress bar when its output goes to a pipe; `conpty.py` runs it in a hidden pseudo console so the download progress arrives live.
- winget tables (upgrade, search, show, list) are read from a 512-column pseudo console through `updates.vt_screen`, so nothing is shortened with "…"; the pipe is only the fallback.
- winget sometimes links a fork to the original (FlClash X to chen08209.FlClash). `updates.check_identity` compares the installed name and GitHub author with the catalogue; suspect rows cannot be ticked until the user presses "Same program".
- When `winget upgrade` answers NO_APPLICATIONS_FOUND, `updates.upgrade` installs over the old version (only if Windows still lists the program) and then reads the installed version again.
- Sweep opens once: a second start asks the open copy through a local pipe (`INSTANCE` in `main.py`) to show its window and leaves. Copies Sweep restarts itself as (`--page`, `--do`) skip that check.
- Windows gives Store apps as package names (`SpotifyAB.SpotifyMusic`), not display names: `updates.store_name_match` compares the part after the publisher.
- Text and icons in status colours use `Theme.good/warn/bad` and `Theme.accentText`; these get deeper shades on the light theme. `Theme.accent2` is for fills only.
- Open questions: a paid Pro tier (the leaning is open code with a licence key, to stay eligible for SignPath) and the SignPath application.
