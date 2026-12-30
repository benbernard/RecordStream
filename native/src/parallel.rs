//! Ordered parallel map over record-aligned pieces of one input.
//!
//! The calling thread is the coordinator. It hands pieces of input to
//! worker threads, takes the results back in whatever order they finish
//! and gives them to the sink strictly in input order. So the bytes a
//! command writes are those of its sequential loop, for any thread count.
//!
//! * A regular file is cut by offset. Each worker reads its own stride
//!   and a short overlap, and two neighbours agree on the record boundary
//!   between them without talking to each other.
//! * Any other input is read by the coordinator, one piece per read, cut
//!   at the last line feed. It reads ahead only while the input has bytes
//!   waiting. Before a read that can wait it has emitted every finished
//!   result and calls `idle`, so nothing complete is held back.
//! * At most `window` pieces exist at a time. A slow consumer of the
//!   output therefore stops the reading, and memory stays bounded.
//!
//! A piece that fails does not stop the pieces before it: they are
//! emitted first, then the sink sees the failure, exactly where the
//! sequential loop would have stopped. Later pieces were computed in
//! vain and are dropped. The work function must have no effect other
//! than filling its output.
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read},
    sync::{mpsc, Condvar, Mutex},
};

/// Bytes of a file each worker owns per piece, and the target size of a
/// piece read from a pipe.
pub const STRIDE: usize = 1 << 20;
pub const PIPE_PIECE: usize = 256 * 1024;
/// Neighbouring file pieces both read this many bytes around their
/// common boundary. A longer record sends the rest of the file through
/// the coordinator's reader, which has no such limit.
const OVERLAP: usize = 4096;
/// Recursive decoding runs on worker threads. Give them the main
/// thread's usual stack so deep nesting behaves the same on any thread.
const STACK: usize = 8 << 20;

/// What the sink decides after seeing one piece.
pub enum Verdict {
    /// Take the next piece.
    Next,
    /// The command ends with this status. Nothing else is emitted.
    Stop(i32),
    /// Give this piece and all later input back to the caller untouched.
    Handback,
}

/// How a phase ended.
pub struct Ended {
    /// Set when the sink stopped the command.
    pub status: Option<i32>,
    /// Set when the sink handed the input back.
    pub handback: bool,
    /// For a file: the offset of the first byte no piece consumed.
    pub offset: u64,
    /// For a stream: bytes read from it that no piece consumed, in order.
    pub rest: Vec<u8>,
    /// After a handback: the read error that ended the input. It follows
    /// `rest`, and the source may not report it a second time.
    pub failure: Option<io::Error>,
}

enum Task {
    Range {
        seq: u64,
        offset: u64,
        first: bool,
        data: Vec<u8>,
    },
    Data {
        seq: u64,
        /// Storage whose first `len` bytes are the piece.
        data: Vec<u8>,
        len: usize,
    },
}

struct Done<T> {
    seq: u64,
    /// Storage that is handed around without being cleared, so a
    /// reused buffer is never filled with zeros again.
    data: Vec<u8>,
    /// The bytes of `data` this piece owns. None when a file piece
    /// could not find its boundaries or the file was shorter than expected.
    span: Option<(usize, usize)>,
    out: T,
    /// The worker that built `out`. It gets the value back to reuse or
    /// free: memory released on the thread that allocated it does not
    /// contend with the allocations of the other threads.
    origin: usize,
    /// A key some record of the piece has more than once. The coordinator
    /// reports it when the piece's turn comes.
    repeated: Option<String>,
}

enum Message<T> {
    Done(Done<T>),
    Panicked,
}

struct Queue {
    tasks: VecDeque<Task>,
    closed: bool,
}

struct Shared<'a> {
    queue: Mutex<Queue>,
    wake: Condvar,
    file: Option<&'a File>,
    stride: usize,
    overlap: usize,
}

impl Shared<'_> {
    fn pop(&self) -> Option<Task> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(task) = queue.tasks.pop_front() {
                return Some(task);
            }
            if queue.closed {
                return None;
            }
            queue = self.wake.wait(queue).unwrap_or_else(|e| e.into_inner());
        }
    }
    fn push(&self, task: Task) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tasks
            .push_back(task);
        self.wake.notify_one();
    }
    /// Take back every task no worker has started.
    /// The oldest queued task, without waiting for one.
    fn take(&self) -> Option<Task> {
        self.queue.lock().unwrap().tasks.pop_front()
    }
    fn cancel(&self) -> Vec<Task> {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tasks
            .drain(..)
            .collect()
    }
    fn close(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.tasks.clear();
        queue.closed = true;
        drop(queue);
        self.wake.notify_all();
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}
#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    // Each call names its own offset, so concurrent calls do not
    // disturb each other. Only the shared cursor is left undefined.
    while !buf.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, buf, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
#[cfg(not(any(unix, windows)))]
fn read_exact_at(_: &File, _: &mut [u8], _: u64) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// True when offset reads are implemented for this platform.
pub const POSITIONAL: bool = cfg!(any(unix, windows));

/// Tell whether a read from this descriptor returns without waiting.
/// None when the platform or the kind of input gives no answer. Such an
/// input is left to the sequential loop.
#[cfg(unix)]
pub fn readiness(input: &impl std::os::fd::AsRawFd) -> impl Fn() -> Option<bool> {
    let fd = input.as_raw_fd();
    move || {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `poll` points to one valid pollfd for the duration of
        // the call and the timeout of zero never blocks.
        let n = unsafe { libc::poll(&mut poll, 1, 0) };
        // End of input and errors also make the next read return at once.
        (n >= 0).then_some(n > 0)
    }
}
#[cfg(windows)]
pub fn readiness(input: &impl std::os::windows::io::AsRawHandle) -> impl Fn() -> Option<bool> {
    use std::os::windows::io::RawHandle;
    extern "system" {
        fn GetFileType(handle: RawHandle) -> u32;
        fn PeekNamedPipe(
            pipe: RawHandle,
            buffer: *mut u8,
            size: u32,
            read: *mut u32,
            available: *mut u32,
            left: *mut u32,
        ) -> i32;
    }
    const FILE_TYPE_DISK: u32 = 1;
    const FILE_TYPE_PIPE: u32 = 3;
    // The handle is only inspected, never read or closed here.
    let handle = input.as_raw_handle() as usize;
    // SAFETY: GetFileType accepts any handle value and only reports its kind.
    let kind = unsafe { GetFileType(handle as RawHandle) };
    move || match kind {
        FILE_TYPE_DISK => Some(true),
        FILE_TYPE_PIPE => {
            let mut available = 0_u32;
            // SAFETY: no buffer is passed, and `available` is a valid
            // output location for the duration of the call.
            let ok = unsafe {
                PeekNamedPipe(
                    handle as RawHandle,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut available,
                    std::ptr::null_mut(),
                )
            };
            // A closed pipe fails the call. The next read reports the end.
            Some(ok == 0 || available > 0)
        }
        _ => None,
    }
}

fn worker<L, T: Default>(
    origin: usize,
    shared: &Shared<'_>,
    results: mpsc::Sender<Message<T>>,
    returned: mpsc::Receiver<T>,
    local: &(impl Fn() -> L + Sync),
    work: &(impl Fn(&mut L, &[u8], &mut T) + Sync),
) {
    // A panic in `work` must not leave the coordinator waiting.
    struct Alarm<'a, T>(&'a mpsc::Sender<Message<T>>);
    impl<T> Drop for Alarm<'_, T> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                let _ = self.0.send(Message::Panicked);
            }
        }
    }
    let _alarm = Alarm(&results);
    let mut state = local();
    let mut spare: Option<T> = None;
    while let Some(task) = shared.pop() {
        // Outputs the coordinator has finished with. Keep one to refill
        // and release the others here, on the thread that built them.
        for old in returned.try_iter() {
            spare = Some(old);
        }
        let out = spare.take().unwrap_or_default();
        let done = execute(shared, &mut state, task, out, origin, work);
        if results.send(Message::Done(done)).is_err() {
            return;
        }
    }
}

/// Run one task, on a worker or on the coordinating thread.
fn execute<L, T>(
    shared: &Shared<'_>,
    state: &mut L,
    task: Task,
    mut out: T,
    origin: usize,
    work: &impl Fn(&mut L, &[u8], &mut T),
) -> Done<T> {
    match task {
        Task::Data { seq, data, len } => {
            let ((), repeated) = crate::json::piece(|| work(state, &data[..len], &mut out));
            Done {
                seq,
                span: Some((0, len)),
                data,
                out,
                origin,
                repeated,
            }
        }
        Task::Range {
            seq,
            offset,
            first,
            mut data,
        } => {
            let (stride, overlap) = (shared.stride, shared.overlap);
            let need = stride + overlap;
            if data.len() < need {
                data.resize(need, 0);
            }
            let span = shared
                .file
                .and_then(|file| read_exact_at(file, &mut data[..need], offset).ok())
                .and_then(|()| {
                    // The first line feed at or after a nominal offset
                    // ends the earlier piece. Both sides see it.
                    let start = if first {
                        0
                    } else {
                        memchr::memchr(10, &data[..overlap])? + 1
                    };
                    let end = stride + memchr::memchr(10, &data[stride..need])? + 1;
                    Some((start, end))
                });
            let mut repeated = None;
            if let Some((start, end)) = span {
                ((), repeated) = crate::json::piece(|| work(state, &data[start..end], &mut out));
            }
            Done {
                seq,
                data,
                span,
                out,
                origin,
                repeated,
            }
        }
    }
}

/// The coordinator's side of a running pool.
pub struct Engine<'s, 'a, T> {
    shared: &'s Shared<'a>,
    results: mpsc::Receiver<Message<T>>,
    returns: Vec<mpsc::Sender<T>>,
    /// The coordinating thread is one of the threads. It runs a task
    /// itself whenever it would otherwise wait for a worker.
    help: Box<dyn FnMut(Task, T) -> Done<T> + 's>,
    /// Outputs of its own tasks, to refill.
    own: Vec<T>,
    window: u64,
    next: u64,
    emitted: u64,
    received: VecDeque<Option<Done<T>>>,
    buffers: Vec<Vec<u8>>,
    trace: Trace,
}

/// Where the coordinator spends its time, for `RECS_TRACE_JOBS=1`.
#[derive(Default)]
struct Trace {
    on: bool,
    pieces: u64,
    bytes: u64,
    sink: std::time::Duration,
    read: std::time::Duration,
    wait: std::time::Duration,
    help: std::time::Duration,
}
impl Trace {
    fn start(&self) -> Option<std::time::Instant> {
        self.on.then(std::time::Instant::now)
    }
}
fn lap(total: &mut std::time::Duration, start: Option<std::time::Instant>) {
    if let Some(start) = start {
        *total += start.elapsed();
    }
}

fn panicked() -> io::Error {
    io::Error::other("a worker thread panicked")
}

impl<T: Default + Send> Engine<'_, '_, T> {
    fn outstanding(&self) -> u64 {
        self.next - self.emitted
    }
    fn buffer(&mut self) -> Vec<u8> {
        self.buffers.pop().unwrap_or_default()
    }
    fn recycle(&mut self, done: Done<T>) {
        // Keep a few ordinary buffers. One huge record must not pin
        // its memory for the rest of the run.
        if done.data.capacity() <= 8 * STRIDE && self.buffers.len() < 2 * self.window as usize {
            self.buffers.push(done.data);
        }
        match self.returns.get(done.origin) {
            Some(worker) => drop(worker.send(done.out)),
            None if self.own.len() < 2 => self.own.push(done.out),
            None => {}
        }
    }
    fn file(&mut self, done: Done<T>) {
        let slot = (done.seq - self.emitted) as usize;
        if self.received.len() <= slot {
            self.received.resize_with(slot + 1, || None);
        }
        self.received[slot] = Some(done);
    }
    /// Apply the sink to one piece and time it when tracing.
    fn sunk(
        &mut self,
        done: &mut Done<T>,
        sink: &mut impl FnMut(&mut T, &[u8]) -> io::Result<Verdict>,
    ) -> io::Result<Verdict> {
        let (from, to) = done.span.unwrap_or((0, 0));
        let start = self.trace.start();
        if let Some(name) = done.repeated.take() {
            crate::json::report_repeated(&name);
        }
        let verdict = sink(&mut done.out, &done.data[from..to]);
        lap(&mut self.trace.sink, start);
        self.trace.pieces += 1;
        self.trace.bytes += (to - from) as u64;
        verdict
    }
    /// File one more result under its sequence number: one a worker has
    /// finished, or else the oldest queued task, run on this thread.
    fn receive(&mut self) -> io::Result<()>
    where
        T: Default,
    {
        match self.results.try_recv() {
            Ok(Message::Done(done)) => {
                self.file(done);
                return Ok(());
            }
            Ok(Message::Panicked) => return Err(panicked()),
            Err(_) => {}
        }
        if let Some(task) = self.shared.take() {
            let start = self.trace.start();
            let out = self.own.pop().unwrap_or_default();
            let done = (self.help)(task, out);
            lap(&mut self.trace.help, start);
            self.file(done);
            return Ok(());
        }
        let start = self.trace.start();
        let message = self.results.recv();
        lap(&mut self.trace.wait, start);
        match message {
            Ok(Message::Done(done)) => {
                self.file(done);
                Ok(())
            }
            Ok(Message::Panicked) | Err(_) => Err(panicked()),
        }
    }
    /// The next result in input order, if it has arrived.
    fn in_order(&mut self) -> Option<Done<T>> {
        if self.received.front().is_some_and(Option::is_some) {
            self.emitted += 1;
            return self.received.pop_front().flatten();
        }
        None
    }
    /// Stop after a verdict. Collect, in input order, the input bytes of
    /// every piece from `first` on, which the caller may need back.
    fn unwind(&mut self, first: Option<Done<T>>, keep: bool) -> io::Result<Vec<u8>> {
        let mut rest = vec![];
        let mut pieces: Vec<(u64, Vec<u8>, usize)> = vec![];
        for task in self.shared.cancel() {
            match task {
                Task::Data { seq, data, len } => pieces.push((seq, data, len)),
                Task::Range { seq, data, .. } => pieces.push((seq, data, 0)),
            }
        }
        // Everything dispatched and not cancelled will still report.
        let cancelled = pieces.len() as u64;
        let waiting = self.received.iter().filter(|d| d.is_some()).count() as u64;
        let mut running = self.outstanding() - cancelled - waiting;
        while running > 0 {
            self.receive()?;
            running -= 1;
        }
        for done in self.received.drain(..).flatten() {
            let len = done.span.map_or(0, |(_, to)| to);
            pieces.push((done.seq, done.data, len));
        }
        if keep {
            if let Some(done) = first {
                let len = done.span.map_or(0, |(_, to)| to);
                pieces.push((done.seq, done.data, len));
            }
            pieces.sort_unstable_by_key(|(seq, _, _)| *seq);
            for (_, data, len) in pieces {
                rest.extend_from_slice(&data[..len]);
            }
        }
        self.emitted = self.next;
        Ok(rest)
    }

    /// Process the part of `file` from `start` that whole strides cover.
    /// The tail, and anything after a record longer than the overlap, is
    /// left for `stream`: `offset` in the result says where it begins.
    pub fn ranges(
        &mut self,
        start: u64,
        len: u64,
        mut sink: impl FnMut(&mut T, &[u8]) -> io::Result<Verdict>,
    ) -> io::Result<Ended> {
        let stride = self.shared.stride as u64;
        // Every piece needs its stride and the overlap in full.
        let count = if len.saturating_sub(start) >= 2 * stride {
            (len - start - self.shared.overlap as u64) / stride
        } else {
            0
        };
        let base = self.next;
        let mut issued = 0;
        let mut ended = Ended {
            status: None,
            handback: false,
            offset: start,
            rest: vec![],
            failure: None,
        };
        loop {
            while issued < count && self.outstanding() < self.window {
                let task = Task::Range {
                    seq: self.next,
                    offset: start + issued * stride,
                    first: issued == 0,
                    data: self.buffer(),
                };
                self.shared.push(task);
                self.next += 1;
                issued += 1;
            }
            if self.outstanding() == 0 {
                return Ok(ended);
            }
            self.receive()?;
            while let Some(mut done) = self.in_order() {
                let Some((_, to)) = done.span else {
                    // An overlong record or a file that shrank.
                    self.unwind(None, false)?;
                    return Ok(ended);
                };
                match self.sunk(&mut done, &mut sink)? {
                    Verdict::Next => {
                        ended.offset = start + (done.seq - base) * stride + to as u64;
                        self.recycle(done);
                    }
                    Verdict::Stop(status) => {
                        ended.status = Some(status);
                        self.unwind(None, false)?;
                        return Ok(ended);
                    }
                    Verdict::Handback => {
                        ended.handback = true;
                        self.unwind(None, false)?;
                        return Ok(ended);
                    }
                }
            }
        }
    }

    /// Process `carry` followed by everything `reader` still has.
    /// `ready` tells whether a read returns at once. `idle` runs before
    /// a read that can wait, when every finished result has been emitted.
    pub fn stream(
        &mut self,
        reader: &mut impl Read,
        ready: &dyn Fn() -> Option<bool>,
        carry: Vec<u8>,
        piece: usize,
        mut sink: impl FnMut(&mut T, &[u8]) -> io::Result<Verdict>,
        mut idle: impl FnMut() -> io::Result<()>,
    ) -> io::Result<Ended> {
        let mut ended = Ended {
            status: None,
            handback: false,
            offset: 0,
            rest: vec![],
            failure: None,
        };
        // `pending` is storage. Its first `filled` bytes are input no
        // piece has taken yet: at most one partial record, except for the
        // caller's carry, which can hold complete lines.
        let mut pending = carry;
        let mut filled = pending.len();
        // The first `scanned` bytes of `pending` hold no line feed. A
        // record longer than a piece is searched once, not once per read.
        let mut scanned = 0;
        let mut eof = false;
        // A failed read ends the input. Everything complete before it is
        // still processed and emitted, as one thread would have done.
        let mut failure: Option<io::Error> = None;
        loop {
            while let Some(mut done) = self.in_order() {
                match self.sunk(&mut done, &mut sink)? {
                    Verdict::Next => self.recycle(done),
                    Verdict::Stop(status) => {
                        ended.status = Some(status);
                        self.unwind(None, false)?;
                        return Ok(ended);
                    }
                    Verdict::Handback => {
                        ended.handback = true;
                        ended.rest = self.unwind(Some(done), true)?;
                        ended.rest.extend_from_slice(&pending[..filled]);
                        ended.failure = failure;
                        return Ok(ended);
                    }
                }
            }
            if !eof && self.outstanding() < self.window {
                // Complete lines carried over from the caller go first.
                let last = |pending: &[u8], from: usize, to: usize| {
                    memchr::memrchr(10, &pending[from..to]).map(|end| from + end + 1)
                };
                let mut cut = last(&pending, scanned, filled);
                if cut.is_none() {
                    scanned = filled;
                    let available = ready().unwrap_or(false);
                    if !available && self.outstanding() > 0 {
                        // Reading now could wait while results are due.
                        self.receive()?;
                        continue;
                    }
                    if !available {
                        idle()?;
                    }
                    // One read per piece, and more only while bytes
                    // are waiting. A fast producer fills whole pieces. A
                    // slow one gets each line processed as it arrives.
                    loop {
                        // Steps grow with a long record, so reading one
                        // costs time in proportion to its length.
                        let limit = piece.max(filled + (64 * 1024).max(filled / 2));
                        if pending.len() < limit {
                            pending.resize(limit, 0);
                        }
                        let start = self.trace.start();
                        let n = loop {
                            match reader.read(&mut pending[filled..limit]) {
                                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                                other => break other,
                            }
                        };
                        lap(&mut self.trace.read, start);
                        let n = match n {
                            Ok(n) => n,
                            Err(e) => {
                                failure = Some(e);
                                0
                            }
                        };
                        filled += n;
                        if n == 0 {
                            eof = true;
                            break;
                        }
                        if filled >= piece || ready() != Some(true) {
                            break;
                        }
                    }
                    // The end of the input ends the last record. After a
                    // failed read an unfinished record is not one.
                    cut = if eof && failure.is_none() {
                        Some(filled)
                    } else {
                        last(&pending, scanned, filled)
                    };
                    if cut.is_none() {
                        scanned = filled;
                    }
                }
                if let Some(cut) = cut.filter(|&cut| cut > 0) {
                    // The partial record after the cut starts the next piece.
                    let mut next = self.buffer();
                    let tail = filled - cut;
                    if next.len() < tail {
                        next.resize(tail, 0);
                    }
                    next[..tail].copy_from_slice(&pending[cut..filled]);
                    let data = std::mem::replace(&mut pending, next);
                    filled = tail;
                    scanned = tail;
                    self.shared.push(Task::Data {
                        seq: self.next,
                        data,
                        len: cut,
                    });
                    self.next += 1;
                }
                continue;
            }
            if self.outstanding() == 0 {
                return match failure {
                    Some(error) => Err(error),
                    None => Ok(ended),
                };
            }
            self.receive()?;
        }
    }
}

/// Run `body` with `threads` workers. Each worker keeps one `local`
/// value and applies `work` to the pieces it is given. The threads end
/// when `body` returns, whatever it returns.
pub fn scope<L, T, X>(
    threads: usize,
    file: Option<&File>,
    stride: usize,
    local: impl Fn() -> L + Sync,
    work: impl Fn(&mut L, &[u8], &mut T) + Sync,
    body: impl FnOnce(&mut Engine<'_, '_, T>) -> io::Result<X>,
) -> io::Result<X>
where
    T: Default + Send,
{
    let threads = threads.max(1);
    let shared = Shared {
        queue: Mutex::new(Queue {
            tasks: VecDeque::new(),
            closed: false,
        }),
        wake: Condvar::new(),
        file,
        stride: stride.max(2),
        // A test can ask for tiny strides. Keep the overlap inside one.
        overlap: OVERLAP.min(stride.max(2) / 2),
    };
    let (sender, results) = mpsc::channel();
    std::thread::scope(|scope| {
        // Close the queue however the body ends, so the scope can join.
        struct Close<'s, 'a>(&'s Shared<'a>);
        impl Drop for Close<'_, '_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let _close = Close(&shared);
        let mut returns = vec![];
        // The calling thread is one of the `threads`.
        for i in 0..threads - 1 {
            let sender = sender.clone();
            let (back, returned) = mpsc::channel();
            let (shared, local, work) = (&shared, &local, &work);
            let spawned = std::thread::Builder::new()
                .name(format!("recs-{i}"))
                .stack_size(STACK)
                .spawn_scoped(scope, move || worker(i, shared, sender, returned, local, work));
            // Under a process limit, carry on with the workers we have.
            match spawned {
                Ok(_) => returns.push(back),
                Err(_) => break,
            }
        }
        drop(sender);
        let started = std::time::Instant::now();
        let mut state = local();
        let origin = returns.len();
        let (shared, work) = (&shared, &work);
        let mut engine = Engine {
            shared,
            results,
            // Two pieces per thread keep every worker busy while the
            // coordinator writes, and bound the memory in flight.
            window: 2 * (returns.len() as u64 + 1),
            returns,
            help: Box::new(move |task, out| execute(shared, &mut state, task, out, origin, work)),
            own: vec![],
            next: 0,
            emitted: 0,
            received: VecDeque::new(),
            buffers: vec![],
            trace: Trace {
                on: crate::jobs::trace(),
                ..Trace::default()
            },
        };
        let result = body(&mut engine);
        let trace = &engine.trace;
        if trace.on {
            eprintln!(
                "recs-jobs threads={} pieces={} bytes={} total_ms={:.1} sink_ms={:.1} read_ms={:.1} help_ms={:.1} wait_ms={:.1}",
                engine.returns.len() + 1,
                trace.pieces,
                trace.bytes,
                started.elapsed().as_secs_f64() * 1e3,
                trace.sink.as_secs_f64() * 1e3,
                trace.read.as_secs_f64() * 1e3,
                trace.help.as_secs_f64() * 1e3,
                trace.wait.as_secs_f64() * 1e3,
            );
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Upper-case every line and number it within its piece. The piece
    /// numbering must never reach the output order.
    fn work(_: &mut (), data: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.extend(data.iter().map(u8::to_ascii_uppercase));
    }

    /// A reader that returns a few bytes at a time.
    struct Dribble<'a>(&'a [u8], usize);
    impl Read for Dribble<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.1.min(buf.len()).min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn lines(count: usize) -> Vec<u8> {
        let mut data = vec![];
        for i in 0..count {
            writeln!(data, "line {i} {}", "x".repeat(i % 97)).unwrap();
        }
        data
    }

    #[test]
    fn a_stream_comes_out_in_input_order() {
        let data = lines(20_000);
        for threads in [1, 2, 7] {
            for (step, piece) in [(1 << 20, 64), (333, 1000), (5, 7), (70_000, 4096)] {
                let mut seen = vec![];
                let mut idles = 0;
                let ended = scope(
                    threads,
                    None,
                    STRIDE,
                    || (),
                    work,
                    |engine| {
                        engine.stream(
                            &mut Dribble(&data, step),
                            &|| Some(true),
                            vec![],
                            piece,
                            |out, input| {
                                assert_eq!(out.len(), input.len());
                                seen.extend_from_slice(out);
                                Ok(Verdict::Next)
                            },
                            || {
                                idles += 1;
                                Ok(())
                            },
                        )
                    },
                )
                .unwrap();
                assert!(ended.status.is_none() && !ended.handback);
                assert_eq!(seen, data.to_ascii_uppercase(), "{threads} {step} {piece}");
                assert_eq!(idles, 0, "a ready input never idles");
            }
        }
    }

    /// Gives its bytes, then fails every read.
    struct Broken<'a>(&'a [u8]);
    impl Read for Broken<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(io::Error::other("the device failed"));
            }
            let n = buf.len().min(self.0.len()).min(4000);
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn a_failed_read_still_emits_every_complete_line_before_it() {
        // The input ends in the middle of a record when the read fails.
        let mut data = lines(5_000);
        data.extend_from_slice(b"half a rec");
        let whole = data.len() - 10;
        for threads in [1, 2, 6] {
            let mut seen = vec![];
            let result = scope(threads, None, STRIDE, || (), work, |engine| {
                engine.stream(
                    &mut Broken(&data),
                    &|| Some(true),
                    vec![],
                    1000,
                    |out, _| {
                        seen.extend_from_slice(out);
                        Ok(Verdict::Next)
                    },
                    || Ok(()),
                )
            });
            assert_eq!(result.err().unwrap().to_string(), "the device failed");
            assert_eq!(seen, data[..whole].to_ascii_uppercase(), "{threads}");
        }
    }

    #[test]
    fn a_handback_carries_a_failed_read_with_it() {
        // Two pieces. The read fails while the second is being filled.
        let mut data = lines(200);
        data.extend_from_slice(b"half a rec");
        for threads in [1, 3] {
            let mut consumed = 0;
            let mut pieces = 0;
            let ended = scope(threads, None, STRIDE, || (), work, |engine| {
                engine.stream(
                    &mut Broken(&data),
                    &|| Some(true),
                    vec![],
                    6000,
                    |_, input| {
                        pieces += 1;
                        if pieces == 2 {
                            return Ok(Verdict::Handback);
                        }
                        consumed += input.len();
                        Ok(Verdict::Next)
                    },
                    || Ok(()),
                )
            })
            .unwrap();
            assert!(ended.handback);
            assert_eq!(ended.rest, &data[consumed..], "{threads}");
            assert_eq!(ended.failure.unwrap().to_string(), "the device failed");
        }
    }

    #[test]
    fn a_long_record_is_searched_once() {
        // 40 MiB in one line, in 64-byte pieces: quadratic work would
        // search it some ten thousand times over.
        let mut data = vec![b'a'; 40 << 20];
        data.push(b'\n');
        data.extend_from_slice(b"tail\n");
        let started = std::time::Instant::now();
        let mut total = 0;
        let mut pieces = 0;
        scope(2, None, STRIDE, || (), work, |engine| {
            engine.stream(
                &mut Dribble(&data, 1 << 16),
                &|| Some(true),
                vec![],
                64,
                |out, _| {
                    total += out.len();
                    pieces += 1;
                    Ok(Verdict::Next)
                },
                || Ok(()),
            )
        })
        .unwrap();
        assert_eq!(total, data.len());
        assert!(pieces <= 2, "{pieces}");
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn an_input_that_may_wait_is_drained_first() {
        // With no bytes known to be waiting, a read happens only after
        // every complete line read so far has been emitted, and `idle`
        // runs before it.
        use std::cell::Cell;
        let data = lines(500);
        let (read, emitted) = (Cell::new(0_usize), Cell::new(0_usize));
        struct Watch<'a>(Dribble<'a>, &'a Cell<usize>, &'a Cell<usize>);
        impl Read for Watch<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                // Only one partial line may be outstanding.
                assert!(self.1.get() - self.2.get() < 120, "read with results pending");
                let n = self.0.read(buf)?;
                self.1.set(self.1.get() + n);
                Ok(n)
            }
        }
        let mut idles = 0;
        let mut seen = vec![];
        scope(
            4,
            None,
            STRIDE,
            || (),
            work,
            |engine| {
                engine.stream(
                    &mut Watch(Dribble(&data, 300), &read, &emitted),
                    &|| Some(false),
                    vec![],
                    64,
                    |out, input| {
                        seen.extend_from_slice(out);
                        emitted.set(emitted.get() + input.len());
                        Ok(Verdict::Next)
                    },
                    || {
                        idles += 1;
                        Ok(())
                    },
                )
            },
        )
        .unwrap();
        assert_eq!(seen, data.to_ascii_uppercase());
        assert!(idles > 10);
    }

    #[test]
    fn a_stop_keeps_everything_before_it_and_nothing_after() {
        let data = lines(5000);
        for threads in [1, 3, 8] {
            let mut seen = vec![];
            let mut pieces = 0;
            let ended = scope(
                threads,
                None,
                STRIDE,
                || (),
                work,
                |engine| {
                    engine.stream(
                        &mut Dribble(&data, 4096),
                        &|| Some(true),
                        vec![],
                        512,
                        |out, _| {
                            pieces += 1;
                            if pieces == 20 {
                                return Ok(Verdict::Stop(7));
                            }
                            seen.extend_from_slice(out);
                            Ok(Verdict::Next)
                        },
                        || Ok(()),
                    )
                },
            )
            .unwrap();
            assert_eq!(ended.status, Some(7));
            assert_eq!(pieces, 20);
            assert!(data.to_ascii_uppercase().starts_with(&seen));
        }
    }

    #[test]
    fn a_handback_returns_the_unconsumed_bytes_in_order() {
        let data = lines(5000);
        for threads in [1, 4] {
            let mut consumed = 0;
            let mut pieces = 0;
            let mut reader = Dribble(&data, 2000);
            let ended = scope(
                threads,
                None,
                STRIDE,
                || (),
                work,
                |engine| {
                    engine.stream(
                        &mut reader,
                        &|| Some(true),
                        b"carried ".to_vec(),
                        700,
                        |_, input| {
                            pieces += 1;
                            if pieces == 9 {
                                return Ok(Verdict::Handback);
                            }
                            consumed += input.len();
                            Ok(Verdict::Next)
                        },
                        || Ok(()),
                    )
                },
            )
            .unwrap();
            assert!(ended.handback);
            let mut all = b"carried ".to_vec();
            all.extend_from_slice(&data);
            let mut rest = ended.rest;
            rest.extend_from_slice(reader.0);
            assert_eq!(rest, &all[consumed..], "{threads}");
        }
    }

    #[test]
    fn file_pieces_meet_at_record_boundaries() {
        let data = lines(40_000);
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&data).unwrap();
        for threads in [1, 2, 5] {
            for stride in [8192, 10_000, 65_536] {
                let mut seen = vec![];
                let ended = scope(
                    threads,
                    Some(&file),
                    stride,
                    || (),
                    work,
                    |engine| {
                        engine.ranges(0, data.len() as u64, |out, input| {
                            assert!(input.ends_with(b"\n"));
                            seen.extend_from_slice(out);
                            Ok(Verdict::Next)
                        })
                    },
                )
                .unwrap();
                assert!(ended.status.is_none() && !ended.handback);
                // The tail is left to the stream phase.
                assert_eq!(seen, data[..ended.offset as usize].to_ascii_uppercase());
                assert!(data.len() as u64 - ended.offset < 2 * stride as u64 + 200);
            }
        }
    }

    #[test]
    fn an_overlong_record_ends_the_ranges_before_it() {
        let mut data = lines(3000);
        let long = data.len();
        data.extend(std::iter::repeat_n(b'y', 3 * OVERLAP));
        data.push(b'\n');
        data.extend(lines(3000));
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&data).unwrap();
        let mut seen = vec![];
        let ended = scope(
            3,
            Some(&file),
            8192,
            || (),
            work,
            |engine| {
                engine.ranges(0, data.len() as u64, |out, _| {
                    seen.extend_from_slice(out);
                    Ok(Verdict::Next)
                })
            },
        )
        .unwrap();
        assert!(ended.offset as usize <= long && ended.offset > 0);
        assert_eq!(seen, data[..ended.offset as usize].to_ascii_uppercase());
    }

    #[test]
    fn an_error_from_the_sink_ends_the_scope() {
        let data = lines(5000);
        let result = scope(
            4,
            None,
            STRIDE,
            || (),
            work,
            |engine| {
                engine.stream(
                    &mut Dribble(&data, 4096),
                    &|| Some(true),
                    vec![],
                    256,
                    |_, _| Err(io::ErrorKind::BrokenPipe.into()),
                    || Ok(()),
                )
            },
        );
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::BrokenPipe);
    }
}
