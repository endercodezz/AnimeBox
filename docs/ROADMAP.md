# Планы

## 3.1.0

- [x] Сервер совместного просмотра ставится через Docker, в файлах релиза его нет.
- [ ] Версия для macOS.
  - [ ] Вывод видео: `apps/desktop/src/output/macos.rs`. mpv рисует через render API (`vo=libmpv`, OpenGL) в слой
    `CAOpenGLLayer`, его `NSView` лежит под прозрачным WKWebView. Способ с Windows не подходит: `--wid` на macOS
    в документации mpv не описан, а Metal в render API нет.
  - [ ] libmpv из [media-kit/libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build), вариант
    `macos-universal-video-default`: LGPL, OpenGL и VideoToolbox включены, но mpv там старый, 0.36.0.
    ffmpeg для загрузок выбрать отдельно: у BtbN сборок для macOS нет.
  - [ ] Проверка кода на Linux в каждом PR: `cargo check --target aarch64-apple-darwin`. SDK от Apple и Mac для неё не нужны.
  - [ ] Пакет собирается на раннере macOS, и только по тегу релиза или вручную. На Linux его не собираем: для линковки
    нужен SDK, а лицензия Xcode (п. 2.7) запрещает использовать его не на компьютерах Apple.
  - [ ] Пакет `.dmg`, автообновление через `.app.tar.gz`, запуск пакета в `xtask smoke`.
  - [ ] Решить про подпись: без сертификата Apple система не даст просто открыть программу.
  - [ ] Проверить на настоящем Mac: картинка под интерфейсом, полный экран, Retina, аппаратное декодирование.
- [ ] Конфигурация для NixOS: `flake.nix` с пакетом программы и модулем для сервера.

## Позже

- Версия для телевизоров, возможно.
