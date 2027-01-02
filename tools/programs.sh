#!/bin/bash
# Compiles the port's own programs for the card (*.comp, *.vert, *.frag) to SPIR-V beside them, checked: those that changed, or all of them (`tools/programs.sh all`),
# several at a time. Needs glslang and spirv-val: on the path, or among the owner's shared tools. Only needed when one of them changes: the results are part of the
# repository.
cd "$(dirname "$0")/.." || exit 1
tools=/usr/local
glslang=$(command -v glslang || ls -d $tools/glslang-16.7.0-windows-x86_64/bin/glslang.exe)
val=${SPIRV_VAL:-$(command -v spirv-val || echo $tools/spirv-tools-20261120/spirv-val.exe)}
export glslang val
for f in crates/*/programs/*.comp crates/*/programs/*.vert crates/*/programs/*.frag; do
    [ -f "$f" ] || continue
    # (name.comp gives name.spv, name.vert name.vert.spv.)
    to="${f%.comp}.spv"
    [ "$1" = all ] || [ "$f" -nt "$to" ] || continue
    echo "$f $to"
# (One that says so in its first line stays as it is written: what it does twice is done twice.)
done | xargs -r -P 8 -L 1 bash -c 'o=-Os; head -1 "$0" | grep -q "As written" && o=-Od; "$glslang" -V --target-env vulkan1.3 $o -o "$1" "$0" && "$val" --target-env vulkan1.3 "$1"'
