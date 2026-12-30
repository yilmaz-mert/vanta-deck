**English** · [Türkçe](README.tr.md)

# Vanta Deck

A gaming and power-user command center for Windows. Your game library, cloud save backups, downloads, system maintenance, network tools and fan control live in one fast, keyboard-friendly app.

**[Download the latest release](https://github.com/yilmaz-mert/vanta-deck/releases/latest)**

![The game library](docs/screenshots/library-paper.webp)

## Install

- **Requirements:** Windows 10 or 11, 64-bit, with WebView2 (already on Windows 11). Encrypted DNS needs Windows 11.
- Download `Vanta-Deck_<version>_x64-setup.exe` from the latest release and run it.
- The installer isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.
- **Updates** arrive inside the app. Each update is checked against Vanta Deck's signature before it installs.

## Features

**Games**
- **Library:** scans your game folders and finds Steam, Epic, GOG and Xbox games. Covers come from Steam and the Xbox store, or from SteamGridDB with a free key of your own. Tracks playtime; mark games as Playing, Finished or Dropped.
- **Game pages:** patch notes, PCGamingWiki details, screenshots, and a tone taken from the game's own artwork.
- **Cloud Save:** backs up your saves to **your own Google Drive** when a game closes, compressed and versioned. Restore any version. Save locations come from the Ludusavi manifest, and you can add your own.
- **Catalog and downloads:** browse the FitGirl Repacks list, read on your PC by a small separate tool ([fitgirl-sync](https://github.com/yilmaz-mert/fitgirl-sync)) once a day, and add your own catalogs in the Hydra source format if you like. A built-in BitTorrent client handles downloads; every download starts only after you confirm it. Vanta Deck ships no content, and what you download is your responsibility.
- **Install and forget:** download, install, verify, add to the library and clean up in one go.

**System**
- **Storage:** drive usage at a glance, folder analysis, and suggestions for big games you haven't played in a while.
- **Maintenance:** checks for the Visual C++, .NET and DirectX runtimes games need, plus a safe, opt-in cache cleaner.
- **Automation:** rules such as "when a game starts, pause downloads and switch the power plan", undone when the game closes. Game mode does all of it in one click from the tray.
- **Network:** encrypted DNS (DNS over HTTPS) with Windows' own client, and an optional DPI bypass engine.
- **Hardware:** live temperatures, clocks and loads, plus fan curves on supported motherboards.
- **ClawdStage (optional):** shows on your Discord profile what [Claude Code](https://claude.com/claude-code) is doing. Installed from **Settings → Dev Mode**.

**Everywhere**
- Command palette (`Ctrl+K`), a tray panel, dark and light themes with accent colours, English and Turkish.

## Screenshots

| | |
|---|---|
| ![A game's page: artwork, playtime, technical info and its Cloud Save backups](docs/screenshots/game-paper.webp) | ![Cloud Save: every game's backups on your own Google Drive](docs/screenshots/cloud-save-paper.webp) |
| A game's page | Cloud Save |
| ![Hardware and Fans: live temperatures and fan curves](docs/screenshots/hardware-paper.webp) | ![Network: encrypted DNS providers](docs/screenshots/network-paper.webp) |
| Hardware and fans | Encrypted DNS |

## Privacy and security

- No account and no analytics. The app only goes online for what a feature needs: Google Drive, SteamGridDB, Steam, the Xbox store, PCGamingWiki, the FitGirl site and its picture hosts, your catalogs and GitHub (updates).
- Cloud Save uses Google's `drive.file` permission: Vanta Deck can only see the files it created, not the rest of your Drive.
- Keys and sign-in tokens are kept in Windows Credential Manager, never in plain files.
- The app itself never runs as administrator. Changes that need admin rights (DNS settings, the optional services) ask once through Windows' UAC prompt.
- **Optional services:** the DPI engine and fan control run as Windows services. They are off until you install them in **Settings → System services**, and can be removed there.
- **ClawdStage** is a separate download and stays off until you install it, switch it on and agree. Then your project folder's name and what Claude Code is doing are visible on your Discord profile. You choose what the card shows; your prompts, commands and file contents never appear. The card's pictures come from jsDelivr. If you turn on the project button, ClawdStage asks GitHub, without using an account, whether the project is public; it never asks about projects you hide. While it is on, Vanta Deck looks for a newer ClawdStage on GitHub and installs it only when you press the update button.

## Build from source

You need:
- Node.js 24 and pnpm 12.29;
- Rust 1.95 or newer (MSVC);
- Visual Studio Build Tools with the C++ x64 toolset.

```sh
pnpm install
pnpm sidecar:fetch   # downloads the pinned install engine and checks its SHA-256
pnpm tauri dev       # run in development
pnpm tauri build     # build the installer
```

`pnpm tauri` loads the MSVC environment by itself. A local build has no built-in Google client; to use Cloud Save, connect with your own client under **Advanced**.

Checks: `pnpm build`, `pnpm test`, and `cargo test --workspace` / `cargo clippy --workspace --all-targets` in `src-tauri`.

## Third-party components

- [librqbit](https://github.com/ikatson/rqbit): BitTorrent engine.
- [arc-unpacker](https://github.com/JoeyKhd/arc-unpacker) (MIT / Apache-2.0): the silent install engine is [a fork of it](https://github.com/yilmaz-mert/arc-unpacker).
- [WinDivert](https://reqrypt.org/windivert.html) (LGPL-3.0): packet driver used only by the optional DPI service.
- [PawnIO](https://pawnio.eu/): hardware access driver used only by the optional fan service.
- [ClawdStage](https://github.com/yilmaz-mert/clawdstage) (MIT): not part of the installer, downloaded only if you install it.
- [Ludusavi manifest](https://github.com/mtkennerly/ludusavi-manifest): save locations.
- [SteamGridDB](https://www.steamgriddb.com/) and [PCGamingWiki](https://www.pcgamingwiki.com/): artwork and game details.

## License

Vanta Deck is released under the [MIT License](LICENSE). The third-party components above keep their own licenses.
