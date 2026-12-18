# Set up R-Music

[English home](../README.md) · [中文部署指南](NAS.md) · [Release files](https://github.com/ddgsdde/Rmusic-Public/releases)

## Install Core on your NAS

Use a Linux NAS with an AMD64 or ARM64 CPU, Docker Engine, Compose v2, curl and sha256sum. In a terminal with Docker access, run these commands in a persistent location.

```sh
mkdir -p rmusic && cd rmusic
curl -fL https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/install.sh -o install.sh
sh install.sh
```

The installer selects the architecture, verifies the image and Compose file against the release checksums, and starts Core. The web player is included. No registry login is required.

1. Put music in the new `music` directory, or edit `.env` to set `RMUSIC_MUSIC=/volume1/music` to your existing library. The folder is mounted read-only. Grant UID 10001 read and directory traversal access. If port 7800 is busy, change `RMUSIC_PORT`. Apply changes with `docker compose up -d`.
2. Open `http://NAS-IP:7800` on your trusted LAN. Run `docker compose exec core cat /data/bootstrap.token` privately, then enter the one-time token to create your administrator account. Never post it in an issue.
3. Add `/music` to the library in Core and start a scan. This is the path inside the container.

For offline installation, download `rmusic-nas.zip`, `SHA256SUMS` and the matching `rmusic-core-linux-*.tar.gz` from the same release. Verify the hashes. Extract the ZIP, import the image with `docker load -i <image-file>`, create the music directory and run `docker compose up -d` alongside `compose.yaml`.

## Choose a player

Download the files from [Releases](https://github.com/ddgsdde/Rmusic-Public/releases) and check them against the matching `SHA256SUMS`. Connect to the same LAN as Core. If discovery fails, enter the Core URL in the client. Bridges use the local network.

| Platform | Installation |
| --- | --- |
| Browser | Open the Core address. No separate install is required. |
| Android 8+ | Install `rmusic-android.apk` on ARM64 or x86_64. [Signing fingerprint](../android/signing-fingerprint.txt) |
| Apple Silicon, macOS 27+ | Open `rmusic-mac-arm64.dmg` for the player or `rmusic-bridge-mac-arm64.dmg` for the menu bar bridge. Use Install.command with Homebrew, or install FFmpeg and drag the app to Applications. Both apps are ad hoc signed and not notarized. |
| Windows x64 bridge | Extract `rmusic-bridge-windows-x64.zip` and run `install-windows.cmd`. If it installs FFmpeg, reopen the installer after PATH updates. |
| Linux ALSA bridge | On Debian 12+ or Ubuntu 24.04+ with systemd, put `install-linux.sh` next to the matching bridge DEB and run `sudo sh install-linux.sh`. |

## Online music

In Core settings, enable the provider and sign in with your own account. QQ Music supports QR login. Apple Music requires an active subscription and a separate [Wrapper v2](https://github.com/glomatico/wrapper-v2) on a trusted network. Enter its private URL in the plugin settings. Keep the Wrapper off the public internet.

## Remote access and updates

For listening away from home, configure a verified HTTPS endpoint under Core network settings. If using a reverse proxy, forward WebSockets and specify the trusted proxy address. Keep the default HTTP port on the LAN.

Before upgrading, back up Core data, plugin configuration, `.env` and `compose.yaml`. Download the current installer and run it from the original directory. The installer preserves the existing configuration and volumes. Import individual plugin ZIPs in Core if existing plugins need updates. Avoid `docker compose down -v`, which deletes the volumes.
