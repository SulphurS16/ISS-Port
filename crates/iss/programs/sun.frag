#version 460
#extension GL_EXT_ray_query : require
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_scalar_block_layout : require
// Whether the sun sees each point, by rays: in the place of the steps that look at a shadow map (7a9a51cfc4985032 nearer by, 17dbfb6ee9d647e4 far off). Each of
// them has one of the sun's rounds; what was drawn into its map is what the rays meet, where it stands on the map. The map looks along the sun's light, so
// the way to the sun is its third axis. What has holes (leaves, fences) is on a map of its own, and is looked at there as the game does.
// The step's constants, how it goes over from one map to the next and how its share is added to the others' stay the game's.
// (After the owner's First Light port, crates/ifl/src/own/sun.frag; there everything is bound, here it is found by address.)
layout(set = 0, binding = 0) uniform texture2D images[];
layout(set = 0, binding = 0) uniform utexture2D marks_[];
layout(set = 0, binding = 2) uniform samplerShadow compares[];
layout(buffer_reference, scalar, buffer_reference_align = 4) readonly buffer View { vec4 r[7]; };
layout(buffer_reference, scalar, buffer_reference_align = 4) readonly buffer Map {
    vec4 r[26];
    vec2 off;
};
layout(push_constant) uniform Way {
    layout(offset = 64) uvec2 tree;
    uint rays;
    uint holes;
    // How far everything is, the surfaces' marks and directions, how the map is looked at.
    uint depth, marks, normals, compare;
    uvec2 view_at, map_at;
};
// (Of the step's own vertex program: the way from the camera through the point, over a fourth number.)
layout(location = 16) noperspective in vec4 base;
layout(location = 0) out vec4 result;

// How wide the sun is, as seen from here: the sine of half its angle (a little more than it has, so that edges are soft some metres from what throws them).
const float SUN = 0.008;
// Centimetres after which nothing is looked for.
const float LONGEST = 30000.0;

vec3 unfolded(vec2 t) {
    vec2 e = t * 2.0 - 1.0;
    vec3 n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(e.yx)) * vec2(e.x >= 0.0 ? 1.0 : -1.0, e.y >= 0.0 ? 1.0 : -1.0);
    return normalize(n);
}

void main() {
    View view = View(view_at);
    Map map = Map(map_at);
    ivec2 p = ivec2(gl_FragCoord.xy);
    float z = texelFetch(images[depth], p, 0).x;
    // How much of the light is this map's to say here, and how far it goes over into none.
    vec4 over = map.r[13], end = map.r[12];
    float share = clamp((z - over.x) * over.z, 0.0, 1.0) * clamp((z - over.y) * over.w, 0.0, 1.0);
    float ending = clamp(end.x * z + end.y, 0.0, 1.0);
    // The point, from the camera, in centimetres.
    vec4 w = view.r[6] * z + base;
    vec3 at = w.xyz / w.w;
    vec3 n = unfolded(texelFetch(images[normals], p, 0).zw);
    // (What light shines through is lifted towards the light, whichever side of it is seen.)
    bool through = (texelFetch(marks_[marks], p, 0).x & 4u) != 0u;
    vec3 u = vec3(map.r[8].x, map.r[9].x, map.r[10].x), v = vec3(map.r[8].y, map.r[9].y, map.r[10].y), far = vec3(map.r[8].z, map.r[9].z, map.r[10].z);
    vec3 to_sun = normalize(far);
    float side = through ? sign(dot(to_sun, n)) : 1.0;
    // A little above its surface, and where that is on the map.
    vec3 from = at + n * (side * mix(map.off.x, map.off.y, clamp(end.z * z + end.w, 0.0, 1.0)));
    vec3 on = vec3(dot(u, from) + map.r[11].x, dot(v, from) + map.r[11].y, dot(far, from) + map.r[11].z);
    float lit = 0.0;
    if (share > 0.0 && (through || dot(to_sun, n) > 0.0)) {
        vec3 start = vec3(2.0 * on.x - 1.0, 1.0 - 2.0 * on.y, on.z);
        vec3 t = normalize(cross(to_sun, abs(to_sun.z) < 0.9 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0))), b = cross(to_sun, t);
        float turn = 6.2831853 * fract(52.9829189 * fract(dot(vec2(p), vec2(0.06711056, 0.00583715))));
        // A few rays over the sun's disc; more where they don't agree, which is along a shadow's edge.
        uint free = 0u, sent = 0u, most = rays;
        for (uint i = 0u; i < most; i++) {
            float r = SUN * sqrt((float(i) + 0.5) / float(i < rays ? rays : rays * 4u)), a = turn + 2.3999632 * float(i);
            vec3 way = normalize(to_sun + t * (r * cos(a)) + b * (r * sin(a)));
            rayQueryEXT q;
            rayQueryInitializeEXT(q, accelerationStructureEXT(tree), gl_RayFlagsOpaqueEXT | gl_RayFlagsTerminateOnFirstHitEXT, 0xFF, start, 0.0, vec3(2.0 * dot(u, way), -2.0 * dot(v, way), dot(far, way)), LONGEST);
            rayQueryProceedEXT(q);
            free += rayQueryGetIntersectionTypeEXT(q, true) == gl_RayQueryCommittedIntersectionNoneEXT ? 1u : 0u;
            sent++;
            if (i + 1u == rays && free != 0u && free != rays) most = rays * 4u;
        }
        lit = float(free) / float(sent);
    }
    // (Where some of the sun is seen, four neighbours are taken together, each with other rays: a quarter of the grain.)
    float across = dFdxFine(lit), along = dFdyFine(lit);
    if (lit > 0.0 && lit < 1.0) lit = clamp(lit - across * (float(p.x & 1) - 0.5) - along * (float(p.y & 1) - 0.5), 0.0, 1.0);
    // Leaves and the like.
    if (holes != ~0u && lit > 0.0 && share > 0.0) {
        vec4 how = map.r[25];
        float sum = 0.0;
        for (int i = 0; i < 9; i++) {
            vec2 o = vec2(float(i % 3 - 1), float(i / 3 - 1)) * (how.y * 1.5);
            sum += textureLod(sampler2DShadow(images[holes], compares[compare]), vec3(on.xy + o, on.z), 0.0);
        }
        lit *= clamp(how.z * (sum / 9.0) + how.w, 0.0, 1.0);
    }
    result = vec4(share * mix(lit, 1.0, ending));
}
