# Building from source

[Back to the main page](../README.md)

You need Windows, [Rust](https://rustup.rs) 1.96 or newer, CMake and the C++ build tools of Visual Studio 2022.

```
cargo build --release -p iss -p iss-launcher
```

The programs are then in `target/release`. They also need these files beside them. Take them from the [latest release](https://github.com/SulphurS16/ISS-Port/releases/latest) or build them yourself.

| File | What it is |
| --- | --- |
| `h264.dll` | FFmpeg's H.264 decoder alone, built with `tools/video/build.sh` |
| `upscalers` | AMD's and Intel's libraries for FSR and XeSS |

`python tools/release/package.py` puts the whole download together.

No game files, game code or keys are in the sources or needed to build them.
