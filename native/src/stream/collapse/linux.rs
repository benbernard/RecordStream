//! Discovery is advisory. The only protocol bytes are on the Unix socket.

use std::{
    fs, mem,
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, RawFd},
        linux::net::SocketAddrExt,
        unix::{
            fs::{FileTypeExt, MetadataExt},
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    time::Duration,
};

const LIMIT: Duration = Duration::from_millis(250);

struct Pipe {
    dev: u64,
    ino: u64,
    uid: u32,
}

fn has_direction(process: &str, fd: RawFd) -> Option<()> {
    let info = fs::read_to_string(format!("{process}/fdinfo/{fd}")).ok()?;
    let flags = info.lines().find_map(|line| line.strip_prefix("flags:"))?;
    let mode = i32::from_str_radix(flags.trim(), 8).ok()? & libc::O_ACCMODE;
    (mode
        == if fd == 0 {
            libc::O_RDONLY
        } else {
            libc::O_WRONLY
        })
    .then_some(())
}

impl Pipe {
    fn get(fd: RawFd) -> Option<Self> {
        let path = format!("/proc/self/fd/{fd}");
        let stat = fs::metadata(&path).ok()?;
        if !stat.file_type().is_fifo() || !fs::read_link(path).ok()?.to_str()?.starts_with("pipe:[")
        {
            return None;
        }
        has_direction("/proc/self", fd)?;
        // SAFETY: these functions take no arguments and cannot fail.
        let (uid, euid, gid, egid) = unsafe {
            (
                libc::getuid(),
                libc::geteuid(),
                libc::getgid(),
                libc::getegid(),
            )
        };
        if uid != euid || gid != egid || stat.uid() != uid {
            return None;
        }
        Some(Self {
            dev: stat.dev(),
            ino: stat.ino(),
            uid,
        })
    }

    fn name(&self, fast: bool) -> String {
        format!(
            "recs-collapse-{}-{}-{}-{}-{}",
            self.uid,
            self.dev,
            self.ino,
            u8::from(*crate::value::PURE),
            u8::from(*crate::value::JSON_XS)
                | (u8::from(*crate::value::LEGACY_XS) << 1)
                | (u8::from(fast) << 2)
        )
    }

    fn verify(&self, socket: &UnixStream, other: RawFd) -> Option<libc::pid_t> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = mem::size_of_val(&cred) as libc::socklen_t;
        // SAFETY: both output pointers refer to live objects of the supplied size.
        let rc = unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        if rc != 0
            || len as usize != mem::size_of_val(&cred)
            || cred.uid != self.uid
            || cred.pid <= 0
        {
            return None;
        }
        let path = format!("/proc/{}", cred.pid);
        // Reject subshells that may resume reading or writing the same
        // pipe after one participant exits.
        let status = fs::read_to_string(format!("{path}/status")).ok()?;
        let parent = status.lines().find_map(|l| l.strip_prefix("PPid:"))?;
        // SAFETY: getppid takes no arguments.
        if parent.trim().parse::<i32>().ok()? != unsafe { libc::getppid() } {
            return None;
        }
        has_direction(&path, other)?;
        for namespace in ["user", "pid", "mnt", "net"] {
            if fs::read_link(format!("{path}/ns/{namespace}")).ok()?
                != fs::read_link(format!("/proc/self/ns/{namespace}")).ok()?
            {
                return None;
            }
        }
        // One scan per link, before the reader answers the identity
        // challenge. The writer waits for the answer before reopening.
        if other == 1 {
            exclusive(self, parent.trim().parse().ok()?, cred.pid, other)?;
        }
        let exe = fs::metadata("/proc/self/exe").ok()?;
        let peer = fs::metadata(format!("{path}/exe")).ok()?;
        let fd = fs::metadata(format!("{path}/fd/{other}")).ok()?;
        if (exe.dev(), exe.ino()) != (peer.dev(), peer.ino())
            || (fd.dev(), fd.ino()) != (self.dev, self.ino)
        {
            return None;
        }
        socket.set_read_timeout(Some(LIMIT)).ok()?;
        socket.set_write_timeout(Some(LIMIT)).ok()?;
        proof(socket, other == 0)?;
        unshared(other == 0)?;
        Some(cred.pid)
    }

    fn connect(&self, fast: bool) -> Option<UnixStream> {
        // A full listen queue must not block an unrelated stdout writer.
        // SAFETY: initialized sockaddr_un with a bounded, abstract sun_path.
        let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
        addr.sun_family = libc::AF_UNIX as _;
        let name = self.name(fast);
        for (dst, byte) in addr
            .sun_path
            .get_mut(1..=name.len())?
            .iter_mut()
            .zip(name.bytes())
        {
            *dst = byte as _;
        }
        let len = mem::offset_of!(libc::sockaddr_un, sun_path) + 1 + name.len();
        // SAFETY: socket returns a new owned fd on success. Transfer it exactly once.
        let fd = unsafe {
            libc::socket(
                libc::AF_UNIX,
                libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                0,
            )
        };
        if fd < 0 {
            return None;
        }
        let stream = unsafe { UnixStream::from_raw_fd(fd) };
        // SAFETY: addr is live for the call and len fits within it.
        if unsafe { libc::connect(fd, (&raw const addr).cast(), len as _) } != 0 {
            return None;
        }
        stream.set_nonblocking(false).ok()?;
        Some(stream)
    }
}

pub(super) fn pipe_output() -> bool {
    Pipe::get(1).is_some()
}

// An already execed, different sibling reading this link cannot
// implement our protocol. This hint can only skip a connection.
fn foreign_reader(pipe: &Pipe) -> Option<bool> {
    // SAFETY: getppid has no preconditions.
    let parent = unsafe { libc::getppid() };
    let children = fs::read_to_string(format!("/proc/{parent}/task/{parent}/children")).ok()?;
    for pid in children.split_whitespace().rev() {
        let Ok(input) = fs::metadata(format!("/proc/{pid}/fd/0")) else {
            continue;
        };
        if (input.dev(), input.ino()) != (pipe.dev, pipe.ino) {
            continue;
        }
        let peer = fs::metadata(format!("/proc/{pid}/exe")).ok()?;
        for path in ["/proc/self/exe".to_owned(), format!("/proc/{parent}/exe")] {
            let exe = fs::metadata(path).ok()?;
            if (peer.dev(), peer.ino()) == (exe.dev(), exe.ino()) {
                return Some(false);
            }
        }
        return Some(true);
    }
    None
}

pub(super) fn outgoing(fast: bool) -> Option<UnixStream> {
    let pipe = Pipe::get(1)?;
    let start = std::time::Instant::now();
    loop {
        if let Some(s) = pipe.connect(fast) {
            pipe.verify(&s, 0)?;
            return Some(s);
        }
        if start.elapsed() >= Duration::from_millis(10) || foreign_reader(&pipe) == Some(true) {
            return None;
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

pub(super) fn incoming(fast: bool) -> Option<UnixStream> {
    let pipe = Pipe::get(0)?;
    let addr = SocketAddr::from_abstract_name(pipe.name(fast).as_bytes()).ok()?;
    let listener = UnixListener::bind_addr(&addr).ok()?;
    listener.set_nonblocking(true).ok()?;
    let mut fds = [0, listener.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    // SAFETY: both entries are initialized and live through poll.
    if unsafe { libc::poll(fds.as_mut_ptr(), 2, 15) } <= 0 || fds[0].revents != 0 {
        return None;
    }
    let (s, _) = listener.accept().ok()?;
    pipe.verify(&s, 1)?;
    Some(s)
}

use std::fs::File;
pub(super) fn sink() -> bool {
    let Ok(m) = fs::metadata("/proc/self/fd/1") else {
        return false;
    };
    if m.is_file() {
        use rustix::fs::{fcntl_get_seals, fcntl_getfl, OFlags, SealFlags};
        let out = std::io::stdout();
        let Ok(flags) = fcntl_getfl(&out) else {
            return false;
        };
        if flags.intersects(OFlags::DIRECT | OFlags::NONBLOCK | OFlags::PATH)
            || flags & OFlags::ACCMODE == OFlags::RDONLY
        {
            return false;
        }
        // A sealed memory file can be opened for writing and still
        // reject every write. Leave the kernel pipe between processes.
        return match fcntl_get_seals(&out) {
            Ok(seals) => seals.is_empty() || seals == SealFlags::SEAL,
            Err(rustix::io::Errno::INVAL) => true,
            Err(_) => false,
        };
    }
    m.file_type().is_char_device()
        && (std::io::IsTerminal::is_terminal(&std::io::stdout()) || m.rdev() == libc::makedev(1, 3))
}
pub(super) fn valid(f: &File) -> bool {
    use rustix::fs::{fcntl_getfl, OFlags};
    fcntl_getfl(f).is_ok_and(|flags| flags & OFlags::ACCMODE != OFlags::RDONLY)
        && f.metadata()
            .is_ok_and(|m| m.is_file() || m.file_type().is_fifo() || m.file_type().is_char_device())
}

// A programmatic launcher can retain an endpoint, feed a second writer
// later or pass it to another process. Restrict this optimization to
// ordinary foreground shell siblings with no parent copy of the pipe.
pub(super) fn eligible() -> bool {
    // SAFETY: getppid has no preconditions. getrlimit fills a live rlimit.
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let parent = unsafe { libc::getppid() };
    if unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) } != 0
        || limit.rlim_cur != libc::RLIM_INFINITY
    {
        return false;
    }
    let Ok(exe) = fs::metadata(format!("/proc/{parent}/exe")) else {
        return false;
    };
    ["/bin/bash", "/bin/dash", "/bin/zsh"].iter().any(|name| {
        fs::metadata(name).is_ok_and(|shell| (shell.dev(), shell.ino()) == (exe.dev(), exe.ino()))
    })
}

// Check the shell's process tree, including other pipeline members.
// A duplicated descriptor, forked reader or writer makes the candidate
// ambiguous. Unknown topology is never permission to bypass the pipe.
fn exclusive(pipe: &Pipe, root: i32, peer: i32, other: RawFd) -> Option<()> {
    // A reparented process can have opened /proc/self/fd/N instead of
    // using dup. This is a separate open file description, so epoll
    // alone cannot detect it. Include all processes born since the pipe
    // was created, even outside this shell's process tree. Use a margin
    // for the one-second resolution of the boot time.
    let created = fs::metadata(format!("/proc/self/fd/{}", 1 - other))
        .ok()?
        .ctime();
    let boot = fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|s| s.strip_prefix("btime "))?
        .parse::<i64>()
        .ok()?;
    // SAFETY: sysconf only queries the system clock tick frequency.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 || created <= boot {
        return None;
    }
    let mut matches = 0;
    for process in fs::read_dir("/proc").ok()? {
        let process = process.ok()?;
        let Ok(pid) = process.file_name().to_str()?.parse::<i32>() else {
            continue;
        };
        if pid != root && pid != peer && pid as u32 != std::process::id() {
            let stat = match fs::read_to_string(process.path().join("stat")) {
                Ok(stat) => stat,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                _ => return None,
            };
            let start = stat
                .rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(19)?
                .parse::<i64>()
                .ok()?;
            if boot + start / hz + 2 < created || process.metadata().ok()?.uid() != pipe.uid {
                continue;
            }
        }
        for entry in fs::read_dir(format!("/proc/{pid}/fd")).ok()? {
            let entry = entry.ok()?;
            let meta = match fs::metadata(entry.path()) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                _ => return None,
            };
            if (meta.dev(), meta.ino()) != (pipe.dev, pipe.ino) {
                continue;
            }
            let fd = entry.file_name().to_str()?.parse::<i32>().ok()?;
            if !(pid == peer && fd == other || pid as u32 == std::process::id() && fd == 1 - other)
            {
                return None;
            }
            matches += 1;
        }
    }
    // An extra writer may have already written and exited.
    if other == 1 && crate::parallel::readiness(&std::io::stdin())()? {
        return None;
    }
    (matches == 2).then_some(())
}

// The inode number is only a rendezvous hint. Test the *live kernel
// object* via a one-byte advisory OFD lock at a fresh offset. Pipe
// reads and writes ignore locks. No control byte enters the data path.
fn proof(mut channel: &UnixStream, writer: bool) -> Option<()> {
    use std::io::{Read, Write};
    let mut bytes = [0; 8];
    if writer {
        File::open("/dev/urandom")
            .ok()?
            .read_exact(&mut bytes)
            .ok()?;
    } else {
        channel.read_exact(&mut bytes).ok()?;
    }
    let start = i64::from_ne_bytes(bytes) & (i64::MAX >> 1);
    // SAFETY: zero initializes all fields of this integer-only C struct.
    let mut lock: libc::flock = unsafe { mem::zeroed() };
    lock.l_start = start;
    lock.l_len = 1;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_type = if writer { libc::F_WRLCK } else { libc::F_RDLCK } as _;
    if writer {
        // SAFETY: fcntl receives a live flock for each nonblocking call.
        if unsafe { libc::fcntl(1, libc::F_OFD_SETLK, &lock) } != 0 {
            return None;
        }
        let mut ack = [0];
        let result = channel
            .write_all(&bytes)
            .and_then(|_| channel.read_exact(&mut ack));
        lock.l_type = libc::F_UNLCK as _;
        if unsafe { libc::fcntl(1, libc::F_OFD_SETLK, &lock) } != 0 {
            return None;
        }
        result.ok()?;
        (ack == [1]).then_some(())
    } else {
        // SAFETY: GETLK fills the same live flock that supplied the query.
        if unsafe { libc::fcntl(0, libc::F_OFD_GETLK, &mut lock) } != 0
            || lock.l_type != libc::F_WRLCK as i16
            || lock.l_pid != -1
            || lock.l_start != start
            || lock.l_len != 1
        {
            return None;
        }
        channel.write_all(&[1]).ok()
    }
}

// A background grandchild may have been reparented before exec. Epoll
// removes a watch only on the *last* close of an open file description.
// Replace our descriptor with a new description of the very same pipe,
// keeping it open throughout (no EOF, no SIGPIPE, no bytes consumed).
// If the old watch survives, another holder inherited or duped this end.
// The new description also works for the normal JSON fallback.
fn unshared(writer: bool) -> Option<()> {
    use rustix::{
        event::epoll::{self, CreateFlags, EventData, EventFlags},
        fs::{fcntl_getfl, fcntl_setfl, open, Mode, OFlags},
        stdio::{dup2_stdin, dup2_stdout},
    };
    let poll = epoll::create(CreateFlags::CLOEXEC).ok()?;
    let flags = if writer {
        OFlags::WRONLY
    } else {
        OFlags::RDONLY
    };
    let path = if writer {
        "/proc/self/fd/1"
    } else {
        "/proc/self/fd/0"
    };
    let info = format!("/proc/self/fdinfo/{}", poll.as_raw_fd());
    let watched = || {
        Some(
            fs::read_to_string(&info)
                .ok()?
                .lines()
                .any(|line| line.starts_with("tfd:")),
        )
    };
    let add = |fd: std::os::fd::BorrowedFd<'_>| {
        if fcntl_getfl(fd)
            .ok()?
            .intersects(OFlags::NONBLOCK | OFlags::DIRECT | OFlags::ASYNC)
        {
            return None;
        }
        epoll::add(&poll, fd, EventData::new_u64(1), EventFlags::empty()).ok()
    };
    if writer {
        add(std::io::stdout().as_fd())?
    } else {
        add(std::io::stdin().as_fd())?
    }
    if !watched()? {
        return None;
    }
    let fresh = open(
        path,
        flags | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    fcntl_setfl(&fresh, flags).ok()?;
    if writer {
        dup2_stdout(fresh).ok()?
    } else {
        dup2_stdin(fresh).ok()?
    }
    (!watched()?).then_some(())
}
