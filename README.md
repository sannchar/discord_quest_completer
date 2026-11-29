<p align="center">
  <img src="rust/assets/icon.png" alt="Discord Quest Runner icon" width="96" />
</p>

<h1 align="center">Discord Quest Runner</h1>

<p align="center">
  A fast, lightweight native Windows desktop app written in Rust (<code>eframe</code> / <code>egui</code>) to track active Discord Orbs quests and complete desktop play quests without downloading or installing full games.
</p>

## Features

- **Active Orbs Quest Feed (`Quests`)**
  - Displays current Orbs quests with reward amounts, region filtering (persisted in Windows Registry), and a campaign expiration bar (`Ends in: ...`).
  - One-click **Launch** (`▶ Launch`) automatically matches the quest's game in the catalog and sets the timer to the quest duration + 1 minute buffer (or click `⚙` to customize).
  - Track progress with **Completed** checkboxes (automatically checked when a timer finishes, sorted to the bottom of the list, and cleared when you click **Refresh**).
- **Concurrent Game Runner (`Launch`)**
  - Run multiple games simultaneously — each with its own isolated process, countdown timer, and live progress bar.
  - Adjustable timer presets (`16 min`, `31 min`, `−1 min` / `+1 min`) and clean **Stop** / **Stop all** process tree termination (also cleans up automatically on app exit).
  - Includes a **Remove temp files** button to clean up temporary `cmd.exe` copies from `fake_games/`.
- **10,400+ Detectable Games Catalog (`Games`)**
  - Bundled database of detectable Windows games and their expected `.exe` paths, searchable by title or executable name.
  - **Refresh catalog** pulls the latest detectable Windows titles directly from Discord's public API and caches them locally in `%LOCALAPPDATA%\DiscordQuestRunner`.
- **English & Russian UI (`Settings`)**
  - Defaults to **English**, with instant switching between **English** and **Русский** saved across restarts.

## Screenshots

| Quests | Launch |
| --- | --- |
| ![Quests tab](docs/screenshots/quests.png) | ![Launch tab](docs/screenshots/launch.png) |

| Games | Settings |
| --- | --- |
| ![Games tab](docs/screenshots/games.png) | ![Settings tab](docs/screenshots/settings.png) |

## Download & Usage

1. Download **`DiscordQuestRunner.exe`** from the [Latest Release](../../releases/latest).
2. Run `DiscordQuestRunner.exe` (standalone single binary — no runtime or dependencies required).
3. Accept a quest in Discord, then click **▶ Launch** on the quest card (or pick any game from **Games** and start it on **Launch**).
4. Leave the opened console window running until the timer finishes, then claim your Orbs in Discord.

## How It Works

Instead of downloading multi-gigabyte games or injecting into the Discord client:
- Discord detects running games by matching executable names and folder paths.
- When you start a quest, the app copies Windows' own signed `cmd.exe` into `fake_games/<Game>/<relative_path>/<game>.exe` next to `DiscordQuestRunner.exe` and runs it with a countdown timer.
- No Discord tokens, memory hooks, or third-party binaries are used.

## Building from Source

The v2 rewrite lives in [`rust/`](rust).

```powershell
cd rust
cargo test
cargo build --release
```

The compiled binary will be at `rust/target/release/discord-quest-runner.exe`.
