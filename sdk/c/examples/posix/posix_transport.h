/* A jg_transport on POSIX sockets, and a random source (MIT). */
#ifndef POSIX_TRANSPORT_H
#define POSIX_TRANSPORT_H

#include "jonggrang.h"

typedef struct {
    int fd;
} posix_socket;

/* Fills io with callbacks on s (s->fd = -1 until connected). */
void posix_transport(jg_transport *io, posix_socket *s);
/* jg_random_fn reading /dev/urandom. */
int posix_random(void *ctx, uint8_t *buf, size_t len);

#endif
