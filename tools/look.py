"""Opens the real window on Windows, presses its buttons the way a person does and takes pictures of the screen.

    python tools/look.py PATH_TO_SWEEP_EXE FOLDER_FOR_PICTURES

CI only. It sets a wallpaper, and with SWEEP_SYSTEM_TESTS=1 it also cleans the PC and puts everything back."""
from __future__ import annotations

import ctypes
import faulthandler
import json
import os
import subprocess
import sys
import threading
import time
import winreg
from ctypes import wintypes
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageGrab

user32 = ctypes.windll.user32
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, *[ctypes.c_int] * 4, wintypes.UINT]
TOPMOST = wintypes.HWND(-1)
failures: list[str] = []
started: list[subprocess.Popen] = []
sys.stdout.reconfigure(line_buffering=True)
faulthandler.dump_traceback_later(1300, exit=True)          # says where it hangs before the step runs out of time


def check(what: str, ok: bool, more: str = "") -> None:
    print(("ok    " if ok else "FAIL  ") + what + (f"  ({more})" if more else ""))
    if not ok:
        failures.append(what)


def wallpaper(file: Path, size: tuple[int, int], shift: int) -> None:
    w, h = size
    img = Image.new("RGB", size, (14, 18, 40))
    d = ImageDraw.Draw(img)
    colours = [(196, 44, 150), (232, 96, 70), (40, 96, 230), (240, 176, 90), (16, 120, 130)]
    for i in range(5):
        x = (i * w // 5 + shift) % w
        d.ellipse((x - w // 4, h // 2 - w // 5 + (i % 3) * h // 6, x + w // 4, h // 2 + w // 3), fill=colours[(i + shift // 100) % 5])
    img.filter(ImageFilter.GaussianBlur(3)).save(file, quality=92)
    # Windows tells every window about it and waits for each of them, a stuck one can hold it for minutes
    done = threading.Thread(target=user32.SystemParametersInfoW, args=(20, 0, str(file), 3), daemon=True)
    done.start()
    done.join(12)
    print("      wallpaper", "still being set" if done.is_alive() else "set")
    time.sleep(2)


def quiet_off() -> str:
    """Presses the switch; what it says afterwards."""
    return subprocess.run(["powershell", "-NoProfile", "-Command", r'''
        Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
        Start-Process ms-settings:notifications
        Start-Sleep 8
        $of = [Windows.Automation.AutomationElement]
        $name = New-Object Windows.Automation.PropertyCondition($of::NameProperty, 'Do not disturb')
        foreach ($e in $of::RootElement.FindAll('Descendants', $name)) {
            $switch = $null
            if ($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$switch)) {
                if ($switch.Current.ToggleState -eq 'On') { $switch.Toggle(); Start-Sleep 1 }
                "do not disturb: $($switch.Current.ToggleState)"
            }
        }
        Stop-Process -Name SystemSettings -Force -ErrorAction Ignore'''], capture_output=True, text=True).stdout.strip()


def let_windows_speak() -> None:
    """The PC of CI keeps notifications back: "Do not disturb" is on. It is switched off in the Settings of Windows, and
    now and then the switch does not listen the first time."""
    for _ in range(4):
        said = quiet_off()
        print("     ", said or "no switch for notifications")
        if said.endswith("Off"):
            break
    # Right after the switch Windows still loses some of them, so wait until one has really been seen
    for n in range(1, 11):
        empty = notice_place()
        one = subprocess.Popen(["powershell", "-NoProfile", "-Command", '''
            Add-Type -AssemblyName System.Windows.Forms, System.Drawing
            $icon = New-Object Windows.Forms.NotifyIcon
            $icon.Icon = [Drawing.SystemIcons]::Information
            $icon.Visible = $true
            $icon.ShowBalloonTip(5000, 'A try', 'Is this seen?', 'Info')
            Start-Sleep 4
            $icon.Dispose()'''])
        seen = False
        while one.poll() is None:
            seen = seen or notice_place() != empty
            time.sleep(0.2)
        time.sleep(2)
        if seen:
            break
    print(f"      a notification was {'seen' if seen else 'never seen'}, try {n}")


def notice_place() -> bytes:
    """The corner of the screen where notifications appear."""
    w, h = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
    return ImageGrab.grab((w - 360, h - 170, w - 20, h - 60)).tobytes()


def clear_desk() -> None:
    """The program that runs all of this on the PC of CI has a console window behind ours. A click that misses would mark
    text in it, and then it stands still. It is made small."""
    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        name = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, name, 64)
        if name.value in ("CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass") and user32.IsWindowVisible(hwnd):
            print("      made small:", name.value)
            user32.ShowWindow(hwnd, 7)
        return True

    user32.EnumWindows(each, 0)
    time.sleep(1)


def window_of(pid: int, seconds: float = 20) -> int:
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd) and user32.GetWindowTextLengthW(hwnd):
            found.append(hwnd)
        return True

    end = time.time() + seconds
    while time.time() < end and not found:
        user32.EnumWindows(each, 0)
        time.sleep(0.02)
    return found[0] if found else 0


def rect(hwnd: int) -> tuple[int, int, int, int]:
    r = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


def move(hwnd: int, x: int, y: int) -> None:
    """Also above everything, so nothing covers it on the picture."""
    assert user32.SetWindowPos(hwnd, TOPMOST, x, y, 0, 0, 0x41), "the window did not move"


def shot(name: str) -> Image.Image:
    img = ImageGrab.grab()
    img.save(OUT / f"{name}.png")
    return img


def press(hwnd: int, x: int, y: int, wait: float = 0.6) -> None:
    """`x` from the left edge (from the right one when negative), logical pixels."""
    left, top, right, _ = rect(hwnd)
    k = user32.GetDpiForWindow(hwnd) / 96
    user32.SetCursorPos(int((right if x < 0 else left) + x * k), int(top + y * k))
    time.sleep(0.12)
    user32.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.05)
    user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(wait)


# Where the sections of the menu stand
MENU = {"overview": 132, "junk": 213, "drives": 251, "space": 289, "registry": 327, "programs": 407, "updates": 445, "install": 483,
        "boot": 564, "privacy": 602, "guard": 640, "speed": 678, "quarantine": 731, "settings": 769}


def go(hwnd: int, page: str, wait: float = 0.6) -> None:
    press(hwnd, 100, MENU[page], wait)


def write(text: str) -> None:
    """Into the field that has the focus; "\x1b" empties a search, and leaves it when it is empty."""
    for c in text:
        code = 0x1B if c == "\x1b" else user32.VkKeyScanW(ord(c))
        shift = code >> 8 & 1
        if shift:
            user32.keybd_event(0x10, 0, 0, 0)
        user32.keybd_event(code & 255, 0, 0, 0)
        user32.keybd_event(code & 255, 0, 2, 0)
        if shift:
            user32.keybd_event(0x10, 0, 2, 0)
        time.sleep(0.04)
    time.sleep(0.5)


def keys(*codes: int) -> None:
    """Pressed together, the last one released first."""
    for c in codes:
        user32.keybd_event(c, 0, 0, 0)
    for c in reversed(codes):
        user32.keybd_event(c, 0, 2, 0)
    time.sleep(0.5)


def find(words: str) -> None:
    """Ctrl+K, a few letters and Enter: the way to any page."""
    keys(0x11, ord("K"))
    write(words)
    keys(0x0D)
    time.sleep(1.2)


def search(hwnd: int, words: str) -> None:
    """Into the search of the page, in place of what is there."""
    press(hwnd, -187, 88)
    keys(0x11, ord("A"))
    write(words)


def is_main(hwnd: int, x: int, y: int) -> bool:
    """The one bright button (dark on white) stands here."""
    left, top, right, _ = rect(hwnd)
    grab = ImageGrab.grab()
    r, g, b = grab.getpixel(((right if x < 0 else left) + x, top + y))[:3]
    page = grab.getpixel((left + 262, top + 300))[0]
    return min(r, g, b) > 228 if page < 90 else max(r, g, b) < 60


def said_in(log: Path, words: str, seconds: float) -> bool:
    end = time.time() + seconds
    while time.time() < end:
        if log.exists() and words in log.read_text("utf-8", "replace"):
            return True
        time.sleep(1)
    return False


def programs(hwnd: int, log: Path) -> None:
    """Looks for updates, installs two programs and removes them again, all with the mouse."""
    go(hwnd, "updates", 1.5)                               # Updates
    shot("real-updates-looking")
    check("winget lists updates", said_in(log, "updates: Exit", 300))
    time.sleep(45)
    shot("real-updates")

    go(hwnd, "install", 30)                                # Install
    for name in ("sumatra", "notepad++"):
        search(hwnd, name)
        press(hwnd, 284, 387)
    shot("real-install-chosen")
    press(hwnd, -90, 159, 8)                                 # Install chosen
    shot("real-installing")
    there = [said_in(log, f"winget install {name}: Exit(0)", 300) for name in ("SumatraPDF.SumatraPDF", "Notepad++.Notepad++")]
    check("SumatraPDF and Notepad++ are installed", all(there), str(there))
    if not all(there):
        shot("real-not-installed")
        return
    time.sleep(3)
    left, top, *_ = rect(hwnd)
    line = shot("real-installed").getpixel((left + 700, top))
    check("Windows draws no bright line over the window", max(line[:3]) < 90, str(line))
    press(hwnd, -90, 159, 8)                                 # Done

    go(hwnd, "programs", 4)                                 # Installed
    shot("real-programs")
    press(hwnd, -110, 159)                                   # Choose several
    for name in ("sumatra", "notepad++"):
        search(hwnd, name)
        press(hwnd, 284, 373)
    write("\x1b")
    shot("real-programs-chosen")
    press(hwnd, -90, 159, 2)                                 # Uninstall chosen
    shot("real-removal-ask")
    press(hwnd, -90, 159, 3)                                 # Uninstall
    shot("real-removal-going")
    for name in ("SumatraPDF", "Notepad++"):
        check(f"{name} is removed", said_in(log, f"uninstall {name}", 400))
    time.sleep(20)
    shot("real-removal-choice")
    press(hwnd, -90, 159, 8)                                 # Clear chosen, or Done when nothing is left
    shot("real-removal-over")
    gone = [line for line in log.read_text("utf-8").splitlines() if "uninstall " in line and "still_listed" in line]
    check("Windows does not list them any more", len(gone) == 2 and all("still_listed: false" in g for g in gone), str(gone))


def yours() -> tuple[list[Path], list[Path]]:
    """Things of the user in all the places where Sweep cleans, a year old, and some real junk next to them."""
    home, temp = Path.home(), Path(os.environ["TEMP"])
    keep = [
        home / "Documents/SweepLook/measurements.log", home / "Documents/SweepLook/raw data.tmp", home / "Documents/SweepLook/Plan.docx",
        home / "Desktop/SweepLook/.git/HEAD", home / "Desktop/SweepLook/old.tmp", home / "Downloads/SweepLook/App.sln", home / "Downloads/SweepLook/x.tmp",
        temp / "SweepLook project/.vscode/settings.json", temp / "SweepLook project/main.py", temp / "SweepLook.docx",
        Path("C:/SweepLook/World of Warcraft/.build.info"), Path("C:/SweepLook/World of Warcraft/_retail_/Cache/ADB/DBCache.tmp"),
        Path("C:/SweepLook/World of Warcraft/_retail_/Logs/Client.log"), Path("C:/SweepLook/Игры/Quake/old.log"),
        temp / "NVIDIA Corporation/NV_Cache/shaders.bin",
        Path("C:/SweepLook/site/package.json"), Path("C:/SweepLook/site/old.log"), Path("C:/SweepLook/site/build/old.tmp"),
    ]
    junk = [temp / "SweepLook.tmp", temp / "SweepLook installer/data.cab", Path("C:/SweepLook/old.tmp"), Path("C:/SweepLook/old.log")]
    old = time.time() - 365 * 86400
    for file in keep + junk:
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(str(file), "utf-8")
    for file in keep + junk:
        os.utime(file, (old, old))
    return keep, junk


def files(hwnd: int, log: Path) -> None:
    """The list behind a row: one file is never touched from now on, and then it is an ordinary one again."""
    kept = lambda: json.loads((log.parent / "settings.json").read_text("utf-8")).get("keep", [])
    go(hwnd, "junk", 1.5)                               # Junk, its first row
    press(hwnd, 1089, 723, 3)                                # Show the files
    shot("real-files")
    press(hwnd, 1089, 723, 2)                                # Never touch
    shot("real-files-kept")
    found = kept()
    check("a file is on the list of what is never touched", len(found) == 1 and Path(found[0]).exists(), str(found))
    check("and its path is the long one", "~" not in "".join(found), str(found))
    press(hwnd, 309, 88, 1)                                  # Back
    shot("real-files-back")
    go(hwnd, "settings", 1)                                 # Settings
    press(hwnd, 700, 429, 1)                                 # Never touch
    press(hwnd, 1089, 723, 1.5)                              # Open the list
    shot("real-kept")
    press(hwnd, 928, 280, 3)                                 # the bin of its row
    shot("real-kept-none")
    check("and off it again", kept() == [], str(kept()))
    folder = Path("C:/SweepKept")
    folder.mkdir(exist_ok=True)
    press(hwnd, -90, 159, 4)                                 # Add a folder: the dialog of Windows
    shot("real-dialog")
    # Pasted: while a path is typed, the dialog completes it and loses letters
    subprocess.run(["powershell", "-NoProfile", "-Command", f"Set-Clipboard '{folder}'"], timeout=60)
    keys(0x11, 0x56)
    time.sleep(1)
    shot("real-dialog-path")
    keys(0x0D)                                               # goes there
    time.sleep(1.5)
    keys(0x0D)                                               # and chooses it
    time.sleep(2)
    shot("real-dialog-answered")
    check("a folder chosen in the dialog of Windows is on the list", kept() == [str(folder)], str(kept()))
    if not kept():
        write("\x1b\x1b")
        time.sleep(1)
    press(hwnd, 928, 280, 3)
    check("and off it", kept() == [], str(kept()))


def corner(p: subprocess.Popen, hwnd: int, log: Path) -> None:
    """The window goes to the icon next to the clock and comes back, by the menu and by a second start."""
    is_there = lambda: bool(user32.IsWindowVisible(hwnd))
    icon = user32.FindWindowW("SweepTray", None)
    check("the icon has a window of its own", bool(icon))
    press(hwnd, -24, 31, 1)
    shot("real-close-ask")
    press(hwnd, 731, 491, 2)                                 # Keep it there
    chosen = json.loads((log.parent / "settings.json").read_text("utf-8")).get("closeAction")
    check("the window waits next to the clock", p.poll() is None and not is_there() and chosen == "tray", str(chosen))
    shot("real-corner")
    memory(p.pid)
    time.sleep(20)
    memory(p.pid)                                            # what 20 seconds of waiting cost
    user32.SetCursorPos(1500, 900)
    user32.PostMessageW(icon, 0x8001, 1, 0x0205)             # the right button on the icon
    t0 = time.time()
    while time.time() - t0 < 20 and not user32.IsWindowVisible(user32.FindWindowW("#32768", None)):
        time.sleep(0.1)
    print(f"      the menu is there after {time.time() - t0:.1f} s")
    time.sleep(0.5)
    shot("real-corner-menu")
    keys(0x28)
    keys(0x0D)
    t0 = time.time()
    while time.time() - t0 < 15 and not is_there():
        time.sleep(0.1)
    took = time.time() - t0
    time.sleep(1)
    shot("real-corner-back")
    check("its menu opens the window", is_there(), f"{took:.1f} s")
    press(hwnd, -24, 31, 1)
    check("the cross asks only once", p.poll() is None and not is_there())
    second = subprocess.run([EXE, "--page", "guard"], timeout=60)
    time.sleep(2)
    shot("real-corner-guard")
    check("a second start opens the first one", second.returncode == 0 and is_there() and user32.GetForegroundWindow() == hwnd)
    keys(0x12, 0x73)                                         # Alt+F4
    t0 = time.time()
    while time.time() - t0 < 10 and p.poll() is None:
        time.sleep(0.1)
    check("Alt+F4 closes it for good", p.poll() is not None, f"{time.time() - t0:.1f} s")
    shot("real-corner-gone")


def one_back(hwnd: int, log: Path) -> None:
    """One file out of a cleaning that has just been made."""
    press(hwnd, 1089, 645, 3)                                # Show the files
    shot("real-stored-files")
    press(hwnd, 284, 327, 1)                                 # the first one
    press(hwnd, -90, 159, 4)                                 # Put the chosen back
    shot("real-stored-one-back")
    last = json.loads((log.parent / "history.json").read_text("utf-8"))
    back = [e for e in last if e["kind"] == "restored"]
    check("one file goes back, the rest stays", len(back) == 1 and back[0].get("n") == 1, str(back))
    kept = json.loads((log.parent / "settings.json").read_text("utf-8")).get("keep", [])
    check("and is never touched again", len(kept) == 1 and Path(kept[0]).exists(), str(kept))


def drives(hwnd: int, log: Path) -> None:
    """The box in front of drive C: off and on again."""
    chosen = lambda: json.loads((log.parent / "settings.json").read_text("utf-8")).get("searchDrives", {}).get("C")
    go(hwnd, "drives", 1.5)                               # Drives
    press(hwnd, 355, 88, 1)
    shot("real-drives-without-c")
    check("drive C is left out", chosen() is False, str(chosen()))
    go(hwnd, "overview", 1)
    shot("real-overview-without-c")
    go(hwnd, "drives", 1.5)
    press(hwnd, 355, 88, 1)
    shot("real-drives-with-c")
    check("and is looked at again", chosen() is True, str(chosen()))


def space(hwnd: int, name: str) -> None:
    """Into the largest folder with two presses on the map, and out again with Escape."""
    number = lambda img: img.crop((rect(hwnd)[0] + 270, rect(hwnd)[1] + 128, rect(hwnd)[0] + 480, rect(hwnd)[1] + 190)).tobytes()
    top = number(shot(f"{name}-space"))
    press(hwnd, 400, 320, 0.05)
    press(hwnd, 400, 320, 1)
    check("two presses open a folder", number(shot(f"{name}-space-folder")) != top)
    write("\x1b")
    check("Escape leads out of it", number(shot(f"{name}-space-back")) == top)


def registry(hwnd: int) -> None:
    """A startup entry of a program that is gone, and one that is easy to take for it: cleaned, then put back."""
    run = winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run", 0,
                             winreg.KEY_ALL_ACCESS | winreg.KEY_WOW64_64KEY)
    names = lambda: {winreg.EnumValue(run, n)[0] for n in range(winreg.QueryInfoKey(run)[1])}
    here = next(Path(os.environ["ProgramFiles"]).glob("*/*.exe")).with_suffix("")
    winreg.SetValueEx(run, "SweepLook here", 0, winreg.REG_SZ, f"{here} -tray")    # no quotes and no .exe
    winreg.SetValueEx(run, "SweepLook gone", 0, winreg.REG_SZ, r"C:\Program Files (x86)\Sweep Gone\gone one.exe -tray")
    go(hwnd, "registry", 4)                                 # Leftovers, the registry
    shot("real-registry-found")
    press(hwnd, -90, 159, 1.5)                               # Clean
    shot("real-registry-cleaning")
    t = time.time()
    while time.time() - t < 330 and "SweepLook gone" in names():
        time.sleep(1)
    time.sleep(6)
    shot("real-registry-cleaned")
    check("a dead entry goes, a live one stays", "SweepLook gone" not in names() and "SweepLook here" in names(), f"{here}, {time.time() - t:.0f} s")
    press(hwnd, -90, 159, 1)                                 # Put back
    t = time.time()
    while time.time() - t < 60 and "SweepLook gone" not in names():
        time.sleep(1)
    time.sleep(3)
    shot("real-registry-returned")
    check("the copy brings it back", {"SweepLook gone", "SweepLook here"} <= names())
    for name in ("SweepLook gone", "SweepLook here"):
        if name in names():
            winreg.DeleteValue(run, name)


def guard(hwnd: int, log: Path) -> None:
    go(hwnd, "guard", 2)
    press(hwnd, 1183, 305, 4)                                # on
    shot("real-guard-on")
    check("Guard is on", said_in(log, "guard: on", 5))
    task = ["schtasks.exe", "/Query", "/TN", r"\Sweep Guard"]
    check("its task is there", subprocess.run(task, capture_output=True).returncode == 0)
    check("it looks without a window", subprocess.run([EXE, "--guard"], timeout=90).returncode == 0)
    press(hwnd, 1183, 305, 4)                                # and off again
    check("Guard is off", said_in(log, "guard: off", 5))
    check("its task is gone", subprocess.run(task, capture_output=True).returncode != 0)


def memory(pid: int) -> float:
    said = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).WorkingSet64; (Get-Process -Id {pid}).CPU"],
                          capture_output=True, text=True).stdout.replace(",", ".").split()
    print(f"      memory {int(said[0]) / 1048576:.0f} MB, processor time {said[1]} s")
    return int(said[0]) / 1048576


def start(*args: str) -> tuple[subprocess.Popen, int]:
    t = time.time()
    p = subprocess.Popen([EXE, *args])
    started.append(p)
    hwnd = window_of(p.pid)
    check(f"the window opens {' '.join(args)}", bool(hwnd), f"{time.time() - t:.2f} s")
    if not hwnd:
        shot("no-window")
        raise SystemExit(1)
    move(hwnd, 180, 90)
    user32.SetForegroundWindow(hwnd)
    return p, hwnd


def colour(img: Image.Image, hwnd: int) -> tuple[int, ...]:
    """Average colour of the glass in the title bar."""
    left, top, right, _ = rect(hwnd)
    return img.crop((left + 200, top + 4, right - 260, top + 40)).resize((1, 1)).getpixel((0, 0))[:3]


def main() -> None:
    screen = ImageGrab.grab().size
    print("screen", screen)
    paper = OUT.resolve() / "wall.jpg"
    wallpaper(paper, screen, 0)
    let_windows_speak()

    p, hwnd = start("--demo")
    time.sleep(3)
    shot("demo-notice")
    user32.SetCursorPos(screen[0] - 200, screen[1] - 120)    # the notification
    user32.mouse_event(2, 0, 0, 0, 0)
    user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(2)
    shot("demo-notice-pressed")
    check("a press on the notification opens the new version", is_main(hwnd, 1020, 724))
    go(hwnd, "overview", 1)                                 # Overview
    left, top, right, bottom = rect(hwnd)
    print("window", (right - left, bottom - top), "dpi", user32.GetDpiForWindow(hwnd))
    time.sleep(4.5)
    before = shot("demo-overview")
    memory(p.pid)
    move(hwnd, 640, 200)
    time.sleep(0.4)
    moved = shot("demo-moved")
    check("the glass follows the window", colour(before, hwnd) != colour(moved, hwnd))
    t = time.process_time(), time.time()
    for i in range(60):
        move(hwnd, 640 - i * 6, 200 - i)
        time.sleep(0.01)
    print(f"      60 steps of moving took {time.time() - t[1]:.2f} s")
    memory(p.pid)
    old = colour(shot("demo-back"), hwnd)
    wallpaper(paper, screen, 500)
    time.sleep(5)
    check("the glass takes the new wallpaper", colour(shot("demo-new-wall"), hwnd) != old)
    press(hwnd, 347, 286, 1.1)                               # Clean
    shot("demo-cleaning")
    time.sleep(3.5)
    shot("demo-stored")
    go(hwnd, "junk")                                    # Junk
    shot("demo-junk")
    go(hwnd, "space", 5)
    space(hwnd, "demo")
    top = shot("demo-space-before")
    press(hwnd, 632, 88, 1)                                  # Largest files
    check("the largest files are shown", shot("demo-space-files").tobytes() != top.tobytes())
    go(hwnd, "junk")
    press(hwnd, -178, 31, 1.8)                               # white
    shot("demo-light")
    press(hwnd, -69, 31, 1.6)                                # maximise
    big = rect(hwnd)
    shot("demo-maximised")
    check("maximised", big[2] - big[0] >= screen[0] - 20, str(big))
    press(hwnd, -69, 31, 1.6)                                # and small again
    press(hwnd, -24, 31, 1)
    shot("demo-close-ask")
    write("\x1b")
    time.sleep(1)
    check("Escape leaves it open", p.poll() is None and bool(user32.IsWindowVisible(hwnd)))
    press(hwnd, -24, 31, 1)
    press(hwnd, 643, 491, 2)                                 # Quit
    check("the cross closes it", p.poll() is not None)

    keep, junk = yours()
    p, hwnd = start()
    time.sleep(1.5)
    shot("real-terms")
    check("the terms are accepted", accept(hwnd))
    log = Path(os.environ["ProgramData"]) / "Sweep" / "log.txt"
    t0 = time.time()
    while time.time() - t0 < 300 and p.poll() is None and not can_clean(hwnd):
        time.sleep(0.5)
    check("junk can be cleaned", can_clean(hwnd), f"after {time.time() - t0:.0f} s")
    shot("real-overview")
    memory(p.pid)
    left, top, *_ = rect(hwnd)
    user32.SetCursorPos(left + 400, top + 505)               # only the pointer over a share, its blocks rise
    time.sleep(0.7)
    shot("real-pointed")
    for name in ("guard", "junk", "drives", "registry", "programs", "boot", "privacy", "speed", "quarantine", "settings"):
        go(hwnd, name, 1.5)
        shot(f"real-first-{name}")
    for name, words in {"gone": "traces", "builtin": "built", "startup": "startup", "services": "windows serv", "backups": "registry b",
                        "history": "history", "system": "about this"}.items():
        find(words)
        shot(f"real-{name}")
    go(hwnd, "space", 2)
    shot("real-space-looking")
    check("drive C is looked through", said_in(log, "space on C:", 200))
    said = [line for line in log.read_text("utf-8").splitlines() if "space on C:" in line][-1:]
    check("out of its file table", bool(said) and said[0].endswith("file table"), str(said))
    time.sleep(1.5)
    space(hwnd, "real")
    memory(p.pid)
    press(hwnd, 207, 31, 1)                                  # the menu folds
    shot("real-folded")
    press(hwnd, 32, 31, 1)                                   # and unfolds
    if os.environ.get("SWEEP_SYSTEM_TESTS") == "1":
        go(hwnd, "privacy", 1.5)
        press(hwnd, 920, 439, 3)                             # the advertising ID off, and back on
        shot("real-privacy-switched")
        press(hwnd, 920, 439, 3)
        files(hwnd, log)
        go(hwnd, "overview", 1)
        check("the overview offers to clean", can_clean(hwnd))
        press(hwnd, 347, 286, 0.8)                           # Clean
        shot("real-cleaning")
        t0 = time.time()
        while time.time() - t0 < 120 and not can_clean(hwnd):
            time.sleep(1)
        shot("real-stored")
        check("nothing of the user is gone", all(f.exists() and f.read_text("utf-8") == str(f) for f in keep), str([str(f) for f in keep if not f.exists()]))
        print("      junk that is still there:", [str(f) for f in junk if f.exists()] or "none")
        go(hwnd, "quarantine", 2)
        shot("real-quarantine-full")
        one_back(hwnd, log)
        go(hwnd, "overview", 1)
        press(hwnd, 455, 286, 30)                            # Put back
        shot("real-returned")
        find("history")
        shot("real-history-full")
        drives(hwnd, log)
        registry(hwnd)
        guard(hwnd, log)
        programs(hwnd, log)
        memory(p.pid)
        said = log.read_text("utf-8") if log.exists() else ""
        print(said[-9000:] or "no log")
        check("it cleaned and wrote it down", "to quarantine" in said)
        kinds = [(e["kind"], e.get("on")) for e in json.loads((log.parent / "history.json").read_text("utf-8"))]
        check("a switch went off and on again", ("privacy", True) in kinds and ("privacy", False) in kinds, str(kinds))
        check("the files went back", ("restored", None) in kinds)
        check("and in the end nothing of the user is gone either", all(f.exists() for f in keep))
        print("      left in quarantine:", [x.name for x in (log.parent / "Quarantine").iterdir()] or "nothing")
    check("it is still alive", p.poll() is None)
    corner(p, hwnd, log)
    if p.poll() is None:
        p.kill()


def accept(hwnd: int) -> bool:
    """Presses the bright button of the question in the middle of the window."""
    _, top, _, bottom = rect(hwnd)
    for y in range(400, bottom - top - 120, 6):
        if is_main(hwnd, 800, y):
            press(hwnd, 840, y + 14, 1)
            return not is_main(hwnd, 800, y)
    return False


def can_clean(hwnd: int) -> bool:
    """The bright button of the overview stands there only when nothing is going on, or junk is known already."""
    return is_main(hwnd, 284, 288)


if __name__ == "__main__":
    EXE, OUT = sys.argv[1], Path(sys.argv[2])
    OUT.mkdir(parents=True, exist_ok=True)
    clear_desk()
    try:
        main()
    finally:
        for one in started:
            if one.poll() is None:
                one.kill()
        print("failed:", failures or "nothing")
    sys.exit(1 if failures else 0)
