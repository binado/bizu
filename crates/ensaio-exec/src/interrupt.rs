use nix::sys::signal::{SigHandler, Signal, signal};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Records the last termination signal so that steps can stop.
#[derive(Clone, Default)]
pub(crate) struct Interrupt {
    // Zero until a signal arrives.
    signal: Arc<AtomicUsize>,
}

impl Interrupt {
    /// Handle termination signals. Repeats change nothing because cleanup time is bounded, and
    /// closing a terminal or running under `timeout` can deliver the same signal twice.
    pub(crate) fn register() -> io::Result<Self> {
        let interrupt = Self::default();
        interrupt.watch(Signal::SIGINT)?;
        interrupt.watch(Signal::SIGTERM)?;
        // SAFETY: SIG_IGN runs no code in signal context.
        let hangup = unsafe { signal(Signal::SIGHUP, SigHandler::SigIgn) }?;
        // Leave hangups ignored under nohup.
        if hangup != SigHandler::SigIgn {
            interrupt.watch(Signal::SIGHUP)?;
        }
        Ok(interrupt)
    }

    fn watch(&self, signal: Signal) -> io::Result<()> {
        let number = signal as i32;
        signal_hook::flag::register_usize(number, self.signal.clone(), number as usize)?;
        Ok(())
    }

    pub(crate) fn received(&self) -> Option<Signal> {
        match self.signal.load(Ordering::SeqCst) {
            0 => None,
            number => Signal::try_from(number as i32).ok(),
        }
    }

    pub(crate) fn is_set(&self) -> bool {
        self.received().is_some()
    }
}
