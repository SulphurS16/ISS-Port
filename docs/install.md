# Install, update and uninstall

[Back to the main page](../README.md)

## What you need

- Windows 10 or 11, 64-bit.
- A graphics card with Vulkan 1.3 and a current driver. See [System requirements](requirements.md).
- Your own copy of inFAMOUS Second Son for PS4 with update 1.07, with its files decrypted. It is about 31 GB.
- About 1 GB of free disk space for prepared shaders, saves and backups.

Every release of the game works in the same way.

| Release | Number |
| --- | --- |
| Europe | CUSA00004, CUSA00263 |
| America | CUSA00223 |
| Japan | CUSA00305 |
| Asia | CUSA00309 |

The update can be merged into the game's folder or lie beside it in a folder of its own, such as `CUSA00004-patch`. Add-ons you own are found in the same place.

## Install

The easiest way is the [Reshelve Launcher](https://github.com/SulphurS16/Reshelve-Launcher), one launcher for all my ports. It installs this one and keeps it up to date. By hand it goes like this.

1. Download `ISS-Port-<version>.zip` from the [latest release](https://github.com/SulphurS16/ISS-Port/releases/latest).
2. Unzip it into a folder of its own, for example `C:\Games\Second Son`.
3. Start `iss-launcher.exe`. If Windows says "Windows protected your PC", click **More info**, then **Run anyway**. The programs are not signed.
4. Choose your game folder. The launcher checks it and says what is missing.
5. Click **Prepare Shaders** and wait until they are ready. It takes a few minutes and is needed once, and again after a new graphics driver. Without it the game may stutter.
6. Click **Play**.

If the launcher says that `iss.exe` is missing, antivirus software such as Windows Defender may have removed it. Allow the file there and unzip the whole download again.

## Update

The launcher offers a new version when there is one. You can also unzip the new version over the old one. Settings, saves and prepared shaders stay.

## Uninstall

Click **Uninstall** in the launcher. It asks what to keep. Your game is never touched.

## Where things are

Settings, saves and their backups are in `%APPDATA%\ISS`. Prepared shaders and logs are in `%LOCALAPPDATA%\ISS`.

To keep everything in one place, put an empty file named `portable.txt` beside `iss.exe`. All of it then goes into the folder `user` there.
