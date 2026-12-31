"""Linux IPC experiments. All peers, descriptors and fixture bytes are private to this test."""
import csv
import fcntl
import json
import mmap
import os
import select
import socket
import struct
import sys
import time
import zlib

SLOTS = 4
SHAPE = b"id:u32,team:u8,value:u16,text:bytes\n"
ROWS = [(i, i % 16, i * 37 % 100, ("GET /orders/%d/東京" % i).encode()) for i in range(2048)]
JSON = b"".join((json.dumps(dict(id=i, team=t, value=v, text=x.decode()),
                             ensure_ascii=False, separators=(",", ":")) + "\n").encode()
                for i, t, v, x in ROWS)
BINARY = b"".join(struct.pack("<IBHH", i, t, v, len(x)) + x for i, t, v, x in ROWS)
COUNT = 1024


def name(fd):
    st = os.fstat(fd)
    return f"\0recs-bench-{st.st_dev}-{st.st_ino}-{os.getuid()}"


def verify(sock, pid):
    cred = sock.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
    assert struct.unpack("3i", cred)[:2] == (pid, os.getuid())


def write(fd, block):
    remaining = memoryview(block)
    while remaining:
        remaining = remaining[os.write(fd, remaining):]


def reader(mode, rd, parent, ready):
    if mode in ("socket", "ring"):
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(name(rd))
            listener.listen(1)
            write(ready, b"R")
            s, _ = listener.accept()
        verify(s, parent)
        # Compare the actual open pipe objects, not just a supplied address.
        socket.send_fds(s, [b"1"], [rd])
        if mode == "ring":
            ver, fds, _, _ = socket.recv_fds(s, 1, 2)
            assert ver == b"1" and len(fds) == 2
            ring = mmap.mmap(fds[0], 0, access=mmap.ACCESS_READ)
        else:
            rd = s.fileno()
    else:
        write(ready, b"R")
    digest = size = 0
    if mode == "ring":
        while os.read(rd, 1):
            start = (size % SLOTS) * len(BINARY)
            digest = zlib.crc32(memoryview(ring)[start:start + len(BINARY)], digest)
            os.eventfd_write(fds[1], 1)
            size += 1
        assert size == COUNT
    else:
        while block := os.read(rd, 256 * 1024):
            digest = zlib.crc32(block, digest)
            size += len(block)
        assert size > 0
    return digest


def trial(mode):
    block = JSON if mode in ("json", "large", "hello") else BINARY
    prefix = {"hello": b'{"_recs":1,"shape":"id,team,value,text"}\n',
              "binary": SHAPE, "socket": SHAPE}.get(mode, b"")
    digest = zlib.crc32(prefix)
    for _ in range(COUNT):
        digest = zlib.crc32(block, digest)
    rd, wr = os.pipe()
    ready, notify = os.pipe()
    assert name(rd) == name(wr)
    if mode == "large":
        fcntl.fcntl(wr, fcntl.F_SETPIPE_SZ, 1048576)
    then = time.perf_counter()
    cpu = time.process_time()
    parent = os.getpid()
    child = os.fork()
    if not child:
        os.close(wr)
        os.close(ready)
        actual = reader(mode, rd, parent, notify)
        os._exit(int(actual != digest))
    os.close(rd)
    os.close(notify)
    assert os.read(ready, 1) == b"R"
    os.close(ready)
    start = time.perf_counter_ns()
    if mode in ("socket", "ring"):
        s = socket.socket(socket.AF_UNIX)
        s.connect(name(wr))
        verify(s, child)
        ver, rights, _, _ = socket.recv_fds(s, 1, 1)
        assert ver == b"1" and len(rights) == 1
        peer = rights[0]
        assert name(peer) == name(wr)
        assert fcntl.fcntl(peer, fcntl.F_GETFL) & os.O_ACCMODE == os.O_RDONLY
        os.close(peer)
        if mode == "ring":
            fd = os.memfd_create("recs-bench")
            os.ftruncate(fd, SLOTS * len(block))
            ring = mmap.mmap(fd, 0)
            credit = os.eventfd(SLOTS, os.EFD_SEMAPHORE)
            socket.send_fds(s, [b"1"], [fd, credit])
    setup = time.perf_counter_ns() - start
    if mode == "ring":
        for i in range(COUNT):
            assert select.select([credit, s], [], [], 10)[0] == [credit]
            os.eventfd_read(credit)
            start = i % SLOTS * len(block)
            ring[start:start + len(block)] = block
            write(wr, b"R")
        ring.close()
        os.close(fd)
        os.close(credit)
    else:
        sink = s.fileno() if mode == "socket" else wr
        write(sink, prefix)
        for _ in range(COUNT):
            write(sink, block)
    os.close(wr)
    if mode in ("socket", "ring"):
        s.close()
    _, code, usage = os.wait4(child, 0)
    assert code == 0
    return (len(block) * COUNT + len(prefix), time.perf_counter() - then,
            time.process_time() - cpu + usage.ru_utime + usage.ru_stime, setup)


if __name__ == "__main__":
    w = csv.writer(sys.stdout)
    w.writerow(["mode", "run", "bytes", "wall", "cpu", "setup_ns"])
    for rep in range(5):
        for mode in ("json", "hello", "large", "binary", "socket", "ring")[::(-1 if rep % 2 else 1)]:
            w.writerow([mode, rep, *trial(mode)])
            sys.stdout.flush()
