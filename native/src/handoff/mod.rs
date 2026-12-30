//! Opt-in Linux transport. No handshake or non-JSON bytes touch stdio.
//! One frame can be outstanding per edge. The cursor transfers rows to the
//! reader individually. The ACK lets the writer discard the entire frame.
mod codec;
pub(crate) use codec::{Frame, Wire};
mod peer;
mod progress;
use progress::Progress;

use crate::value::{write_row, Row};
use std::{
    env,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
};

const MAX_ROWS: usize = 256;
const MAX_BYTES: usize = 64 * 1024;

pub fn enabled() -> bool {
    env::var("RECS_PIPE_HANDOFF").as_deref() == Ok("1")
        && env::var_os("RECS_NO_HANDOFF").is_none()
        && !crate::value::TYPESCRIPT.get().copied().unwrap_or_default()
}

pub fn ready(file: bool) -> bool {
    peer::ready(file)
}

pub fn trace(message: &str) {
    if env::var_os("RECS_TRACE_HANDOFF").is_some() {
        let line = format!("recs-handoff pid={} {message}\n", std::process::id());
        let _ = io::stderr().write_all(line.as_bytes());
    }
}

pub enum Event<T> {
    Rows(T),
    Flush,
}

pub struct Reader {
    stream: UnixStream,
    progress: Progress<true>,
    in_frame: bool,
    bytes: Vec<u8>,
}

// Keep the progress and ACK rules of the original row iterator. The
// caller must release the borrowed row before advancing the same cursor.
pub struct Batch<'a> {
    rows: codec::Frames<'a>,
    progress: &'a mut Progress<true>,
    stream: &'a mut UnixStream,
    in_frame: &'a mut bool,
}

impl Batch<'_> {
    pub fn next(&mut self) -> io::Result<Option<codec::Frame<'_>>> {
        match self.rows.next()? {
            Some(row) => {
                self.progress.received();
                Ok(Some(row))
            }
            None => {
                *self.in_frame = false;
                let _ = self.stream.write_all(b"A");
                Ok(None)
            }
        }
    }
}

impl Reader {
    pub fn open() -> Option<Self> {
        let stream = peer::reader();
        trace(if stream.is_some() {
            "stdin=socket"
        } else {
            "stdin=json"
        });
        let (stream, progress) = stream?;
        Some(Self {
            stream,
            in_frame: false,
            progress,
            bytes: vec![],
        })
    }

    // No acknowledgement for an incomplete or invalid frame. Dropping the
    // stream lets the writer replay that batch on stdout. Always resume fd 0
    // after socket EOF so a writer can also fall back at a batch boundary.
    pub fn next(&mut self) -> Option<Event<Batch<'_>>> {
        if !peer::socket_ready(&self.stream) {
            return None;
        }
        let mut length = [0; 4];
        self.stream.read_exact(&mut length).ok()?;
        let n = u32::from_le_bytes(length) as usize;
        if n == 0 {
            return Some(Event::Flush);
        }
        if n > MAX_BYTES {
            return None;
        }
        self.bytes.resize(n, 0);
        self.stream.read_exact(&mut self.bytes).ok()?;
        self.in_frame = true;
        Some(Event::Rows(Batch {
            rows: codec::Frames::new(&self.bytes),
            progress: &mut self.progress,
            stream: &mut self.stream,
            in_frame: &mut self.in_frame,
        }))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // A normal pipe can accept a short producer's entire output before
        // the reader diagnoses a bad operand. On an orderly early exit keep
        // fd 0 alive for that final write. Never drain it (another reader
        // may follow), and never wait indefinitely on a full pipe or a live
        // upstream source. SIGKILL skips Drop and uses the cursor alone.
        if self.in_frame
            && self.stream.write_all(b"E").is_ok()
            && self
                .stream
                .set_read_timeout(Some(std::time::Duration::from_millis(250)))
                .is_ok()
        {
            let _ = self.stream.read(&mut [0]);
        }
    }
}

pub struct Writer {
    stream: Option<UnixStream>,
    exiting: Option<UnixStream>,
    unflushed: usize,
    flush_limit: usize,
    progress: Progress<false>,
    acknowledged: u32,
    pending: Vec<u8>,
    pending_count: usize,
    last: Option<Row>,
    keys: codec::Dictionary,
    count: usize,
    bytes: Vec<u8>,
}

impl Writer {
    pub fn open() -> Option<Self> {
        let stream = peer::writer();
        trace(if stream.is_some() {
            "stdout=socket"
        } else {
            "stdout=json"
        });
        let (stream, progress) = stream?;
        // A reader can receive at most one pipe capacity per read, even
        // when the producer writes a larger buffered chunk in one call.
        // SAFETY: F_GETPIPE_SZ queries fd 1 and takes no extra argument.
        let capacity = unsafe { libc::fcntl(1, libc::F_GETPIPE_SZ) };
        let flush_limit = usize::try_from(capacity)
            .unwrap_or(crate::STDOUT_BUFFER)
            .min(crate::STDOUT_BUFFER);
        Some(Self {
            stream: Some(stream),
            flush_limit,
            exiting: None,
            unflushed: 0,
            progress,
            acknowledged: 0,
            pending: vec![],
            pending_count: 0,
            last: None,
            keys: codec::Dictionary::default(),
            count: 0,
            bytes: vec![],
        })
    }

    fn finish_row(&mut self, size: usize, out: &mut impl Write) -> io::Result<()> {
        self.unflushed += size;
        self.count += 1;
        // A normal BufWriter also emits when full. Propagate this
        // implicit flush for dense inputs feeding sparse filters.
        if self.unflushed >= self.flush_limit {
            self.flush(out)?;
        } else if self.count == MAX_ROWS || self.bytes.len() >= MAX_BYTES / 2 {
            self.transmit(out)?;
        }
        Ok(())
    }

    // A writer belongs to a single plan with a fixed set of named input
    // columns. Only successive simple records within this frame share it.
    pub fn push_fields(
        &mut self,
        keys: &[String],
        order: &[usize],
        values: &[&[u8]],
        out: &mut impl Write,
    ) -> io::Result<bool> {
        if self.stream.is_none() {
            return Ok(false);
        }
        let start = self.bytes.len();
        let reuse = self.count != 0 && self.last.is_none();
        let size = codec::fields(&mut self.bytes, keys, order, values, reuse);
        if let Some(size) = size.filter(|_| self.bytes.len() <= MAX_BYTES) {
            self.last = None;
            self.finish_row(size, out)?;
            return Ok(true);
        }
        self.bytes.truncate(start);
        Ok(false)
    }

    // On an unrepresentable record the caller restarts on the input
    // row. Never expose a partial dictionary or an uncommitted prefix.
    pub fn push_record<S: Wire>(
        &mut self,
        row: &crate::flat::layout::Record<'_, S>,
        edit: Option<(&str, &crate::value::Value)>,
        out: &mut impl Write,
    ) -> io::Result<bool> {
        if self.stream.is_none() {
            return Ok(false);
        }
        let start = self.bytes.len();
        let size = codec::record(&mut self.bytes, &mut self.keys, row, edit);
        if let Some(size) = size.filter(|_| self.bytes.len() <= MAX_BYTES) {
            self.last = None;
            self.finish_row(size, out)?;
            return Ok(true);
        }
        self.keys.clear();
        self.bytes.truncate(start);
        Ok(false)
    }

    pub fn push(&mut self, row: Row, out: &mut impl Write) -> io::Result<()> {
        if self.stream.is_some() {
            let start = self.bytes.len();
            let size = codec::push(&mut self.bytes, &row, self.last.as_ref());
            if let Some(size) = size.filter(|_| self.bytes.len() <= MAX_BYTES) {
                self.keys.clear();
                self.last = Some(row);
                return self.finish_row(size, out);
            }
            self.bytes.truncate(start);
            // Commit earlier rows but do not send a flush marker. A
            // short JSON array of integers can exceed MAX_BYTES on the
            // wire while still sharing one public write with its prefix.
            self.resume_json(out, "stdout=json reason=record-limit")?;
        }
        write_row(out, &row)?;
        out.write_all(b"\n")
    }

    /// The next row needs the public encoder. Commit earlier rows and
    /// keep any exiting reader alive until the next ordinary flush.
    pub fn resume_json(&mut self, out: &mut impl Write, reason: &str) -> io::Result<()> {
        if self.stream.is_some() {
            self.transmit(out)?;
            self.settle(out)?;
            self.unflushed = 0;
            self.stream.take();
            trace(reason);
        }
        Ok(())
    }

    fn replay(bytes: &[u8], skip: usize, out: &mut impl Write) -> io::Result<()> {
        for row in codec::Rows::<true>::new(bytes).skip(skip) {
            write_row(out, &row?)?;
            out.write_all(b"\n")?;
        }
        // Keep the suffix and subsequent rows in the same stdout buffer.
        // Flushing per frame fragments pipe pages, so even one capacity's
        // worth of JSON can block behind a reader that has stopped early.
        // Writer::flush drains the buffer before releasing an exiting peer.
        Ok(())
    }

    fn settle(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.pending_count == 0 {
            return Ok(());
        }
        let mut ack = [0];
        if self.stream.as_mut().unwrap().read_exact(&mut ack).is_err() || ack != *b"A" {
            let stream = self.stream.take();
            if ack == *b"E" {
                self.exiting = stream;
            }
            let consumed = self.progress.count().wrapping_sub(self.acknowledged) as usize;
            trace("stdout=json reason=unacknowledged");
            Self::replay(&self.pending, consumed, out)?;
        }
        self.acknowledged = self.acknowledged.wrapping_add(self.pending_count as u32);
        self.pending.clear();
        self.pending_count = 0;
        Ok(())
    }

    // Fill the next batch while the reader processes the previous one.
    // Keep just one outstanding frame and its exact replay bytes.
    fn transmit(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        self.settle(out)?;
        let sent = self.stream.as_mut().is_some_and(|s| {
            s.write_all(&(self.bytes.len() as u32).to_le_bytes())
                .and_then(|()| s.write_all(&self.bytes))
                .is_ok()
        });
        if sent {
            std::mem::swap(&mut self.bytes, &mut self.pending);
            self.pending_count = self.count;
        } else {
            self.stream.take();
            trace("stdout=json reason=unacknowledged");
            Self::replay(&self.bytes, 0, out)?;
            self.bytes.clear();
        }
        self.count = 0;
        self.last = None;
        self.keys.clear();
        Ok(())
    }
    pub fn flush(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.transmit(out)?;
        self.settle(out)?;
        // A frame is a transport unit, not a flush boundary. Flushing the
        // consumer after every frame makes short pipelines hit SIGPIPE
        // before they would have filled one ordinary pipe buffer.
        if self.unflushed != 0 {
            self.unflushed = 0;
            if let Some(stream) = &mut self.stream {
                if stream.write_all(&0u32.to_le_bytes()).is_err() {
                    self.stream.take();
                }
            }
        }
        if self.exiting.is_some() {
            out.flush()?;
            self.exiting.take();
        }
        Ok(())
    }

    // An in-flight frame still needs its acknowledgement or replay.
    // Keep processing until a normal flush resolves the writer's state,
    // including any peer waiting for a final write on the original pipe.
    pub fn can_retire(&self) -> bool {
        self.pending_count == 0 && self.exiting.is_none()
    }

    /// No frame is in flight. Put unsent rows in the original stdout
    /// buffer so they share a write with the ordinary JSON suffix. The
    /// receiver sees EOF before it has to consume anything from stdin.
    pub fn retire(mut self, out: &mut impl Write) -> io::Result<()> {
        debug_assert!(self.can_retire());
        if self.stream.take().is_some() {
            trace("stdout=json reason=layout-turnover");
        }
        if self.count != 0 {
            Self::replay(&self.bytes, 0, out)?;
        }
        Ok(())
    }
}
