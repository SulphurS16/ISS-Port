#!/bin/bash
# Builds the port's video decoder: FFmpeg 9.1 with nothing in it but H.264 (LGPL 2.1 or later, no GPL parts), behind h264.c.
#   FFMPEG_SOURCE=<ffmpeg-9.1.tar.xz> tools/video/build.sh      -> local/video/h264.dll
# Windows: Git Bash, Visual Studio's C compiler, NASM and GNU Make (MAKE, NASM name them, else the owner's shared tools).
set -e
cd "$(dirname "$0")/../.."
root="$PWD" tools=/usr/local
src="${FFMPEG_SOURCE:-$tools/ffmpeg-9.1-source/ffmpeg-9.1.tar.xz}"
if [ "$1" != inside ]; then
    vs="$("/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)"
    printf '@call "%s\\VC\\Auxiliary\\Build\\vcvars64.bat" >nul\r\n@"%s" "%s" inside\r\n' "$vs" "$(cygpath -w "$BASH")" "$(cygpath -m "$root/tools/video/build.sh")" > local/video-build.cmd
    exec cmd //c "$(cygpath -w "$root/local/video-build.cmd")"
fi
echo "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433  $src" | sha256sum -c -
# (-MT: the C library is in it. Windows doesn't bring Visual Studio's, and not every PC has it.)
# (Git Bash has a program of its own called link: Visual Studio's must come first.)
PATH="$(dirname "$(command -v cl.exe)"):$(dirname "${NASM:-$tools/nasm-2.16.03/nasm.exe}"):$(dirname "${MAKE:-$tools/make-4.4.1-3-msys2/usr/bin/make.exe}"):$PATH"
mkdir -p local/video/build/src
cd local/video/build
# (FFmpeg's checks of itself name their source files. From `src` on, not with this PC's folders before it: by the compiler's own variable, as what configure is told goes into the library.)
export CL="-d1trimfile:$(cygpath -w "$PWD")\\"
[ -f src/configure ] || tar -xJf "$src" -C src --strip-components=1
[ -f config.h ] || src/configure --toolchain=msvc --arch=x86_64 --target-os=win64 --enable-static --disable-shared --disable-everything --disable-autodetect \
    --disable-programs --disable-doc --disable-network --disable-avdevice --disable-avformat --disable-avfilter --disable-swscale --disable-swresample \
    --enable-decoder=h264 --disable-debug --extra-cflags=-MT
# (What the two libraries are called depends on the compiler.)
pre="$(sed -n 's/^LIBPREF=//p' ffbuild/config.mak)" suf="$(sed -n 's/^LIBSUF=//p' ffbuild/config.mak)"
libs="libavcodec/${pre}avcodec$suf libavutil/${pre}avutil$suf"
make -j 12 $libs
cl.exe -nologo -O2 -MT -LD -Isrc -I. "$(cygpath -w "$root/tools/video/h264.c")" -Fe:h264.dll $libs bcrypt.lib user32.lib
cp h264.dll ..
grep -E "^License|LGPL|GPL" ffbuild/config.log | head -3 || true
ls -la ../h264.dll
