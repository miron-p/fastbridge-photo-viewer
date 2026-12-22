// Linux browsing only. The caller owns both buffers. Keep libjpeg jumps in C.
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include <jpeglib.h>

struct gs_errors {
    struct jpeg_error_mgr base;
    jmp_buf handler;
};
static void gs_error(j_common_ptr c) {
    longjmp(((struct gs_errors *)c->err)->handler,1);
}
static void gs_warning(j_common_ptr c, int level) {
    if (level < 0) gs_error(c);
}

// Keep only a single scanline outside the caller's patch. Full-width reads
// retain the same chroma interpolation at crop boundaries as a full decode.
int gs_jpeg_patch(const unsigned char *src, unsigned long bytes,
                  unsigned int w, unsigned int h, unsigned int x, unsigned int y,
                  unsigned int width, unsigned int height, unsigned char *out,
                  size_t capacity) {
    if (!src || !out || !bytes || !width || !height || w > 20000 || h > 20000 ||
        x >= w || y >= h || width > w-x || height > h-y ||
        width > 1024 || height > 1024 || (size_t)width*height*3 != capacity ||
        sizeof(JSAMPLE) != 1) return 0;
    struct gs_errors errors;
    struct jpeg_decompress_struct *c = calloc(1, sizeof(*c));
    if (!c) return 0;
    c->err = jpeg_std_error(&errors.base);
    errors.base.error_exit = gs_error;
    errors.base.emit_message = gs_warning;
    if (setjmp(errors.handler)) {
        jpeg_destroy_decompress(c);
        free(c);
        return 0;
    }
    jpeg_create_decompress(c);
    jpeg_mem_src(c, src, bytes);
    if (jpeg_read_header(c, TRUE) != JPEG_HEADER_OK ||
        c->image_width != w || c->image_height != h || c->data_precision != 8 ||
        c->num_components != 3 || c->progressive_mode || c->arith_code ||
        jpeg_has_multiple_scans(c)) gs_error((j_common_ptr)c);
    c->out_color_space = JCS_RGB;
    if (!jpeg_start_decompress(c) || c->output_components != 3 ||
        c->output_width != w || c->output_height != h) gs_error((j_common_ptr)c);
    // The decoder's pool releases the row even on a libjpeg error jump.
    JSAMPARRAY line = (*c->mem->alloc_sarray)((j_common_ptr)c, JPOOL_IMAGE, w*3, 1);
    while (c->output_scanline < h) {
        unsigned int row = c->output_scanline;
        if (jpeg_read_scanlines(c, line, 1) != 1) gs_error((j_common_ptr)c);
        if (row >= y && row-y < height)
            memcpy(out + (size_t)(row-y)*width*3, line[0] + x*3, width*3);
    }
    if (!jpeg_finish_decompress(c)) gs_error((j_common_ptr)c);
    jpeg_destroy_decompress(c);
    free(c);
    return 1;
}

int gs_scaled_jpeg(const unsigned char *src, unsigned long bytes,
                   unsigned int w, unsigned int h, unsigned int scale,
                   unsigned char *out, size_t capacity) {
    struct gs_errors errors;
    struct jpeg_decompress_struct *c=calloc(1,sizeof(*c));
    if(!c) return 0;
    c->err=jpeg_std_error(&errors.base);
    errors.base.error_exit=gs_error;
    errors.base.emit_message=gs_warning;
    if(setjmp(errors.handler)) {
        jpeg_destroy_decompress(c);
        free(c);
        return 0;
    }
    jpeg_create_decompress(c);
    jpeg_mem_src(c,src,bytes);
    if(jpeg_read_header(c,TRUE)!=JPEG_HEADER_OK ||
       c->image_width!=w || c->image_height!=h ||
       w>20000 || h>20000 || !scale || scale>7 ||
       c->data_precision!=8 || c->num_components!=3 ||
       c->progressive_mode || jpeg_has_multiple_scans(c)) gs_error((j_common_ptr)c);
    c->out_color_space=JCS_RGB;
    c->scale_num=scale;
    c->scale_denom=8;
    jpeg_calc_output_dimensions(c);
    if(c->output_width!=(w*scale+7)/8 || c->output_height!=(h*scale+7)/8 ||
       (size_t)c->output_width*c->output_height*3!=capacity ||
       !jpeg_start_decompress(c) || c->output_components!=3) gs_error((j_common_ptr)c);
    while(c->output_scanline<c->output_height){
        JSAMPROW row=out+(size_t)c->output_scanline*c->output_width*3;
        if(jpeg_read_scanlines(c,&row,1)!=1) gs_error((j_common_ptr)c);
    }
    if(!jpeg_finish_decompress(c)) gs_error((j_common_ptr)c);
    jpeg_destroy_decompress(c);
    free(c);
    return 1;
}
