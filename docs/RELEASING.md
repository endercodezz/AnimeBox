# Выпуск релизов AnimeBox

Пакеты собирает и публикует [release.yml](../.github/workflows/release.yml) с помощью `cargo xtask`.

| Система | Пакет |
|---|---|
| Windows 10/11 x64 | `AnimeBox-<версия>-Windows-x64-setup.exe` — установщик, `…-Windows-x64.zip` — без установки |
| Linux x64, Steam Deck | `AnimeBox-<версия>-Linux-x64.AppImage` |
| macOS 13.3+, Apple Silicon | `AnimeBox-<версия>-macOS-arm64.dmg` — для установки, `…-macOS-arm64.app.tar.gz` — для автообновления |
| Сервер совместного просмотра | Docker-образ `ghcr.io/endercodezz/animebox-server`, в файлы релиза не входит |

Внутри каждого пакета — ffmpeg (GPL-сборка: BtbN, для macOS — Martin Riedl), libmpv и файлы лицензий.

## Порядок действий

1. Поставьте новую версию в `Cargo.toml`, в зависимостях `crates/cli/Cargo.toml` и `crates/core/Cargo.toml` и в
   интерфейсе: `npm version X.Y.Z --no-git-tag-version` в папке `frontend`. Выполните `cargo metadata`, чтобы обновился
   `Cargo.lock`. Проверка: `cargo xtask version`. Предварительной версии нужен суффикс: `X.Y.Z-beta.1`.
2. В `CHANGELOG.md` замените «Следующая версия» на `[X.Y.Z] — ГГГГ-ММ-ДД`. Проверка: `cargo xtask release-notes`.
3. Влейте изменения в `main` через PR, затем поставьте и отправьте оттуда тег:

   ```bash
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

## Что делает workflow

На `main` и при ручном запуске пакеты собираются и остаются артефактами:

1. **build** — на Windows и Ubuntu 24.04 собирает пакеты, проверяет их содержимое и запускает каждый в пустой папке:
   должны открыться интерфейс и видеовыход и найтись вложенный ffmpeg.
2. **macos** — то же самое на macOS.
3. **server** — собирает Docker-образ сервера и запускает его.

Тег ничего не пересобирает:

4. **publish** ждёт, пока на `main` для этого же коммита пройдут `ci.yml` и сборка, и берёт готовые пакеты. Ставить тег
   можно сразу после слияния. Затем сверяет тег с версией, ещё раз проверяет и подписывает пакеты, пишет `latest.json`
   для обновления и `SHA256SUMS.txt`, создаёт релиз с описанием из `CHANGELOG.md`.
   Затем отправляет образ сервера в GitHub Container Registry под номером версии и как `latest` и записывает в `main`
   версию и сумму AppImage для [NixOS](NIXOS.md). После самого первого выпуска образ закрыт: владелец один раз открывает его в настройках пакета,
   «Change visibility».

Пакеты можно скачать и проверить до релиза. Сборка запускается и вручную, через `workflow_dispatch`, в том числе на
рабочей ветке. Если на `main` она не удалась или её отменило следующее слияние, перезапустите её и потом задачу
**publish**.

Если GitHub не нашёл свободный раннер и отменил задачу, перезапустите только её: `gh run rerun <номер> --failed`.

## Локальная сборка

Пакет собирается только в той системе, для которой он нужен. Понадобятся Rust, Node.js и распакованная сборка
[ffmpeg от BtbN](https://github.com/BtbN/FFmpeg-Builds/releases) (`…-gpl`). В Windows — ещё `mpv-dev-lgpl-x86_64` из
[mpv-winbuild](https://github.com/zhongfly/mpv-winbuild/releases), в Linux — пакеты из шага «Linux packages» в `release.yml`. Для macOS
адреса ffmpeg и libmpv записаны в `release.yml` и `.github/actions/libmpv/action.yml`; файл `ffmpeg` положите в папку `bin`.

```bash
cd frontend && npm ci && cd ..
export LIBMPV_DIR=/путь/к/libmpv      # Windows и macOS
cargo xtask dist --ffmpeg /путь/к/ffmpeg
cargo xtask smoke target/release/animebox
```

Готовые пакеты лежат в `target/dist`.

## Если сборка libmpv или ffmpeg не скачивается

Старые сборки из mpv-winbuild удаляют примерно через месяц. Возьмите свежую ссылку и её SHA-256 и поправьте
[.github/actions/libmpv/action.yml](../.github/actions/libmpv/action.yml).
Ссылка на ffmpeg для macOS — в задаче `macos` в `release.yml`.

## Обновление и его ключ

Установленные программы сами находят новый релиз по `latest.json` и ставят его, если подпись подошла. Предварительные
релизы они не видят.

Пакеты подписывает `cargo xtask manifest` ключом из секрета репозитория `TAURI_SIGNING_PRIVATE_KEY`. Открытая половина
лежит в `apps/desktop/tauri.conf.json`; если половины не подходят друг к другу, выпуск остановится. Храните копию ключа
отдельно: **без него установленные программы больше не обновятся**, новую версию придётся ставить вручную.

Не заменяйте файлы в уже выпущенном релизе: подпись перестанет подходить. Выпустите следующую версию.

## Подпись macOS

Пакет подписан локально (`signingIdentity: "-"`), сертификата Apple нет. При первом запуске macOS его заблокирует, и
человек разрешает запуск вручную. Инструкция и скрипт для этого лежат в `xtask/macos/`, всё из этой папки попадает в образ
рядом с программой. Появится сертификат — укажите его в `tauri.conf.json` и включите там `hardenedRuntime`:
с локальной подписью он не даёт загрузить libmpv. Инструкцию и скрипт тогда уберите.

## Подпись Windows

Сертификата нет, поэтому при первом запуске Windows может показать предупреждение SmartScreen.
