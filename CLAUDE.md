# Sweep: working notes for Claude

Sweep is a free, open-source (MIT) Windows 10/11 cleaner: Rust, window in Slint, everything drawn by the processor.
Repository: `drakedog-dev/sweep`. Version 1.x (Python, PySide6) lives in the branch `1.x` and gets no new work.

## Words

- Everything on GitHub is in English only, the interface is in Russian and English. No em dashes in any of it.
- No names, no real e-mail addresses and no links to chats, in files, commits and releases alike. The repository is public.

## Rules for every change

- Nothing happens without the user's click; everything is reversible (quarantine, `.reg` backups, restore point before big changes).
- Projects and documents are never junk, wherever they lie: `core/src/work.rs` knows them, and every new rule that may take
  a whole folder asks it.
- Games are left alone: `core/src/games.rs` knows the folders of programs and games, their launchers and the caches of
  shaders. Nothing searches for junk in them, and saves are shown but never ticked.
- Nobody is disturbed: what Sweep does by itself waits while something takes the whole screen (`sys::is_screen_taken`), and
  the folder of a running program is no junk (`fsx::running_from`). Windows lets go of such a folder, so do not count on it.
- No telemetry. A new network connection must be described in `PRIVACY.md` and in the first question of the window
  (`ask_for_terms` in `app/src/state.rs`), and `TERMS` there is raised so users are asked again.
- Never touch Windows activation or licensing.
- No Russian programs and no little-known browsers in the catalogue (`core/src/catalog.rs`).
- Two looks only, black and white, no accent colours and no pictures of our own: the glass takes the user's wallpaper.
- Words are written in both languages next to each other, `w.t("Очистить", "Clean")`.
- Every call to Windows has an answer in the made-up PC (`app/src/pc/`).

## Where things are

- `core/src/keep.rs`: what the user wants never touched (`keep` in the settings). `quarantine::must_stay` asks it before every
  move; a new rule that finds files asks it too, so they are not counted and offered.
- `core/` has no interface; every function takes a `Ctx` with the folders to work in. Decisions are plain code tested on
  any system, calls to Windows live only in `core/src/win/`. Services, scheduled tasks and built-in apps go through the
  `Host` trait (`ThisPc` on a real PC, `FakeHost` in tests).
- Data folder `%ProgramData%\Sweep`. The formats of `settings.json`, the quarantine manifest, `.reg` names and
  `history.json` are those of 1.x: 2.0 is an update of it (same AppId, folder and task names in `installer/Sweep.iss`).
- `app/ui/`: `main.slint` (menu, title bar, questions, search), `overview.slint`, `page.slint` (one frame for all other
  pages), `model.slint` (what pages show), `theme.slint`. `app/src/pages.rs` fills them; `FAMILIES` are pages with tabs.
- `app/src/glass.rs`, `wall.rs`: the glass. `relief.rs`: the map of 78 blocks, ray-marched once for the size at hand and
  then put together from sprites; `overview.rs` decides what every block shows.
- `tray.rs` (window) and `core/src/win/tray.rs` (Windows): the icon next to the clock, its menu, notifications, and the word of a
  second copy or an installer. `App::say` shows a notification, `say_if_hidden` only when nobody sees the window.
- `core/src/space.rs`: what takes the room on a drive, and `about`, the words for well-known folders; `core/src/mft.rs` reads the file table of an NTFS drive
  (seconds), and where that is not possible the folders are walked through (minutes); `app/src/space.rs`: its page with the map. It only
  shows: nothing may ever be deleted from there.
- `core/src/before.rs`: what stood in the registry before a switch changed it. Whatever changes a setting of Windows notes it there first and brings
  exactly that back.
- `peek.rs`: the files behind a row, a page on top of the one it was opened from.
- `core/src/winget/source.rs`: who may be updated or installed. Only what has a proof (the list `MAKERS` with the download addresses of known makers, or the
  program itself names the same site); everything else is shown with its `Doubt` and cannot be ticked. There is no "update it anyway", and there shall be none.
  `tests/winget.rs` holds the 41 offers against the catalogue of the day: when a maker moves, its line in `MAKERS` has to follow.
- `installed.rs` removal in six steps (`core/src/uninstall/watch.rs` notices an uninstaller that hangs), `market.rs` updates, installs and their queue, `watch.rs` Guard, `own.rs` Sweep's own updates.
- `app/fonts/` are cuts of Inter made by `tools/fonts.py`; `app/sweep.ico` and `docs/logo.png` by `tools/app_icon.py`;
  the button and the numbers of the README by `tools/download_button.py` and `tools/readme_strip.py`; icons by `tools/icons.py`; `installer/THIRD-PARTY.txt` by `tools/licences.py` (after every change of `Cargo.lock`).
- The Slint badge in `README.md` is a condition of its licence. Do not remove it.

## Run and check

```bash
cargo run -p sweep-app -- --demo                    # a made-up PC; the only mode on Linux (needs libfontconfig-dev)
cargo run -p sweep-app -- --shots out --wall some.png [--size 2] [--only en-]    # pictures of every page
cargo test && cargo test -p sweep-app
cargo clippy --all-targets -- -D warnings && cargo clippy -p sweep-app --all-targets -- -D warnings
cargo clippy -p sweep-core --all-targets --features wincheck -- -D warnings      # Windows code, checked on Linux
```

`cfg(windows)` code of `app` is compiled only by CI. The tests in `core/tests/` can be type-checked on Linux: copy one without
its `#![cfg(windows)]` line, `cargo check -p sweep-core --tests --features wincheck`, and delete the copy. `tools/look.py` uses the real window with the mouse: when the layout
moves, its coordinates (for 1220 x 800) move too. `tools/installer_test.py` installs over 1.0.31.

## Reading CI results

Reports are git notes, pictures and the program are one commit without a past:

```bash
git fetch origin "+refs/notes/*:refs/notes/*"
git notes --ref=linux show HEAD; git notes --ref=windows show HEAD; git notes --ref=window show HEAD; git notes --ref=installer show HEAD; git notes --ref=release show HEAD
git fetch origin +refs/builds/window:refs/builds/window && git archive refs/builds/window | tar -x
```

## Releases

- A release is built when `version` in `Cargo.toml` becomes a plain number on `main`. Notes come from `CHANGELOG.md`.
- `CHANGELOG.md`: `## 2.3.0 - 2026-12-28`, one line about what matters most, then `### New`, `### Better`, `### Fixed`,
  `### Removed`. Points under New begin with a bold name. Then `python3 tools/readme_news.py` brings README.md up to date (CI
  checks it), `docs/news.webp` is a picture of the main novelty (README and release notes), and `NEWS` in `app/src/own.rs` tells the same in both languages inside Sweep.
- Push changes first (branch `next` runs the same checks), wait for green, then change the version in a commit of its own.
- Code signing through SignPath Foundation is prepared in `release.yml` and switches on once `SIGNPATH_API_TOKEN` and
  `SIGNPATH_ORGANIZATION_ID` exist. The application has not been sent yet.

## Good to know

- The manifest makes UTF-8 the encoding of the process, so `CP_ACP` is not the encoding of Windows (`ansi_text` in
  `core/src/win/mod.rs`). The integration tests of `core` get the same manifest from `core/build.rs`.
- The account was renamed once. Old versions of Sweep rely on GitHub's redirect from the old name, so a repository with it must never be made again.
- Commits are made as `drakedog-dev` with the address GitHub gives (`...@users.noreply.github.com`).
- Kaspersky silently blocks registry writes of unsigned programs; Sweep names the antivirus when a change did not stick.
- winget holds back its progress when its output goes to a pipe; `core/src/win/conpty.rs` runs it in a hidden console.
- winget sometimes links a fork to the original (FlClash X to chen08209.FlClash): `winget/identity.rs` compares name and author.
- The Restart Manager closes everything that has a file open, also those who only look at it. On the PC of CI that is the
  watchman of GitHub, and the run stands still for ever. So `installer/Sweep.iss` asks Sweep itself to close.
- Some installers refuse administrator rights (Spotify): `winget/user.rs` starts winget as the signed-in user.
