// Flat particles: smoke, steam, dust, rain, sparks. All of a frame's are one draw over the lit picture, sorted from far to near, each a square with a picture on it. Where Delsin fights with smoke
// that is twenty to sixty times the whole screen, and this program ran for every point of it: 1.3 to 2 of a frame's 4 ms on an RTX 4090, some 10 of 18 on a laptop's RTX 4060 (2026-12-31).
//
// It does what the game's own does (0x225e9618ca1f6f11), step by step, and leaves out what that one only does because it was written for another machine and is translated word by word: corners
// taken apart and put together again by hand for forty numbers, the material read in six pieces with its limits checked each time, points that ask their neighbours at each fork whether anybody is
// left. What comes out is the same: a scene held still with both, 0.0003 of 255 apart on the mean (`docs/HISTORY.md`).
//
// The interface is the translator's (`crates/shaders`): one table of all pictures and samplers, what a vertex program hands on by the console's numbers. But for what is the same for the whole draw: the game's own reads
// some thirty numbers for each point, one by one, through its table and four others. Here they stand side by side, gathered by the processor once for each draw (`Context::flats`), where its table's address was.
#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
#extension GL_EXT_demote_to_helper_invocation : require

// (What the card's test of depth throws away is never worked out. Nothing is written there, so it comes to the same as testing behind it.)
layout(early_fragment_tests) in;
layout(set = 0, binding = 0) uniform texture2D flats[];
layout(set = 0, binding = 4) uniform texture2DArray layers[];
layout(set = 0, binding = 2) uniform sampler samplers[];
layout(set = 0, binding = 2) uniform samplerShadow compares[];
layout(buffer_reference, std430, buffer_reference_align = 16) readonly buffer Same {
    vec4 way;     // the two numbers that lead from a depth to a distance; the two by which the sun's map ends
    vec4 sun;     // the way of its light
    vec4 light;   // its colour
    uvec4 sheets; // the numbers of the four textures that hold all squares' pictures
    uvec4 rest;   // the number of the picture of depths and of its sampler, of the sun's map and of its sampler
    uvec4 more;   // the sampler of the squares' pictures; where the materials begin (two words), how many bytes each has
};
// How its edge goes out (2), over what depth it is cut (2); how bright what lies in front of things is, how it is bent (+0x18, +0x1c); how the sun goes through (+0x20), which texture (+0x2c).
// (52 bytes each: word by word.)
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Material { float f[]; };
layout(push_constant) uniform Registers { layout(offset = 112) uvec2 same; };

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

// (Endless numbers are kept out: a driver may take it that there are none, as NVIDIA's does for the RTX 50. The game's own way gets nought or one from them in the end, and so does this one.)
const float MOST = 1e30;

void main() {
    Same t = Same(same);
    uvec4 rest = t.rest, where = t.more;
    vec4 way = t.way;
    Material m = Material(packUint2x32(where.yz) + uint64_t(floatBitsToUint(kind.x) * where.w));
    vec4 edge = min(vec4(m.f[0], m.f[1], m.f[2], m.f[3]), vec4(MOST));
    vec2 uv = on.xy, p = 2.0 * uv - 1.0;
    float r2 = dot(p, p), r = sqrt(r2);
    float round = clamp(edge.x + r * edge.y, 0.0, 1.0);

    // How far in front of what is there: below -1 whole, up to 0 thinner and thinner, at 1 and beyond nothing.
    // (Nothing either beyond its round edge, a fifth of each square: known before anything else is read. The neighbours of a point that is seen go on beside it, unseen: how large
    // its picture is there is told from them.)
    float fade = 1.0;
    if (round > 0.0) {
        float there = textureLod(sampler2D(flats[rest.x], samplers[rest.y]), at.xy, 0.0).x;
        fade = (1.0 / (way.y * at.z + way.x) - 1.0 / (way.x + way.y * there)) * min(on.w, MOST);
    }
    float seen = fade >= 1.0 ? 0.0 : 1.0;
    // (All four go on as long as one is seen, the one across too: the level of the picture comes from the whole block. Without it a small spark was a fifth too bright.)
    float below = dFdyFine(seen);
    if (seen + abs(dFdxFine(seen)) + abs(below) + abs(dFdxFine(below)) == 0.0) discard;
    if (seen == 0.0) demote;
    vec3 more = vec3(m.f[6], m.f[7], m.f[8]);

    if (abs(more.y) > 0.001) {
        float b = 1.0 - more.y;
        float far = max(b, 0.0) + max(-b, 0.0) * r2;
        uv = 0.5 * p * ((r2 - r2 * abs(b) + far * r) / max(r, 1e-9)) + 0.5;
    }
    vec4 c = texture(sampler2DArray(layers[nonuniformEXT(t.sheets[min(floatBitsToUint(m.f[11]), 3u)])], samplers[where.x]), vec3(cut.xy + uv * cut.zw, roundEven(float(floatBitsToInt(kind.y)))));
    float a = c.w * (3.0 * round * round - 2.0 * round * round * round);
    if (a < 0.001) discard;

    float front = clamp(-fade, 0.0, 1.0);
    front *= front;
    float near = clamp(fade, -1.0, 1.0);
    vec3 light = lit.xyz;
    float alpha = lit.w;
    if (lit.x + lit.y > -lit.z || on.z < 1.0) {
        float turned = 0.5 - 0.5 * dot(t.sun.xyz, eye.xyz * inversesqrt(max(dot(eye.xyz, eye.xyz), 1e-20)));
        float through = clamp(more.z * (1.414 * turned * turned - 1.414) + 1.0, 0.0, 1.0);
        float beyond = clamp(way.z * at.z + way.w, 0.0, 1.0);
        vec3 on_map = shade.xyz * (1.0 / shade.w);
        float open = textureLod(sampler2DShadow(flats[rest.z], compares[rest.w]), on_map, 0.0);
        light *= c.xyz * (around.xyz + t.light.xyz * (own.w * (open + beyond - beyond * open) * through));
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
