/* A jg_transport on POSIX sockets, and a random source (MIT). */
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <unistd.h>

#include "posix_transport.h"

#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif

static int px_connect(void *ctx, const char *host, uint16_t port)
{
    posix_socket *s = (posix_socket *)ctx;
    struct addrinfo hints, *res, *ai;
    char service[8];
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    snprintf(service, sizeof service, "%u", (unsigned)port);
    if (getaddrinfo(host, service, &hints, &res) != 0) {
        return -1;
    }
    s->fd = -1;
    for (ai = res; ai; ai = ai->ai_next) {
        int fd = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (fd < 0) {
            continue;
        }
        if (connect(fd, ai->ai_addr, ai->ai_addrlen) == 0) {
            s->fd = fd;
            break;
        }
        close(fd);
    }
    freeaddrinfo(res);
    return s->fd >= 0 ? 0 : -1;
}

static int px_send(void *ctx, const uint8_t *data, size_t len)
{
    posix_socket *s = (posix_socket *)ctx;
    for (;;) {
        ssize_t n = send(s->fd, data, len, MSG_NOSIGNAL);
        if (n < 0 && errno == EINTR) {
            continue;
        }
        return n > 0 ? (int)n : -1;
    }
}

static int px_recv(void *ctx, uint8_t *buf, size_t cap, uint32_t timeout_ms)
{
    posix_socket *s = (posix_socket *)ctx;
    struct pollfd p;
    int r;
    ssize_t n;
    p.fd = s->fd;
    p.events = POLLIN;
    do {
        r = poll(&p, 1, (int)timeout_ms);
    } while (r < 0 && errno == EINTR);
    if (r == 0) {
        return 0;
    }
    if (r < 0) {
        return -1;
    }
    do {
        n = recv(s->fd, buf, cap, 0);
    } while (n < 0 && errno == EINTR);
    return n > 0 ? (int)n : -1; /* 0: the host hung up */
}

static void px_close(void *ctx)
{
    posix_socket *s = (posix_socket *)ctx;
    if (s->fd >= 0) {
        close(s->fd);
    }
    s->fd = -1;
}

void posix_transport(jg_transport *io, posix_socket *s)
{
    s->fd = -1;
    io->ctx = s;
    io->connect = px_connect;
    io->send = px_send;
    io->recv = px_recv;
    io->close = px_close;
}

int posix_random(void *ctx, uint8_t *buf, size_t len)
{
    int fd = open("/dev/urandom", O_RDONLY);
    size_t got = 0;
    (void)ctx;
    if (fd < 0) {
        return -1;
    }
    while (got < len) {
        ssize_t n = read(fd, buf + got, len - got);
        if (n <= 0) {
            close(fd);
            return -1;
        }
        got += (size_t)n;
    }
    close(fd);
    return 0;
}
