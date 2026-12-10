use crate::{POLL, interrupt::Interrupt};
use nix::{
    errno::Errno,
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    io,
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

const TERM_GRACE: Duration = Duration::from_secs(2);

pub(crate) enum Ended {
    Exited(ExitStatus),
    Interrupted,
    TimedOut,
}

/// A step's processes. The leader heads its own process group.
pub(crate) struct ProcessGroup {
    child: Child,
}

impl ProcessGroup {
    // Dropping the command closes our copies of the output pipes, so readers can see end of file.
    pub(crate) fn spawn(mut cmd: Command) -> io::Result<Self> {
        let child = cmd.process_group(0).spawn()?;
        Ok(Self { child })
    }

    /// Wait for the leader, then stop whatever is left in the group.
    pub(crate) fn finish(
        mut self,
        interrupt: &Interrupt,
        deadline: Option<Instant>,
    ) -> io::Result<Ended> {
        let ended = self.wait_for_leader(interrupt, deadline);
        // Background descendants can still hold the output pipes or files open.
        self.terminate()?;
        ended
    }

    /// SIGTERM, a grace period, then SIGKILL. Timeouts and interrupts share this path.
    fn terminate(&mut self) -> io::Result<()> {
        if !self.signal(Signal::SIGTERM)? {
            return Ok(());
        }
        let deadline = Instant::now() + TERM_GRACE;
        while Instant::now() < deadline {
            if !self.signal(None)? {
                return Ok(());
            }
            thread::sleep(POLL);
        }
        match killpg(self.group(), Signal::SIGKILL) {
            Ok(()) | Err(Errno::ESRCH) => (),
            Err(e) => return Err(e.into()),
        }
        self.child.wait()?;
        Ok(())
    }

    /// Signal the group and report whether any process remains in it.
    fn signal(&mut self, signal: impl Into<Option<Signal>>) -> io::Result<bool> {
        // An unreaped leader would keep the group alive.
        self.child.try_wait()?;
        match killpg(self.group(), signal) {
            // macOS reports EPERM while the group holds only zombies that await reaping.
            Ok(()) | Err(Errno::EPERM) => Ok(true),
            Err(Errno::ESRCH) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    // `pid_t` is `i32`; `Child::id` is that process id as `u32`.
    #[allow(clippy::cast_possible_wrap)]
    fn group(&self) -> Pid {
        Pid::from_raw(self.child.id() as i32)
    }

    fn wait_for_leader(
        &mut self,
        interrupt: &Interrupt,
        deadline: Option<Instant>,
    ) -> io::Result<Ended> {
        loop {
            if interrupt.is_set() {
                return Ok(Ended::Interrupted);
            }
            if let Some(status) = self.child.try_wait()? {
                return Ok(Ended::Exited(status));
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(Ended::TimedOut);
            }
            thread::sleep(POLL);
        }
    }
}
