//! The file index is a hint. Only a fresh connection attribute on the
//! original pipe can disclose the rendezvous name to its other end.
use std::{
    fs::File,
    io::{self, Read, Write},
    mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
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
            Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*,
            WindowsProgramming::PUBLIC_OBJECT_BASIC_INFORMATION, IO::IO_STATUS_BLOCK,
        },
    },
};
const LIMIT: Duration = Duration::from_millis(500);
const ATTR: &[u8] = b"recs-collapse-v2\0";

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
    // PowerShell's text adapters are separate readers and writers.
    // This is a negative hint only. It never authorizes a connection.
    let input = io::stdin().as_raw_handle();
    let output = io::stdout().as_raw_handle();
    let mut pid = 0;
    for (h, query) in [
        (
            input,
            GetNamedPipeServerProcessId as unsafe extern "system" fn(HANDLE, *mut u32) -> i32,
        ),
        (output, GetNamedPipeClientProcessId),
    ] {
        // SAFETY: the system query only writes pid.
        if unsafe { GetFileType(h) == FILE_TYPE_PIPE && query(h, &mut pid) != 0 } {
            if let Some((_, path)) = process(pid, &mut [0; 128]) {
                let path = String::from_utf16_lossy(&path).to_ascii_lowercase();
                if path.ends_with(r"\powershell.exe") || path.ends_with(r"\pwsh.exe") {
                    return false;
                }
            }
        }
    }
    let err = io::stderr().as_raw_handle();
    err != io::stdout().as_raw_handle() && err != io::stdin().as_raw_handle()
}
pub(super) fn sink() -> bool {
    // SAFETY: the standard handle stays live for this query.
    unsafe { GetFileType(io::stdout().as_raw_handle()) == FILE_TYPE_DISK }
}

pub(super) fn pipe_output() -> bool {
    // SAFETY: the standard handle stays live for this query.
    unsafe { GetFileType(io::stdout().as_raw_handle()) == FILE_TYPE_PIPE }
}

fn handles(h: HANDLE) -> Option<u32> {
    // SAFETY: the handle is borrowed and the result buffer is fully sized.
    unsafe {
        let mut info: PUBLIC_OBJECT_BASIC_INFORMATION = mem::zeroed();
        (NtQueryObject(
            h,
            ObjectBasicInformation,
            (&raw mut info).cast(),
            mem::size_of_val(&info) as _,
            null_mut(),
        ) == 0)
            .then_some(info.HandleCount)
    }
}

fn cmd_reader(h: HANDLE) -> bool {
    let mut pid = 0;
    // SAFETY: the output pointer is live and this is the reader handle.
    if unsafe { GetNamedPipeServerProcessId(h, &mut pid) } == 0 {
        return false;
    }
    process(pid, &mut [0; 128]).is_some_and(|(_, path)| {
        String::from_utf16_lossy(&path)
            .to_ascii_lowercase()
            .ends_with(r"\cmd.exe")
    })
}

// cmd.exe can leave a copy of each earlier reader in every later
// child. It gives the copy a different handle number from stdin. Only
// advertise inherited, non-standard pipe readers in our own process.
// The count is an index into this list, never proof of ownership.
const STRIDE: usize = 4 + mem::size_of::<usize>() * super::MAX_STAGES;
fn inherited(packet: &mut [u8]) -> Option<()> {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessHandleInformation,
    };
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Entry {
        handle: usize,
        references: usize,
        pointers: usize,
        access: u32,
        kind: u32,
        attributes: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Snapshot {
        count: usize,
        reserved: usize,
        entries: [Entry; 512],
    }
    let input = io::stdin().as_raw_handle();
    if !cmd_reader(input) {
        return Some(());
    }
    let standard = [
        input,
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    let mut list = Snapshot {
        count: 0,
        reserved: 0,
        entries: [Entry::default(); 512],
    };
    // SAFETY: the buffer has the native snapshot layout. Reject an
    // incomplete or oversized snapshot. No handle ownership is taken.
    unsafe {
        if NtQueryInformationProcess(
            GetCurrentProcess(),
            ProcessHandleInformation,
            (&raw mut list).cast(),
            mem::size_of_val(&list) as _,
            null_mut(),
        ) != 0
        {
            return None;
        }
        let entries = list.entries.get(..list.count)?;
        let kind = entries.iter().find(|e| e.handle == input as usize)?.kind;
        for e in entries {
            let h = e.handle as HANDLE;
            if e.kind != kind || standard.contains(&h) {
                continue;
            }
            let mut flags = 0;
            if GetHandleInformation(h, &mut flags) == 0
                || flags & HANDLE_FLAG_INHERIT == 0
                || GetFileType(h) != FILE_TYPE_PIPE
                || GetNamedPipeInfo(h, &mut flags, null_mut(), null_mut(), null_mut()) == 0
                || flags & PIPE_SERVER_END == 0
            {
                continue;
            }
            let n = handles(h)? as usize;
            if (2..=super::MAX_STAGES).contains(&n) {
                let offset = 4 + (n - 1) * mem::size_of::<usize>();
                let slot = &mut packet[offset..offset + mem::size_of::<usize>()];
                if slot.iter().any(|x| *x != 0) {
                    return None;
                }
                slot.copy_from_slice(&e.handle.to_le_bytes());
            }
        }
    }
    Some(())
}

pub(super) fn readers(next: Option<&mut Channel>, count: usize, incoming: bool) -> Option<Vec<u8>> {
    let mut ids = vec![0u8; STRIDE * count];
    ids[..4].copy_from_slice(&std::process::id().to_le_bytes());
    if let Some(channel) = next {
        channel.read_exact(&mut ids[STRIDE..]).ok()?;
        // SAFETY: source holds the process authenticated by verify.
        let pid = unsafe { GetProcessId(channel.source.as_ref()?.as_raw_handle()) };
        if pid == 0 || ids[STRIDE..STRIDE + 4] != pid.to_le_bytes() {
            return None;
        }
    }
    if !incoming {
        return Some(ids);
    }
    let input = io::stdin().as_raw_handle();
    inherited(&mut ids[..STRIDE])?;
    let n = handles(input)? as usize;
    if n == 1 {
        return Some(ids);
    }
    if n != count || !cmd_reader(input) {
        return None;
    }
    let mut me = [0; 128];
    let identity = process(std::process::id(), &mut me)?;
    let mut seen = std::collections::HashSet::from([std::process::id()]);
    for chunk in ids[STRIDE..].chunks_exact(STRIDE) {
        let pid = u32::from_le_bytes(chunk[..4].try_into().ok()?);
        let offset = 4 + (n - 1) * mem::size_of::<usize>();
        let other = usize::from_le_bytes(
            chunk[offset..offset + mem::size_of::<usize>()]
                .try_into()
                .ok()?,
        );
        if other == 0 {
            return None;
        }
        let mut peer = [0; 128];
        if !seen.insert(pid) || process(pid, &mut peer)? != identity {
            return None;
        }
        // SAFETY: both token buffers remain live. Request a zero-access
        // duplicate for comparison only. Do not read or close the original.
        unsafe {
            if EqualSid(
                (*peer.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                (*me.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            ) == 0
            {
                return None;
            }
            let child = take(OpenProcess(PROCESS_DUP_HANDLE, 0, pid))?;
            let mut raw = null_mut();
            if DuplicateHandle(
                child.as_raw_handle(),
                other as HANDLE,
                GetCurrentProcess(),
                &mut raw,
                0,
                0,
                0,
            ) == 0
            {
                return None;
            }
            let copy = take(raw)?;
            if CompareObjectHandles(input, copy.as_raw_handle()) == 0 {
                return None;
            }
        }
    }
    (handles(input)? as usize == n).then_some(ids)
}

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
        if handles(h)? != 1 && !(server && cmd_reader(h)) {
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

fn name(id: i64, token: [u8; 16], fast: bool) -> Vec<u16> {
    wide(&format!(
        r"\\.\pipe\recs-{id:x}-{:x}-{}{}",
        u128::from_le_bytes(token),
        *crate::value::PURE as u8,
        *crate::value::JSON_XS as u8
            | ((*crate::value::LEGACY_XS as u8) << 1)
            | (u8::from(fast) << 2)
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
    // Hold the verified server process through descriptor transfer.
    // The server does not need to open the client process.
    let source = if server {
        None
    } else {
        // SAFETY: this is the kernel-reported server PID of the live
        // local control connection, validated above.
        Some(unsafe {
            take(OpenProcess(
                PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            ))?
        })
    };
    Some(Channel {
        source,
        file: File::from(pipe),
        timeout: Some(LIMIT),
    })
}

// Poll briefly during process startup. On Windows a millisecond
// sleep can delay an already-ready chain by an entire timer tick.
fn pause(start: Instant) {
    if start.elapsed() < Duration::from_millis(2) {
        std::thread::yield_now();
    } else {
        std::thread::sleep(Duration::from_micros(500));
    }
}
pub(super) fn incoming(fast: bool) -> Option<Channel> {
    let stdin = io::stdin();
    let h = stdin.as_raw_handle();
    let id = index(h, true)?;
    if attribute(h, None) != Err(STATUS_NOT_FOUND) {
        return None;
    }
    let token = nonce()?;
    let path = name(id, token, fast);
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
    let ready = crate::parallel::readiness(&stdin);
    while start.elapsed() < Duration::from_millis(100) {
        // A writer already sending JSON cannot switch. Don't hold up a
        // normal pipeline for the remaining discovery timeout.
        if ready()? {
            return None;
        }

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
        pause(start);
    }
    None
}

pub(super) fn outgoing(fast: bool) -> Option<Channel> {
    let stdout = io::stdout();
    let h = stdout.as_raw_handle();
    let id = index(h, false)?;
    for ms in [0, 1, 2, 4, 8] {
        std::thread::sleep(Duration::from_millis(ms));
        match attribute(h, None) {
            Err(STATUS_NOT_FOUND) => continue,
            Err(_) => return None,
            Ok(token) => {
                let path = name(id, token, fast);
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
    source: Option<OwnedHandle>,
    file: File,
    timeout: Option<Duration>,
}
impl Channel {
    pub(super) fn set_read_timeout(&mut self, d: Option<Duration>) -> io::Result<()> {
        // Once a participant offers its plan, wait on the kernel for
        // commitment and status instead of waking every millisecond.
        let mode = if d.is_none() { PIPE_WAIT } else { PIPE_NOWAIT };
        // SAFETY: this channel owns a duplex handle and mode is live.
        if unsafe { SetNamedPipeHandleState(self.file.as_raw_handle(), &mode, null(), null()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        self.timeout = d;
        Ok(())
    }
}
impl Read for Channel {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.timeout.is_none() {
            return self.file.read(b);
        }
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
            pause(start);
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

// Send a borrowed handle value across the verified control connection.
// The sender holds it until the receiver has committed or disconnected.
pub(super) fn send(s: &mut Channel, file: &File, _: usize) -> Option<()> {
    let raw = file.as_raw_handle() as usize;
    s.write_all(&raw.to_le_bytes()).ok()
}

pub(super) fn receive(s: &mut Channel) -> Option<(File, usize)> {
    let mut raw = [0; mem::size_of::<usize>()];
    s.read_exact(&mut raw).ok()?;
    let source = s.source.as_ref()?;
    let mut handle = null_mut();
    // SAFETY: request a private duplicate in this process without changing
    // the source. Transfer ownership of the returned handle exactly once.
    unsafe {
        if DuplicateHandle(
            source.as_raw_handle(),
            usize::from_le_bytes(raw) as HANDLE,
            GetCurrentProcess(),
            &mut handle,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return None;
        }
        let output = take(handle)?;
        if !matches!(
            GetFileType(output.as_raw_handle()),
            FILE_TYPE_DISK | FILE_TYPE_PIPE
        ) {
            return None;
        }
        Some((File::from(output), 0))
    }
}
