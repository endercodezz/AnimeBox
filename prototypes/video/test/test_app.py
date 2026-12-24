"""Проверка собранного прототипа: настоящее окно, снимки экрана и клики мышью.

    cargo build && python -m pytest test

На Windows проверки занимают экран и мышь, поэтому идут только в GitHub Actions (или с VIDEO_WINDOW_TESTS=1).
На Linux экран виртуальный и работе не мешает.
Путь к программе можно задать в VIDEO_PROTOTYPE. Снимки упавших проверок — в target/screenshots.
"""

import os
import socket
import subprocess
import sys
import time
from pathlib import Path

import pytest
from PIL import ImageChops

import desktop

HERE = Path(__file__).resolve().parent
MEDIA = HERE / "media"
SCREENSHOTS = HERE.parent / "target" / "screenshots"
PROGRAM = Path(
    os.environ.get("VIDEO_PROTOTYPE")
    or HERE.parent / "target" / "debug" / ("video-prototype" + (".exe" if sys.platform == "win32" else ""))
)
REFERRER = "https://player.example/"

# Цветные полосы testsrc2 слева направо: какие каналы (R, G, B) горят.
STRIPES = [(1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1)]


pytestmark = pytest.mark.skipif(
    sys.platform == "win32" and not (os.environ.get("CI") or os.environ.get("VIDEO_WINDOW_TESTS")),
    reason="займёт экран и мышь",
)


class App:
    def __init__(self, screen, folder, args):
        self.screen, self.log_path, self.mpv_log = screen, folder / "app.log", folder / "mpv.log"
        # Свои папки профиля и кэша: каждый запуск — как первый, данные пользователя не затронуты.
        profile = {
            "WEBVIEW2_USER_DATA_FOLDER": str(folder / "webview2"),
            "XDG_DATA_HOME": str(folder / "data"),
            "XDG_CACHE_HOME": str(folder / "cache"),
            "LIBGL_ALWAYS_SOFTWARE": "1",
            "MPV_LOG": str(self.mpv_log),
        }
        with self.log_path.open("wb") as log:
            self.process = subprocess.Popen(
                [str(PROGRAM), *map(str, args)], env=desktop.merged(profile | screen.env), stdout=log, stderr=log
            )
        try:
            screen.prepare(self.check_alive)
        except AssertionError as error:
            self.process.kill()
            raise AssertionError(f"{error}\n{self.log}") from None

    def check_alive(self):
        code = self.process.poll()
        assert code is None, f"программа завершилась сама, код {code}"

    @property
    def log(self):
        """Вывод программы и команды, которые дошли до mpv."""
        read = lambda path: path.read_text(encoding="utf-8", errors="replace") if path.exists() else ""
        commands = [line for line in read(self.mpv_log).splitlines() if "Run command:" in line]
        return "\n".join([read(self.log_path), *commands])

    def wait(self, check, message, timeout=60):
        try:
            desktop.wait_until(check, message, timeout, self.check_alive)
        except AssertionError as error:
            raise AssertionError(f"{error}\n{self.log}") from None

    def wait_for_picture(self):
        """Ждёт и видео, и панель: страница загружается отдельно и бывает позже видео."""

        def ready():
            image = self.screen.screenshot()
            return stripes(image) == STRIPES and is_dimmed_red(image.getpixel((30, image.height - 55)))

        self.wait(ready, "нет видео с полупрозрачной панелью поверх него")

    def is_moving(self):
        before = middle(self.screen.screenshot())
        time.sleep(0.7)
        return ImageChops.difference(before, middle(self.screen.screenshot())).getbbox() is not None

    def click(self, button):
        # Кнопки нижней панели; ширина зависит от шрифта, поэтому берём точки ближе к левому краю.
        x = {"back": 70, "pause": 160}[button]
        self.screen.click(x, self.screen.screenshot().height - 55)

    def close(self):
        self.screen.close_window()
        assert self.process.wait(timeout=20) == 0, f"программа завершилась с ошибкой\n{self.log}"


def is_dimmed_red(color):
    """Панель на 60% чёрная: красная полоса под ней видна, но притушена."""
    red, green, blue = color
    return 60 < red < 170 and green < 60 and blue < 60


def middle(image):
    """Часть видео без панелей."""
    return image.crop((0, 110, image.width, image.height - 110))


def stripes(image):
    """Преобладающий цвет каждой полосы: движущиеся фигуры ролика не мешают."""
    found = []
    for number in range(6):
        x = round(image.width * (number + 0.5) / 6)
        colors = [
            tuple(int(channel > 128) for channel in image.getpixel((x + shift, y)))
            for shift in (-30, 0, 30)
            for y in range(120, image.height - 120, 12)
        ]
        found.append(max(set(colors), key=colors.count))
    return found


@pytest.fixture(params=desktop.names())
def screen(request):
    screen = desktop.create(request.param)
    yield screen
    screen.stop()


@pytest.fixture
def launch(screen, tmp_path, request):
    apps = []

    def start(*args):
        apps.append(App(screen, tmp_path, args))
        return apps[-1]

    yield start
    for app in apps:
        if app.process.poll() is None:  # проверка упала раньше, чем закрыла окно
            SCREENSHOTS.mkdir(parents=True, exist_ok=True)
            try:
                screen.screenshot().save(SCREENSHOTS / f"{request.node.name}.png")
            finally:
                app.process.kill()
                app.process.wait()


@pytest.fixture
def server():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    process = subprocess.Popen(
        [sys.executable, str(HERE / "server.py"), str(MEDIA), str(port)], stderr=subprocess.DEVNULL
    )

    def answers():
        with socket.socket() as probe:
            return probe.connect_ex(("127.0.0.1", port)) == 0

    desktop.wait_until(answers, "тестовый сервер не запустился")
    yield f"http://127.0.0.1:{port}"
    process.kill()
    process.wait()


def test_video_is_under_translucent_panel(launch):
    app = launch(MEDIA / "h264.mp4")
    app.wait_for_picture()
    app.close()


def test_click_pauses_seeks_and_resumes(launch):
    app = launch(MEDIA / "h264.mp4")
    app.wait_for_picture()
    assert app.is_moving()

    app.click("pause")
    app.wait(lambda: not app.is_moving(), "клик не поставил паузу")

    paused = middle(app.screen.screenshot())
    app.click("back")
    changed = lambda: ImageChops.difference(paused, middle(app.screen.screenshot())).getbbox()
    app.wait(changed, "перемотка не сменила кадр")
    time.sleep(1)
    assert not app.is_moving(), "перемотка сняла паузу"

    app.click("pause")
    app.wait(app.is_moving, "повторный клик не продолжил просмотр")
    app.close()


def test_plays_hevc_10_bit(launch):
    app = launch(MEDIA / "hevc10.mkv")
    app.wait_for_picture()
    assert "HEVC" in app.log
    app.close()


def test_plays_hls_with_referrer(launch, server):
    app = launch(f"{server}/hls/index.m3u8", REFERRER)
    app.wait_for_picture()
    app.close()


def test_hls_without_referrer_reports_error(launch, server):
    app = launch(f"{server}/hls/index.m3u8")
    app.wait(lambda: "ошибка mpv" in app.log, "нет сообщения об ошибке")
    assert stripes(app.screen.screenshot()) != STRIPES
    app.close()
