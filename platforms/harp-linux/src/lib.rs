//! Run a Harp device on a computer, with the same core as the firmware.
//!
//! On Linux, [`Port::create`] makes a virtual serial port that Harp clients
//! can open. [`Port::open`] serves the device on an existing serial port, on
//! Windows too.
//!
//! ```no_run
//! # #[cfg(target_os = "linux")]
//! # fn example<App: harp_device::runtime::Application>() -> std::io::Result<()> {
//! use harp_linux::{Port, run, stop_on_signal};
//!
//! let port = Port::create(Some("/tmp/my-device".as_ref()))?;
//! run(port, stop_on_signal()?, |app: &mut App, events| {
//!     // Read inputs and send events, as in the firmware's main loop.
//! })
//! # }
//! ```

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

use harp_device::runtime::{Action, Application, Device, Events};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

mod port;
#[cfg(target_os = "linux")]
mod pty;

pub use port::Port;

/// The longest wait for input, which bounds the delay of a due event.
const POLL_INTERVAL: Duration = Duration::from_millis(1);

/// Monotonic microseconds since the first call.
pub fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

/// Return a flag that Ctrl+C or SIGTERM sets. A second signal ends the process
/// at once. Call this once, from `main`.
pub fn stop_on_signal() -> io::Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        // Registered first, so it sees the flag as the previous signal left it.
        flag::register_conditional_default(signal, stop.clone())?;
        flag::register(signal, stop.clone())?;
    }
    Ok(stop)
}

/// Run a device until `stop` is set or a client requests the bootloader.
///
/// `service` runs about once per millisecond, and more often under traffic. A
/// reset request restarts the device and its clock but keeps the port open.
/// To control the loop or the device yourself, call [`Port::poll`] instead.
pub fn run<A: Application>(
    port: Port,
    stop: Arc<AtomicBool>,
    service: impl FnMut(&mut A, &mut Events<'_, A::Message>),
) -> io::Result<()> {
    run_with_schedule::<A, 0>(port, stop, service)
}

/// As [`run`], with capacity for `Q` scheduled controller requests.
pub fn run_with_schedule<A: Application, const Q: usize>(
    mut port: Port,
    stop: Arc<AtomicBool>,
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message>),
) -> io::Result<()> {
    let mut device = Device::<A, 64, Q>::new(now_us());
    eprintln!("{} listening on {}", A::NAME, port.name());
    while !stop.load(Ordering::Relaxed) {
        device.service(now_us(), &mut service);
        match port.poll(&mut device)? {
            Some(Action::Reboot) => device = Device::new(now_us()),
            Some(Action::Bootloader) => {
                eprintln!("Bootloader requested. Exiting.");
                // Closing a virtual port discards what the client has not read.
                thread::sleep(Duration::from_millis(100));
                break;
            }
            None => {}
        }
    }
    Ok(())
}
