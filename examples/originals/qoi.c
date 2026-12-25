/* The Quite OK Image format, with the reference code in qoi.h, which is as its author wrote it.

   What is here checks what that code leaves to its caller: how many bytes there really are. Pictures are
   small bytes in rows, 3 to a pixel (red, green, blue) or 4 (and alpha). */

#define QOI_IMPLEMENTATION
#define QOI_NO_STDIO
#include "qoi.h"

#include <limits.h>
#include <stddef.h>

/* The picture as a file. NULL if there is no such picture: its sides, channels or colorspace aren't ones
   that a file can have, or there aren't as many bytes as it takes. */
unsigned char *encode(const unsigned char *pixels, size_t n, const qoi_desc *desc, int *len) {
	if ((size_t)desc->width * desc->height * desc->channels != n) {
		return NULL;
	}
	return qoi_encode(pixels, desc, len);
}

/* What a file says about its picture. All zeros if it isn't a file that `decode` reads. */
qoi_desc describe(const unsigned char *data, size_t n) {
	qoi_desc none = {0, 0, 0, 0}, desc;
	int p = 4;
	if (n > INT_MAX || n < QOI_HEADER_SIZE + sizeof(qoi_padding)) {
		return none;
	}
	desc.width = qoi_read_32(data, &p);
	desc.height = qoi_read_32(data, &p);
	desc.channels = data[p++];
	desc.colorspace = data[p++];
	p = 0;
	if (
		qoi_read_32(data, &p) != QOI_MAGIC ||
		desc.width == 0 || desc.height == 0 ||
		desc.channels < 3 || desc.channels > 4 || desc.colorspace > 1 ||
		desc.height >= QOI_PIXELS_MAX / desc.width ||
		/* A byte stands for 62 pixels at most. A file of 23 bytes could ask for gigabytes otherwise. */
		(size_t)desc.width * desc.height > 62 * (n - QOI_HEADER_SIZE - sizeof(qoi_padding))
	) {
		return none;
	}
	return desc;
}

/* A file's pixels, with 3 or 4 channels, or with as many as the file says if `channels` is 0. */
unsigned char *decode(const unsigned char *data, size_t n, unsigned char channels, int *len) {
	qoi_desc desc = describe(data, n);
	unsigned char *pixels;
	if (desc.width == 0) {
		return NULL;
	}
	pixels = qoi_decode(data, n, &desc, channels);
	if (pixels != NULL) {
		*len = desc.width * desc.height * (channels == 0 ? desc.channels : channels);
	}
	return pixels;
}
