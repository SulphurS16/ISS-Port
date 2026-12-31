# Other people's work

The port's own code is under the GNU General Public License, version 3 or (at your option) any later version ([LICENSE](LICENSE)), with an additional permission for NVIDIA DLSS and Intel XeSS (`docs/license.md`, in the download `licenses/ISS-Port.txt`). What others made keeps its own license, and none of it is code from other people's GPL projects.

Below: what, whose, version, license, where. License texts go into `licenses/` and with every release; crates are fetched by Cargo, their versions are in `Cargo.lock`.

All of it may be used in a program under the GPL version 3 (looked through on 2026-12-29): MIT, ISC, BSD, Zlib, 0BSD and Unlicense ask for no more than their notices, Apache-2.0 goes together with version 3, and FFmpeg's LGPL 2.1 or later may become any later version. The font Inter is data of its own under the SIL Open Font License, which allows it in any program. Only Intel's library for XeSS and NVIDIA's file for DLSS have terms of their own: the additional permission is for them.

## In the port
| What | Version | License | Where |
| --- | --- | --- | --- |
| FFmpeg, its H.264 decoder and nothing else, unchanged, as a library of its own beside the program (`h264.dll`), which anyone can replace by one built with `tools/video/build.sh` | 9.1 | LGPL 2.1 or later | `tools/video`, loaded by `crates/video` |
| SDL 3, with the bindings sdl3-sys and their copy of its source, sdl3-src | 3.4.22; 0.7.4 | Zlib; in it hidapi (its BSD license of three to choose from), yuv2rgb (BSD-3-Clause) and Sun's mathematics (their own short notice), all in `licenses/sdl-parts.txt` | `crates/audio`, `crates/window`, `crates/sdl` |
| ash (Vulkan's interface), libloading (loads a driver by its file, for tests) | 0.38.0; 0.8.9 | MIT or Apache-2.0; ISC | `crates/gpu` |
| parking_lot, with parking_lot_core, lock_api, scopeguard, smallvec, cfg-if | 0.12.5 | MIT or Apache-2.0 | `crates/sync`, `crates/gpu`, `crates/gnm` |
| iced-x86, with lazy_static | 1.22.0 | MIT; MIT or Apache-2.0 | `crates/host` |
| rspirv, with spirv and rustc-hash | 0.13.0 | Apache-2.0; rustc-hash Apache-2.0 or MIT | `crates/shaders`, `crates/gnm` |
| sha2, with digest, block-buffer, crypto-common, generic-array, typenum, cpufeatures | 0.10.9 | MIT or Apache-2.0; generic-array MIT | `crates/host`, `crates/sce-elf`, `crates/config`, `crates/launcher` |
| miniz_oxide, with adler2 | 0.8.9 | MIT, Zlib or Apache-2.0; adler2 also 0BSD | `crates/iss`, `crates/gpu`, `crates/canvas` |
| Inter, the launcher's font and the overlay's | 4.1 | SIL Open Font License 1.1; `assets/fonts/Inter-LICENSE.txt` goes with the download | `assets/fonts`, `crates/launcher`, `crates/iss` |
| ttf-parser (reads the shapes of letters) | 0.25.1 | MIT or Apache-2.0 | `crates/canvas` |
| ed25519-compact (whether an update is signed by the owner) | 2.8.0 | MIT | `crates/launcher` |
| serde_json, with serde_core, itoa, memchr, zmij (reads what GitHub says of a release) | 1.0.157 | MIT or Apache-2.0; memchr Unlicense or MIT; zmij MIT | `crates/launcher` |
| ruzstd (unpacks what NVIDIA's driver hands over) | 0.8.3 | MIT | `crates/gpu` |
| windows-sys, with windows-link (Windows); libc, with bitflags (Linux, macOS) | 0.61.2; 0.2.192 | MIT or Apache-2.0 | `crates/sys` |
| The Rust standard library, in both programs | 1.96 | MIT or Apache-2.0 | |
| Visual Studio's C library, in both programs and in `h264.dll` | 2022 | Microsoft's; a system library as the GPL has it, brought by the compiler | |
| The formula of FSR 1's sharpening (RCAS), written anew | 1.0 | MIT, Copyright (c) 2021 Advanced Micro Devices, Inc. | `crates/iss/programs/crisp.comp` |

## Used where they are there, not in this repository
The port asks for these libraries by their public interfaces (`crates/upscale`, written out from the public headers; nothing of theirs is linked into the programs) and goes on without any that is missing. The download brings AMD's and Intel's as their makers built them, with their license texts, whole.

| What | Version | License | Where |
| --- | --- | --- | --- |
| NVIDIA DLSS (`nvngx_dlss.dll`), not in the download: the launcher fetches it from NVIDIA once the player accepts its license | 310.9.16 | NVIDIA RTX SDKs License | `crates/upscale/src/dlss.rs` |
| AMD FidelityFX Super Resolution (`amd_fidelityfx_loader_vk.dll`, `amd_fidelityfx_upscaler_vk.dll`) | SDK 2.4.0 | MIT (the SDK's `docs/license.md` lists both files under it) | `crates/upscale/src/fsr.rs` |
| Intel XeSS (`libxess.dll`) | 3.0.2 | Intel Simplified Software License (October 2022), and the SDK's `third-party-programs.txt` | `crates/upscale/src/xess.rs` |

## Only to build or to develop, never shipped
| What | Version | License | Where |
| --- | --- | --- | --- |
| cc, cmake, rpkg-config, shlex, find-msvc-tools, version_check | `Cargo.lock` | MIT or Apache-2.0; rpkg-config Zlib | SDL's build |
| glslang, SPIRV-Tools (Khronos) | 16.7.0; 2026-11-20 | BSD-3-Clause and others; Apache-2.0 | compile and check our own programs (`tools/programs.sh`), whose results are in the repository |

Names in `data/ps4-names.txt` are facts of the PS4's public interface (what its system functions are called), not code.
