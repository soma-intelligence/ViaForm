//! Serial port access without a serial crate: `std::fs::OpenOptions` plus libc termios.
//!
//! 1,000,000 baud is not a POSIX rate. On macOS it is set with the `IOSSIOSPEED` ioctl after
//! `tcsetattr` (any later `tcsetattr` would reset it, so the port is configured once). The
//! receive latency of the macOS serial driver is lowered with `IOSSDATALAT` (microseconds).
//! On Linux `B1000000` exists and is used directly.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::sync::Mutex;

use handkit_fw_core::feetech;

/// Byte pipe to one bus adapter. `read_avail` never blocks (returns 0 when nothing arrived).
pub trait Link {
    fn write_all(&mut self, b: &[u8]) -> io::Result<()>;
    fn read_avail(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// `_IOW('T', 2, speed_t)`: set an arbitrary baud rate (IOKit/serial/ioss.h).
#[cfg(target_os = "macos")]
const IOSSIOSPEED: libc::c_ulong = 0x8008_5402;
/// `_IOW('T', 0, unsigned long)`: receive latency in microseconds (IOKit/serial/ioss.h).
#[cfg(target_os = "macos")]
const IOSSDATALAT: libc::c_ulong = 0x8008_5400;

/// Open tty file descriptors, for the emergency torque-off of the panic hook.
static EMERGENCY_FDS: Mutex<Vec<RawFd>> = Mutex::new(Vec::new());

/// Writes the torque-off broadcast (address 40 = 0, the same on both series) three times on
/// every open adapter. Used by the panic hook and the signal path; errors are ignored.
pub fn emergency_torque_off_all() {
    let mut p = [0u8; 16];
    let n = feetech::encode_write(feetech::BROADCAST, feetech::sts::TORQUE_ENABLE, &[0], &mut p);
    let fds = match EMERGENCY_FDS.lock() {
        Ok(g) => g.clone(),
        Err(e) => e.into_inner().clone(),
    };
    for fd in fds {
        for _ in 0..handkit_fw_core::ESTOP_REPEAT {
            unsafe {
                libc::write(fd, p.as_ptr() as *const libc::c_void, n);
            }
            // The packets must not merge on the wire: 1 Mbps, 8 bytes = 80 us.
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }
}

/// One USB serial adapter (`/dev/cu.*` on macOS, not `/dev/tty.*`, which waits for carrier).
pub struct Tty {
    file: File,
}

fn os_err<T>(what: &str) -> io::Result<T> {
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("{what}: {e}")))
}

impl Tty {
    /// Opens `path` exclusively, raw 8N1, no flow control, non-blocking, at `baud`.
    /// `latency_us` > 0 sets the macOS driver receive latency (ignored elsewhere).
    pub fn open(path: &str, baud: u32, latency_us: u32) -> io::Result<Tty> {
        let file = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(path)?;
        let fd = file.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, libc::TIOCEXCL as _) != 0 {
                return os_err("TIOCEXCL (port busy?)");
            }
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut t) != 0 {
                return os_err("tcgetattr");
            }
            libc::cfmakeraw(&mut t);
            t.c_cflag |= libc::CLOCAL | libc::CREAD | libc::CS8;
            t.c_cflag &= !(libc::PARENB | libc::CSTOPB | libc::CRTSCTS);
            t.c_iflag &= !(libc::IXON | libc::IXOFF | libc::IXANY);
            t.c_cc[libc::VMIN] = 0;
            t.c_cc[libc::VTIME] = 0;
            set_speed(fd, &mut t, baud)?;
            #[cfg(target_os = "macos")]
            if latency_us > 0 {
                let lat: libc::c_ulong = latency_us as libc::c_ulong;
                // Not every driver implements it: a failure is not fatal.
                libc::ioctl(fd, IOSSDATALAT, &lat);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = latency_us;
            libc::tcflush(fd, libc::TCIOFLUSH);
        }
        if let Ok(mut g) = EMERGENCY_FDS.lock() {
            g.push(fd);
        }
        Ok(Tty { file })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
}

#[cfg(target_os = "macos")]
unsafe fn set_speed(fd: RawFd, t: &mut libc::termios, baud: u32) -> io::Result<()> {
    unsafe {
        // A standard rate for tcsetattr, then the real one through IOSSIOSPEED.
        libc::cfsetspeed(t, libc::B115200);
        if libc::tcsetattr(fd, libc::TCSANOW, t) != 0 {
            return os_err("tcsetattr");
        }
        let speed: libc::speed_t = baud as libc::speed_t;
        if libc::ioctl(fd, IOSSIOSPEED, &speed) != 0 {
            let e = io::Error::last_os_error();
            // ENOTTY: not a serial driver at all (a pty, used to run against an emulator).
            if e.raw_os_error() == Some(libc::ENOTTY) {
                eprintln!("warning: not a serial driver (pty?): baud rate not set");
                return Ok(());
            }
            return Err(io::Error::new(e.kind(), format!("IOSSIOSPEED (driver refuses {baud} baud): {e}")));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
unsafe fn set_speed(fd: RawFd, t: &mut libc::termios, baud: u32) -> io::Result<()> {
    let b = match baud {
        1_000_000 => libc::B1000000,
        500_000 => libc::B500000,
        115_200 => libc::B115200,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsupported baud on Linux")),
    };
    unsafe {
        libc::cfsetspeed(t, b);
        if libc::tcsetattr(fd, libc::TCSANOW, t) != 0 {
            return os_err("tcsetattr");
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
unsafe fn set_speed(_fd: RawFd, _t: &mut libc::termios, _baud: u32) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "set 1 Mbps with stty on this OS"))
}

impl Link for Tty {
    fn write_all(&mut self, mut b: &[u8]) -> io::Result<()> {
        let fd = self.fd();
        let t0 = std::time::Instant::now();
        while !b.is_empty() {
            let n = unsafe { libc::write(fd, b.as_ptr() as *const libc::c_void, b.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted {
                    if t0.elapsed().as_millis() > 100 {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "serial write stalled 100 ms"));
                    }
                    std::thread::yield_now();
                    continue;
                }
                return Err(e);
            }
            b = &b[n as usize..];
        }
        Ok(())
    }

    fn read_avail(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(self.fd(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted {
                return Ok(0);
            }
            return Err(e);
        }
        Ok(n as usize)
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        let fd = self.fd();
        if let Ok(mut g) = EMERGENCY_FDS.lock() {
            g.retain(|&x| x != fd);
        }
    }
}
