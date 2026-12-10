use crate::{POLL, interrupt::Interrupt};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
};
use std::{
    fs::File,
    io::{self, PipeReader, PipeWriter, Read, Write},
    os::fd::AsFd,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

// The largest pipe an unprivileged process can create on Linux. Pipes on macOS are smaller.
const PIPE_CAPACITY: usize = 1 << 20;
const INTERRUPT_GRACE: Duration = Duration::from_secs(1);

/// Where a reader puts what it receives.
enum Sink {
    /// A log file, and labelled lines on stdout.
    Log {
        file: File,
        label: String,
    },
    Buffer(Vec<u8>),
}

/// Drains one pipe of a step's output on its own thread.
pub(crate) struct Reader {
    closing: Arc<AtomicBool>,
    thread: JoinHandle<io::Result<Vec<u8>>>,
}

impl Reader {
    /// Copy to a log at `path` and to stdout lines that start with `label`.
    pub(crate) fn log(path: &Path, label: &str) -> io::Result<(Self, PipeWriter)> {
        let dir = path.parent().unwrap_or(Path::new("."));
        let file = tempfile::NamedTempFile::new_in(dir)?
            .persist(path)
            .map_err(|e| e.error)?;
        Self::start(Sink::Log {
            file,
            label: label.to_owned(),
        })
    }

    pub(crate) fn buffer() -> io::Result<(Self, PipeWriter)> {
        Self::start(Sink::Buffer(vec![]))
    }

    fn start(sink: Sink) -> io::Result<(Self, PipeWriter)> {
        let (read, write) = io::pipe()?;
        let closing = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let closing = closing.clone();
            move || copy(read, sink, &closing)
        });
        Ok((Self { closing, thread }, write))
    }

    /// Collect the remaining output of a step whose process group has ended. A process that left
    /// the group can hold the pipe open, so end of file may never arrive.
    pub(crate) fn finish(self, interrupt: &Interrupt) -> io::Result<Vec<u8>> {
        self.closing.store(true, Ordering::SeqCst);
        let mut deadline = None;
        while !self.thread.is_finished() {
            // Wait for a slow stdout consumer unless the user wants to stop.
            if interrupt.is_set()
                && Instant::now()
                    > *deadline.get_or_insert_with(|| Instant::now() + INTERRUPT_GRACE)
            {
                return Err(io::Error::other("stdout blocked while stopping"));
            }
            thread::sleep(POLL);
        }
        self.thread.join().expect("output reader panicked")
    }
}

fn copy(mut read: PipeReader, mut sink: Sink, closing: &AtomicBool) -> io::Result<Vec<u8>> {
    let mut chunk = [0; 8192];
    let mut pending = Vec::new();
    // After the group ends, its unread output is already in the pipe and fits its capacity.
    let mut remaining = PIPE_CAPACITY;
    while remaining > 0 {
        // Load before polling so that an empty pipe afterwards means nothing is left.
        let closing = closing.load(Ordering::SeqCst);
        if !readable(&read, if closing { Duration::ZERO } else { POLL })? {
            if closing {
                break;
            }
            continue;
        }
        let count = match read.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if closing {
            remaining = remaining.saturating_sub(count);
        }
        let received = &chunk[..count];
        match &mut sink {
            Sink::Buffer(buffer) => buffer.extend_from_slice(received),
            Sink::Log { file, label } => {
                file.write_all(received)?;
                let held = pending.len();
                pending.extend_from_slice(received);
                // The held bytes are an unfinished line, so only the new bytes can end one.
                if let Some(newline) = received.iter().rposition(|&b| b == b'\n') {
                    let end = held + newline;
                    print_lines(label, &pending[..=end])?;
                    pending.drain(..=end);
                }
            }
        }
    }
    match sink {
        Sink::Buffer(buffer) => Ok(buffer),
        Sink::Log { label, .. } => {
            print_lines(&label, &pending)?;
            Ok(vec![])
        }
    }
}

fn readable(read: &PipeReader, timeout: Duration) -> io::Result<bool> {
    let mut fds = [PollFd::new(read.as_fd(), PollFlags::POLLIN)];
    let timeout = PollTimeout::try_from(timeout).expect("poll timeout out of range");
    loop {
        match poll(&mut fds, timeout) {
            Ok(ready) => return Ok(ready > 0),
            Err(Errno::EINTR) => (),
            Err(e) => return Err(e.into()),
        }
    }
}

fn print_lines(label: &str, text: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for line in text.split_inclusive(|&b| b == b'\n') {
        out.write_all(label.as_bytes())?;
        out.write_all(line)?;
        if !line.ends_with(b"\n") {
            out.write_all(b"\n")?;
        }
    }
    out.flush()
}
