//! Termination signals for the attach client.
//!
//! SIGINT, SIGTERM and SIGHUP (the terminal window closed) end the client
//! loop through `should_quit`, so the normal path restores the terminal
//! (alternate screen, raw mode, mouse and paste modes, cursor). The signal
//! is recorded so the process then exits with 128+signal, as a shell expects
//! of a process killed by it. On Windows, ctrlc's console handler sets the
//! same flag; no exit code is recorded there.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

/// The first termination signal received, 0 for none.
static RECEIVED: AtomicI32 = AtomicI32::new(0);

/// Signals that end the client.
#[cfg(unix)]
pub(crate) const TERMINATION_SIGNALS: [i32; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

/// Catch the termination signals: record the first and set `quit`.
#[cfg(unix)]
pub(super) fn install(quit: Arc<AtomicBool>) -> io::Result<()> {
    install_for(&TERMINATION_SIGNALS, &RECEIVED, quit)
}

#[cfg(unix)]
fn install_for(
    signals: &[i32],
    received: &'static AtomicI32,
    quit: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut signals = signal_hook::iterator::Signals::new(signals)?;
    std::thread::Builder::new()
        .name("client-signals".into())
        .spawn(move || {
            for signal in signals.forever() {
                let _ = received.compare_exchange(0, signal, Ordering::AcqRel, Ordering::Acquire);
                quit.store(true, Ordering::Release);
            }
        })?;
    Ok(())
}

#[cfg(windows)]
pub(super) fn install(quit: Arc<AtomicBool>) -> io::Result<()> {
    ctrlc::set_handler(move || quit.store(true, Ordering::Release)).map_err(io::Error::other)
}

/// The exit code for a client ended by a signal: 128+signal.
pub(crate) fn exit_code_for(signal: i32) -> i32 {
    128 + signal
}

/// The exit code owed to a termination signal received so far, if any.
pub(super) fn exit_code() -> Option<i32> {
    match RECEIVED.load(Ordering::Acquire) {
        0 => None,
        signal => Some(exit_code_for(signal)),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn exit_code_is_128_plus_signal() {
        assert_eq!(exit_code_for(libc::SIGTERM), 143);
        assert_eq!(exit_code_for(libc::SIGHUP), 129);
        assert_eq!(exit_code_for(libc::SIGINT), 130);
    }

    #[test]
    fn a_signal_is_recorded_and_sets_quit() {
        // SIGUSR2 stands in for the real set: catching SIGINT/SIGTERM in the
        // test process would swallow a Ctrl-C of the test run.
        static RECEIVED_HERE: AtomicI32 = AtomicI32::new(0);
        let quit = Arc::new(AtomicBool::new(false));
        install_for(&[libc::SIGUSR2], &RECEIVED_HERE, quit.clone()).unwrap();
        signal_hook::low_level::raise(libc::SIGUSR2).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !quit.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(quit.load(Ordering::Acquire));
        assert_eq!(RECEIVED_HERE.load(Ordering::Acquire), libc::SIGUSR2);
    }
}
