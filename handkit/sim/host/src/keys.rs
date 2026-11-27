//! Keyboard (single keys without Enter) and the stop signals.
//!
//! Space = software e-stop, Ctrl-C (SIGINT), SIGTERM and SIGHUP = e-stop and exit. The terminal
//! keeps ISIG so Ctrl-C still raises SIGINT; the handler only sets a flag, the control loop
//! does the bus work.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);
static SAVED: Mutex<Option<libc::termios>> = Mutex::new(None);

extern "C" fn on_signal(_sig: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

pub fn install_signals() {
    unsafe {
        for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(s, on_signal as *const () as libc::sighandler_t);
        }
    }
}

/// A stop signal arrived.
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Puts stdin in single-key mode (no line buffering, no echo, reads never block). No-op when
/// stdin is not a terminal; returns whether keys are available.
pub fn raw_stdin() -> bool {
    unsafe {
        if libc::isatty(0) != 1 {
            return false;
        }
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut t) != 0 {
            return false;
        }
        if let Ok(mut g) = SAVED.lock() {
            if g.is_none() {
                *g = Some(t);
            }
        }
        t.c_lflag &= !(libc::ICANON | libc::ECHO);
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = 0;
        libc::tcsetattr(0, libc::TCSANOW, &t) == 0
    }
}

/// Restores the terminal (idempotent; also called from the panic hook).
pub fn restore_stdin() {
    let saved = match SAVED.lock() {
        Ok(mut g) => g.take(),
        Err(e) => e.into_inner().take(),
    };
    if let Some(t) = saved {
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &t);
        }
    }
}

/// Next key pressed, if any.
pub fn key() -> Option<u8> {
    let mut b = [0u8; 1];
    let n = unsafe { libc::read(0, b.as_mut_ptr() as *mut libc::c_void, 1) };
    if n == 1 { Some(b[0]) } else { None }
}
