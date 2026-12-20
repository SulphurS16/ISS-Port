# Other people's work

What, whose, version, license, where. No code from other people's GPL projects. License texts go into `licenses/` and with every release; crates are fetched by Cargo, their versions are in `Cargo.lock`.

## In the port
| What | Version | License | Where |
| --- | --- | --- | --- |
| FFmpeg, its H.264 decoder and nothing else, unchanged, as a library of its own beside the program (`h264.dll`), which anyone can replace by one built with `tools/video/build.sh` | 9.1 | LGPL 2.1 or later | `tools/video`, loaded by `crates/video` |
| SDL 3, with the bindings sdl3-sys and their copy of its source, sdl3-src | 3.4.22; 0.7.4 | Zlib | `crates/audio`, `crates/window` |
| ash (Vulkan's interface), with libloading | 0.38.0; 0.8.9 | MIT or Apache-2.0; ISC | `crates/gpu` |
| parking_lot, with parking_lot_core, lock_api, scopeguard, smallvec, cfg-if | 0.12.5 | MIT or Apache-2.0 | `crates/sync`, `crates/gpu`, `crates/gnm` |
| iced-x86, with lazy_static | 1.22.0 | MIT; MIT or Apache-2.0 | `crates/host` |
| rspirv, with spirv and rustc-hash | 0.13.0 | Apache-2.0; rustc-hash Apache-2.0 or MIT | `crates/shaders` |
| sha2, with digest, block-buffer, crypto-common, generic-array, typenum, cpufeatures | 0.10.9 | MIT or Apache-2.0; generic-array MIT | `crates/host` |
| miniz_oxide, with adler2 | 0.8.9 | MIT, Zlib or Apache-2.0; adler2 also 0BSD | `crates/iss` |
| windows-sys, with windows-link (Windows); libc, with bitflags (Linux, macOS) | 0.61.2; 0.2.192 | MIT or Apache-2.0 | `crates/sys` |

## Only to build or to develop, never shipped
| What | Version | License | Where |
| --- | --- | --- | --- |
| cc, cmake, rpkg-config, shlex, find-msvc-tools, version_check | `Cargo.lock` | MIT or Apache-2.0; rpkg-config Zlib | SDL's build |
| iced-x86 | 1.22.0 | MIT | `tools/xscan` |
| glslang, SPIRV-Tools (Khronos) | 16.7.0; 2026-11-20 | BSD-3-Clause and others; Apache-2.0 | compile and check our own programs (`tools/programs.sh`), whose results are in the repository |

Names in `data/ps4-names.txt` are facts of the PS4's public interface (what its system functions are called), not code. The owner's own parts that were copied in: `docs/PROVENANCE.md`.
