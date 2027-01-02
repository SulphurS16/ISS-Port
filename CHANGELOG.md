# Changelog

What changed for players, newest first. "Unreleased" is kept as changes land.

## Unreleased

## 0.1.4
- The big drop in the fight with the chain at the start of the game should be gone on RTX 50 cards, for the splinters as well as for the smoke (issue #2). Single sparks got lost there and held up the graphics card in every frame until they went out. Not yet tested on an RTX 50 card.
- The same could happen anywhere in the game on these cards, with a smaller drop. That should be gone too.
- Splinters and leaves that hit something no longer vanish for single frames, on every card.
- The launcher no longer calls the American release CUSA00223 untested. Players run it.
- RTX 50 and Intel cards have to prepare a part of their shaders once more after this update. That is much quicker than the first time. All others keep what they have.

## 0.1.3
- Smoke, fire and explosions take a quarter to half less of the graphics card than in 0.1.2 and look the same. That helps most with cars that blow up. Not yet tested on the card it was reported for.
- Neon's Karmic Attack no longer waits for hundreds of small copies in each frame on AMD and Intel cards. That held it back on an RX 9070 XT (issue #2). Not yet tested on one.
- Neon's Karmic Attack also asks less of the processor, on every PC.
- AMD cards draw all surfaces with much shorter shaders. The white polygons in the distance with a high Detail Distance should be gone with that (issue #3). Not yet tested on an AMD card.
- Smoke right in front of the camera no longer goes missing.
- A possible crash in explosions on a very busy PC is ruled out.
- Dead zones for the left and the right stick, in the launcher under Controls and in PC Settings (issue #3).
- When the frame rate falls far below what it just was, the log says what the graphics card was busy with and what the game waited for.
- The drop with the chain attack on an RTX 5080 isn't fixed yet (issue #2). A log of this version from that fight should show its cause.
- AMD cards have to prepare their shaders once more after this update. All others keep what they have.

## 0.1.2
- Subtitles no longer vanish early. At high frame rates a line could lose its subtitle at once or halfway through.
- Reflex no longer holds the game at about 64 frames a second when the graphics card is at its limit (issue #2). Not yet tested on an RTX 50 card.
- Smoke, steam, dust and sparks cost the graphics card about half as much and look the same. That helps most with the chain, smoke's attacks and Orbital Drop. Not yet tested on smaller cards.
- Neon's Karmic Attack is a few percent faster, because things that move no longer count as standing in people's way.

## 0.1.1
- The car comes off Reggie without a touchpad too, with a key or a controller's button (issue #1).
- The game starts when NVIDIA's driver refuses DLSS. It asks the driver again, and FSR takes over if DLSS stays off.
- The screen should no longer stay black on Intel Arc cards. Not yet tested on such a card.
- AMD and Intel cards with 8 GB no longer rely on a driver feature that fails on RX 9070 cards. Not yet tested on one either.
- The sound comes back by itself when a sound device drops out for a moment.
- No sounds get lost on a device that reports more speakers than are connected. Not yet tested on such a device.
- XeSS is as sharp as the game's own picture now.
- Loading screens keep to your frame rate limit too.
- Frames In Between stay smooth with a limit set in RivaTuner or the NVIDIA app. Not yet tested with these two themselves.
- The launcher says when the game's program is missing, for example because Windows Defender removed it.
- When the game ends without a word, its log says how it ended and what Windows knows about it.
- Updates and the DLSS download try a second way when the first one fails.

## 0.1.0
- This is the first release.
- The launcher has a button to the Reshelve Launcher, one launcher for all my ports.
