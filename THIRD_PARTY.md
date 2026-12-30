# Стороннее ПО

Что входит в AnimeBox, чьи идеи в нём использованы и на каких условиях. Тексты лицензий лежат рядом с программой в
каждом пакете.

## anicli-api

- **Репозиторий:** https://github.com/vypivshiy/anicli-api
- **Автор:** vypivshiy
- **Лицензия:** MIT, текст — в [crates/anicli/LICENSE](crates/anicli/LICENSE)
- **Для чего:** крейт `crates/anicli` — производная работа. Оттуда перенесено знание о сайтах и плеерах: адреса, разбор
  страниц, шифры. Перенос сделан с коммита `df4be53eb09b04df09501a335795a19a493168c4`.

## libmpv

- **Репозиторий:** https://github.com/mpv-player/mpv
- **Лицензия:** LGPL-2.1-or-later в используемой конфигурации, текст — `LICENSE-libmpv.txt`
- **Для чего:** просмотр видео. Подключается динамически, файл библиотеки можно заменить своим.
- **Сборка для Windows:** `mpv-dev-lgpl` из [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild), там же
  скрипты сборки. Для Linux — пакет `libmpv2` из Ubuntu 24.04 вместе с его зависимостями.
- **Сборка для macOS:** `macos-arm64-video-default` из
  [media-kit/libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build), там же скрипты сборки. Внутри FFmpeg
  под LGPL-3.0, поэтому в пакете для macOS лежит текст LGPL-3.0. Рядом его зависимости: libass, FreeType, FriBidi, HarfBuzz,
  dav1d, libpng, libxml2, uchardet, Mbed TLS.
- **Обёртка для Rust:** [libmpv2](https://crates.io/crates/libmpv2), LGPL-2.1.

## FFmpeg

- **Сайт:** https://ffmpeg.org/
- **Лицензия:** GPL-3.0-or-later в используемой конфигурации, текст — `LICENSE-ffmpeg.txt`
- **Для чего:** загрузка HLS и DASH, проверка файлов и сжатие для Steam Deck. Это отдельная программа, AnimeBox с ней не
  линкуется.
- **Сборка:** неизменённая `gpl` из [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), там же исходники и
  скрипты. Для macOS — неизменённая сборка [Martin Riedl](https://ffmpeg.martin-riedl.de/).

## Окно и библиотеки Rust

| Проект | Лицензия | Для чего |
|---|---|---|
| [Tauri](https://github.com/tauri-apps/tauri) и его плагины | MIT или Apache-2.0 | Окно, диалоги, пакеты, обновление |
| [Tokio](https://github.com/tokio-rs/tokio), [reqwest](https://github.com/seanmonstar/reqwest), [Serde](https://github.com/serde-rs/serde), tracing, regex, base64, thiserror, anyhow, fs4 | MIT, часть — также Apache-2.0 | Сеть, данные, журнал |
| [scraper](https://github.com/rust-scraper/scraper) | ISC | Разбор HTML |
| [rusqlite](https://github.com/rusqlite/rusqlite) с SQLite внутри | MIT; SQLite — общественное достояние | База |
| [axum](https://github.com/tokio-rs/axum), [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) | MIT | Комнаты для совместного просмотра |
| [RustCrypto](https://github.com/RustCrypto) argon2, hmac, sha2 и chacha20poly1305, [getrandom](https://github.com/rust-random/getrandom) | MIT или Apache-2.0 | Ключ сервера и шифрование комнат |
| [x25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek) | BSD-3-Clause | Вход в лобби в одной сети |
| [tower-http](https://github.com/tower-rs/tower-http), [if-addrs](https://github.com/messense/if-addrs), [windows-registry](https://github.com/microsoft/windows-rs) | MIT, часть — также Apache-2.0 или BSD-3-Clause | Раздача серии и выбор сетевого адаптера |
| [zip](https://github.com/zip-rs/zip2), [minisign-verify](https://github.com/jedisct1/rust-minisign-verify) | MIT | Обновление и проверка его подписи |
| [rmcp](https://github.com/modelcontextprotocol/rust-sdk), [schemars](https://github.com/GREsau/schemars) | Apache-2.0; MIT | Управление из ИИ-агента по MCP |
| [open](https://github.com/Byron/open-rs) | MIT | Страницы AnimeBox в браузере |
| [discord-rich-presence](https://github.com/vionya/discord-rich-presence) | MIT | Статус в Discord |
| [objc2](https://github.com/madsmtm/objc2) и его крейты для библиотек Apple | MIT; часть — Zlib или Apache-2.0 | Вывод видео в macOS |
| [WebKitGTK](https://webkitgtk.org) и GTK | LGPL-2.1-or-later и BSD | Интерфейс в Linux, лежат внутри AppImage |

Полный список с лицензиями и версиями: `cargo metadata` по `Cargo.lock`.

## Интерфейс

| Проект | Лицензия | Для чего |
|---|---|---|
| [React](https://github.com/facebook/react), [React Router](https://github.com/remix-run/react-router) | MIT | Экраны и переходы |
| [Geologica](https://github.com/googlefonts/geologica) и [Onest](https://github.com/googlefonts/onest) через [Fontsource](https://fontsource.org/) | SIL Open Font License 1.1 | Шрифты |

## Только идеи

Кода этого проекта в AnimeBox нет.

| Проект | Лицензия | Что взяли |
|---|---|---|
| [ani-cli-ru](https://github.com/vypivshiy/ani-cli-ru), vypivshiy | GPL-3.0 | Путь «поиск → серия → озвучка → просмотр» |
