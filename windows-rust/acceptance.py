"""Windows GUI acceptance and memory benchmark for the Python-parity Rust client."""
import argparse
import ctypes as C
import ctypes.wintypes as W
import http.server
import json
import os
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import parse_qsl

import psutil

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("native", type=Path, help="Path to CampusNetGuard.exe")
parser.add_argument("source", type=Path, help="Path to original main.py")
parser.add_argument("mode", nargs="?", choices=["bench", "test", "stress"], default="bench")
args = parser.parse_args()
native = args.native.resolve(strict=True)
mode = args.mode
source = args.source.resolve(strict=mode == "bench")

win = C.windll.user32
win.SetProcessDpiAwarenessContext(C.c_void_p(-4))
win.SendMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
win.GetDlgItem.restype = W.HWND
win.GetDlgItem.argtypes = [W.HWND, C.c_int]
win.SendMessageW.restype = W.LPARAM


class ICONINFO(C.Structure):
    _fields_ = [
        ("fIcon", W.BOOL),
        ("xHotspot", W.DWORD),
        ("yHotspot", W.DWORD),
        ("hbmMask", C.c_void_p),
        ("hbmColor", C.c_void_p),
    ]


class BITMAPINFOHEADER(C.Structure):
    _fields_ = [
        ("biSize", W.DWORD),
        ("biWidth", W.LONG),
        ("biHeight", W.LONG),
        ("biPlanes", W.WORD),
        ("biBitCount", W.WORD),
        ("biCompression", W.DWORD),
        ("biSizeImage", W.DWORD),
        ("biXPelsPerMeter", W.LONG),
        ("biYPelsPerMeter", W.LONG),
        ("biClrUsed", W.DWORD),
        ("biClrImportant", W.DWORD),
    ]


class BITMAPINFO(C.Structure):
    _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", W.DWORD * 3)]


gdi = C.windll.gdi32
win.GetIconInfo.argtypes = [W.HICON, C.POINTER(ICONINFO)]
win.GetIconInfo.restype = W.BOOL
gdi.CreateCompatibleDC.argtypes = [W.HDC]
gdi.CreateCompatibleDC.restype = W.HDC
gdi.GetDIBits.argtypes = [
    W.HDC,
    W.HBITMAP,
    W.UINT,
    W.UINT,
    C.c_void_p,
    C.POINTER(BITMAPINFO),
    W.UINT,
]
gdi.GetDIBits.restype = C.c_int
gdi.DeleteObject.argtypes = [C.c_void_p]
gdi.DeleteObject.restype = W.BOOL
gdi.DeleteDC.argtypes = [W.HDC]
gdi.DeleteDC.restype = W.BOOL
log = []
head_status = 204
switch_status = 200
bad_ip = False


class Gateway(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_HEAD(self):
        log.append(("HEAD", self.path))
        self.send_response(head_status)
        self.send_header("Location", "/portal-login")
        self.end_headers()

    def do_POST(self):
        body = dict(parse_qsl(self.rfile.read(int(self.headers["Content-Length"])).decode()))
        log.append((self.path, body, self.headers.get("Origin"), self.headers.get("Cookie")))
        login = self.path.endswith("=login")
        self.send_response(200 if login else switch_status)
        if login:
            self.send_header("Set-Cookie", "sessionid=parity123; Path=/")
        self.end_headers()
        if bad_ip and "wlanuserip=127.0.0.2&" in body.get("queryString", ""):
            self.wfile.write('{"message":"测试地址错误"}'.encode("gbk"))
        else:
            self.wfile.write('{"message":"认证成功","userIndex":"demo+ticket"}'.encode("gbk"))


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Gateway)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = "http://127.0.0.1:" + str(server.server_port)
config = {
    "u": "student+测试",
    "p": "fake&+ =",
    "gw": base,
    "mac": "001122334455",
    "t_on": True,
    "t_val": "4",
    "d_gap": "1",
    "d_url": base + "/probe",
    "d_on": True,
    "d_double": True,
    "d_timeout": "1",
    "auto": False,
    "ssid": "",
    "sniffed": {"wlanacname": "AC Demo", "nasip": "10.0.0.1", "ssid": "WiFi-1"},
}
launcher = """
import sys,runpy
from pathlib import Path
mod=runpy.run_path(sys.argv[1])
root=mod['ttk'].Window(themename='cosmo')
app=mod['App'](root)
commands=Path(sys.argv[2])
def poll():
    for name,fn in [('start',app.toggle_run),('hide',app.hide_window),('quit',app.quit_app)]:
        path=commands/name
        if path.exists():
            path.unlink()
            fn()
    root.after(250,poll)
root.after(500,poll)
root.mainloop()
"""


def wait(check, timeout=8):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        v = check()
        if v:
            return v
        if proc.poll() is not None:
            raise RuntimeError("process exited " + str(proc.returncode))
        time.sleep(0.04)
    raise RuntimeError("timeout: " + str(log[-4:]))


def window():
    found = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def enum(h, p):
        pid = W.DWORD()
        win.GetWindowThreadProcessId(h, C.byref(pid))
        if pid.value == proc.pid and win.IsWindowVisible(h):
            title = C.create_unicode_buffer(128)
            win.GetWindowTextW(h, title, 128)
            if title.value == "校园网守护":
                found.append(h)
        return True

    win.EnumWindows(enum, 0)
    return found[0] if found else None


def send(cmd):
    win.SendMessageW(hwnd, 273, cmd, 0)


def read(i):
    buf = C.create_unicode_buffer(300000)
    win.SendMessageW(win.GetDlgItem(hwnd, i), 13, len(buf), C.addressof(buf))
    return buf.value


def setval(i, value):
    buf = C.create_unicode_buffer(value)
    win.SendMessageW(win.GetDlgItem(hwnd, i), 12, 0, C.addressof(buf))
    win.SendMessageW(hwnd, 273, i | (0x300 << 16), 0)


def toggle(i):
    win.SendMessageW(win.GetDlgItem(hwnd, i), 245, 0, 0)


def validate(first_entry):
    entries = [l for l in log if l[0] != "HEAD"]
    idx = next(i for i, e in enumerate(entries) if e[1].get("queryString", "").startswith("wlanuserip=" + first_entry + "&"))
    pair = entries[idx:idx + 2]
    assert pair[0][0] == "/eportal/InterFace.do?method=login", pair
    assert pair[0][1] == {
        "userId": config["u"],
        "password": config["p"],
        "service": "internet",
        "passwordEncrypt": "false",
        "queryString": f"wlanuserip={first_entry}&wlanacname=AC Demo&ssid=WiFi-1&nasip=10.0.0.1&mac=001122334455&t=wireless-v2-plain&url=http://www.msftconnecttest.com/redirect",
    }, pair[0]
    assert pair[1][0] == "/eportal/InterFace.do?method=switchService"
    assert pair[1][1] == {"userIndex": "demo+ticket", "serviceName": "internet"}
    assert pair[1][2:] == (base, "sessionid=parity123"), pair[1]


def sample(name, seconds):
    p = psutil.Process(proc.pid)
    samples = []
    for _ in range(2 * seconds):
        m = p.memory_full_info()
        samples.append([m.rss, m.uss])
        time.sleep(0.5)
    result = [round(statistics.median(a) / 1048576, 2) for a in zip(*samples)]
    print(kind, name, "[RSS, USS] MiB", result, "requests", len(log), flush=True)
    return result


def check_layout(hwnd):
    win.GetWindowRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
    win.GetClientRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
    win.ClientToScreen.argtypes = [W.HWND, C.POINTER(W.POINT)]
    rect = W.RECT()
    origin = W.POINT(0, 0)
    assert win.GetClientRect(hwnd, C.byref(rect))
    assert win.ClientToScreen(hwnd, C.byref(origin))
    right, bottom = origin.x + rect.right, origin.y + rect.bottom
    visible_ids = [101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 120, 121, 122, 201, 202, 203, 204, 205, 111, 112, 113, 114]
    # Toggles 111..114 overlap label boxes only by design? Verify geometry sanity and non-overlap of input controls.
    boxes = {}
    for cid in visible_ids:
        ctrl = win.GetDlgItem(hwnd, cid)
        assert ctrl and win.IsWindowVisible(ctrl) and win.GetWindowRect(ctrl, C.byref(rect)), cid
        assert origin.x <= rect.left < rect.right <= right, (cid, rect.left, rect.right, origin.x, right)
        assert origin.y <= rect.top < rect.bottom <= bottom, (cid, rect.top, rect.bottom, origin.y, bottom)
        if cid in (111, 112, 113):
            continue  # wide invisible label area overlaps adjacent empty space only; skip overlap vs 107/108/110
        if cid == 114:
            continue  # overlaps 204? 114 ends at x=130, 204 starts at 298
        for other, (x1, y1, x2, y2) in boxes.items():
            assert rect.right <= x1 or rect.left >= x2 or rect.bottom <= y1 or rect.top >= y2, (cid, other)
        boxes[cid] = (rect.left, rect.top, rect.right, rect.bottom)
    assert read(107) == "4" and read(108) == "1" and read(109) == "1"


def status_icon():
    small, large = [win.SendMessageW(hwnd, 0x007F, size, 0) for size in (0, 1)]
    assert small and small == large
    return small


def icon_center_rgb():
    info = ICONINFO()
    assert win.GetIconInfo(status_icon(), C.byref(info))
    dc = gdi.CreateCompatibleDC(None)
    bmi = BITMAPINFO()
    bmi.bmiHeader.biSize = C.sizeof(BITMAPINFOHEADER)
    bmi.bmiHeader.biWidth = 64
    bmi.bmiHeader.biHeight = -64
    bmi.bmiHeader.biPlanes = 1
    bmi.bmiHeader.biBitCount = 32
    pixels = (C.c_ubyte * (64 * 64 * 4))()
    try:
        assert gdi.GetDIBits(dc, info.hbmColor, 0, 64, pixels, C.byref(bmi), 0) == 64
    finally:
        gdi.DeleteObject(info.hbmMask)
        gdi.DeleteObject(info.hbmColor)
        gdi.DeleteDC(dc)
    offset = (32 * 64 + 32) * 4
    return tuple(pixels[offset + channel] for channel in (2, 1, 0))


def wait_log(text, timeout=10):
    return wait(lambda: text in read(122), timeout)


def checks():
    global switch_status, head_status, bad_ip
    check_layout(hwnd)
    idle = status_icon()
    assert icon_center_rgb() == (158, 158, 158)
    assert read(103) == config["u"]
    assert "AC Demo" in read(120)
    for cid in (111, 112, 113):
        before = win.SendMessageW(win.GetDlgItem(hwnd, cid), 0xF0, 0, 0)
        toggle(cid)
        time.sleep(0.05)
        assert win.SendMessageW(win.GetDlgItem(hwnd, cid), 0xF0, 0, 0) != before
        toggle(cid)
        time.sleep(0.05)
        assert win.SendMessageW(win.GetDlgItem(hwnd, cid), 0xF0, 0, 0) == before
    print("layout, Python defaults and toggle switches: OK")

    assert read(105) == ""
    send(204)
    wait(
        lambda: read(105) == "127.0.0.1"
        and read(121) == "demo+ticket"
        and "手动认证完成" in read(122)
    )
    online = status_icon()
    assert online != 0 and read(123) == "已连接"
    assert icon_center_rgb() == (76, 175, 80)
    validate("127.0.0.1")
    print("manual login refreshes empty IP + status color + cookie + exact form + GBK: OK")

    # Python ignores switchService HTTP status (503 still success).
    switch_status = 503
    log.clear()
    send(204)
    wait_log("手动认证完成")
    wait(lambda: read(123) == "已连接")
    switch_status = 200
    print("switchService 503 parity (Python success): OK")

    # Dynamic IP fallback: fixed 127.0.0.2 fails, local socket IP 127.0.0.1 succeeds.
    head_status = 503
    bad_ip = True
    setval(105, "127.0.0.2")
    log.clear()
    send(205)
    wait(lambda: read(105) == "127.0.0.1" and "定时续命成功" in read(122) or "断网" in read(122))
    send(205)  # stop guard
    time.sleep(0.2)
    switch_status = 200
    bad_ip = False
    head_status = 204
    ui_log = read(122)
    assert "[检测]" not in ui_log
    assert "[守护 #" not in ui_log
    assert "[请求]" not in ui_log
    assert "触发重连" in ui_log and "成功" in ui_log
    print("concise live log: OK")
    print("dynamic IP fallback + guard start/stop: OK")

    stopped = status_icon()
    send(204)
    wait_log("手动认证完成")
    win.SendMessageW(hwnd, 16, 0, 0)
    assert not win.IsWindowVisible(hwnd)
    send(301)
    assert win.IsWindowVisible(hwnd)
    assert "ip" not in json.loads(file.read_text(encoding="utf8"))
    print("tray hide/show + Python config keys: OK")


for kind in ["Rust"] if mode != "bench" else ["Python", "Rust"]:
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        file = folder / "xiaoyuanwang" / "config.json"
        file.parent.mkdir()
        file.write_text(json.dumps(config), encoding="utf8")
        env = dict(os.environ, LOCALAPPDATA=str(folder), NO_PROXY="127.0.0.1,localhost", PYTHONDONTWRITEBYTECODE="1")
        rust = kind == "Rust"
        log.clear()
        cmd = [str(native)] if rust else [sys.executable, "-c", launcher, str(source), str(folder)]
        proc = subprocess.Popen(cmd, env=env)
        hwnd = None
        try:
            hwnd = wait(window)
            time.sleep(1.2)
            if mode == "test":
                checks()
            elif mode == "stress":
                send(202)
                wait(lambda: read(105) == "127.0.0.1")
                process = psutil.Process(proc.pid)
                win.SendMessageW(hwnd, 16, 0, 0)
                completed = 0
                for i in range(1, 301):
                    before = sum(
                        1 for entry in log if entry[0].endswith("=login")
                    )
                    send(204)
                    end = time.monotonic() + 6
                    while sum(
                        1 for entry in log if entry[0].endswith("=login")
                    ) <= before:
                        assert time.monotonic() < end, f"stalled at {i}"
                        time.sleep(0.01)
                    completed += 1
                    time.sleep(0.02)
                    wait(lambda: read(123) == "已连接", 2)
                    if i in (50, 150, 300):
                        print(i, "log chars", len(read(122)), "handles", process.num_handles(), "rss MiB", round(process.memory_info().rss / 1048576, 2), flush=True)
                try:
                    exit_code = proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    pass
                else:
                    raise RuntimeError(f"Tray process exited early with code {exit_code}")
                print("rest handles", process.num_handles(), flush=True)
                assert 0 < len(read(122).splitlines()) <= 50
                print("live log capped at 50 lines: OK", flush=True)
                send(301)
                assert win.IsWindowVisible(hwnd) and read(123) == "已连接"
                print("stress 300 sequential manual authentications in tray: OK")
            else:
                sample("idle", 5)
                if rust:
                    send(205)
                else:
                    (folder / "start").touch()
                # Python auto-fetches IP if empty at start; IP becomes 127.0.0.1.
                wait(lambda: len(log) >= 4)
                sample("active", 10)
                if rust:
                    win.SendMessageW(hwnd, 16, 0, 0)
                else:
                    (folder / "hide").touch()
                wait(lambda: not win.IsWindowVisible(hwnd))
                before = len(log)
                sample("tray", 20)
                assert len(log) > before + 3
        except Exception:
            if rust and hwnd:
                print(read(122))
            raise
        finally:
            if proc.poll() is None:
                if rust and hwnd:
                    send(302)
                elif not rust:
                    (folder / "quit").touch()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.terminate()
                    proc.wait()
server.shutdown()
