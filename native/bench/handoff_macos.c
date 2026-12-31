// Standalone Darwin probe. Run in a fresh private directory under TMPDIR.
// Each process discovers its own pipe endpoint. No bytes go down the pipe.
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <libproc.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/ucred.h>
#include <sys/un.h>
#include <unistd.h>

struct identity {
    uint64_t handle, peer;
    pid_t pid;
};

static void exchange(int fd, struct identity me) {
    struct xucred cred = {0};
    pid_t pid = 0;
    socklen_t n = sizeof(cred);
    assert(getsockopt(fd, SOL_LOCAL, LOCAL_PEERCRED, &cred, &n) == 0);
    assert(cred.cr_version == XUCRED_VERSION && cred.cr_uid == geteuid());
    n = sizeof(pid);
    assert(getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &n) == 0);
    assert(n == sizeof(pid) && pid > 0);
    struct identity other;
    assert(write(fd, &me, sizeof(me)) == sizeof(me));
    assert(recv(fd, &other, sizeof(other), MSG_WAITALL) == sizeof(other));
    assert(pid == other.pid && me.peer == other.handle && me.handle == other.peer);
    fprintf(stderr, "pid=%d peer_pid=%d uid_ok=1 both_handles_match=1\n", me.pid, pid);
}

int main(int argc, char **argv) {
    assert(argc == 2);
    alarm(5);
    int writer = !strcmp(argv[1], "write");
    int fd = writer ? STDOUT_FILENO : STDIN_FILENO;
    struct pipe_fdinfo info = {0};
    assert(proc_pidfdinfo(getpid(), fd, PROC_PIDFDPIPEINFO, &info, sizeof(info)) == sizeof(info));
    struct identity me = {info.pipeinfo.pipe_handle, info.pipeinfo.pipe_peerhandle, getpid()};
    fprintf(stderr, "%s pid=%d handle=%016" PRIx64 " peer=%016" PRIx64 "\n",
            argv[1], me.pid, me.handle, me.peer);
    assert(me.handle && me.peer && me.handle != me.peer);
    struct sockaddr_un addr = {.sun_family = AF_UNIX, .sun_len = sizeof(addr)};
    int len = snprintf(addr.sun_path, sizeof(addr.sun_path), "recs-%016" PRIx64 "-%016" PRIx64,
                       writer ? me.handle : me.peer, writer ? me.peer : me.handle);
    assert(len > 0 && (size_t)len < sizeof(addr.sun_path));
    const struct sockaddr *sa = (const struct sockaddr *)&addr;
    if (writer) {
        for (int i = 0; i < 500; ++i) {
            int s = socket(AF_UNIX, SOCK_STREAM, 0);
            assert(s >= 0);
            if (connect(s, sa, sizeof(addr)) == 0) {
                exchange(s, me);
                close(s);
                return 0;
            }
            assert(errno == ENOENT || errno == ECONNREFUSED);
            close(s);
            usleep(2000);
        }
        return 1;
    }
    // The test uses one private directory per pipeline. The kernel releases
    // this lock on SIGKILL. Only its owner may remove a stale endpoint.
    int guard = open("guard", O_CREAT | O_RDWR | O_NOFOLLOW, 0600);
    assert(guard >= 0 && flock(guard, LOCK_EX | LOCK_NB) == 0);
    struct stat st;
    if (lstat(addr.sun_path, &st) == 0) {
        assert(S_ISSOCK(st.st_mode) && st.st_uid == geteuid());
        int probe = socket(AF_UNIX, SOCK_STREAM, 0);
        assert(probe >= 0 && connect(probe, sa, sizeof(addr)) == -1 && errno == ECONNREFUSED);
        close(probe);
        assert(unlink(addr.sun_path) == 0);
        fprintf(stderr, "reclaimed_stale_socket=1\n");
    } else {
        assert(errno == ENOENT);
    }
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    assert(s >= 0 && bind(s, sa, sizeof(addr)) == 0);
    assert(listen(s, 1) == 0);
    if (!strcmp(argv[1], "crash"))
        kill(getpid(), SIGKILL);
    int c = accept(s, NULL, NULL);
    assert(c >= 0);
    assert(unlink(addr.sun_path) == 0);
    exchange(c, me);
    close(c);
    close(s);
    close(guard);
    return 0;
}
