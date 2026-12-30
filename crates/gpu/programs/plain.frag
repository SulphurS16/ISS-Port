#version 460
layout(push_constant) uniform P { uint n; uint loops; };
layout(location = 0) out vec4 c;
void main() { vec4 x = gl_FragCoord; for (uint i = 0u; i < loops; i++) x = fract(x * 1.7 + 0.31); c = x; }
