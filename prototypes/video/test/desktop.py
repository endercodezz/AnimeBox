"""Экран и мышь для проверок окна: Windows, X11 (Xvfb) и Wayland (sway без монитора).

У каждого варианта одинаковые методы; координаты считаются от угла окна.
"""

import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

TITLE = "AnimeBox: прототип видео"


def wait_until(check, message, timeout=60, still_possible=lambda: None):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        still_possible()
        if result := check():
            return result
        time.sleep(0.2)
    raise AssertionError(message)


class Windows:
    SIZE = (980, 660)  # на серверах GitHub экран всего 1024x768

    def __init__(self):
        import ctypes
        from ctypes import wintypes

        self.api, self.types = ctypes.windll.user32, wintypes
        self.ref = ctypes.byref
        self.api.FindWindowW.restype = wintypes.HWND
        self.api.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
        self.env = {}

    def _window(self):
        return self.types.HWND(self.api.FindWindowW(None, TITLE))

    def prepare(self, check_alive):
        wait_until(lambda: self._window().value, "окно не появилось", still_possible=check_alive)
        topmost, show = self.types.HWND(-1), 0x40
        self.scale = self.api.GetDpiForWindow(self._window()) / 96
        width, height = (round(side * self.scale) for side in self.SIZE)
        self.api.SetWindowPos(self._window(), topmost, 0, 0, width, height, show)

    def _area(self):
        rect, corner = self.types.RECT(), self.types.POINT(0, 0)
        self.api.GetClientRect(self._window(), self.ref(rect))
        self.api.ClientToScreen(self._window(), self.ref(corner))
        return corner.x, corner.y, corner.x + rect.right, corner.y + rect.bottom

    def screenshot(self):
        from PIL import ImageGrab

        image = ImageGrab.grab(self._area(), all_screens=True).convert("RGB")
        return image.resize((round(image.width / self.scale), round(image.height / self.scale)), Image.NEAREST)

    def click(self, x, y):
        left, top, *_ = self._area()
        self.api.SetCursorPos(left + round(x * self.scale), top + round(y * self.scale))
        time.sleep(0.2)
        for event in (0x2, 0x4):  # левая кнопка: нажать, отпустить
            self.api.mouse_event(event, 0, 0, 0, 0)

    def close_window(self):
        self.api.PostMessageW(self._window(), 0x10, 0, 0)  # WM_CLOSE

    def stop(self):
        pass


class X11:
    def __init__(self):
        read, write = os.pipe()
        self.server = subprocess.Popen(
            ["Xvfb", "-displayfd", str(write), "-screen", "0", "1280x800x24"], pass_fds=[write], stderr=subprocess.DEVNULL
        )
        os.close(write)
        with os.fdopen(read) as pipe:
            display = pipe.readline().strip()
        assert display, "Xvfb не запустился"
        self.env = {"DISPLAY": f":{display}", "GDK_BACKEND": "x11", "WAYLAND_DISPLAY": None}
        self.full_env = merged(self.env)

    def _tool(self, *args, check=True):
        result = subprocess.run(["xdotool", *args], env=self.full_env, capture_output=True, text=True, check=check)
        return result.stdout.split()

    def prepare(self, check_alive):
        self.window = wait_until(
            lambda: self._tool("search", "--onlyvisible", "--name", TITLE, check=False),
            "окно не появилось",
            still_possible=check_alive,
        )[-1]

    def screenshot(self):
        with tempfile.NamedTemporaryFile(suffix=".png") as file:
            subprocess.run(["import", "-window", "root", file.name], env=self.full_env, check=True)
            return Image.open(file.name).convert("RGB")

    def click(self, x, y):
        self._tool("mousemove", str(x), str(y))
        time.sleep(0.2)
        self._tool("click", "1")

    def close_window(self):
        """Просит окно закрыться, как это делает оконный менеджер: в Xvfb его нет."""
        import ctypes
        from ctypes import c_int, c_long, c_ulong, c_void_p

        class ClientMessage(ctypes.Structure):
            _fields_ = [
                ("type", c_int),
                ("serial", c_ulong),
                ("send_event", c_int),
                ("display", c_void_p),
                ("window", c_ulong),
                ("message_type", c_ulong),
                ("format", c_int),
                ("data", c_long * 5),
                ("padding", c_long * 24),  # XEvent больше: Xlib читает его целиком
            ]

        xlib = ctypes.CDLL("libX11.so.6")
        xlib.XOpenDisplay.restype = c_void_p
        xlib.XInternAtom.argtypes = [c_void_p, ctypes.c_char_p, c_int]
        xlib.XInternAtom.restype = c_ulong
        xlib.XSendEvent.argtypes = [c_void_p, c_ulong, c_int, c_long, c_void_p]
        xlib.XCloseDisplay.argtypes = [c_void_p]

        display = xlib.XOpenDisplay(self.env["DISPLAY"].encode())
        atom = lambda name: xlib.XInternAtom(display, name, 0)
        event = ClientMessage(
            type=33, window=int(self.window), message_type=atom(b"WM_PROTOCOLS"), format=32
        )
        event.data[0] = atom(b"WM_DELETE_WINDOW")
        xlib.XSendEvent(display, event.window, 0, 0, ctypes.byref(event))
        xlib.XCloseDisplay(display)

    def stop(self):
        self.server.terminate()
        self.server.wait()


class Wayland:
    def __init__(self):
        self.folder = Path(tempfile.mkdtemp())  # путь к сокету должен быть коротким
        config = self.folder / "sway.conf"
        config.write_text("output HEADLESS-1 resolution 1280x800\ndefault_border none\nxwayland disable\n")
        self.env = {"XDG_RUNTIME_DIR": str(self.folder), "GDK_BACKEND": "wayland", "DISPLAY": None}
        compositor = {"WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1", "WLR_RENDERER": "pixman"}
        self.server = subprocess.Popen(
            ["sway", "-c", str(config)],
            env=merged(self.env | compositor | {"WAYLAND_DISPLAY": None}),
            stderr=subprocess.DEVNULL,
        )
        find = lambda mask: [path for path in self.folder.glob(mask) if path.suffix != ".lock"]
        self.env["WAYLAND_DISPLAY"] = wait_until(lambda: find("wayland-*"), "sway не запустился")[0].name
        self.env["SWAYSOCK"] = str(wait_until(lambda: find("sway-ipc*"), "у sway нет сокета управления")[0])
        self.full_env = merged(self.env)
        self.mouse = VirtualMouse(self.folder / self.env["WAYLAND_DISPLAY"])

    def prepare(self, check_alive):
        tree = lambda: subprocess.run(["swaymsg", "-t", "get_tree"], env=self.full_env, capture_output=True, text=True)
        wait_until(lambda: TITLE in tree().stdout, "окно не появилось", still_possible=check_alive)

    def screenshot(self):
        with tempfile.NamedTemporaryFile(suffix=".png") as file:
            subprocess.run(["grim", file.name], env=self.full_env, check=True)
            return Image.open(file.name).convert("RGB")

    def click(self, x, y):
        self.mouse.click(x, y)

    def close_window(self):
        subprocess.run(["swaymsg", "-q", "kill"], env=self.full_env, check=True)

    def stop(self):
        self.server.terminate()
        self.server.wait()
        shutil.rmtree(self.folder, ignore_errors=True)


class VirtualMouse:
    """Мышь по протоколу wlr-virtual-pointer. Живёт всё время проверки, иначе GTK не успевает её подключить."""

    MANAGER = b"zwlr_virtual_pointer_manager_v1"

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(10)
        self.socket.connect(str(path))
        self._send(1, 1, struct.pack("=I", 2))  # wl_display.get_registry
        self._send(1, 0, struct.pack("=I", 3))  # wl_display.sync: ответ придёт после всего списка
        name = self._manager_name()
        interface = self.MANAGER + b"\0"
        interface = struct.pack("=I", len(interface)) + interface.ljust(-(-len(interface) // 4) * 4, b"\0")
        self._send(2, 0, struct.pack("=I", name) + interface + struct.pack("=II", 1, 4))  # wl_registry.bind
        self._send(4, 0, struct.pack("=II", 0, 5))  # create_virtual_pointer

    def _send(self, target, opcode, body=b""):
        self.socket.sendall(struct.pack("=II", target, (8 + len(body)) << 16 | opcode) + body)

    def _read(self, size):
        data = b""
        while len(data) < size:
            part = self.socket.recv(size - len(data))
            assert part, "sway закрыл соединение"
            data += part
        return data

    def _manager_name(self):
        found = None
        while True:
            target, head = struct.unpack("=II", self._read(8))
            body = self._read((head >> 16) - 8)
            if target == 3:
                assert found is not None, "sway не поддерживает виртуальную мышь"
                return found
            if target == 2 and body[8:].startswith(self.MANAGER + b"\0"):
                found = struct.unpack_from("=I", body)[0]

    def click(self, x, y):
        now = lambda: int(time.monotonic() * 1000) & 0xFFFFFFFF
        for step in (4, 0):
            self._send(5, 1, struct.pack("=IIIII", now(), x - step, y, 1280, 800))
            self._send(5, 4)
            time.sleep(0.15)
        for pressed in (1, 0):
            self._send(5, 2, struct.pack("=III", now(), 0x110, pressed))
            self._send(5, 4)
            time.sleep(0.05)


def merged(changes):
    """Окружение процесса с правками; None убирает переменную."""
    env = os.environ | {name: value for name, value in changes.items() if value is not None}
    return {name: value for name, value in env.items() if changes.get(name, "") is not None}


def names():
    return ["windows"] if sys.platform == "win32" else ["x11", "wayland"]


def create(name):
    return {"windows": Windows, "x11": X11, "wayland": Wayland}[name]()
