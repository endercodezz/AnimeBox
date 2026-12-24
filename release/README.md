# Portable-сборки AnimeBox

Сборка нативная для каждой системы. В Windows, Linux или macOS с Python 3.12 и Node 24+:

```bash
python scripts/patch_anicli.py --checkout
python -m pip install -r backend/requirements.txt -r release/requirements-build.txt
python release/build_portable.py --ffmpeg /путь/к/ffmpeg
python release/verify_archive.py release/artifacts/AnimeBox-<версия>-<платформа>.zip
```

Архив называется `AnimeBox-<версия>-<платформа>-<архитектура>` (версия — из `backend/__init__.py`).
`AnimeBox-<версия>-Linux-x64` подходит и для Steam Deck/SteamOS.

Создаваемые файлы (все игнорируются git):

- `release/work/` — кэш PyInstaller;
- `release/dist/` — собранное приложение одной папкой;
- `release/artifacts/` — готовая папка, архив и `.sha256`.

В архив входят Python, зависимости бэкенда, собранный фронтенд, anicli-api, FFmpeg с `tools/FFMPEG-NOTICE.txt`, `.env` по
умолчанию, пустые `data/` и `library/`, `LICENSE.txt`, `THIRD_PARTY.md` и `CHANGELOG.md`. Для запуска не нужны Python, Node
и Git. В macOS сборщик кладёт несистемные библиотеки FFmpeg в `tools/lib/`, переписывает пути загрузки, ставит ad-hoc
подпись и добавляет `scripts/grant-macos-permissions.sh`.

`verify_archive.py` прерывает сборку, если не хватает обязательных файлов, если внутрь попали файлы разработки и
ИИ-агентов (`.tmp`, `.claude`, `.references`, …) или данные пользователя (базы, логи, недокачанные файлы, видео), а также
если не сходится контрольная сумма.

Как релиз выпускает CI — в [docs/RELEASING.md](../docs/RELEASING.md).
