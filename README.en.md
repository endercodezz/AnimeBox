<div align="center">

<img src="apps/desktop/icons/icon.png" width="160" alt="A cat girl in a box, the AnimeBox icon">

# AnimeBox

Anime with Russian voiceovers: watch online or take episodes with you

**[Download](https://github.com/endercodezz/AnimeBox/releases/latest)** · [Install](#install) · [Features](#features) · [What's new (in Russian)](CHANGELOG.md)

Windows · Linux · Steam Deck · macOS

[Русский](README.md) | **English**

</div>

A desktop app for anime with Russian voiceovers: find a title, pick a voiceover, watch it, or download episodes and watch
them offline. The main use case is loading a laptop or Steam Deck before a trip. No account or cloud is needed: episodes
are regular files on your disk. The interface is in Russian.

## Features

- **What's new** on the home screen: fresh episodes, the best of what is airing, and the new season.
- **Search** across several sites at once. Results appear as soon as the first site answers, and if one does not respond,
  the others still show theirs.
- **Voiceovers**: a list of those available for each episode. AnimeBox remembers the one you watched with.
  If the site offers a subtitled version, it is in the same list, and the settings can make it the default.
- **Player** for HEVC and MKV that resumes where you stopped, starts the next episode, and skips openings when the site
  provides their timing. Quality, audio track, subtitles and speed can be changed while watching.
- **Downloads**: one episode or a whole season, pause, resume after a restart. A file enters the library only after it is
  checked to be complete.
- **Library** works offline: posters, descriptions, watched marks. The "Проверить папку" (rescan) button finds episodes
  moved to another disk or computer.
- **Lists**: watching, planned, completed, paused, dropped, plus a watched mark on every episode.
- **Steam Deck compression** makes downloaded episodes smaller.
- **Watch together**: shared episode, pause and seeking, plus chat. One person runs the server
  ([guide in Russian](docs/SERVER.md)), the others only need the `.animebox` file and its password.
- **Discord status** shows the title, episode, voiceover and poster in your profile while you watch, and what you
  are doing the rest of the time. It is off by default, and the title can be hidden.

### Sources

| Site | Voiceovers |
|---|---|
| AnimeGO, Yummy Anime | Many |
| AniLiberty, AnimeVost, Dream Cast, SameBand | Their own only |
| AniLib | Many. Off by default: the site rejects third-party apps |

Sources can be switched and checked in the settings. AnimeBox does not bypass CAPTCHAs or other site protection, so
HDRezka is not supported.

## Install

Packages are on the [releases page](https://github.com/endercodezz/AnimeBox/releases) with everything included.

| System | File |
|---|---|
| Windows 10 and 11 | `…-Windows-x64-setup.exe` installer, or `…-Windows-x64.zip` without installation |
| Linux, Steam Deck | `…-Linux-x64.AppImage`: allow it to run in the file properties, then open it |
| NixOS | `nix run github:endercodezz/AnimeBox`, see [docs/NIXOS.md](docs/NIXOS.md) (in Russian) |
| macOS 13.3 or later, Apple Silicon | `…-macOS-arm64.dmg`: drag AnimeBox to Applications |

After that AnimeBox updates itself: it looks for a new version at launch, downloads it in the background and installs it
when you close the program. You can turn this off in **Настройки → Обновления** (Settings → Updates): AnimeBox will then only
tell you that a new version is out. On NixOS the system updates it instead.

Windows may show a SmartScreen warning because the packages have no certificate. Files can be checked against
`SHA256SUMS.txt`.

macOS blocks the first launch because the app has no Apple certificate. Try to open it, then press "Open Anyway" in
**System Settings → Privacy & Security**. The disk image also has a guide (in Russian) and a script that unblocks only
AnimeBox: type `bash ` in Terminal, drag the `.sh` file there and press Enter. Intel Macs stay on 2.0.

## Moving from 1.x and 2.0

Open **Настройки → Старая версия** (Settings → Old version) and pick the old AnimeBox folder. History, downloaded episodes
and settings are imported. The old folder is not changed and the videos stay in it, so keep its `library/`.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Space or K | Pause |
| ← and → | 5 seconds |
| J and L | 85 seconds, the length of an opening |
| ↑ and ↓ | Volume |
| M | Mute |
| F | Full screen |
| N | Next episode |
| Esc | Leave full screen or the player |
| / | Search |

## Where the data is

| | Windows | Linux | macOS |
|---|---|---|---|
| Episodes (the folder can be changed) | `Videos\AnimeBox` | `~/Videos/AnimeBox` | `~/Movies/AnimeBox` |
| Database and log | `%APPDATA%\io.github.endercodezz.animebox` | `~/.local/share/io.github.endercodezz.animebox` | `~/Library/Application Support/io.github.endercodezz.animebox` |

## Troubleshooting

- **A video does not open.** Pick another voiceover or quality, then check the sites in **Настройки → Источники**.
- **A site does not respond.** It may be unreachable from your network. A proxy from the settings is used for search and
  downloads; playback works only through an `http://` proxy.
- **Episodes disappeared from the library.** Press "Проверить папку" on the "На диске" page.
- **Nothing helped.** Open an [issue](https://github.com/endercodezz/AnimeBox/issues) and attach the report from the
  "Если что-то сломалось" section of the settings. It has no proxy password or user name.

## Build from source

You need [Rust](https://rustup.rs), Node.js 24, ffmpeg in `PATH`, and libmpv:

- **Windows:** extract `mpv-dev-lgpl-x86_64` from [mpv-winbuild](https://github.com/zhongfly/mpv-winbuild/releases) and
  set `LIBMPV_DIR` to that folder;
- **Ubuntu 24.04:** `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libmpv-dev libepoxy-dev librsvg2-dev libssl-dev`;
- **macOS, Apple Silicon:** see [docs/RELEASING.md](docs/RELEASING.md#локальная-сборка) (in Russian) for where to get ffmpeg
  and libmpv and how to build the package.

To run a development build on Windows or Linux:

```bash
git clone https://github.com/endercodezz/AnimeBox.git
cd AnimeBox/frontend
npm ci
cd ../apps/desktop
node ../../frontend/node_modules/@tauri-apps/cli/tauri.js dev
```

To get the Discord status, put `DISCORD_APPLICATION_ID=` with the ID of your own application from the
[Discord Developer Portal](https://discord.com/developers/applications) into `.env` in the repository root. Without it the
app is built without this setting.

The core also runs without a window: `cargo run -p animebox-cli -- --help`.

Developer documentation is in Russian: [design](docs/RUST_REWRITE.md), [watch-together server](docs/SERVER.md),
[releasing](docs/RELEASING.md).

## Legal notice

AnimeBox is a local client and does not host any media. Use it only with sources and content permitted by applicable
law and the sources' terms. You are responsible for the sources you choose and the files you save.

## Credits

AnimeBox uses and is inspired by:

- [anicli-api](https://github.com/vypivshiy/anicli-api) — the basis for sources and players;
- [mpv](https://mpv.io) and [FFmpeg](https://ffmpeg.org) — playback and downloads;
- [ani-cli-ru](https://github.com/vypivshiy/ani-cli-ru) — the flow from search to watching;
- [HakuNeko](https://github.com/manga-download/hakuneko) — download manager design;
- [Sonarr](https://github.com/Sonarr/Sonarr) — durable queues, failed-download handling and library lifecycle.

With gratitude to the authors of the original projects. Licenses and reuse details: [THIRD_PARTY.md](THIRD_PARTY.md).
