# Install, update and uninstall

[Back to the main page](../README.md)

## What you need

- Windows 10 or 11.
- A graphics card with Vulkan 1.3 and at least 4 GB, with a current driver. See [System requirements](requirements.md).
- Your own copy of inFAMOUS Second Son for PS4 with its update 1.07, dumped and decrypted. It is about 31 GB. The update can be in the game's folder or in a folder beside it.

| Region | Number | |
| --- | --- | --- |
| Europe | CUSA00004 | Tested |
| Europe | CUSA00263 | Should work |
| USA | CUSA00223 | Should work |
| Japan | CUSA00305 | Should work |
| Asia | CUSA00309 | Should work |

If yours should work but doesn't, please [report it](report-a-bug.md).

## Install

1. Download `ISS-Port-<version>.zip` from the [latest release](https://github.com/SulphurS16/ISS-Port/releases/latest).
2. Unzip it into a folder of its own, not into Program Files.
3. Start `iss-launcher.exe`. If Windows says "Windows protected your PC", click **More info**, then **Run anyway**.
4. Choose your game folder. The launcher checks it and says what is missing.
5. Click **Play**.

The first start prepares the game for your graphics card and takes a minute or two. It happens again after an update of the graphics driver. You can play before it is done, but the game may stutter then.

Add-ons you own are found when their folder lies beside the game.

## Update

The launcher says when a new version is out and installs it when you say so. By hand, unzip the new version over the old one. Settings and saves stay.

## Uninstall

**Uninstall** in the launcher removes everything the port put on your PC and asks about your saves. Your game stays.

## Portable

With an empty file named `portable.txt` beside `iss.exe`, settings, saves and logs stay in the folder `user` there.
