//! Darwin exposes two reciprocal pipe handles and a kernel flag for
//! shared file descriptions. Use both in addition to peer credentials.
use std::{
    fs::{self, File},
    io::IsTerminal,
    mem,
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::PathBuf,
    time::Duration,
};

fn identity(pid: i32, fd: i32) -> Option<(u64, u64)> {
    // Darwin sys/proc_info.h, PROC_PIDFDPIPEINFO = 6. The 64-bit ABI
    // starts with proc_fileinfo followed by pipe_info (vinfo_stat, two
    // handles, two ints). Reject a changed layout or shared description.
    let mut data = [0u64; 23];
    let size = mem::size_of_val(&data) as i32;
    // SAFETY: aligned initialized storage of the advertised size.
    let n = unsafe { libc::proc_pidfdinfo(pid, fd, 6, data.as_mut_ptr().cast(), size) };
    if n != size || data[0] >> 32 & 1 != 0 || data[0] & 3 != if fd == 1 { 2 } else { 1 } {
        return None;
    }
    let (a, b) = (data[20], data[21]);
    if a == 0 || b == 0 || a == b {
        return None;
    }
    Some(if fd == 1 { (a, b) } else { (b, a) })
}

fn executable(buf: &[u8], n: usize) -> Option<String> {
    let path = std::str::from_utf8(buf.get(..n)?).ok()?;
    path.starts_with('/').then(|| path.to_owned())
}

#[test]
fn missing_or_truncated_process_paths_decline_discovery() {
    assert!(executable(b"", 0).is_none());
    assert!(executable(b"/abc", 5).is_none());
    assert!(executable(b"abc", 3).is_none());
    assert_eq!(executable(b"/abc", 4).as_deref(), Some("/abc"));
}

fn process(pid: i32) -> Option<(i32, String)> {
    // SAFETY: initialized BSD metadata and path buffers are valid for
    // exactly the lengths supplied to libproc.
    unsafe {
        let mut info: libc::proc_bsdinfo = mem::zeroed();
        let len = mem::size_of_val(&info) as i32;
        if libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), len) != len {
            return None;
        }
        let mut buf = [0u8; 4096];
        let n = libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as _) as usize;
        Some((info.pbi_ppid as i32, executable(&buf, n)?))
    }
}

pub(super) fn eligible() -> bool {
    // SAFETY: getters have no preconditions and getrlimit fills a live struct.
    unsafe {
        let mut limit: libc::rlimit = mem::zeroed();
        libc::getuid() == libc::geteuid()
            && libc::getgid() == libc::getegid()
            && libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) == 0
            && limit.rlim_cur == libc::RLIM_INFINITY
            && process(libc::getppid()).is_some_and(|(_, path)| {
                matches!(path.as_str(), "/bin/bash" | "/bin/zsh" | "/bin/sh")
            })
    }
}

fn name(fd: i32) -> Option<PathBuf> {
    // SAFETY: geteuid is infallible.
    let uid = unsafe { libc::geteuid() };
    let (a, b) = identity(std::process::id() as i32, fd)?;
    let dir = PathBuf::from(format!("/tmp/recs-pipe-{uid}"));
    let _ = fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = dir.symlink_metadata().ok()?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 {
        return None;
    }
    Some(dir.join(format!(
        "{a:x}-{b:x}-{}{}",
        *crate::value::PURE as u8,
        *crate::value::JSON_XS as u8
    )))
}

fn verify(s: UnixStream, fd: i32) -> Option<UnixStream> {
    let mut pid = 0i32;
    let mut len = mem::size_of_val(&pid) as libc::socklen_t;
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: caller owns the socket and all live output buffers.
    unsafe {
        if libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) != 0
            || uid != libc::geteuid()
            || libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut len,
            ) != 0
            || len != 4
            || pid <= 0
        {
            return None;
        }
    }
    let me = std::process::id() as i32;
    if process(me)? != process(pid)? || identity(me, fd)? != identity(pid, 1 - fd)? {
        return None;
    }
    s.set_nonblocking(false).ok()?;
    let limit = Some(Duration::from_millis(500));
    s.set_read_timeout(limit).ok()?;
    s.set_write_timeout(limit).ok()?;
    Some(s)
}

pub(super) fn incoming() -> Option<UnixStream> {
    let path = name(0)?;
    let listener = UnixListener::bind(&path).ok()?;
    let accepted = (|| {
        listener.set_nonblocking(true).ok()?;
        let mut fds = [0, listener.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: both entries are initialized and live through poll.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, 200) } <= 0 || fds[0].revents != 0 {
            return None;
        }
        verify(listener.accept().ok()?.0, 0)
    })();
    let _ = fs::remove_file(path);
    accepted
}

pub(super) fn outgoing() -> Option<UnixStream> {
    for ms in [0, 1, 2, 4, 8, 16, 32] {
        std::thread::sleep(Duration::from_millis(ms));
        if let Some(path) = name(1) {
            use rustix::net::{connect, socket, AddressFamily, SocketAddrUnix, SocketType};
            let fd = socket(AddressFamily::UNIX, SocketType::STREAM, None).ok()?;
            let s = UnixStream::from(fd);
            s.set_nonblocking(true).ok()?;
            if connect(&s, &SocketAddrUnix::new(path).ok()?).is_ok() {
                return verify(s, 1);
            }
        }
    }
    None
}
pub(super) fn sink() -> bool {
    let Ok(m) = fs::metadata("/dev/fd/1") else {
        return false;
    };
    m.is_file()
        || (m.file_type().is_char_device()
            && (std::io::stdout().is_terminal()
                || fs::metadata("/dev/null").is_ok_and(|null| m.rdev() == null.rdev())))
}
pub(super) fn create() -> Option<File> {
    tempfile::tempfile().ok()
}
pub(super) fn valid(f: &File) -> bool {
    f.metadata().is_ok_and(|m| m.is_file() && m.nlink() == 0)
}
pub(super) fn seal(f: &File) -> Option<()> {
    valid(f).then_some(())
}
pub(super) fn reserve(f: &File) -> Option<()> {
    let m = fs::metadata("/dev/fd/1").ok()?;
    if !m.is_file() {
        return Some(());
    }
    let stdout = std::io::stdout();
    if m.len() != 0
        || rustix::fs::tell(&stdout).ok()? != 0
        || rustix::fs::fcntl_getfl(&stdout)
            .ok()?
            .intersects(rustix::fs::OFlags::APPEND | rustix::fs::OFlags::NONBLOCK)
    {
        return None;
    }
    let n = f.metadata().ok()?.len();
    if n > 0 {
        // SAFETY: fstore_t fields are initialized for the duration of the call.
        unsafe {
            let mut req: libc::fstore_t = mem::zeroed();
            req.fst_flags = libc::F_ALLOCATEALL;
            req.fst_posmode = libc::F_PEOFPOSMODE;
            req.fst_length = n as _;
            if libc::fcntl(1, libc::F_PREALLOCATE, &mut req) != 0 {
                return None;
            }
        }
    }
    Some(())
}
