// Flat particles: smoke, steam, dust, rain, sparks. All of a frame's are one draw over the lit picture, sorted from far to near, each a square with a picture on it. Where Delsin fights with smoke
// that is twenty to sixty times the whole screen, and this program ran for every point of it: 1.3 to 2 of a frame's 4 ms on an RTX 4090, some 10 of 18 on a laptop's RTX 4060 (2026-12-31).
//
// It does what the game's own does (0x225e9618ca1f6f11), step by step, and leaves out what that one only does because it was written for another machine and is translated word by word: corners
// taken apart and put together again by hand for forty numbers, the material read in six pieces with its limits checked each time, points that ask their neighbours at each fork whether anybody is
// left. What comes out is the same: a scene held still with both, 0.0003 of 255 apart on the mean (`docs/HISTORY.md`).
//
// The interface is the translator's (`crates/shaders`): the game's registers behind the vertex program's, windows of 4 GiB, one table of all pictures and samplers.
#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
#extension GL_EXT_demote_to_helper_invocation : require

layout(set = 0, binding = 0) uniform texture2D flats[];
layout(set = 0, binding = 4) uniform texture2DArray layers[];
layout(set = 0, binding = 2) uniform sampler samplers[];
layout(set = 0, binding = 2) uniform samplerShadow compares[];
layout(set = 0, binding = 3, std140) uniform Windows { uvec4 at[67]; } windows;
layout(push_constant) uniform Registers { layout(offset = 64) uint s[16]; };
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Words { uint w[]; };
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Numbers { float f[]; };

// (By the console's numbers of what a vertex program hands on.)
layout(location = 15) in vec4 on;              // where on the square, 0 to 1; how much it only adds; one through how far it fades out in front of things
layout(location = 16) noperspective in vec4 at; // where on the screen, its depth
layout(location = 17) in vec4 lit;             // its colour in the light, how thick it is
layout(location = 18) in vec4 own;             // its own light; how much of the sun it takes
layout(location = 19) in vec4 shade;           // where in the sun's map
layout(location = 20) in vec4 eye;             // which way it is seen
layout(location = 21) in vec4 cut;             // which part of its picture
layout(location = 22) flat in vec4 kind;       // its material, the layer (whole numbers)
layout(location = 23) in vec4 fog;             // the air between
layout(location = 24) in vec4 around;          // the light around it
layout(location = 0) out vec4 colour;

const uint TWINS = 1024;
// (Endless numbers are kept out: a driver may take it that there are none, as NVIDIA's does for the RTX 50. The game's own way gets nought or one from them in the end, and so does this one.)
const float MOST = 1e30;
uint64_t place(uint low, uint high) { return packUint2x32(windows.at[high & 63u].xy) + uint64_t(low); }
// (A picture that is to be read as light has its twin as many places on as the table has: a sampler's bit 20.)
uint picture(uint w3, uint w7, uint sampler0) { return min(w7 + bitfieldExtract(w3, 12, 4), windows.at[65].x) + (sampler0 >> 20 & 1u) * (windows.at[65].x + 1u); }

void main() {
    Words t = Words(place(s[12], s[13]));
    // Its material: how its edge goes out (2), over what depth it is cut (2), how bright what lies in front of things is, how it is bent (+0x1c), how the sun goes through (+0x20), which sheet (+0x2c).
    Words of = Words(place(t.w[48], t.w[49] & 0xFFFFu) + uint64_t(floatBitsToUint(kind.x) * (t.w[49] >> 16 & 0x3FFFu)));
    vec4 edge = min(uintBitsToFloat(uvec4(of.w[0], of.w[1], of.w[2], of.w[3])), vec4(MOST));
    vec2 uv = on.xy, p = 2.0 * uv - 1.0;
    float r2 = dot(p, p), r = sqrt(r2);
    float round = clamp(edge.x + r * edge.y, 0.0, 1.0);

    // How far in front of what is there: below -1 whole, up to 0 thinner and thinner, at 1 and beyond nothing.
    // (Nothing either beyond its round edge, a fifth of each square: known before anything else is read. The neighbours of a point that is seen go on beside it, unseen: how large
    // its picture is there is told from them.)
    float fade = 1.0;
    if (round > 0.0) {
        Numbers n = Numbers(place(t.w[60], t.w[61] & 0xFFFFu));
        vec2 way = vec2(n.f[8], n.f[9]);
        float there = textureLod(sampler2D(flats[picture(t.w[11], t.w[15], t.w[44])], samplers[t.w[47] >> 12 & 2047u | TWINS]), at.xy, 0.0).x;
        fade = (1.0 / (way.y * at.z + way.x) - 1.0 / (way.x + way.y * there)) * min(on.w, MOST);
    }
    float seen = fade >= 1.0 ? 0.0 : 1.0;
    // (All four go on as long as one is seen, the one across too: the level of the picture comes from the whole block. Without it a small spark was a fifth too bright.)
    float below = dFdyFine(seen);
    if (seen + abs(dFdxFine(seen)) + abs(below) + abs(dFdxFine(below)) == 0.0) discard;
    if (seen == 0.0) demote;
    vec3 more = uintBitsToFloat(uvec3(of.w[6], of.w[7], of.w[8]));
    uint sheet = of.w[11];

    if (abs(more.y) > 0.001) {
        float b = 1.0 - more.y;
        float far = max(b, 0.0) + max(-b, 0.0) * r2;
        uv = 0.5 * p * ((r2 - r2 * abs(b) + far * r) / max(r, 1e-9)) + 0.5;
    }
    uint first = sheet == 0u ? 16u : sheet == 1u ? 24u : sheet == 2u ? 0u : 32u;
    vec4 c = texture(sampler2DArray(layers[nonuniformEXT(picture(t.w[first + 3u], t.w[first + 7u], s[8]))], samplers[s[11] >> 12 & 2047u | TWINS]), vec3(cut.xy + uv * cut.zw, roundEven(float(floatBitsToInt(kind.y)))));
    float a = c.w * (3.0 * round * round - 2.0 * round * round * round);
    if (a < 0.001) discard;

    float front = clamp(-fade, 0.0, 1.0);
    front *= front;
    float near = clamp(fade, -1.0, 1.0);
    vec3 light = lit.xyz;
    float alpha = lit.w;
    if (lit.x + lit.y > -lit.z || on.z < 1.0) {
        Numbers sun = Numbers(place(t.w[52], t.w[53] & 0xFFFFu));
        float turned = 0.5 - 0.5 * dot(vec3(sun.f[20], sun.f[21], sun.f[22]), eye.xyz * inversesqrt(max(dot(eye.xyz, eye.xyz), 1e-20)));
        float through = clamp(more.z * (1.414 * turned * turned - 1.414) + 1.0, 0.0, 1.0);
        Numbers ends = Numbers(place(t.w[56], t.w[57] & 0xFFFFu));
        float beyond = clamp(ends.f[48] * at.z + ends.f[49], 0.0, 1.0);
        vec3 m = shade.xyz * (1.0 / shade.w);
        float open = textureLod(sampler2DShadow(flats[picture(s[3], s[7], 0u)], compares[t.w[43] >> 12 & 2047u]), m, 0.0);
        light *= c.xyz * (around.xyz + vec3(sun.f[24], sun.f[25], sun.f[26]) * (own.w * (open + beyond - beyond * open) * through));
        alpha = clamp((lit.w * a * front - edge.z) * edge.w, 0.0, 1.0);
    }
    // What shines by itself does so a little way into things as well.
    float shines = more.x - 1.0, in_front = clamp(1.0 - near, 0.0, 1.0);
    float glow = clamp((lit.w * a * (front + clamp(shines, 0.0, 1.0) * (in_front * in_front - front)) - edge.z) * edge.w, 0.0, 1.0);
    float close = 1.0 - abs(near);
    vec3 sum = light * alpha + glow * own.xyz * c.xyz * (close * close * shines + 1.0);
    float whole = max(alpha, glow) * (1.0 - on.z);
    colour = vec4(mix(sum, fog.xyz * whole, fog.w), whole);
}
