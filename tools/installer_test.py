"""Installs the newest Sweep 1.x, lets it work, puts this version over it and looks whether everything was kept.

    python tools/installer_test.py SETUP_EXE FOLDER_FOR_PICTURES

CI only: it installs and removes Sweep on the PC it runs on."""
from __future__ import annotations

import ctypes
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.request
import winreg
from ctypes import wintypes
from pathlib import Path

import look
from look import check, press, rect, shot

OLD = "1.0.31"
OLD_URL = f"https://github.com/drakedog-dev/sweep/releases/download/v{OLD}/"
APP = Path(os.environ["ProgramFiles"]) / "Sweep"
DATA = Path(os.environ["ProgramData"]) / "Sweep"
MENU = Path(os.environ["ProgramData"]) / r"Microsoft\Windows\Start Menu\Programs\Sweep"
OLD_FILE = Path(os.environ["SystemRoot"]) / "Temp" / "sweep-installer-test.tmp"
SILENT = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]


def run(file: Path, *args: str, seconds: int = 180) -> int | None:
    """Waits for this program only, not for the Sweep it may open."""
    p = subprocess.Popen([str(file), *args])
    try:
        return p.wait(seconds)
    except subprocess.TimeoutExpired:
        p.kill()
        return None


def fetch(name: str) -> bytes:
    with urllib.request.urlopen(OLD_URL + name, timeout=120) as r:
        return r.read()


def listed() -> list[str]:
    """What the list of installed programs of Windows says about Sweep."""
    found = []
    for view in (winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", 0, winreg.KEY_READ | view) as all_:
            for n in range(winreg.QueryInfoKey(all_)[0]):
                with winreg.OpenKey(all_, winreg.EnumKey(all_, n)) as one:
                    try:
                        if str(winreg.QueryValueEx(one, "DisplayName")[0]).startswith("Sweep"):
                            found.append(winreg.QueryValueEx(one, "DisplayVersion")[0])
                    except OSError:
                        pass
    return found


def running() -> list[int]:
    said = subprocess.run(["powershell", "-NoProfile", "-Command", "(Get-Process Sweep -ErrorAction Ignore).Id"], capture_output=True, text=True).stdout
    return [int(x) for x in said.split()]


def stop() -> None:
    for pid in running():
        subprocess.run(["taskkill.exe", "/F", "/PID", str(pid)], capture_output=True)
    time.sleep(1)


def is_task(name: str) -> bool:
    return subprocess.run(["schtasks.exe", "/Query", "/TN", name], capture_output=True).returncode == 0


def fresh(setup: Path, version: str) -> None:
    """On a PC that never had Sweep: install, update over the open window, uninstall."""
    subprocess.run(["cmd.exe", "/C", "rmdir", "/S", "/Q", str(DATA)], capture_output=True)
    check("it installs", run(setup, *SILENT) == 0 and (APP / "Sweep.exe").exists())
    check("it is in the Start menu", (MENU / "Sweep.lnk").exists())
    check("Windows lists it once", listed() == [version], str(listed()))
    p = subprocess.Popen([str(APP / "Sweep.exe")])
    hwnd = look.window_of(p.pid)
    check("the installed program opens", bool(hwnd))
    look.user32.SetForegroundWindow(hwnd)
    time.sleep(3)
    shot("fresh-first-start")
    check("the first start asks about the terms", look.accept(hwnd))
    time.sleep(3)
    shot("fresh-accepted")
    run(setup, *SILENT, "/CLOSEAPPLICATIONS", "/RELAUNCH=1")
    time.sleep(4)
    check("an update closes it", p.poll() is not None)
    if p.poll() is None:
        shot("fresh-not-closed")
        print((DATA / "log.txt").read_text("utf-8")[-3000:])
    check("and opens it again", bool(running()))
    stop()
    closing()
    a_game()
    p = subprocess.Popen([str(APP / "Sweep.exe")])
    look.window_of(p.pid)
    time.sleep(3)
    uninstall()
    check("the uninstaller closes the open Sweep", p.poll() is not None)


class User(ctypes.Structure):
    """Who uses a file, as the Restart Manager says."""
    _fields_ = [("pid", wintypes.DWORD), ("since", wintypes.DWORD * 2), ("name", ctypes.c_wchar * 256), ("service", ctypes.c_wchar * 64),
                ("kind", ctypes.c_int), ("status", wintypes.ULONG), ("session", wintypes.DWORD), ("restartable", wintypes.BOOL)]


def close_by_windows() -> tuple[int, float]:
    """Asks the Restart Manager to close whatever holds Sweep.exe, the way installers do. Its answer (0 is good) and the time.

    A watchman of GitHub looks into every program that has just been started. For as long as he does, the Restart Manager
    would close him as well, and with him the connection of this PC: so it is asked again until Sweep is alone."""
    rm = ctypes.windll.rstrtmgr
    for _ in range(40):
        session, key = wintypes.DWORD(), ctypes.create_unicode_buffer(64)
        rm.RmStartSession(ctypes.byref(session), 0, key)
        files = (ctypes.c_wchar_p * 1)(str(APP / "Sweep.exe"))
        rm.RmRegisterResources(session, 1, files, 0, None, 0, None)
        needed, count, why, users = wintypes.UINT(), wintypes.UINT(20), wintypes.DWORD(), (User * 20)()
        rm.RmGetList(session, ctypes.byref(needed), ctypes.byref(count), users, ctypes.byref(why))
        others = [u.name for u in users[:count.value] if not u.name.lower().startswith("sweep")]
        if not others:
            break
        print("      also looks at Sweep.exe:", others)
        rm.RmEndSession(session)
        time.sleep(0.25)
    else:
        return -1, 0.0
    t = time.time()
    said = rm.RmShutdown(session, 0, None)
    took = time.time() - t
    rm.RmEndSession(session)
    return said, took


def closing(times: int = 2) -> None:
    """Closes Sweep the way an installer does, through the Restart Manager of Windows, at different moments of its start."""
    slow = []
    for wait in (0.1, 0.5, 1, 1.7, 2.5, 3.5, 5, 7) * times:
        p = subprocess.Popen([str(APP / "Sweep.exe")])
        hwnd = look.window_of(p.pid)
        time.sleep(wait)
        said, took = close_by_windows()
        if said or took > 5 or p.poll() is None:
            shown = bool(look.user32.IsWindowVisible(hwnd))
            threads = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {p.pid}).Threads | Group-Object ThreadState, WaitReason | ForEach-Object {{ \"$($_.Name) $($_.Count)\" }}"], capture_output=True, text=True).stdout.split("\n")
            slow.append(f"{wait} s after the start: answer {said} after {took:.1f} s, the window is {'there' if shown else 'gone'}, {threads}")
            shot(f"closing-{len(slow)}")
            p.kill()
    check("an installer closes it at any moment", not slow, "; ".join(slow))
    file = DATA / "settings.json"
    file.write_text(json.dumps(json.loads(file.read_text("utf-8")) | {"closeAction": "tray"}), "utf-8")
    p = subprocess.Popen([str(APP / "Sweep.exe")])
    hwnd = look.window_of(p.pid)
    look.move(hwnd, 180, 90)
    look.user32.SetForegroundWindow(hwnd)
    time.sleep(4)
    press(hwnd, -24, 31, 2)
    hidden = p.poll() is None and not look.user32.IsWindowVisible(hwnd)
    said, took = close_by_windows()
    time.sleep(1)
    check("and next to the clock too", hidden and p.poll() is not None, f"hidden: {hidden}, answer {said} after {took:.1f} s")
    if p.poll() is None:
        p.kill()


def a_game() -> None:
    """A window on the whole screen: what the scheduled tasks start waits until it is over, and an installer can still close it."""
    game = subprocess.Popen([sys.executable, "-c", "import tkinter; w = tkinter.Tk(); w.attributes('-fullscreen', True, '-topmost', True); "
                                                   "w.configure(bg='#203040'); w.after(500, w.focus_force); w.mainloop()"])
    time.sleep(6)
    state = ctypes.c_int()
    ctypes.windll.shell32.SHQueryUserNotificationState(ctypes.byref(state))
    guard = subprocess.Popen([str(APP / "Sweep.exe"), "--guard"])
    time.sleep(8)
    shot("game")
    check("Sweep waits while a game takes the screen", guard.poll() is None, f"Windows says {state.value}")
    said, took = close_by_windows()
    time.sleep(1)
    check("an installer closes the one that waits", guard.poll() is not None, f"answer {said} after {took:.1f} s")
    if guard.poll() is None:
        guard.kill()
    guard = subprocess.Popen([str(APP / "Sweep.exe"), "--guard"])
    time.sleep(3)
    waited = guard.poll() is None
    game.kill()
    try:
        guard.wait(40)
    except subprocess.TimeoutExpired:
        guard.kill()
    check("and goes on when the game is over", waited and guard.returncode == 0, f"waited: {waited}, {guard.returncode}")


def uninstall() -> None:
    run(APP / "unins000.exe", "/VERYSILENT", "/SUPPRESSMSGBOXES")
    end = time.time() + 30
    while time.time() < end and (APP / "Sweep.exe").exists():
        time.sleep(1)
    check("it uninstalls", not (APP / "Sweep.exe").exists() and not listed())


def over_old(setup: Path, version: str) -> None:
    """Sweep 1.x with settings, a cleaning in quarantine and Guard; then this version over it."""
    subprocess.run(["cmd.exe", "/C", "rmdir", "/S", "/Q", str(DATA)], capture_output=True)
    name = f"Sweep-Setup-{OLD}.exe"
    body, sums = fetch(name), fetch("SHA256SUMS.txt").decode()
    check(f"Sweep {OLD} is downloaded", hashlib.sha256(body).hexdigest() in sums.lower())
    old_setup = Path(os.environ["RUNNER_TEMP"]) / name
    old_setup.write_bytes(body)
    check(f"Sweep {OLD} installs", run(old_setup, *SILENT, seconds=300) == 0 and (APP / "_internal").exists())

    OLD_FILE.write_text("a file of the test")
    os.utime(OLD_FILE, (time.time() - 3 * 86400,) * 2)
    DATA.mkdir(exist_ok=True)
    told = {"lang": "ru", "theme": "light", "accent": "violet", "closeAction": "tray", "termsAccepted": 3, "autoPurge": False,
            "junk": {"temp": True, "cache": False, "wu": False}, "window": {"max": False}, "progUpdates": {"auto": False, "skip": ["Git.Git"]}}
    (DATA / "settings.json").write_text(json.dumps(told), "utf-8")
    run(APP / "Sweep.exe", "--auto", "--no-elevate", seconds=300)
    check(f"Sweep {OLD} took the file to quarantine", not OLD_FILE.exists())
    for task, what in (("Sweep Guard", "--guard"), ("Sweep Auto Clean", "--auto")):
        subprocess.run(["schtasks.exe", "/Create", "/F", "/SC", "WEEKLY", "/TN", task, "/TR", f'"{APP / "Sweep.exe"}" {what}'], capture_output=True)
    old = subprocess.Popen([str(APP / "Sweep.exe"), "--no-elevate"])
    look.window_of(old.pid, 60)
    time.sleep(5)
    shot("upgrade-before")

    check("the new version installs over it", run(setup, *SILENT, "/CLOSEAPPLICATIONS", "/RELAUNCH=1", seconds=300) == 0)
    time.sleep(6)
    check("the old window is closed", old.poll() is not None)
    check("the files of Python and Qt are gone", not (APP / "_internal").exists(), str([x.name for x in APP.iterdir()]))
    check("Windows lists one Sweep, the new one", listed() == [version], str(listed()))
    check("one shortcut in the Start menu", [x.name for x in MENU.iterdir()] == ["Sweep.lnk"], str([x.name for x in MENU.iterdir()]))
    check("the tasks of Guard and the weekly cleaning stay", is_task("Sweep Guard") and is_task("Sweep Auto Clean"))
    pids = running()
    check("it opens by itself", len(pids) == 1, str(pids))
    hwnd = look.window_of(pids[0]) if pids else 0
    check("its window is there", bool(hwnd))
    if hwnd:
        look.move(hwnd, 180, 90)
        look.user32.SetForegroundWindow(hwnd)
        t0 = time.time()
        while time.time() - t0 < 180 and not look.can_clean(hwnd):
            time.sleep(1)
        check("no terms to accept again, junk is counted", look.can_clean(hwnd))
        shot("upgrade-overview")
        left, top, *_ = rect(hwnd)
        light = sum(look.ImageGrab.grab().getpixel((left + 262, top + 300))[:3]) > 600    # beside the text
        check("the light theme is the white look", light)
        press(hwnd, 100, 728, 2)
        shot("upgrade-quarantine")
        press(hwnd, 1089, 685, 6)                            # Put the files back
        shot("upgrade-returned")
        check("the file that 1.x cleaned goes back", OLD_FILE.exists())
        look.find("history")                                 # the window speaks Russian, a word of the other language fits too
        shot("upgrade-history")
        press(hwnd, -24, 31, 2)
    now = json.loads((DATA / "settings.json").read_text("utf-8"))
    kept = [k for k in ("lang", "theme", "junk", "autoPurge", "termsAccepted", "closeAction") if now.get(k) != told[k]]
    check("the settings are kept", not kept and now["progUpdates"]["skip"] == ["Git.Git"], str(kept))
    check("Guard looks without a window", run(APP / "Sweep.exe", "--guard", seconds=90) == 0)
    stop()
    uninstall()
    check("its tasks are gone", not is_task("Sweep Guard") and not is_task("Sweep Auto Clean"))
    end = time.time() + 30
    while time.time() < end and APP.exists():                # the uninstaller removes itself last
        time.sleep(1)
    check("its folder is gone", not APP.exists(), str([x.name for x in APP.iterdir()] if APP.exists() else ""))
    check("quarantine and settings stay", (DATA / "settings.json").exists())


if __name__ == "__main__":
    file, look.OUT = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    look.OUT.mkdir(parents=True, exist_ok=True)
    number = file.stem.removeprefix("Sweep-Setup-")
    stop()
    look.clear_desk()
    try:
        fresh(file, number)
        over_old(file, number)
    finally:
        print("failed:", look.failures or "nothing")
    sys.exit(1 if look.failures else 0)
