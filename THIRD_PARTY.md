# Стороннее ПО

AnimeBox использует перечисленные ниже открытые проекты и вдохновляется ими. Там, где код адаптирован, указание авторства
сохранено в комментариях. Репозитории для изучения лежат локально в `.references/`, не хранятся в git и не входят в архивы
релизов (кроме самого установленного пакета `anicli-api`).

## anicli-api

- **Репозиторий:** https://github.com/vypivshiy/anicli-api
- **Автор:** vypivshiy
- **Лицензия:** MIT
- **Для чего:** поиск, данные тайтлов, серии, озвучки, источники и получение потоков (AnimeGO, AniLiberty, AnimeVost,
  Yummy Anime и другие экстракторы). Устанавливается с закреплённого коммита (`patches/anicli-api.ref`) с небольшим патчем
  совместимости (`patches/`), обёртка — в `backend/providers/`.
- **Адаптированный код:** `backend/providers/players.py` содержит адаптер на основе декодера `CdnVideoHub` из anicli-api
  (для текущих адресов CVH на AnimeGO) и async-вариант получения CVH для Yummy Anime. Оба помечены комментариями с
  указанием авторства. Пакет anicli-api входит в portable-сборки на условиях своей лицензии MIT.

## ani-cli-ru

- **Репозиторий:** https://github.com/vypivshiy/ani-cli-ru
- **Автор:** vypivshiy
- **Лицензия:** GPL-3.0
- **Для чего:** идеи сценария (поиск → серия → озвучка → просмотр), порядка предпочитаемых озвучек и передачи записей
  плейлиста HLS через локальный обратный прокси. AnimeBox 1.x адаптировал код переписывания HLS из ani-cli-ru; в
  AnimeBox 2.0 его заменила собственная реализация (`backend/player/proxy.py`, `backend/player/sessions.py`) на токенах
  сессий, которые выдаёт сервер. Исходного кода ani-cli-ru в 2.0 нет.

## HakuNeko

- **Репозиторий:** https://github.com/manga-download/hakuneko
- **Организация:** manga-download / HakuNeko
- **Лицензия:** Unlicense (передача в общественное достояние)
- **Для чего:** идеи архитектуры — реестр коннекторов, очередь загрузок, хранение настроек и структура папок библиотеки.
  Только вдохновение: коннекторы на JavaScript не переносились.

## Sonarr

- **Репозиторий:** https://github.com/Sonarr/Sonarr
- **Организация:** участники Sonarr / Servarr
- **Лицензия:** GPL-3.0
- **Для чего:** идеи архитектуры — надёжная очередь загрузок, обработка неудач, проверка перед импортом, именование и
  жизненный цикл библиотеки. Только вдохновение: файлы на C# не копировались.

## FFmpeg

- **Сайт:** https://ffmpeg.org/
- **Проект:** участники FFmpeg
- **Лицензия:** LGPL-2.1-or-later или GPL-2.0-or-later в зависимости от конфигурации сборки (встроенные сборки — GPL)
- **Для чего:** загрузка HLS/DASH, перепаковка, проверка файлов и необязательное сжатие для Steam Deck. Архивы для Windows и
  Linux/Steam Deck содержат неизменённые GPL-сборки из [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds)
  (там опубликованы исходники и скрипты сборки); архивы для macOS — FFmpeg из Homebrew с перенесёнными динамическими
  библиотеками. В каждом архиве есть `tools/FFMPEG-NOTICE.txt` и, если его предоставляет исходный пакет, файл лицензии
  FFmpeg. FFmpeg работает отдельной программой, AnimeBox с ним не линкуется.

## PyInstaller

- **Репозиторий:** https://github.com/pyinstaller/pyinstaller
- **Лицензия:** GPL-2.0-or-later с исключением для загрузчика, которое разрешает распространять собранные приложения
- **Для чего:** упаковка Python и бэкенда в portable-версии.

## Библиотеки фронтенда (входят в веб-интерфейс)

| Проект | Лицензия | Для чего |
|---|---|---|
| [React](https://github.com/facebook/react), [React Router](https://github.com/remix-run/react-router) | MIT | Интерфейс и маршрутизация |
| [hls.js](https://github.com/video-dev/hls.js) | Apache-2.0 | Воспроизведение HLS в браузере |
| [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss) | MIT | Стили (при сборке) |
| [Sofia Sans](https://github.com/lettersoup/Sofia-Sans) и Sofia Sans Extra Condensed через [Fontsource](https://fontsource.org/) | SIL Open Font License 1.1 | Шрифты интерфейса и заголовков |

## Библиотеки Python (входят в portable-сборки)

FastAPI, Pydantic, SQLAlchemy, aiosqlite, h2, attrs (MIT); Starlette, Uvicorn, httpx, httpcore (BSD-3-Clause). Файлы их
лицензий лежат в метаданных пакетов внутри сборки.

---

Если меняете сторонний код в `.references/`, не трогайте исходные файлы LICENSE, а изменения AnimeBox храните патчами в
`patches/`.
