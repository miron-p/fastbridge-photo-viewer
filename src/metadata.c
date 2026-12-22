#include <libraw/libraw.h>
#include <string.h>

// Separate fixed-size fields. Rust truncates each at the first NUL.
void grainstride_lens(const libraw_data_t *ctx, unsigned char *out, float *crop, unsigned long long *nikon_id) {
    if (strncmp(ctx->idata.make, "NIKON", 5) == 0 || strncmp(ctx->idata.make, "Nikon", 5) == 0)
        *nikon_id = ctx->lens.makernotes.LensID;
    memcpy(out, ctx->lens.Lens, 128);
    memcpy(out + 128, ctx->lens.makernotes.Lens, 128);
    memcpy(out + 256, ctx->lens.LensMake, 128);
    memcpy(out + 384, ctx->shootinginfo.BodySerial, 64);
    if(ctx->other.focal_len > 0)
        *crop = ctx->lens.FocalLengthIn35mmFormat / ctx->other.focal_len;
}

// Use the same headers as the decoder rather than mirroring LibRaw's full
// camera-dependent layout in Rust. Only copy values needed in the inspector.
int grainstride_metadata(const libraw_data_t *ctx, char *model, float *values) {
    memcpy(model, ctx->idata.model, 64);
    values[0] = ctx->other.iso_speed;
    values[1] = ctx->other.aperture;
    values[2] = ctx->other.shutter;
    values[3] = ctx->other.focal_len;
    return ctx->sizes.flip;
}

// The editor asks once, before dcraw_process changes daylight multipliers.
void grainstride_as_shot(const libraw_data_t *ctx, float *out) {
    if(ctx->idata.colors != 3) return;
    for (int i = 0; i < 3; ++i) {
        out[i] = ctx->color.cam_mul[i];
        out[3+i] = ctx->color.pre_mul[i];
        for (int j = 0; j < 3; ++j) out[6+i*3+j] = ctx->color.rgb_cam[i][j];
    }
#if LIBRAW_MAJOR_VERSION > 0 || LIBRAW_MINOR_VERSION >= 20
    for (int i = 0; i < 64; ++i)
        for (int j = 0; j < 4; ++j)
            out[15+i*4+j] = ctx->color.WBCT_Coeffs[i][j];
#endif
}

// Linear RGB in sRGB primaries. Apply the display transfer once in Rust.
float grainstride_dng_baseline(const libraw_data_t *ctx) {
    if (!ctx->idata.dng_version || !ctx->idata.filters) return 0.f;
    float ev = ctx->color.dng_levels.baseline_exposure;
    return ev >= -4.f && ev <= 4.f ? ev : 0.f;
}

// Native inspection uses the 8-bit display path, separate from linear edits.
void grainstride_display(libraw_data_t *ctx) {
    // Match the neutral linear path with an sRGB transfer, without allocating
    // a second 16-bit image for a full-resolution detail request.
    ctx->params.gamm[0] = 1.0 / 2.4;
    ctx->params.gamm[1] = 12.92;
    ctx->params.no_auto_bright = 1;
    ctx->params.use_camera_wb = 1;
}

void grainstride_linear(libraw_data_t *ctx, int recover, int camera_colour) {
    // Prefer a file-supplied camera matrix when available, otherwise LibRaw
    // uses its built-in camera calibration. Leave legacy defaults untouched.
    if (camera_colour) ctx->params.use_camera_matrix = 1;
    // Blend unclipped channels at the sensor processing stage.
    ctx->params.highlight = recover ? 2 : 0;
    ctx->params.output_bps = 16;
    ctx->params.output_color = 1;
    ctx->params.use_camera_wb = 1;
    ctx->params.no_auto_bright = 1;
    ctx->params.gamm[0] = 1.0;
    ctx->params.gamm[1] = 1.0;
}

// LibRaw normalizes white-balance multipliers by their largest value
// when blending highlights, versus their smallest in clipping mode.
float grainstride_headroom(const libraw_data_t *ctx) {
    float low = 1.f;
    for (int i = 0; i < 4; ++i) {
        float m = ctx->color.pre_mul[i];
        if (m > 0.f && m < low) low = m;
    }
    return 1.f / low;
}
