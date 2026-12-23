#!/bin/bash
# Compiles the port's own programs for the card (*.comp, *.vert, *.frag) to SPIR-V beside them, checked. Needs glslang and spirv-val: on the path,
# or among the owner's shared tools. Only needed when one of them changes: the results are part of the repository.
cd "$(dirname "$0")/.." || exit 1
tools=/usr/local
glslang=$(command -v glslang || ls -d $tools/glslang-16.7.0-windows-x86_64/bin/glslang.exe)
val=${SPIRV_VAL:-$(command -v spirv-val || echo $tools/spirv-tools-20261120/spirv-val.exe)}
for f in crates/*/programs/*.comp crates/*/programs/*.vert crates/*/programs/*.frag; do
    [ -f "$f" ] || continue
    # (name.comp gives name.spv, name.vert name.vert.spv.)
    to="${f%.comp}.spv"
    "$glslang" -V --target-env vulkan1.3 -Os -o "$to" "$f" || exit 1
    "$val" --target-env vulkan1.3 "$to" || exit 1
done
