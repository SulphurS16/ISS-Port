#version 460
// A finished picture into the window, the way the display is to have it: as large as it fits there, sent out as the console's video output sends it, with the player's "Brightness"; in HDR (`scale` above
// nought) in HDR10's terms, the same curve about 100 nits, then so many times its light, and what would go beyond the display's brightest brought below it.
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_nonuniform_qualifier : require
layout(set = 0, binding = 0) uniform texture2D images[];
layout(set = 0, binding = 2) uniform sampler samplers[];
// The picture's size; from where on in the window and how large it goes there; its place in the table, that of a smooth sampler; whether it goes out as to a television.
layout(push_constant) uniform Words { uvec2 size; ivec2 from; uvec2 shown; uint picture, smooth_, television; float power, scale, peak; };
layout(location = 0) out vec4 color;

// What the console's video output makes of a picture. The numbers it is given stand for light by the curve of computers' displays (sRGB), those it sends out by that of televisions (BT.709): darker, the
// more so the darker it is.
vec3 sent(vec3 c) {
    c = clamp(c, 0.0, 1.0);
    vec3 l = mix(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, lessThanEqual(c, vec3(0.04045)));
    return mix(1.099 * pow(l, vec3(0.45)) - 0.099, 4.5 * l, lessThan(l, vec3(0.018)));
}
const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
vec3 to_pq(vec3 nits) {
    vec3 p = pow(clamp(nits / 10000.0, 0.0, 1.0), vec3(m1));
    return pow((c1 + c2 * p) / (1.0 + c3 * p), vec3(m2));
}
vec3 from_pq(vec3 v) {
    vec3 p = pow(clamp(v, 0.0, 1.0), vec3(1.0 / m2));
    return 10000.0 * pow(max(p - c1, 0.0) / (c2 - c3 * p), vec3(1.0 / m1));
}
// (Smoothly from half of the brightest on.)
vec3 brighter(vec3 nits) {
    float m = max(nits.r, max(nits.g, nits.b));
    if (m <= 0.0) return nits;
    float to = 100.0 * pow(m / 100.0, power) * scale, from = 0.5 * peak;
    if (to > from) to = from + (peak - from) * (1.0 - exp((from - to) / (peak - from)));
    return nits * (to / m);
}
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy) - from;
    vec3 c = size == shown ? texelFetch(images[picture], p, 0).rgb : textureLod(sampler2D(images[picture], samplers[smooth_]), (vec2(p) + 0.5) / vec2(shown), 0.0).rgb;
    // (Half a step of noise, the same in every picture: a television gets more than eight bits a colour from a PS4, and the curves would leave bands here.)
    float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    if (scale > 0.0) {
        c = to_pq(brighter(from_pq(c))) + noise / 1023.0;
    } else if (television != 0 || power != 1.0) {
        if (television != 0) c = sent(c);
        c = pow(max(c, 0.0), vec3(power)) + noise / 255.0;
    }
    color = vec4(clamp(c, 0.0, 1.0), 1.0);
}
