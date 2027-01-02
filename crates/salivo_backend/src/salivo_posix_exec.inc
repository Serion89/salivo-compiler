/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/*
 * salivo_posix_exec.inc - starts a program from an encoded argument vector, without a shell (POSIX).
 * Used by salivo_sys_exec (salivo_sys_runtime.c) and salivo_sys_child_argv (salivo_fsx.inc) where the C runtime serves
 * child processes: macOS, and the Rust pipeline on Linux. The same behavior as std/runtime/processlinux.sal.
 */
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

/* The argv table of an encoded argument vector (each argument as <decimal byte length>:<bytes>, concatenated), with a
 * NUL-ended copy of every argument behind it in the same block: free it once. NULL when the encoding is empty or
 * malformed, or out of memory. */
static char** posix_argv_decode(const char* enc) {
    size_t n = enc ? strlen(enc) : 0;
    if (n == 0) return NULL;
    /* an argument is encoded in at least 2 bytes ("0:"), so at most n / 2 arguments; their copies need at most n bytes */
    size_t table = (n / 2 + 2) * sizeof(char*);
    char** argv = (char**)calloc(1, table + n + 1);
    if (!argv) return NULL;
    char* out = (char*)argv + table;
    size_t pos = 0, argc = 0;
    while (pos < n) {
        size_t len = 0, digits = 0;
        while (pos < n && len <= n && enc[pos] >= '0' && enc[pos] <= '9') {
            len = len * 10 + (size_t)(enc[pos++] - '0');
            digits++;
        }
        if (!digits || pos >= n || enc[pos] != ':' || len > n - pos - 1) {
            free(argv);
            return NULL;
        }
        pos++;
        memcpy(out, enc + pos, len);
        argv[argc++] = out;
        out += len + 1;
        pos += len;
    }
    return argv;
}

/* fd, or a close-on-exec copy of it above 2 when it is 0, 1 or 2 (a program that was started with one of those closed) */
static int posix_above_std(int fd) { return fd >= 0 && fd < 3 ? fcntl(fd, F_DUPFD_CLOEXEC, 3) : fd; }

/* Forks and runs argv[0] (searched on PATH) with fin, fout and ferr as stdin, stdout and stderr; its pid, or -1. A failed
 * exec is reported through a close-on-exec pipe, so the caller sees -1 and not a child that exits with 127. */
static pid_t posix_argv_spawn(char** argv, int fin, int fout, int ferr) {
    int probe[2];
    if (pipe(probe)) return -1;
    fcntl(probe[0], F_SETFD, FD_CLOEXEC);
    fcntl(probe[1], F_SETFD, FD_CLOEXEC);
    pid_t pid = fork();
    if (pid == 0) {
        fin = posix_above_std(fin);
        fout = posix_above_std(fout);
        ferr = posix_above_std(ferr);
        probe[1] = posix_above_std(probe[1]);
        dup2(fin, 0);
        dup2(fout, 1);
        dup2(ferr, 2);
        signal(SIGPIPE, SIG_DFL); /* ignored here, and exec would hand that on: see std/runtime/processlinux.sal */
        execvp(argv[0], argv);
        char why = (char)errno; /* fits a byte on macOS and Linux */
        ssize_t told = write(probe[1], &why, 1);
        (void)told;
        _exit(127);
    }
    close(probe[1]);
    if (pid < 0) {
        close(probe[0]);
        return -1;
    }
    char failed;
    ssize_t got;
    while ((got = read(probe[0], &failed, 1)) < 0 && errno == EINTR) {}
    close(probe[0]);
    if (got != 0) {
        while (waitpid(pid, NULL, 0) < 0 && errno == EINTR) {}
        if (got == 1) errno = (unsigned char)failed;
        return -1;
    }
    return pid;
}
