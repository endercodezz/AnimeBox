<div align="center">

<img src="apps/desktop/icons/icon.png" width="160" alt="A cat girl in a box, the AnimeBox icon">

# AnimeBox

Anime with Russian voiceovers: watch online or take episodes with you

**[Download](https://github.com/endercodezz/AnimeBox/releases/latest)** · [Install](#install) · [Features](#features) · [What's new (in Russian)](CHANGELOG.md)

Windows · Linux · Steam Deck · macOS

[Русский](README.md) | **English**

</div>

AnimeBox searches several sites for anime, shows the available voiceovers, plays episodes and downloads them to your disk.
Downloads can be watched offline, for example on a trip with a laptop or Steam Deck. No account is needed. The interface
is in Russian.

## Features

- Search across all enabled sites at once. If one does not respond, the others still show their results.
- Home screen with new episodes, the best of what is airing, and the new season.
- A choice of voiceover for every episode. AnimeBox remembers the one you watched with. Subtitled versions, when a site has
  them, are in the same list and can be made the default in the settings.
- Player with HEVC and MKV support. It resumes where you stopped, starts the next episode and skips openings when the site
  provides their timing. Quality, audio track, subtitles and speed can be changed while watching.
- Downloads of one episode or a whole season. Pause them or close the app, and they will continue later.
- Library with posters, descriptions and watched marks. It works offline.
- Lists: watching, planned, completed, paused and dropped.
- Compression of downloaded episodes for Steam Deck.
- Watching together with shared pause, seeking and chat. On the same Wi-Fi it works without internet: the downloaded
  episode plays from your computer, and your friend can keep a copy. For friends far away you need [your own server](docs/SERVER.md) (guide in Russian):
  one person sets it up and gives the others an `.animebox` file and a password.
- Control from an AI agent over MCP: "find me an anime and download it". It is off by default, see
  [docs/MCP.md](docs/MCP.md) (in Russian).
- Discord status with the title, episode and voiceover. It is off by default, and the title can be hidden.

### Sources

| Site | Voiceovers |
|---|---|
| AnimeGO, Yummy Anime | Many |
| AniLiberty, AnimeVost, Dream Cast, SameBand | Their own only |
| AniLib | Many. Off by default: the site rejects third-party apps |

Sources can be enabled and checked in **Настройки → Источники** (Settings → Sources). HDRezka is not supported because it
would require bypassing the site's protection.

## Install

Download the file for your system from the [latest release](https://github.com/endercodezz/AnimeBox/releases/latest). Nothing
else has to be installed.

| System | File |
|---|---|
| Windows 10 and 11 | `…-Windows-x64-setup.exe` installer, or `…-Windows-x64.zip` without installation |
| Linux, Steam Deck | `…-Linux-x64.AppImage`: allow it to run in the file properties, then open it |
| NixOS | `nix run github:endercodezz/AnimeBox`, see [docs/NIXOS.md](docs/NIXOS.md) (in Russian) |
| macOS 13.3 or later, Apple Silicon | `…-macOS-arm64.dmg`: drag AnimeBox to Applications |

### First launch

**Windows** may show a SmartScreen warning because the app has no paid certificate. Press "More info", then "Run anyway".
You can check the downloaded file against `SHA256SUMS.txt` from the release.

**macOS** blocks the first launch for the same reason. Try to open the app, then go to **System Settings → Privacy &
Security** and press "Open Anyway". If that does not help, the disk image has a guide (in Russian) and a script that
unblocks AnimeBox. Version 3 does not support Intel Macs, so they stay on 2.0.

### Updates

AnimeBox checks for updates at launch, downloads them in the background and installs them after you close it. You can turn
automatic installation off in **Настройки** (Settings), and AnimeBox will only tell you about a new
version. On NixOS, update it [together with the system](docs/NIXOS.md#обновить).

## Moving from 1.x and 2.0

In **Настройки** (Settings) press "Перенести из старой версии" (Import from an old version) and pick the old AnimeBox
folder. AnimeBox imports the history, the settings and the list of downloaded episodes. The videos stay in the old folder, so keep
its `library/`.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Space or K | Pause |
| ← and → | 5 seconds |
| J and L | 85 seconds, about the length of an opening |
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

- **A video does not open.** Pick another voiceover or quality. If that does not help, check the sites in **Настройки →
  Источники**.
- **A site does not respond.** It may be unreachable from your network. Set a proxy in **Настройки → Источники**. Online
  playback works only through `http://`, while search also works through `socks5://`.
- **Episodes disappeared from the library.** Press "Проверить папку" (Check the folder) on the "На диске" (On disk) page. It
  also finds episodes moved from another disk or computer.
- **Nothing helped.** Open an [issue](https://github.com/endercodezz/AnimeBox/issues) and attach the report from
  **Настройки → Сообщить об ошибке**. It has no proxy password or user name.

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

The Discord status needs the ID of your own application from the
[Discord Developer Portal](https://discord.com/developers/applications). Put it into `.env` in the repository root:
`DISCORD_APPLICATION_ID=…`. Without the ID the app builds, but does not have this setting.

Search and downloads can be tried from a terminal, without the window: `cargo run -p animebox-cli -- --help`.

Developer documents are in Russian: [architecture](docs/RUST_REWRITE.md), [sites and players](docs/SITES.md),
[releasing](docs/RELEASING.md), [plans](docs/ROADMAP.md).

## Legal notice

AnimeBox does not host or distribute video. It comes from the sites in the list of sources. Follow the laws of your country
and the rules of those sites. You are responsible for what you watch and download.

## Credits

- [anicli-api](https://github.com/vypivshiy/anicli-api) by vypivshiy is the basis for the work with sites and players.
- [ani-cli-ru](https://github.com/vypivshiy/ani-cli-ru) by the same author inspired the flow from search to watching.
- [mpv](https://mpv.io) and [FFmpeg](https://ffmpeg.org) play, download and compress video.

Other projects and their licenses are listed in [THIRD_PARTY.md](THIRD_PARTY.md) (in Russian).

## Author and license

Made by [enderlit](https://github.com/endercodezz). The code is under the [MIT](LICENSE) license.
