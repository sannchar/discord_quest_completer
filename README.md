<p align="center">
  <img src="rust/assets/icon.png" alt="Discord Quest Runner icon" width="96" />
</p>

<h1 align="center">Discord Quest Runner</h1>

<p align="center">
  <a href="https://github.com/sannchar/discord_quest_completer/releases/latest/download/DiscordQuestRunner.exe">
    <img src="docs/download-windows.png" width="246" height="46" alt="Download Discord Quest Runner for Windows">
  </a>
</p>

<p align="center">
  <strong>Discord Quest Runner</strong> is a Windows app that can complete supported Discord gaming quests without downloading, installing, or launching the actual games.
</p>

The app simulates running the required game so Discord can count the simulated playtime toward a quest even when you are not actually playing.

## Features

- Complete supported gaming quests without installing the games.
- View available quests, rewards, and deadlines.
- Search for games by name or executable name.
- Automatically refresh the quest list and game catalog on startup. Both can also be refreshed manually.
- Switch between English and Russian. English is the default.

Once Discord marks a quest complete, you can claim the reward directly in Discord.

**Note:** The app does not guarantee completion of all quests and is not officially affiliated with Discord.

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
