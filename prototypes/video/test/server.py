"""Сервер для проверки: отдаёт папку, только если есть нужные Referer и User-Agent, иначе 403.

python server.py <папка> [порт]
"""

import sys
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

REFERRER = "https://player.example/"
USER_AGENT = "AnimeBox-prototype"


class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Referer") != REFERRER or self.headers.get("User-Agent") != USER_AGENT:
            self.send_error(403)
            return
        super().do_GET()


if __name__ == "__main__":
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 8791
    ThreadingHTTPServer(("127.0.0.1", port), partial(Handler, directory=sys.argv[1])).serve_forever()
