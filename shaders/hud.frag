#version 450

layout(set = 0, binding = 0) uniform sampler2D u_atlas;

layout(push_constant) uniform HudPush {
    vec2 inv_viewport;
    uint color_mode;
    float paper_white_nits;
} pc;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_color;

layout(location = 0) out vec4 out_color;

const uint MODE_SRGB_SWAPCHAIN = 0u;
const uint MODE_UNORM_SDR = 1u;
const uint MODE_HDR10_PQ_BT2020 = 2u;
const uint MODE_SCRGB_LINEAR = 3u;

// ITU-R BT.2087 Rec.709 -> Rec.2020 linear matrix (GLSL column-major).
const mat3 REC709_TO_REC2020 = mat3(
    vec3(0.6274039, 0.0690973, 0.0163914),
    vec3(0.3292830, 0.9195404, 0.0880133),
    vec3(0.0433131, 0.0113623, 0.8955953)
);

vec3 srgb_to_linear(vec3 c) {
    vec3 low = c / 12.92;
    vec3 high = pow(max((c + 0.055) / 1.055, vec3(0.0)), vec3(2.4));
    return mix(low, high, step(vec3(0.04045), c));
}

// SMPTE ST.2084 inverse EOTF (linear normalized to 0..1 where 1.0 = 10000 nits).
vec3 linear_to_pq(vec3 l) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 32.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 128.0;
    const float c3 = 2392.0 / 128.0;

    vec3 lm1 = pow(clamp(l, 0.0, 1.0), vec3(m1));
    vec3 num = c1 + c2 * lm1;
    vec3 den = 1.0 + c3 * lm1;
    return pow(max(num / den, vec3(0.0)), vec3(m2));
}

void main() {
    float coverage = texture(u_atlas, v_uv).r;
    float alpha = v_color.a * coverage;
    if (alpha <= 0.0005) {
        discard;
    }

    vec3 rgb = v_color.rgb;
    float paper_white = clamp(pc.paper_white_nits, 80.0, 500.0);

    if (pc.color_mode == MODE_SRGB_SWAPCHAIN) {
        rgb = srgb_to_linear(rgb);
    } else if (pc.color_mode == MODE_HDR10_PQ_BT2020) {
        vec3 lin709 = srgb_to_linear(rgb);
        vec3 lin2020 = max(REC709_TO_REC2020 * lin709, vec3(0.0));
        rgb = linear_to_pq(lin2020 * (paper_white / 10000.0));
    } else if (pc.color_mode == MODE_SCRGB_LINEAR) {
        vec3 lin709 = srgb_to_linear(rgb);
        rgb = lin709 * (paper_white / 80.0);
    } else {
        // MODE_UNORM_SDR: write sRGB-encoded values directly.
    }

    out_color = vec4(rgb, alpha);
}
