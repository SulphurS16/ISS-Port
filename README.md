<h1 align="center">inFAMOUS Second Son PC Port</h1>

<p align="center">
  <a href="https://discord.gg/rSr5JhxxtZ"><img src="https://img.shields.io/badge/Discord-Join%20the%20server-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="Join the Discord" height="48"></a>
  &nbsp;&nbsp;
  <a href="https://github.com/SulphurS16/ISS-Port/releases/latest"><img src="https://img.shields.io/badge/Download-Latest%20release-2EA043?style=for-the-badge&logo=github&logoColor=white" alt="Download the latest release" height="48"></a>
  &nbsp;&nbsp;
  <a href="https://www.patreon.com/SulphurS16"><img src="https://img.shields.io/badge/Support-Patreon-FF424D?style=for-the-badge&logo=patreon&logoColor=white" alt="Support me on Patreon" height="48"></a>
</p>

<p align="center"><b><a href="https://discord.gg/rSr5JhxxtZ">Join the Discord</a></b> for news, help and more ports. <b><a href="https://github.com/SulphurS16/ISS-Port/releases/latest">Download the latest release</a></b> to play.</p>

An unofficial PC port of inFAMOUS Second Son, the PS4 game from 2014, for Windows. It runs the game's own program from your copy of the game, natively and without an emulator. A renderer made for PC graphics cards draws it with Vulkan.

**You need your own copy of the game.** The port contains no game data, no game code and no keys, and it doesn't decrypt your copy. It needs the PS4 game with its update 1.07, dumped and decrypted. Every region should work, so far only the European one was tested. See the [install guide](docs/install.md).

Not affiliated with, endorsed or sponsored by Sony Interactive Entertainment, Sucker Punch Productions or any other rights holder. inFAMOUS is a trademark of Sony Interactive Entertainment.

This is an early version.

## Features

- Any frame rate, with the game at its right speed. Limits from 30 to 240, your screen's rate, or none.
- Frames in between for smoother motion when the graphics card has time.
- Every option is in the game's own menus and in the launcher, and nearly all act at once.
- Windowed, borderless or fullscreen, up to 4K and beyond.
- 16:9, 16:10, 21:9 and 32:9 without stretching. A wider screen shows more.
- NVIDIA DLSS, AMD FSR and Intel XeSS, for more speed or as anti-aliasing.
- Ray-traced sun shadows and ambient occlusion.
- HDR through the game's own HDR mode.
- Sharper shadows, detail farther away, field of view and camera distance.
- Keyboard and mouse with raw mouse look, a pointer in all menus, and prompts for your own keys. Graffiti and everything else made for the touchpad work without one.
- Xbox and PlayStation controllers with their own prompts. Every key and button can be changed.
- NVIDIA Reflex and AMD Anti-Lag 2, or a low latency mode for every card.
- The Paper Trail missions can be played without their website, which closed in 2018.
- Add-ons you own, such as Cole's Legacy.
- Every language your copy holds.
- Trophies as achievements, with their names.
- A launcher that checks your files, sets everything up, backs up and imports saves, and updates the port.

## Performance

On the test PC (Ryzen 9 5900X, RTX 4090) at 2560x1440 without upscaling and without a limit the game runs at about 295 frames a second on average over 27 places from the whole game. That is with Frames In Between on Automatic.

The first start prepares the game for your graphics card, once, for a few minutes. You can play while it does.

## Known issues

- It was tested on one PC with an NVIDIA card. AMD and Intel cards, small cards, HDR screens and real controllers still need testing.
- Nobody has played it from start to end yet.
- A place seen for the first time can pause briefly.

See [all known issues](docs/known-issues.md). Found a bug? Here is [how to report it](docs/report-a-bug.md).

## Roadmap

Goals, roughly in order. They are aims, not promises.

- Fixes for what you report.
- AMD, Intel and small graphics cards tested and tuned with your help.
- Higher frame rates in the busiest streets, and on modest PCs most of all.
- A native Linux version, the Steam Deck included.
- Mods in a folder of their own, so your game files stay as they are.
- A native version for Macs with Apple's processors.

## More

- [Install, update and uninstall](docs/install.md)
- [Controls](docs/controls.md)
- [Settings and saves](docs/settings.md)
- [System requirements](docs/requirements.md)
- [How it works](docs/how-it-works.md)
- [Building from source](docs/building.md)
- [License](docs/license.md)

The port is free software under the [GNU General Public License](LICENSE), version 3 or later, with an [added permission](docs/license.md) for DLSS and XeSS. That covers its own code, not the game. The licenses of what it is built with are in [THIRD_PARTY.md](THIRD_PARTY.md).

Please don't share game files, keys, decrypted files or download links in this project's issues or on the Discord.
