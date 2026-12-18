<h1 align="center"><img src="apps/web/public/icon-192.png" width="42" align="absmiddle" alt=""> R-Music</h1>

<p align="center">
  <b>English</b> · <a href="README.zh-CN.md">简体中文</a>
</p>

**An open-source Roon alternative for self-hosted Hi-Fi.** Run Core on your NAS, pick a record on Android, Mac or the web, and play it through a bridge connected to your living room DAC.

**[Download](https://github.com/ddgsdde/Rmusic-Public/releases)** · [Set up your NAS](docs/quickstart.en.md) · [Connect a player or bridge](docs/quickstart.en.md#choose-a-player) · [Documentation](docs/README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.jpg">
  <img src="docs/images/home-light.jpg" width="100%" alt="R-Music Web with a demo library and the signal path from a 24-bit, 96 kHz FLAC file to a USB DAC">
</picture>

*Example signal path · Follow the bit depth, sample rate and processing at each step from FLAC to USB DAC.*

- **Native-rate playback.** No upsampling by default. Compatible native clients and bridges support exclusive output and PCM up to **768 kHz**.
- **Per-zone DSP.** Set parametric EQ, loudness normalization and headroom for your speakers while keeping DSP bypassed for your headphones.
- **Multi-room listening.** Move a queue between Mac, Windows and Linux bridges. Connect to your library over [HTTPS](docs/quickstart.en.md#remote-access-and-updates) when away.
- **Music discovery.** Browse local albums, Apple Music and QQ Music. Daily picks combine your listening history with similar recordings from ListenBrainz and explain each recommendation.

<details>
<summary>Hi-Fi playback specs · Exclusive output, DSD, resampling and bit-perfect status</summary>

| Feature | Support |
| --- | --- |
| Output | Core Audio on macOS, WASAPI on Windows and ALSA on Linux. Exclusive mode depends on the device and driver. Browser PCM goes up to 192 kHz. |
| DSD | Compatible Linux ALSA bridges offer DoP and native DSD. Both are opt-in. Confirm DAC support before enabling either mode. |
| Conversion | If an [embedded bridge](docs/embedded-bridge.md) cannot accept the source format, Core selects a supported format within your configured limits. Resampling prefers SoXR with a Kaiser-windowed sinc fallback. |
| Bit-perfect status | The indicator uses playback reports to assess the software path. It cannot verify individual bits at the DAC. |

</details>

<details>
<summary>Preview the DSP workspace and synced lyrics</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dsp-dark.jpg">
  <img src="docs/images/dsp-light.jpg" width="100%" alt="Five-band parametric EQ with a frequency response graph and headroom controls for the study">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/player-dark.jpg">
  <img src="docs/images/player-light.jpg" width="100%" alt="The R-Music player with album art and synchronized lyrics from the demo library">
</picture>

</details>

The NAS image includes both music plugins. Apple Music requires an active subscription and a [private Wrapper](docs/quickstart.en.md#online-music).

[AGPL-3.0-or-later](LICENSE) · [Third-party notices](NOTICE.md) · [Builds](https://github.com/ddgsdde/Rmusic-Public/actions/workflows/release.yml)
