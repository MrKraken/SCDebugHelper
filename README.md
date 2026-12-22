# 🥑 SC Debug Helper from MrKraken
For years I have cobbled together hand written, poorly optimised scripts, tools and doodads that I wouldn't release publicly. This project, is not one of those!

SC Debug Helper is a Windows desktop app for Star Citizen that combines the game's local telemetry with its live `Game.log`. It is intended for personal debugging, personal stats, performance analysis, and issue-council report context. Made possible by the local game telemetry service that got enabled December 2026 and AI tooling.

> [!IMPORTANT]
> **Made by the Community** - This is an unofficial Star Citizen fan project that uses the [Star Citizen SDK](https://github.com/cig-oss/starcitizen-sdk) and is not affiliated with, endorsed by, or supported by Cloud Imperium Games or Roberts Space Industries. Use at your own discretion.

## Features
- **Debug window:** live FPS, frame timing, GPU/VRAM, server FPS, ping, packet loss, shard, process information, and recording state.
- **Micro window:** a compact, always-on-top view with the metrics you choose.
- **Stats:** optional historical statistics stored in SQLite.
- **Game.log follower:** live log tail with filtering, highlighting, pause, copy, and auto-scroll.
- **Settings:** launch-at-startup, pinning, telemetry address, passphrase, micro metrics, fonts, recording, database location, and retention.

## Requirements
- Windows
- Star Citizen
- The game telemetry service enabled

## Enable telemetry
1. Start Star Citizen.
2. Open **Options > Comms, FOIP, VR & Head Tracking**.
3. Set **Game Telemetry** to **Yes**.
4. Enable **Game Telemetry Debug Info** if performance and connection fields are needed.
5. Copy the telemetry passphrase from **Game Telemetry Passphrase**.

The app connects only to the local telemetry service at `127.0.0.1:2942` by default. Do not enable **Local Services Access: External** unless you understand and trust every device on the network path. The telemetry connection is not encrypted and an external listener could read the passphrase and telemetry data.

You can instead enable the service through `user.cfg`:

```ini
server.game.telemetry.enabled = 1
server.game.telemetry.debug.displayinfo = 1
```

Then open the app, paste the passphrase in Settings if needed, and connect. The app can also detect the passphrase saved in a supported Star Citizen player profile.

## Recording and privacy
- Recording is off by default.
- When recording is enabled, telemetry and/or `Game.log` events may be stored locally in SQLite.
- The default database is `%APPDATA%\StarCitizenStats\stats.db`; it can be changed in Settings.
- Settings are stored at `%APPDATA%\SCDebugHelper\settings.json`.
- A manually entered passphrase is stored with the app settings. The passphrase is sent only to the game as the local gRPC `Authorization: Bearer <passphrase>` header and is redacted from application debug output.
- Telemetry is not automatically pooled across players or uploaded by this app. It is single-user, local only.
- Update checking is off by default. If you turn on **Check for updates at launch** (or press **Check now** in Settings or the tray menu), the app makes one HTTPS request to `api.github.com` for the latest release version and compares it with the installed one. Nothing about you or your game data is sent, and nothing is downloaded or installed; you are only pointed at the release page.
- Delete the database and settings when you want to remove locally stored data. Settings also provide database retention controls.

Only process the telemetry fields needed for the app feature you use. The app does not trigger Star Citizen gameplay actions, automate gameplay, change game files, or send telemetry to an external service. Apart from the optional update check above, it makes no internet connections.

## Installation

Use a release installer from the maintainer or build from source. An unofficial community build must keep its community branding and must not use CIG names or logos in the fork name, icon, store listing, or branding.

Official releases are built and published by GitHub Actions when a `vMAJOR.MINOR.PATCH` tag is pushed. Release notes are generated from merged pull requests. Windows installers are currently unsigned and may show a SmartScreen warning.

## Build from source

```powershell
npm install
npm run tauri dev
npm run tauri build
cargo test --manifest-path crates/sc-stats/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

Launch with `--background` to start hidden in the tray.

## Project layout

- `src-tauri/` - Tauri 2 backend: telemetry gRPC client, `Game.log` and process monitoring, settings, tray, and commands.
- `src/` - React frontend: main, micro, stats, and settings views.
- `crates/sc-stats/` - SQLite recording and stats queries.
- `crates/sc-gamelog/` - log-tail and game-log parsing helpers.
- `crates/sc-passphrase/` - Windows player-profile passphrase detection.
- `protos/` - copies of the Star Citizen telemetry Protocol Buffers schemas used by this app.

## SDK licence and attribution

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

Third-party dependencies retain their own licences. Dependency notices and license texts must remain in source and packaged distributions as required by those licences.

The SDK's Telemetry Viewer notice is available in the [SDK `NOTICE`](https://github.com/cig-oss/starcitizen-sdk/blob/main/NOTICE). The app's own Rust and JavaScript dependency lists are defined in `src-tauri/Cargo.toml`, `crates/*/Cargo.toml`, and `package.json`; lockfiles record resolved dependency versions.

## Security

- Keep the passphrase private and do not post it in issues, logs, screenshots, or public repositories.
- Do not enable external local-services access on an untrusted network.
- Use Windows account protections appropriate for the player account and locally stored database.
- Reporting security incidents should be done privately; do not disclose an active vulnerability in a public issue.

For SDK or game-telemetry vulnerabilities, use the contact documented by the SDK in [SECURITY.md](https://github.com/cig-oss/starcitizen-sdk/blob/main/SECURITY.md).

## Support and legal

This app is community software and provides no warranty. Star Citizen game access and account use remain subject to the applicable RSI/Cloud Imperium Terms of Service and End User Licence Agreement.

Support and privacy requests should use the contact channel provided by the maintainer of the installer or fork you use. Every community release should publish a support and privacy contact before distribution.

Before distribution or integration, review the complete licence and trademark documents:

- [LICENSE](LICENSE)
- [TRADEMARKS.md](TRADEMARKS.md)
- [NOTICE](NOTICE)
