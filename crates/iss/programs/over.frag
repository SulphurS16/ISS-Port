#version 460
// The scene's depth at the size that is shown: each point has that of the scene's point it lies in.
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_nonuniform_qualifier : require
layout(set = 0, binding = 0) uniform texture2D images[];
layout(push_constant) uniform Words { uvec2 from, to; uint depth; };
void main() {
    gl_FragDepth = texelFetch(images[depth], min(ivec2(gl_FragCoord.xy * vec2(from) / vec2(to)), ivec2(from) - 1), 0).r;
}
