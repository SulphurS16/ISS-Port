# Changelog

What changed for players, newest first. "Unreleased" is kept as changes land.

## Unreleased
- Keyboard and mouse, and controllers (Xbox, DUALSHOCK 4, DualSense and others, by cable or Bluetooth, connected any time, with vibration, touchpad, motion and light bar). The mouse turns the game's own camera directly: no acceleration, no smoothing, the same at every frame rate. Every key and button can be changed.
- The graffiti can be laid out, shaken and painted with the mouse, or with a controller that doesn't feel how it is held.
- Sunlight in the distance and the shadows of street lamps are right in the pictures drawn between frames: they looked at the wrong part of the shadows.
- Streets, stairs and walls can't lose the memory they lie in any more when the game has gone through many places.
- PC settings on pages of the game's own menu, in its letters and colours: display, graphics, mouse, every key and controller button, sound, Quit Game. They open with triangle (Y, F1) from the game's options. A mouse pointer works on them, and the hints show the keys or buttons of what you have in hand.
- The game's texts show your own keys, an Xbox controller's buttons or the PlayStation's, changing with what you have in hand; or always the same, if you prefer.
- The mouse is a real pointer in the pause menu and the options: click a page, a button's sign, a value or a bar, scroll with the wheel.
- The map can be pulled with the mouse; a click brings a place under its cursor, another one sets a waypoint, the wheel zooms. On the page of powers whatever the mouse points at is selected, and the chart can be pulled or scrolled.
- The map is as sharp as the screen allows.
- The chart of powers moves at the same speed at every frame rate; it went the faster the more frames there were.
- When something goes wrong in the port itself, the log says what and where.
- Saving, loading and the game's questions about saves work: the PS4's own screens for them are drawn inside the game.
- All settings are also in `settings.ini`, which may be changed while the game runs.
- Lamps with a glare (spotlights, headlights and the like) have it: it was never drawn, because the card wasn't asked how much of the lamp is seen. It stays on its lamp in the pictures drawn between frames, on a driving car too.
- Water and wet ground mirror the city: what lies below the ground no longer covers the mirror image.
- The backs of cloth, hair and leaves are lit from their own side.
- The game no longer hangs now and then when one mission follows another quickly.
- A texture loaded at the moment old ones are thrown away no longer goes missing.
- Going through the upscalers quickly can't stop the graphics card any more. If the card does stop answering, the game ends with a message instead of standing still.
- Any resolution and shape of screen: the picture follows the screen's, 21:9 and 16:10 show more instead of being stretched, menus and text are drawn at full sharpness. The scene can be drawn smaller or larger than that, and DLSS, FSR and XeSS make the full picture of a smaller one. All of it can change while playing. (No setting in the game yet.)
- Needs much less memory: some 2.7 GB less on the graphics card and 2.5 GB less of the PC's.
- In pictures between the game's frames a face no longer drifts off its head when the camera is close, and is no longer missing while somebody talks; faces and clothes move on with their bones. The haze and the sky keep their colour in them.
- The game's shader programs are made while it runs, those it is known to use first, and kept from then on: nothing has to be prepared before playing, and the first time an effect is seen no longer stops the picture. Every later start is much quicker (into the city in half the time). An update of the port keeps them; only a new graphics driver has them made again.
- Edges can be smoothed by NVIDIA DLSS (DLAA), AMD FSR or Intel XeSS at the picture's own resolution, also together with the pictures drawn between the game's frames; tiny bright lamps stay steady with them. (No setting in the game yet.)
- Pictures can be drawn between the game's own frames, from the game's own motion: camera, people, things and particles all move on. (No setting in the game yet.)
- Smoke, sparks, rain and all other effects are drawn whole and in their right order: one in ten particles was drawn twice, another not at all.
- A rare crash of the graphics driver connection ("device lost") is fixed.
- Edges are smoothed as on the PS4, over two frames (SMAA T2x). The game had fallen back to its simpler smoothing for slow graphics cards.
- Much faster on the graphics card: everything its programs read, where buildings stand, particles and lamps included, now lies in the card's own memory. In Seattle a frame takes the card a fraction of what it did.
- Neon's slow motion while aiming lasts as long as on the PS4 at every frame rate: at high frame rates the game's scripts that wait from one frame to the next skipped frames in slow motion, so it lasted longer (4 % at 450 frames a second, more the higher the rate). Every script that waits for the next frame now runs in the next frame.
- The wait before Delsin's health comes back stands still while he dashes, as on the PS4, at every frame rate: at frame rates such as 165, 300 or 450 it crept on or back a little with every dash. Two more waits the game holds still were fixed the same way.
- Delsin and the people around him stop and start at the same pace at every frame rate: at very high frame rates a stop from a run was up to a fifth too quick. The same now holds for every way the game moves a character: climbing over things, Delsin's dash, characters in scenes and characters on something that moves.
- Fewer hitches when arriving somewhere new: textures are unpacked by helper threads instead of the game's own main thread.
- Effects' work beside drawing waits for the data it needs to be on the graphics card first (it could read some too early).
- Much higher frame rates in the city: effects' work runs beside drawing on the graphics card, as on the PS4, instead of waiting behind it.
- Far fewer hitches when new parts of the game are seen for the first time: its shader programs are prepared as soon as their package is loaded.
- The clips of the powers in the pause menu play instead of showing stripes.
- The smallest levels of some textures are read whole.
- The game no longer stops on some sounds and pieces of music that it took for damaged.
- Objects lit by the game's per-object light (barrels, crates and the like) no longer flicker with other objects' light.
- After jumping to another part of the game, the world is no longer cut to a corner of the screen.
- The game starts and plays from the title through the first graffiti and the longhouse into the first free play, with picture and sound.
- The game's meshes and each frame's data lie in the graphics card's own memory, which makes drawing several times faster.
