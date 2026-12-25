// Minimal open-source shim for Turnip HAL's libsync.so DT_NEEDED symbols.
#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <sys/ioctl.h>

struct sync_merge_data {
    char name[32];
    int32_t fd2;
    int32_t fence;
    uint32_t flags;
    uint32_t pad;
};
#define SYNC_IOC_MAGIC '>'
#define SYNC_IOC_MERGE _IOWR(SYNC_IOC_MAGIC, 3, struct sync_merge_data)

int sync_wait(int fd, int timeout) {
    struct pollfd pfd = { .fd = fd, .events = POLLIN };
    int ret;
    do { ret = poll(&pfd, 1, timeout); } while (ret == -1 && (errno == EINTR || errno == EAGAIN));
    if (ret < 0) return -1;
    if (ret == 0) { errno = ETIME; return -1; }
    return (pfd.revents & (POLLERR | POLLNVAL)) ? -1 : 0;
}

int sync_merge(const char *name, int fd1, int fd2) {
    struct sync_merge_data d = { .fd2 = fd2 };
    if (name) {
        for (int i = 0; i < 31 && name[i]; i++) d.name[i] = name[i];
    }
    if (ioctl(fd1, SYNC_IOC_MERGE, &d) < 0) return -1;
    return d.fence;
}
