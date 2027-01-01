<h1 align="center">inFAMOUS Second Son Port</h1>

<p align="center">
  <a href="https://discord.gg/rSr5JhxxtZ"><img src="https://img.shields.io/badge/Discord-Join%20the%20server-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="Join the Discord" height="48"></a>
  &nbsp;&nbsp;
  <a href="https://github.com/SulphurS16/ISS-Port/releases/latest"><img src="https://img.shields.io/badge/Download-Latest%20release-2EA043?style=for-the-badge&logo=github&logoColor=white" alt="Download the latest release" height="48"></a>
  &nbsp;&nbsp;
  <a href="https://www.patreon.com/SulphurS16"><img src="https://img.shields.io/badge/Support-Patreon-FF424D?style=for-the-badge&logo=patreon&logoColor=white" alt="Support me on Patreon" height="48"></a>
</p>

<p align="center"><b><a href="https://discord.gg/rSr5JhxxtZ">Join the Discord</a></b> for news, help and more ports. <b><a href="https://github.com/SulphurS16/ISS-Port/releases/latest">Download the latest release</a></b> to play. Get the <b><a href="https://github.com/SulphurS16/Reshelve-Launcher">Reshelve Launcher</a></b> to have all my ports in one launcher.</p>

An unofficial native PC port of inFAMOUS Second Son (PS4) for Windows. The game's own code runs directly on your processor, and a renderer made for PC graphics cards draws it with Vulkan. There is no emulator in it.

**You need your own copy of the game.** The port contains no game files, no game code and no keys, and it decrypts nothing. It takes every release of the game with update 1.07, with its files decrypted. See the [install guide](docs/install.md).

Not affiliated with, endorsed or sponsored by Sony Interactive Entertainment, Sucker Punch Productions or any other rights holder. inFAMOUS is a trademark of Sony Interactive Entertainment.

## Features

- As many frames as your PC can make, or any limit you like. The game keeps its normal speed at every frame rate.
- Frames In Between, extra real frames drawn by your graphics card for smoother motion. They work on every card.
- All PC settings in the game's own menus and in the launcher. Nearly all take effect at once.
- Windowed, borderless or exclusive fullscreen with a choice of monitor, resolution and refresh rate.
- Any screen shape without stretching, ultrawide ones included. You choose where the HUD sits, how large it is and how large the menus are.
- NVIDIA DLSS, AMD FSR and Intel XeSS, for more speed or as anti-aliasing at full resolution.
- Ray-traced sun shadows and ambient occlusion.
- Sharper shadows and textures, farther detail, field of view and camera distance. Motion blur, depth of field, bloom, lens flares, vignette and film grain can be turned down or off.
- HDR through the game's own HDR mode.
- Keyboard and mouse with raw mouse look and a pointer in every menu. Every key can be changed, and the game shows your own keys.
- Xbox and PlayStation controllers by cable or Bluetooth, with a dead zone for each stick, and vibration, motion, touchpad and light bar where they have them.
- Graffiti with the mouse, a stick or by motion. Everything made for the touchpad works without one.
- Low latency of the port's own, NVIDIA Reflex and AMD Anti-Lag 2.
- The Paper Trail missions without their website, which closed in 2018.
- Add-ons you own, such as Cole's Legacy.
- Trophies as achievements with a pop-up and a list.
- Automatic backups of your saves, and import of saves from elsewhere.
- Every language of your copy. The port's own menus and launcher speak 20.
- A launcher that checks your game, prepares its shaders and updates the port when you choose.

## Performance

On the test PC (Ryzen 9 5900X, RTX 4090) at 2560x1440 without upscaling and without a limit the game runs at about 320 frames a second on average over 27 places from the whole game. Roaming the open city it runs at 200 to 310, about 250 on average over 8 places. Both are with Frames In Between on Automatic.

Before you play, the launcher prepares the game's shaders on your PC. This takes a few minutes on a fast PC and longer on others. It is needed once, and again after a new graphics driver. You can play without it, but the game may stutter then.

## Known issues

- Nobody has played the port from start to finish yet. It was tested by scripts on one PC.
- AMD and Intel graphics cards, HDR screens and real controllers have not been tested here. A player runs an RX 9070 XT.
- Only the European release CUSA00004 of the game was tested here. A player runs the American CUSA00223. All others should work.

See [all known issues](docs/known-issues.md). Found a bug? Here is [how to report it](docs/report-a-bug.md).

## Roadmap

Goals, roughly in order. They are aims, not promises or dates.

- Fix what players find first, above all on graphics cards nobody has tested yet.
- Higher frame rates in the busiest streets, and a steady 60 on smaller PCs.
- A shorter first start.
- A native Linux version that also runs on the Steam Deck.
- A native macOS version for Apple silicon.
- Mod support that never changes your game files.

## More

- [Install, update and uninstall](docs/install.md)
- [Controls](docs/controls.md)
- [Settings and saves](docs/settings.md)
- [System requirements](docs/requirements.md)
- [Known issues](docs/known-issues.md)
- [How it works](docs/how-it-works.md)
- [Building from source](docs/building.md)

The port is free software under the [GNU General Public License](LICENSE), version 3 or later, with an [added permission](docs/license.md) for DLSS and XeSS. That covers its own code, not the game. The licenses of what it is built with are in [THIRD_PARTY.md](THIRD_PARTY.md).

Please don't share game files, keys, decrypted files or download links in this project's issues or on the Discord.
