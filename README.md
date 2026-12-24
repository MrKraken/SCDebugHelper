# 🥑 SC Debug Helper from MrKraken
For years I have cobbled together hand written, poorly optimised scripts, tools and doodads that I wouldn't release publicly. This project, is not one of those!

SC Debug Helper is a Windows application for Star Citizen that combines the game's local telemetry with its live `Game.log`. It is intended for personal debugging, personal stats, performance analysis, and issue-council report context. Made possible by the local game telemetry service that got enabled December 2026 and AI tooling.

> [!IMPORTANT]
> **Made by the Community** - This is an unofficial Star Citizen fan project that uses the [Star Citizen SDK](https://github.com/cig-oss/starcitizen-sdk) and is not affiliated with, endorsed by, or supported by Cloud Imperium Games or Roberts Space Industries. Use at your own discretion.

## What can it do?

- **Live Debug view:** see FPS, frame and thread timings, GPU/VRAM use, server FPS, ping, packet loss, shard details, the Star Citizen process, and recording status.
- **Micro window:** keep only the metrics you choose in a small, always-on-top window.
- **Optional statistics:** save local play-time and game-event history, then review it in the Stats view.
- **Game.log viewer:** follow the live `Game.log`, filter and highlight text, pause updates, copy lines, and turn on automatic scrolling.
- **Streamer mode:** blur private-looking details such as your username, shard, file paths, and `Game.log` text.

> [!TIP]
> The app is primarily for personal diagnostics and local statistics. It does not interact with Star Citizen controls or change the game.

## Getting started

### Requirements


- Windows
- Star Citizen installed
- Star Citizen's local game telemetry service enabled

### 1. Install or run the app

Download the Windows installer from the [latest GitHub release](https://github.com/MrKraken/SCDebugHelper/releases), or run an installer supplied by the maintainer or community fork you trust.

Windows may show a SmartScreen warning because the installer is currently unsigned. Read the warning and only proceed if you are comfortable. This app is primarily for my own uses but made the source available with an installer for those that want to use it too without needing to build it.

### 2. Enable game telemetry

1. Start Star Citizen.
2. Open **Options > Comms, FOIP, VR & Head Tracking**.
3. Set **Game Telemetry** to **Yes**.
4. Enable **Game Telemetry Debug Info** for performance and connection fields.
5. Copy the passphrase shown under **Game Telemetry Passphrase**.

You can also enable telemetry through `user.cfg`. Add these lines:

```ini
server.game.telemetry.enabled = 1
server.game.telemetry.debug.displayinfo = 1
```

Restart the game after changing `user.cfg`.

### 3. Connect the app
Open SC Debug Helper and start Star Citizen. The app normally connects automatically to the local telemetry service at `127.0.0.1:2942`.

If it does not connect:
1. Open the **Settings** tab.
2. Check the telemetry address.
3. Turn on **Detect the passphrase from the game profile**, or manually paste your passphrase into **Passphrase**.

[Screenshot placeholder: Settings view showing Game connection options]

> [!WARNING]
> Do not enable **Local Services Access: External** unless you understand and trust every device on the network path. The telemetry connection is not encrypted, so an external listener could read the passphrase and telemetry data.

## Using the app

### Debug tab

The Debug tab is the main live view. Use it to inspect:

- **Performance:** client FPS, frame time, CPU-thread timings, GPU time, and VRAM use.
- **Connection:** server FPS, ping, packet loss, server hitch count, and shard.
- **History:** short graphs for FPS, frame time, ping, and packet loss.
- **Game process:** channel, branch, P4 change, running time, and `Game.log` location.
- **Recording:** whether statistics are active and which database is in use.

You can switch the history graph between 1, 3, and 5 minutes.

<img width="656" height="571" alt="image" src="https://github.com/user-attachments/assets/9cc6e999-6206-4c24-8082-d4b826c9ba7a" />


### Micro window

The Micro window is a compact view for keeping selected information on screen while playing.

- Click the Micro-window icon in the header to show or hide it.
- Choose which metrics appear under **Settings > Micro window**.
- Use **Pin the micro window above other applications** to keep it on top.
- Choose wide or tall layouts by resizing the window.

<img width="1430" height="246" alt="2026-12-21_StarCitizen_Z5LOvoTPNI" src="https://github.com/user-attachments/assets/bd5b974b-3155-44e9-a749-5f1afe60cc2a" />



### Stats tab

The Stats tab shows recorded history. Before it can show anything:

1. Open **Settings > Recording**.
2. Turn on **Record statistics**.
3. Optionally choose live telemetry, `Game.log` events, or both.
4. Play while Star Citizen telemetry is enabled.

You can filter stats by date, channel, branch, player, and wipe status. The view includes play time, locations, vehicles, events, economy, combat, travel, network data, and other game activity.

**Contracts** lists every mission you accepted, read from `Game.log`, with its result. Contracts don't survive the end of a session. If you log out, change shard, or aren't back within 15 minutes of a crash or disconnect, open contracts show as **Lost**, with the reason. A contract you return to in time, and that the game brings back, stays open. Giver, objectives and tracked time are added when the telemetry tracked the contract. **Import old logs** also brings in missions from sessions that recording missed.

**Most used gear** ranks armour by time worn, and weapons and tools by time in hand or time equipped (holstered or on your back), from `Game.log`. Click a column heading to sort by it, and again to reverse the order. Only time in the persistent universe counts, and each skin is its own item. The first time the app records with this version, it also reads the game's backed-up logs from the date your recorded history starts. The log doesn't say when something is dropped, so a dropped item can count until its slot is used again.

<img width="1005" height="745" alt="image" src="https://github.com/user-attachments/assets/69dfbcf9-f029-4f36-975c-669332a8cfab" />
<img width="1005" height="996" alt="image" src="https://github.com/user-attachments/assets/5e6ac6d3-bf9c-432f-9ec3-94c224a581ad" />


### Game.log viewer

The Debug tab can display the latest `Game.log` lines. From this area you can filter, highlight, pause, copy, and enable automatic scrolling.

Game.log viewing can be turned on or off under **Settings > Console tail**. The Settings view also controls the number of visible lines and log font.

<img width="652" height="238" alt="image" src="https://github.com/user-attachments/assets/98dc0ed2-887c-49e5-83fd-a17f811a44b9" />


### Streamer mode

Turn on **Streamer mode** from the header or Settings to blur potentially sensitive details in the app. It blurs information such as usernames, shard names, file paths, and `Game.log` output.

Streamer mode is intended as a visible precaution; it does not remove data from the local database.
<img width="665" height="996" alt="image" src="https://github.com/user-attachments/assets/1b925ffa-3af5-4ca8-bffd-5eccb9d4fafb" />


### System tray

Closing the main window can either hide it in the tray or quit the app, depending on **Settings > Close behaviour**.

Right-click or left-click the tray icon to open the app or access tray options for the micro window, pinning, recording, startup, updates, and quitting.

<img width="362" height="284" alt="image" src="https://github.com/user-attachments/assets/07688836-4790-43c5-b842-2f207c7df1b0" />


## Settings guide

All settings are available from the **Settings** tab.

### Windows and startup

- **Start with Windows:** launch hidden in the tray and begin listening automatically.
- **Open this window when launched at boot:** show the main window after a startup launch.
- **Pinning:** keep the main or micro window above other applications.
- **Close behaviour:** minimise to the tray or quit the app when the X button is pressed.
- **Streamer mode:** blur sensitive-looking interface data.

### Text and appearance

- Change the whole-interface text size using the A− / A+ controls or **Text size**.
- Choose a system font or enter a CSS font-family list.
- Separate font settings are available for the `Game.log` tail.

### Recording and history

- Recording is off by default.
- The default database is `%APPDATA%\StarCitizenStats\stats.db`.
- The database file can be changed, created, or opened from Settings.
- History can be retained for a set number of days, or indefinitely with **0**.
- Before an app update changes the database format, a copy of the old database is saved next to it (for example `stats.db.v8.bak`).
- **Clear history** deletes the recorded data in the selected database after confirmation.
- Apps that use the same database take turns recording, so one app should remain the recorder while another app runs in a passive state.

<img width="649" height="350" alt="image" src="https://github.com/user-attachments/assets/3657e403-d947-4ff8-80fd-7f43b1915a82" />

### Updates

Update checking is off by default. If enabled, or when you press **Check now**, the app makes one HTTPS request to GitHub to compare the installed version with the latest release.

The app does not download or install updates automatically. It opens the GitHub release page so you can choose what to install.

## Privacy and local data

- Recording is off unless you enable it.
- Telemetry and `Game.log` events are stored locally in SQLite only when their matching recording option is enabled.
- Settings are stored at `%APPDATA%\SCDebugHelper\settings.json`.
- A manually entered passphrase is stored with the app settings.
- The passphrase is sent only to the game as a local gRPC authorization header and is redacted from application debug output.
- This app does not pool or upload telemetry for a shared service.
- Apart from the optional update check, the app makes no internet connections.

To remove locally stored data:

1. Delete or clear the statistics database in **Settings > Recording**.
2. Delete `%APPDATA%\SCDebugHelper\settings.json`.
3. Remove the app through Windows Settings if you no longer want it installed.

Keep the passphrase private. Do not post it in issues, logs, screenshots, or public repositories.

## Troubleshooting

### The app says it is offline or waiting for the game

- Confirm Star Citizen is running.
- Confirm **Game Telemetry** is set to **Yes**.
- Enable **Game Telemetry Debug Info** if performance fields are missing.
- Restart Star Citizen after changing telemetry settings or `user.cfg`.
- Check that **Telemetry address** is `127.0.0.1:2942` unless you intentionally use another local address.

### The passphrase is not detected

- Turn on passphrase detection in Settings.
- Add the correct Star Citizen channel folder under **Extra game folders**.
- Paste the passphrase manually into **Passphrase**.
- Confirm the passphrase is entered exactly as shown by the game.

### No history appears in Stats

- Turn on **Record statistics** and at least one recording source.
- Confirm the database file exists and is accessible.
- Make sure telemetry is live while you play.
- Select a date range that includes the play session.
- Wait for the Stats tab to refresh or press the refresh button.

### No Game.log lines appear

- Confirm **Show the Game.log tail on the Debug tab** is enabled.
- Confirm Star Citizen is running and has created or updated `Game.log`.
- Check **Extra game folders** if the game is installed in a channel location that the app has not detected.

### Windows SmartScreen warning

The installers are unsigned. Only continue if you downloaded the installer from the maintainer's official release source or a trusted community fork.

## For developers

Official releases are built and published by GitHub Actions when a `vMAJOR.MINOR.PATCH` tag is pushed. Release notes are generated from merged pull requests.

An unofficial community build must keep its community branding and must not use CIG names or logos in the fork name, icon, store listing, or branding.

### Build from source

```powershell
npm install
npm run tauri dev
npm run tauri build
cargo test --manifest-path crates/sc-stats/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

Launch with `--background` to start hidden in the tray.

### Project layout

- `src-tauri/` - Tauri 2 backend: telemetry gRPC client, `Game.log` and process monitoring, settings, tray, and commands.
- `src/` - React frontend: main, micro, stats, and settings views.
- `crates/sc-stats/` - SQLite recording and stats queries.
- `crates/sc-gamelog/` - log-tail and game-log parsing helpers.
- `crates/sc-passphrase/` - Windows player-profile passphrase detection.
- `protos/` - copies of the Star Citizen telemetry Protocol Buffers schemas used by this app.

## Licence and attribution

The Star Citizen SDK source, documentation, and telemetry schemas are covered by the **Star Citizen Developer Terms and Licence**. See [LICENSE](LICENSE) and the original SDK [LICENSE](https://github.com/cig-oss/starcitizen-sdk/blob/main/LICENSE).

The repository includes [NOTICE](NOTICE) for SDK attribution and third-party notice references.

The SDK licence permits this free, non-commercial Star Citizen integration and requires:

- Every distribution to include this licence and required notices.
- Identification of changes made to SDK materials.
- Marking public forks and community releases as unofficial and independent.
- Keeping all features free and not charging for SDK-derived features or tying purchases to the app.
- Processing telemetry on the player's device unless a documented transfer is enabled by the player.
- Maintaining security and respecting player data and support obligations.

Star Citizen, Squadron 42, Roberts Space Industries, Cloud Imperium Games, and related names and logos are trademarks of Cloud Imperium Games. The licence and this project do not grant trademark rights. For fork and branding rules, see [TRADEMARKS](TRADEMARKS.md).

## Third-party software

Third-party dependencies retain their own licences. Dependency notices and licence texts must remain in source and packaged distributions as required by those licences.

The SDK's Telemetry Viewer notice is available in the [SDK `NOTICE`](https://github.com/cig-oss/starcitizen-sdk/blob/main/NOTICE). The app's own Rust and JavaScript dependency lists are defined in `src-tauri/Cargo.toml`, `crates/*/Cargo.toml`, and `package.json`; lockfiles record resolved dependency versions.

## Security

- Keep the passphrase private and do not post it in issues, logs, screenshots, or public repositories.
- Do not enable external local-services access on an untrusted network.
- Use Windows account protections appropriate for the player account and locally stored database.
- Report security incidents privately; do not disclose an active vulnerability in a public issue.

For SDK or game-telemetry vulnerabilities, use the contact documented by the SDK in [SECURITY.md](https://github.com/cig-oss/starcitizen-sdk/blob/main/SECURITY.md).

## Support and legal

This app is community software and provides no warranty. Star Citizen game access and account use remain subject to the applicable RSI/Cloud Imperium Terms of Service and End User Licence Agreement.

Support and privacy requests should use the contact channel provided by the maintainer of the installer or fork you use. Every community release should publish a support and privacy contact before distribution.

Before distribution or integration, review the complete licence and trademark documents:

- [LICENSE](LICENSE)
- [TRADEMARKS.md](TRADEMARKS.md)
- [NOTICE](NOTICE)
