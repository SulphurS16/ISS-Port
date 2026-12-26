# How it works

[Back to the main page](../README.md)

The port isn't rebuilt from the game's source code, and it is no emulator. It runs the game's own PS4 program from your copy of the game's files.

The PS4 has an x86-64 processor like a PC, so that program runs directly on your processor. The port loads it, puts its own native parts in the places where the program talks to the console, and starts it. Files, threads, sound, saves, controllers, movies and menus are such parts.

The game draws through a library of the console with a few hundred functions. The port answers each of them itself and hands the work to your graphics card with Vulkan. The game's shaders are translated once, on your PC, from your files.

Where the game counted frames instead of time, the port corrects it, so everything keeps the console's speed at any frame rate.

No files, code or keys of the game are in this repository.
