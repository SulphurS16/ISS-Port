#version 460
#extension GL_EXT_ray_query : require
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require
// How open each point is, by rays: in the place of the game's own step for that (b8c7dc10ca57c945), which can only look for what is near in the picture. It is
// given what that step is given: how far off everything is (at half the picture's size), the surfaces' directions, and the step's constants.
// (After the owner's First Light port, crates/ifl/src/own/occlusion.frag.)
layout(set = 0, binding = 0) uniform texture2D images[];
layout(buffer_reference, scalar, buffer_reference_align = 4) readonly buffer Constants { vec4 c[57]; };
layout(push_constant) uniform Way {
    layout(offset = 64) uvec2 tree;
    uint rays;
    uint holes;
    uint depth, normals;
    uvec2 constants;
};
layout(location = 0) out vec4 result;

// How far a point sees what closes it in, in centimetres; from some way off more, so that it stays larger than a pixel.
const float REACH = 150.0, REACH_FAR = 0.035;
// Beyond this there is only the sky.
const float NOTHING = 100000.0;

float far_at(ivec2 p) {
    ivec2 last = textureSize(images[depth], 0) - 1;
    return texelFetch(images[depth], clamp(p, ivec2(0), last), 0).x;
}
// A direction out of two numbers (an octahedron unfolded).
vec3 unfolded(vec2 t) {
    vec2 e = t * 2.0 - 1.0;
    vec3 n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(e.yx)) * vec2(e.x >= 0.0 ? 1.0 : -1.0, e.y >= 0.0 ? 1.0 : -1.0);
    return normalize(n);
}

void main() {
    Constants k_ = Constants(constants);
    ivec2 p = ivec2(gl_FragCoord.xy);
    float d = far_at(p);
    float shut = k_.c[3].y, opened = k_.c[3].x;
    result = vec4(shut + opened);
    if (d > NOTHING) return;
    // The view's axes in the world, and how much of the picture's width and height a thing takes at a distance as large as it is.
    vec4 x = k_.c[54], y = k_.c[55], z = k_.c[56];
    vec3 right = vec3(x.x, y.x, z.x), down = vec3(x.y, y.y, z.y), ahead = vec3(x.z, y.z, z.z);
    vec2 wide = vec2(length(right), length(down)) / length(ahead);
    right = normalize(right);
    down = normalize(down);
    ahead = normalize(ahead);
    vec2 size = vec2(textureSize(images[depth], 0));
#define PLACE(q, z) ((right * (((float((q).x) + 0.5) / size.x - 0.5) / wide.x) + down * (((float((q).y) + 0.5) / size.y - 0.5) / wide.y) + ahead) * (z))
    vec3 at = PLACE(p, d);
    // The surface's own direction, from its neighbours: on each axis the nearer one.
    float zl = far_at(p - ivec2(1, 0)), zr = far_at(p + ivec2(1, 0)), zu = far_at(p - ivec2(0, 1)), zd = far_at(p + ivec2(0, 1));
    vec3 across = abs(zl - d) < abs(zr - d) ? at - PLACE(p - ivec2(1, 0), zl) : PLACE(p + ivec2(1, 0), zr) - at;
    vec3 along = abs(zu - d) < abs(zd - d) ? at - PLACE(p - ivec2(0, 1), zu) : PLACE(p + ivec2(0, 1), zd) - at;
    vec3 g = cross(across, along);
    float s = dot(g, g);
    g = s > 0.0 ? g * inversesqrt(s) : -normalize(at);
    if (dot(g, at) > 0.0) g = -g;
    // The picture's, with the detail of the textures; where it disagrees with the surface, the surface's.
    ivec2 whole = textureSize(images[normals], 0);
    vec3 n = unfolded(texelFetch(images[normals], min(ivec2((vec2(p) + 0.5) / size * vec2(whole)), whole - 1), 0).xy);
    if (dot(n, g) < 0.1) n = g;
    // The tree's corners stand as the picture has them, before they are divided by their distance: the same axes, stretched.
#define THERE(v) vec3(2.0 * wide.x * dot(right, v), -2.0 * wide.y * dot(down, v), dot(ahead, v))
    vec3 from = THERE(at + g * (0.5 + 8e-4 * d + 1.5e-6 * d * d));
    float reach = max(REACH, REACH_FAR * d);
    vec3 t = normalize(abs(n.z) < 0.9 ? cross(n, vec3(0.0, 0.0, 1.0)) : cross(n, vec3(1.0, 0.0, 0.0))), b = cross(n, t);
    // (Each of sixteen neighbours has other directions, and together they fill the half sphere evenly: the smoothing after this step puts them together.)
    const uint TURNS[16] = uint[](0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    uint turn = TURNS[(p.y & 3) * 4 + (p.x & 3)];
    float closed = 0.0;
    for (uint i = 0u; i < rays; i++) {
        uint k = i * 16u + turn;
        float u = (float(k) + 0.5) / float(rays * 16u), a = 6.2831853 * fract(float(k) * 0.61803399);
        float r = sqrt(u);
        vec3 way = t * (r * cos(a)) + b * (r * sin(a)) + n * sqrt(1.0 - u);
        // (Under the surface: the same as far above it.)
        float up = dot(way, g);
        if (up < 0.0) way -= 2.0 * up * g;
        rayQueryEXT q;
        rayQueryInitializeEXT(q, accelerationStructureEXT(tree), gl_RayFlagsNoneEXT, 0xFF, from, 0.0, THERE(way), reach);
        while (rayQueryProceedEXT(q)) {
            // (What has holes, leaves and hair: every other piece of it is there, another one for each ray.)
            if (((uint(rayQueryGetIntersectionPrimitiveIndexEXT(q, false)) + i) & 1u) != 0u) rayQueryConfirmIntersectionEXT(q);
        }
        if (rayQueryGetIntersectionTypeEXT(q, true) != gl_RayQueryCommittedIntersectionNoneEXT) {
            float far = rayQueryGetIntersectionTEXT(q, true) / reach;
            closed += 1.0 - far * far;
        }
    }
    result = vec4(shut + opened * (1.0 - closed / float(rays)));
}
