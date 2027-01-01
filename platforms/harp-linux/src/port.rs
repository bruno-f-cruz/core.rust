use std::io::{self, ErrorKind};
#[cfg(target_os = "linux")]
use std::path::Path;

use harp_device::runtime::{Action, Application, Device};
use harp_protocol::MAX_FRAME_LEN;
use serialport::SerialPort;

#[cfg(target_os = "linux")]
use crate::pty::Pty;
use crate::{POLL_INTERVAL, now_us};

/// USB CDC ports ignore the baud rate. This applies to a real UART.
const BAUD_RATE: u32 = 115_200;

enum Link {
    Serial(Box<dyn SerialPort>, String),
    #[cfg(target_os = "linux")]
    Virtual(Pty),
}

/// A serial port that carries one Harp device.
pub struct Port {
    link: Link,
    connected: bool,
    input: [u8; 64],
    input_start: usize,
    input_end: usize,
    output: [u8; MAX_FRAME_LEN],
    output_start: usize,
    output_end: usize,
    dump: bool,
    action: Option<Action>,
}

impl Port {
    /// Create a virtual serial port. `link` is an optional symbolic link to
    /// it, removed on drop. Without one the port has a `/dev/pts` path, which
    /// changes when a client is killed and leaves the port locked.
    #[cfg(target_os = "linux")]
    pub fn create(link: Option<&Path>) -> io::Result<Self> {
        Ok(Self::new(Link::Virtual(Pty::new(link)?)))
    }

    /// Open an existing serial port. It cannot tell when the client closes the
    /// other end, so the device keeps its mode until the client changes it.
    pub fn open(path: &str) -> io::Result<Self> {
        let port = serialport::new(path, BAUD_RATE)
            .timeout(POLL_INTERVAL)
            .open_native()?;
        #[cfg(unix)]
        set_nonblocking(&port)?;
        Ok(Self::new(Link::Serial(Box::new(port), path.into())))
    }

    fn new(link: Link) -> Self {
        Self {
            link,
            connected: false,
            input: [0; 64],
            input_start: 0,
            input_end: 0,
            output: [0; MAX_FRAME_LEN],
            output_start: 0,
            output_end: 0,
            dump: false,
            action: None,
        }
    }

    /// The path a client opens, or this end's name for an existing port.
    pub fn name(&self) -> String {
        match &self.link {
            Link::Serial(_, name) => name.clone(),
            #[cfg(target_os = "linux")]
            Link::Virtual(pty) => pty.path().display().to_string(),
        }
    }

    /// Make one bounded pass through the Harp session, waiting up to 1 ms for
    /// input. Execute a returned action at once. Its reply has been sent.
    ///
    /// Closing a virtual port returns the device to Standby. Any failure of an
    /// existing port is an error.
    pub fn poll<A: Application, const Q: usize>(
        &mut self,
        device: &mut Device<A, 64, Q>,
    ) -> io::Result<Option<Action>> {
        let result = self.step(device);
        #[cfg(target_os = "linux")]
        if result.is_err()
            && let Link::Virtual(pty) = &mut self.link
        {
            // This end of a virtual port only fails while no client has it open.
            if self.connected || pty.has_stale_input()? {
                pty.recycle()?;
                self.disconnect(device);
            }
            std::thread::sleep(POLL_INTERVAL);
            return Ok(None);
        }
        result
    }

    fn step<A: Application, const Q: usize>(
        &mut self,
        device: &mut Device<A, 64, Q>,
    ) -> io::Result<Option<Action>> {
        if !self.write_pending()? {
            return Ok(None);
        }
        if self.action.is_some() {
            self.io().flush()?;
            return Ok(self.action.take());
        }
        if self.dump {
            self.dump = self.queue(device.next_dump(now_us()));
            if self.dump {
                self.write_pending()?;
                return Ok(None);
            }
        }

        if self.queue(device.next_response(now_us())) {
            self.dump = true;
            self.action = device.take_action();
            self.write_pending()?;
            return Ok(None);
        }
        if let Some(action) = device.take_action() {
            return Ok(Some(action));
        }

        if self.input_start == self.input_end {
            self.input_start = 0;
            self.input_end = 0;
            // Send due events before each read, even when the client always
            // has more input waiting. The core's queue bounds this loop.
            while self.connected && self.queue_event(device) {
                if !self.write_pending()? {
                    return Ok(None);
                }
            }
            let mut input = self.input;
            self.input_end = match ready(self.io().read(&mut input))? {
                Some(0) => return Err(ErrorKind::UnexpectedEof.into()),
                count => count.unwrap_or(0),
            };
            self.input = input;
            self.connected = true;
        }
        while self.input_start < self.input_end {
            let byte = self.input[self.input_start];
            self.input_start += 1;
            let replied = self.queue(device.receive(byte, now_us()));
            let action = device.take_action();
            if replied {
                self.dump = true;
                self.action = action;
                self.write_pending()?;
                return Ok(None);
            }
            if action.is_some() {
                return Ok(action);
            }
        }
        Ok(None)
    }

    fn io(&mut self) -> &mut dyn SerialPort {
        match &mut self.link {
            Link::Serial(port, _) => port.as_mut(),
            #[cfg(target_os = "linux")]
            Link::Virtual(pty) => pty.io(),
        }
    }

    fn queue_event<A: Application, const Q: usize>(
        &mut self,
        device: &mut Device<A, 64, Q>,
    ) -> bool {
        self.queue(device.periodic(now_us())) || self.queue(device.next_event(now_us()))
    }

    fn queue(&mut self, frame: Option<&[u8]>) -> bool {
        let bytes = frame.unwrap_or_default();
        self.output[..bytes.len()].copy_from_slice(bytes);
        self.output_end = bytes.len();
        !bytes.is_empty()
    }

    /// Return whether the whole frame was accepted. The rest stays pending
    /// while the client is not reading.
    fn write_pending(&mut self) -> io::Result<bool> {
        while self.output_start < self.output_end {
            let (output, start, end) = (self.output, self.output_start, self.output_end);
            match ready(self.io().write(&output[start..end]))? {
                None | Some(0) => return Ok(false),
                Some(written) => self.output_start += written,
            }
        }
        self.output_start = 0;
        self.output_end = 0;
        Ok(true)
    }

    #[cfg(target_os = "linux")]
    fn disconnect<A: Application, const Q: usize>(&mut self, device: &mut Device<A, 64, Q>) {
        self.connected = false;
        self.input_start = 0;
        self.input_end = 0;
        self.output_start = 0;
        self.output_end = 0;
        self.dump = false;
        self.action = None;
        device.disconnect_at(now_us());
    }
}

/// Without this, a write blocks while the client is not reading.
#[cfg(unix)]
pub(crate) fn set_nonblocking(port: &serialport::TTYPort) -> io::Result<()> {
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use std::os::fd::AsRawFd;

    fcntl(port.as_raw_fd(), FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    Ok(())
}

/// Return `None` when the port was not ready in time.
fn ready(result: io::Result<usize>) -> io::Result<Option<usize>> {
    match result {
        Ok(count) => Ok(Some(count)),
        Err(error) => match error.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted => Ok(None),
            _ => Err(error),
        },
    }
}
