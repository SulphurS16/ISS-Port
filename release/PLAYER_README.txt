inFAMOUS Second Son PC Port @VERSION@
An unofficial PC port of inFAMOUS Second Son (Sucker Punch, PS4, 2014). It
plays your own copy of the game. Nothing of the game is included.


PLAY
1. Unzip everything into a folder of its own, not into Program Files.
2. Start iss-launcher.exe.
3. Choose your game folder and press Play.

Windows may warn about an unknown program. Choose "More info" and "Run anyway".
To see that your download is the right one, compare its SHA-256 with the one on
the page you got it from. In a command prompt type
    certutil -hashfile ISS-Port-@VERSION@.zip SHA256

The launcher prepares the game for your graphics card, once, and again after a
new graphics driver. That takes a minute or two. You can play before it is
done, but the game may stutter then.


THE GAME
Any release of the game with its newest update, 1.07, dumped from your own PS4
and decrypted. That is CUSA00004 or CUSA00263 (Europe), CUSA00223 (America),
CUSA00305 (Japan) or CUSA00309 (Asia). The update can be merged into the game's
folder or lie beside it in a folder of its own, such as CUSA00004-patch.
Add-ons you own are found in the same place. The launcher checks the files and
says what is missing. The port decrypts nothing.
Only the European release CUSA00004 could be tried so far.


YOUR PC
Windows 10 or 11
A processor with AVX and four cores or more
A graphics card with Vulkan 1.3 and 4 GB, better 8, with a current driver
16 GB of memory


CONTROLS
Controllers work by cable or Bluetooth, plugged in at any time.
Keyboard and mouse, all of it can be changed.
  W A S D         move                    Space           jump
  Mouse           camera                  Shift           dash
  Left button     main attack             F               melee
  Right button    zoom                    T               karmic actions
  R, middle one   heavy attack            E               interact, drain
  Q               special power           X, Down         karmic attack
  Tab             where to go             Esc             pause
  Alt+Enter       window or whole screen


GOOD TO KNOW
- All settings are in the launcher and in the game. There, F1 (triangle, Y on
  an Xbox controller) opens them in the options.
- DLSS needs a file from NVIDIA. The launcher fetches it on its page Image.
- Settings and saves with their backups are in %APPDATA%\ISS, what the port
  prepares and its logs in %LOCALAPPDATA%\ISS. With a file named portable.txt
  beside iss.exe all of it is in the folder user there.
- To update by hand, unzip the new version over the old one.
- Uninstall in the launcher takes the port off your PC. Your game stays.


TESTED
@TESTED@


The port is free software under the GNU General Public License, version 3 or
later, with an added permission for DLSS and XeSS. That is for its own code, not
for the game. Its source is at https://github.com/SulphurS16/ISS-Port and all
licenses are in the folder licenses. The port is not affiliated with Sony
Interactive Entertainment or Sucker Punch Productions.
