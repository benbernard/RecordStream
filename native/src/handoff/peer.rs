//! Discovery is advisory. The only protocol bytes are on the Unix socket.
use super::progress::Progress;
use std::{
    fs,
    io::{self, Read, Write},
    mem,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        linux::net::SocketAddrExt,
        unix::{
            fs::{FileTypeExt, MetadataExt},
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    time::Duration,
};

const VERSION: &[u8] = b"recs-row-v1";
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

    fn name(&self) -> String {
        #[cfg(feature = "handoff-bench")]
        if std::env::var_os("RECS_BENCH_RING").is_some() {
            if std::env::var("RECS_BENCH_RING").as_deref() == Ok("auto") {
                return format!("recs-auto-{}-{}-{}", self.uid, self.dev, self.ino);
            }
            return format!("recs-ring-{}-{}-{}", self.uid, self.dev, self.ino);
        }
        format!(
            "recs-v1-{}-{}-{}-{}",
            self.uid,
            self.dev,
            self.ino,
            u8::from(*crate::value::PURE) + u8::from(*crate::value::JSON_XS)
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
        has_direction(&path, other)?;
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
        Some(cred.pid)
    }

    fn connect(&self) -> Option<UnixStream> {
        // A full listen queue must not block an unrelated stdout writer.
        // SAFETY: initialized sockaddr_un with a bounded, abstract sun_path.
        let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
        addr.sun_family = libc::AF_UNIX as _;
        let name = self.name();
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

fn expect(socket: &mut UnixStream, bytes: &[u8]) -> Option<()> {
    let mut buf = [0; VERSION.len()];
    let part = buf.get_mut(..bytes.len())?;
    socket.read_exact(part).ok()?;
    (part == bytes).then_some(())
}

fn committed(socket: UnixStream) -> Option<UnixStream> {
    // No timeout after commit. A slow consumer exerts normal backpressure.
    socket.set_read_timeout(None).ok()?;
    socket.set_write_timeout(None).ok()?;
    Some(socket)
}

pub(super) fn ready(file: bool) -> bool {
    if Pipe::get(1).is_none() {
        return false;
    }
    if file {
        return true;
    }
    // No data is consumed on a missed negotiation. Wait until the first
    // input can actually be processed, including a delayed upstream exec.
    let mut input = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll has exclusive access to one live entry.
    unsafe { libc::poll(&mut input, 1, -1) == 1 && input.revents & libc::POLLIN != 0 }
}

pub(super) fn writer() -> Option<(UnixStream, Progress<false>)> {
    let pipe = Pipe::get(1)?;
    let mut s = pipe.connect().or_else(|| {
        // Give a concurrently exec'ing neighbour one bounded chance.
        std::thread::sleep(Duration::from_millis(2));
        pipe.connect()
    })?;
    let pid = pipe.verify(&s, 0)?;
    s.write_all(VERSION).ok()?;
    expect(&mut s, b"R")?;
    let mut fd = [0; 4];
    s.read_exact(&mut fd).ok()?;
    let progress = Progress::attach(pid, i32::from_le_bytes(fd))?;
    s.write_all(b"C").ok()?;
    expect(&mut s, b"C")?;
    Some((committed(s)?, progress))
}

pub(super) fn reader() -> Option<(UnixStream, Progress<true>)> {
    let pipe = Pipe::get(0)?;
    let addr = SocketAddr::from_abstract_name(pipe.name().as_bytes()).ok()?;
    let listener = UnixListener::bind_addr(&addr).ok()?;
    listener.set_nonblocking(true).ok()?;
    let mut fds = [0, listener.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: poll has exclusive access to both initialized pollfd entries.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return None;
        }
        // The original pipe always wins, including EOF. Never switch late.
        if fds[0].revents != 0 {
            return None;
        }
        let (mut s, _) = listener.accept().ok()?;
        pipe.verify(&s, 1)?;
        expect(&mut s, VERSION)?;
        let (progress, file) = Progress::create()?;
        s.write_all(b"R").ok()?;
        s.write_all(&file.as_raw_fd().to_le_bytes()).ok()?;
        expect(&mut s, b"C")?;
        s.write_all(b"C").ok()?;
        return Some((committed(s)?, progress));
    }
}

// Another process can inherit the write end and produce ordinary JSON
// even after commitment. Retire the socket at the next frame boundary.
// The cursor lets the connected writer retry any in-flight frame on stdout.
pub(super) fn socket_ready(stream: &UnixStream) -> bool {
    let mut fds = [0, stream.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: poll has exclusive access to these initialized entries.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } >= 0 {
            if fds[0].revents & libc::POLLIN != 0 {
                super::trace("stdin=json reason=pipe-data");
                return false;
            }
            return true;
        }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return false;
        }
    }
}
