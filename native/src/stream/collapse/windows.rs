//! The file index is a hint. Only a fresh connection attribute on the
//! original pipe can disclose the rendezvous name to its other end.
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    mem,
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::{
        Foundation::{NtQueryObject, ObjectBasicInformation},
        Storage::FileSystem::{
            FileInternalInformation, NtFsControlFile, NtQueryInformationFile,
            FILE_INTERNAL_INFORMATION, FSCTL_PIPE_GET_CONNECTION_ATTRIBUTE,
            FSCTL_PIPE_SET_CONNECTION_ATTRIBUTE,
        },
    },
    Win32::{
        Foundation::*,
        Security::{
            Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG},
            EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
        },
        Storage::FileSystem::*,
        System::{
            Memory::*, Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*,
            WindowsProgramming::PUBLIC_OBJECT_BASIC_INFORMATION, IO::IO_STATUS_BLOCK,
        },
    },
};
const LIMIT: Duration = Duration::from_millis(500);
const ATTR: &[u8] = b"recs-collapse-v1\0";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn nonce() -> Option<[u8; 16]> {
    let mut buf = [0; 16];
    // SAFETY: buf is writable for exactly 16 bytes.
    (unsafe {
        BCryptGenRandom(
            null_mut(),
            buf.as_mut_ptr(),
            16,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } == 0)
        .then_some(buf)
}
// SAFETY: only call with the result of an API transferring a fresh handle.
unsafe fn take(h: HANDLE) -> Option<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return None;
    }
    Some(unsafe { OwnedHandle::from_raw_handle(h) })
}
pub(super) fn eligible() -> bool {
    // STARTUPINFO can name the same handle for two streams without
    // increasing the object handle count. Do not bypass a shared pipe.
    let err = io::stderr().as_raw_handle();
    err != io::stdout().as_raw_handle() && err != io::stdin().as_raw_handle()
}
pub(super) fn input() -> Option<Option<File>> {
    let stdin = io::stdin();
    // SAFETY: the standard handle is borrowed only for this query.
    match unsafe { GetFileType(stdin.as_raw_handle()) } {
        FILE_TYPE_PIPE => Some(None),
        FILE_TYPE_DISK => Some(Some(File::from(
            stdin.as_handle().try_clone_to_owned().ok()?,
        ))),
        _ => None,
    }
}
pub(super) fn independent(f: &File) -> Option<File> {
    // SAFETY: ReOpenFile returns a fresh description with its own cursor.
    unsafe {
        take(ReOpenFile(
            f.as_raw_handle(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            0,
        ))
        .map(File::from)
    }
}
pub(super) fn sink() -> bool {
    // SAFETY: borrowing a live standard handle.
    unsafe { GetFileType(io::stdout().as_raw_handle()) == FILE_TYPE_DISK }
}
pub(super) fn create() -> Option<File> {
    tempfile::tempfile().ok()
}

pub(super) fn reserve(output: &Output) -> Option<()> {
    let mut out = File::from(io::stdout().as_handle().try_clone_to_owned().ok()?);
    if out.metadata().ok()?.len() != 0 || out.stream_position().ok()? != 0 {
        return None;
    }
    if output.size == 0 {
        return Some(());
    }
    let req = FILE_ALLOCATION_INFO {
        AllocationSize: output.size as i64,
    };
    // SAFETY: this does not change EOF, just the allocation size.
    (unsafe {
        SetFileInformationByHandle(
            out.as_raw_handle(),
            FileAllocationInfo,
            (&raw const req).cast(),
            mem::size_of_val(&req) as u32,
        )
    } != 0)
        .then_some(())
}

// Check the kernel handle count for both endpoints. In particular cmd
// can leave copies of an intermediate read handle in later children.
fn index(h: HANDLE, server: bool) -> Option<i64> {
    // SAFETY: all the synchronous query buffers are sized for the named
    // information classes. No handle is consumed by these queries.
    unsafe {
        let mut flags = 0;
        let mut instances = 0;
        if GetFileType(h) != FILE_TYPE_PIPE
            || GetNamedPipeInfo(h, &mut flags, null_mut(), null_mut(), &mut instances) == 0
            || (flags & PIPE_SERVER_END != 0) != server
            || instances != 1
        {
            return None;
        }
        let mut info: PUBLIC_OBJECT_BASIC_INFORMATION = mem::zeroed();
        if NtQueryObject(
            h,
            ObjectBasicInformation,
            (&raw mut info).cast(),
            mem::size_of_val(&info) as _,
            null_mut(),
        ) != 0
            || info.HandleCount != 1
        {
            return None;
        }
        let mut status: IO_STATUS_BLOCK = mem::zeroed();
        let mut id: FILE_INTERNAL_INFORMATION = mem::zeroed();
        let rc = NtQueryInformationFile(
            h,
            &mut status,
            (&raw mut id).cast(),
            mem::size_of_val(&id) as _,
            FileInternalInformation,
        );
        if rc == STATUS_PENDING {
            WaitForSingleObject(h, INFINITE);
        }
        if rc != 0 || id.IndexNumber == 0 {
            return None;
        }
        Some(id.IndexNumber)
    }
}
fn attribute(h: HANDLE, set: Option<[u8; 16]>) -> Result<[u8; 16], i32> {
    let mut key = ATTR.to_vec();
    if let Some(data) = set {
        key.extend_from_slice(&data)
    }
    let op = if set.is_some() {
        FSCTL_PIPE_SET_CONNECTION_ATTRIBUTE
    } else {
        FSCTL_PIPE_GET_CONNECTION_ATTRIBUTE
    };
    let mut data = [0; 16];
    // SAFETY: the buffers and status block remain live until completion.
    unsafe {
        let event = take(CreateEventW(null(), 1, 0, null())).ok_or(-1)?;
        let mut status: IO_STATUS_BLOCK = mem::zeroed();
        let mut rc = NtFsControlFile(
            h,
            event.as_raw_handle(),
            None,
            null(),
            &mut status,
            op,
            key.as_ptr().cast(),
            key.len() as _,
            data.as_mut_ptr().cast(),
            16,
        );
        if rc == STATUS_PENDING {
            WaitForSingleObject(event.as_raw_handle(), INFINITE);
            rc = status.Anonymous.Status;
        }
        if rc != 0 || (set.is_none() && status.Information != 16) {
            return Err(rc);
        }
    }
    Ok(data)
}

fn name(id: i64, token: [u8; 16]) -> Vec<u16> {
    wide(&format!(
        r"\\.\pipe\recs-{id:x}-{:x}-{}{}",
        u128::from_le_bytes(token),
        *crate::value::PURE as u8,
        *crate::value::JSON_XS as u8
    ))
}
fn process(pid: u32, user: &mut [usize; 128]) -> Option<(u32, Vec<u16>)> {
    // SAFETY: the process and token handles are owned for the duration of
    // the queries. The suitably aligned caller buffer retains the SID.
    unsafe {
        let mut session = 0;
        if ProcessIdToSessionId(pid, &mut session) == 0 {
            return None;
        }
        let proc = take(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid))?;
        let mut path = vec![0; 32768];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(proc.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) == 0
            || len == 0
        {
            return None;
        }
        path.truncate(len as usize);
        let mut token = null_mut();
        if OpenProcessToken(proc.as_raw_handle(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = take(token)?;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            mem::size_of_val(user) as _,
            &mut len,
        ) == 0
        {
            return None;
        }
        Some((session, path))
    }
}
fn verify(pipe: OwnedHandle, server: bool) -> Option<Channel> {
    let mut pid = 0;
    let query = if server {
        GetNamedPipeClientProcessId
    } else {
        GetNamedPipeServerProcessId
    };
    // SAFETY: pid is a live output and both TOKEN_USER buffers stay put.
    unsafe {
        if query(pipe.as_raw_handle(), &mut pid) == 0 || pid == 0 {
            return None;
        }
        let mut me = [0usize; 128];
        let mut peer = [0usize; 128];
        if process(pid, &mut peer)? != process(std::process::id(), &mut me)?
            || EqualSid(
                (*peer.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                (*me.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            ) == 0
        {
            return None;
        }
    }
    Some(Channel {
        file: File::from(pipe),
        timeout: Some(LIMIT),
    })
}

pub(super) fn incoming() -> Option<Channel> {
    let stdin = io::stdin();
    let h = stdin.as_raw_handle();
    let id = index(h, true)?;
    if attribute(h, None) != Err(STATUS_NOT_FOUND) {
        return None;
    }
    let token = nonce()?;
    let path = name(id, token);
    // SAFETY: the first local instance owns its name before publishing it.
    let pipe = unsafe {
        take(CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            null(),
        ))?
    };
    attribute(h, Some(token)).ok()?;
    let start = Instant::now();
    while start.elapsed() < LIMIT {
        // SAFETY: the server is synchronous and in nonblocking mode.
        if unsafe {
            ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) != 0
                || GetLastError() == ERROR_PIPE_CONNECTED
        } {
            if index(h, true)? != id || crate::parallel::readiness(&stdin)()? {
                return None;
            }
            return verify(pipe, true);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

pub(super) fn outgoing() -> Option<Channel> {
    let stdout = io::stdout();
    let h = stdout.as_raw_handle();
    let id = index(h, false)?;
    for ms in [0, 1, 2, 4, 8, 16, 32, 64] {
        std::thread::sleep(Duration::from_millis(ms));
        match attribute(h, None) {
            Err(STATUS_NOT_FOUND) => continue,
            Err(_) => return None,
            Ok(token) => {
                let path = name(id, token);
                // SAFETY: NUL-terminated local pipe name, anonymous QoS,
                // no inherited handles and no outstanding asynchronous IO.
                unsafe {
                    let pipe = take(CreateFileW(
                        path.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        null(),
                        OPEN_EXISTING,
                        SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                        null_mut(),
                    ))?;
                    if SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_NOWAIT, null(), null())
                        == 0
                        || index(h, false)? != id
                    {
                        return None;
                    }
                    return verify(pipe, false);
                }
            }
        }
    }
    None
}

pub(super) struct Channel {
    file: File,
    timeout: Option<Duration>,
}
impl Channel {
    pub(super) fn set_read_timeout(&mut self, d: Option<Duration>) -> io::Result<()> {
        self.timeout = d;
        Ok(())
    }
}
impl Read for Channel {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let start = Instant::now();
        loop {
            let mut n = 0;
            // SAFETY: PeekNamedPipe only writes the available byte count.
            if unsafe {
                PeekNamedPipe(
                    self.file.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut n,
                    null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            if n > 0 || b.is_empty() {
                return self.file.read(b);
            }
            if self.timeout.is_some_and(|limit| start.elapsed() > limit) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
impl Write for Channel {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.file.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) struct Output {
    size: usize,
    name: [u8; 16],
    _mapping: Option<OwnedHandle>,
    _backing: Option<File>,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}
fn mapping_name(id: [u8; 16]) -> Vec<u16> {
    wide(&format!(r"Local\recs-{:x}", u128::from_le_bytes(id)))
}
impl Output {
    fn empty() -> Self {
        Self {
            size: 0,
            name: [0; 16],
            _mapping: None,
            _backing: None,
            view: MEMORY_MAPPED_VIEW_ADDRESS { Value: null_mut() },
        }
    }
    pub(super) fn publish(file: File) -> Option<Self> {
        let size = file.metadata().ok()?.len() as usize;
        if size == 0 {
            return Some(Self::empty());
        }
        let name = nonce()?;
        // SAFETY: the completed temporary file backs the read-only mapping.
        let mapping = unsafe {
            let h = take(CreateFileMappingW(
                file.as_raw_handle(),
                null(),
                PAGE_READONLY,
                0,
                0,
                mapping_name(name).as_ptr(),
            ))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return None;
            }
            h
        };
        Some(Self {
            size,
            name,
            _mapping: Some(mapping),
            _backing: Some(file),
            ..Self::empty()
        })
    }
    pub(super) fn emit(&self, out: &mut impl Write) -> io::Result<()> {
        if self.size == 0 {
            return Ok(());
        }
        assert!(!self.view.Value.is_null());
        // SAFETY: the receiver maps exactly size bytes read-only. The only
        // writable file handle is retained unchanged until all readers finish.
        out.write_all(unsafe { std::slice::from_raw_parts(self.view.Value.cast(), self.size) })
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if !self.view.Value.is_null() {
            // SAFETY: a successful MapViewOfFile has one owner.
            unsafe {
                UnmapViewOfFile(self.view);
            }
        }
    }
}
pub(super) fn send(s: &mut Channel, f: &Output, passed: usize) -> Option<()> {
    s.write_all(&[passed as u8]).ok()?;
    s.write_all(&(f.size as u32).to_le_bytes()).ok()?;
    s.write_all(&f.name).ok()
}
pub(super) fn receive(s: &mut Channel) -> Option<(Output, usize)> {
    let mut data = [0; 21];
    s.read_exact(&mut data).ok()?;
    let passed = data[0] as usize;
    let size = u32::from_le_bytes(data[1..5].try_into().ok()?) as usize;
    if size == 0 {
        return Some((Output::empty(), passed));
    }
    if size > super::MAX_BYTES as usize {
        return None;
    }
    let name = data[5..].try_into().ok()?;
    // SAFETY: map only the checked range and hold the mapping through use.
    unsafe {
        let mapping = take(OpenFileMappingW(
            FILE_MAP_READ,
            0,
            mapping_name(name).as_ptr(),
        ))?;
        let view = MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_READ, 0, 0, size);
        if view.Value.is_null() {
            return None;
        }
        Some((
            Output {
                size,
                name,
                _mapping: Some(mapping),
                _backing: None,
                view,
            },
            passed,
        ))
    }
}
