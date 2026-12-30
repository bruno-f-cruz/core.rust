// Linux PTYs carry serial bytes but have no modem lines. Model the line
// state used by System.IO.Ports only for the port named by HARP_VERIFY_PTY.
#define _GNU_SOURCE
#include <errno.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

static int is_controller(int fd) {
    const char *path = getenv("HARP_VERIFY_PTY");
    struct stat expected, actual;
    return path && stat(path, &expected) == 0 && fstat(fd, &actual) == 0 &&
           S_ISCHR(actual.st_mode) && expected.st_dev == actual.st_dev &&
           expected.st_ino == actual.st_ino;
}

// Linux passes the optional third ioctl argument in one machine word.
// Forward that word unchanged, including for requests without a pointer.
int pty_ioctl(int fd, unsigned long request, unsigned long arg) __asm__("ioctl");
int pty_ioctl(int fd, unsigned long request, unsigned long arg) {
    int result = syscall(SYS_ioctl, fd, request, arg);
    if (result != -1 || errno != ENOTTY)
        return result;

    if (request != TIOCMGET && request != TIOCMSET &&
        request != TIOCMBIS && request != TIOCMBIC)
        return result;
    if (!arg || !is_controller(fd)) {
        errno = ENOTTY;
        return -1;
    }

    static atomic_int lines;
    int *bits = (int *)arg;
    switch (request) {
    case TIOCMGET: *bits = atomic_load(&lines); break;
    case TIOCMSET: atomic_store(&lines, *bits); break;
    case TIOCMBIS: atomic_fetch_or(&lines, *bits); break;
    case TIOCMBIC: atomic_fetch_and(&lines, ~*bits); break;
    }
    return 0;
}
