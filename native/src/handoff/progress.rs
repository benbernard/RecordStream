//! A single shared counter, no record data. The reader publishes a row's
//! delivery just before returning it. A socket hangup can then recover the
//! unconsumed suffix even on SIGKILL. Only the reader can write the counter.
use std::{
    fs::{self, File, OpenOptions},
    mem::size_of,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::OpenOptionsExt,
    },
    sync::atomic::{AtomicU32, Ordering},
};

const SIZE: usize = size_of::<AtomicU32>();
const SEALS: i32 =
    libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL | libc::F_SEAL_FUTURE_WRITE;
pub(super) struct Progress<const OWNER: bool>(*mut AtomicU32);
impl Progress<true> {
    pub fn create() -> Option<(Self, File)> {
        // SAFETY: the constant name is NUL terminated. Take sole ownership
        // of a successful return and keep the file live through negotiation.
        let fd = unsafe {
            libc::memfd_create(
                c"recs-progress".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return None;
        }
        let f = unsafe { File::from_raw_fd(fd) };
        f.set_len(SIZE as u64).ok()?;
        let page = Self::map(&f)?;
        // SAFETY: F_ADD_SEALS takes one integer mask. The current writable
        // mapping remains valid, but no other writable mappings can be made.
        if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, SEALS) } != 0 {
            return None;
        }
        Some((page, f))
    }
}
impl Progress<false> {
    pub fn attach(pid: libc::pid_t, fd: i32) -> Option<Self> {
        let path = format!("/proc/{pid}/fd/{fd}");
        if fs::read_link(&path).ok()?.to_str()? != "/memfd:recs-progress (deleted)" {
            return None;
        }
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(path)
            .ok()?;
        // SAFETY: F_GET_SEALS takes no extra argument. Verify the seals
        // before checking length so an authenticated peer cannot shrink it.
        let seals = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GET_SEALS) };
        if seals < 0 || seals & SEALS != SEALS || f.metadata().ok()?.len() != SIZE as u64 {
            return None;
        }
        Self::map(&f)
    }
}
impl<const OWNER: bool> Progress<OWNER> {
    fn map(file: &File) -> Option<Self> {
        let prot = if OWNER {
            libc::PROT_READ | libc::PROT_WRITE
        } else {
            libc::PROT_READ
        };
        // SAFETY: both callers establish a fixed size before publishing the
        // mapping. mmap returns page-aligned storage. Zero is a valid AtomicU32.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SIZE,
                prot,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        (ptr != libc::MAP_FAILED && !ptr.is_null()).then(|| Self(ptr.cast()))
    }
    pub fn count(&self) -> u32 {
        // SAFETY: the mapping is live, aligned, and accessed only atomically.
        unsafe { &*self.0 }.load(Ordering::Acquire)
    }
}
impl Progress<true> {
    pub fn received(&mut self) {
        // SAFETY: called exclusively by the owner of the writable mapping.
        let counter = unsafe { &*self.0 };
        counter.store(
            counter.load(Ordering::Relaxed).wrapping_add(1),
            Ordering::Release,
        );
    }
}
impl<const OWNER: bool> Drop for Progress<OWNER> {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of this process's mapping.
        unsafe {
            libc::munmap(self.0.cast(), SIZE);
        }
    }
}
