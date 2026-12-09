#version 450

layout(set = 0, binding = 0) uniform sampler2D u_src;

layout(push_constant) uniform TonemapPush {
    uint color_mode;
    float paper_white_nits;
} pc;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

const uint MODE_SRGB_SWAPCHAIN = 0u;
const uint MODE_UNORM_SDR = 1u;
const uint MODE_HDR10_PQ_BT2020 = 2u;
const uint MODE_SCRGB_LINEAR = 3u;

// ITU-R BT.2087 Rec.2020 -> Rec.709 linear matrix (GLSL column-major).
const mat3 REC2020_TO_REC709 = mat3(
    vec3( 1.6604910, -0.1245505, -0.0181508),
    vec3(-0.5876411,  1.1328999, -0.1005789),
    vec3(-0.0728499, -0.0083494,  1.1187297)
);

// SMPTE ST.2084 EOTF (returns linear normalized to 0..1 where 1.0 = 10000 nits).
vec3 pq_to_linear(vec3 pq) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 32.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 128.0;
    const float c3 = 2392.0 / 128.0;

    vec3 p = pow(clamp(pq, 0.0, 1.0), vec3(1.0 / m2));
    vec3 num = max(p - c1, vec3(0.0));
    vec3 den = max(c2 - c3 * p, vec3(1e-6));
    return pow(num / den, vec3(1.0 / m1));
}

vec3 linear_to_srgb(vec3 l) {
    vec3 c = clamp(l, 0.0, 1.0);
    vec3 low = c * 12.92;
    vec3 high = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return mix(low, high, step(vec3(0.0031308), c));
}

// ACES fitted filmic tone-mapping curve (Narkowicz 2015) for HDR -> SDR luminance rolloff.
vec3 aces_tonemap(vec3 x) {
    vec3 num = x * (2.51 * x + 0.03);
    vec3 den = x * (2.43 * x + 0.59) + 0.14;
    return clamp(num / den, 0.0, 1.0);
}

void main() {
    vec4 src = texture(u_src, v_uv);
    float paper_white = clamp(pc.paper_white_nits, 80.0, 500.0);

    vec3 srgb;
    if (pc.color_mode == MODE_HDR10_PQ_BT2020) {
        vec3 lin2020_nits = pq_to_linear(src.rgb) * 10000.0;
        vec3 lin709 = max(REC2020_TO_REC709 * (lin2020_nits / paper_white), vec3(0.0));
        srgb = linear_to_srgb(aces_tonemap(lin709));
    } else if (pc.color_mode == MODE_SCRGB_LINEAR) {
        vec3 lin709 = max(src.rgb * (80.0 / paper_white), vec3(0.0));
        srgb = linear_to_srgb(aces_tonemap(lin709));
    } else if (pc.color_mode == MODE_SRGB_SWAPCHAIN) {
        srgb = linear_to_srgb(src.rgb);
    } else {
        srgb = clamp(src.rgb, 0.0, 1.0);
    }

    out_color = vec4(srgb, 1.0);
}
