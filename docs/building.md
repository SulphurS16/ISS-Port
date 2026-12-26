# Building from source

[Back to the main page](../README.md)

1. Install Rust with rustup, the Visual Studio Build Tools with the C++ workload, CMake, NASM, GNU Make and Git Bash.
2. Download the source of FFmpeg 9.1 and run `FFMPEG_SOURCE=<file> tools/video/build.sh`. It builds a small library with FFmpeg's H.264 decoder and nothing else.
3. Put AMD's and Intel's upscaler libraries with their licenses into `local/upscalers`. Their names are in `tools/release/package.py`. The port runs without them too.
4. Run `python tools/release/package.py`. It builds both programs and writes `local/package/ISS-Port-<version>.zip`.

`cargo build --release -p iss -p iss-launcher` builds the programs without packaging them. The game itself is never part of the build. The programs read it from the folder you choose in the launcher.
