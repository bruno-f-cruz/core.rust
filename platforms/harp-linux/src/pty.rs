use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::path::{Path, PathBuf};

use nix::fcntl::OFlag;
use nix::sys::termios::{FlushArg, tcflush};
use serialport::{ClearBuffer, SerialPort, TTYPort};

use crate::POLL_INTERVAL;
use crate::port::set_nonblocking;

/// The device end of a pseudo-terminal pair. Clients open the other end.
pub struct Pty {
    device: TTYPort,
    client: PathBuf,
    link: Option<PathBuf>,
}

impl Pty {
    pub fn new(link: Option<&Path>) -> io::Result<Self> {
        let (device, client) = open_pair()?;
        if let Some(link) = link {
            replace_link(&client, link)?;
        }
        Ok(Self {
            device,
            client,
            link: link.map(Into::into),
        })
    }

    pub fn path(&self) -> &Path {
        self.link.as_ref().unwrap_or(&self.client)
    }

    pub fn io(&mut self) -> &mut dyn SerialPort {
        &mut self.device
    }

    /// Whether data arrived from a client that closed the port unnoticed.
    pub fn has_stale_input(&self) -> io::Result<bool> {
        Ok(self.device.bytes_to_read()? != 0)
    }

    /// Prepare a closed port for the next client.
    ///
    /// The last close of a real port drops unread data and any exclusive lock.
    /// Here both survive because the device end stays open. Discard the data.
    /// Most clients unlock the port, but not when they are killed. No other
    /// process can unlock or open it then, so replace the pair.
    pub fn recycle(&mut self) -> io::Result<()> {
        self.device.clear(ClearBuffer::Output)?;
        // Keep the input of a client that has already reopened the port.
        if self.is_closed() {
            self.device.clear(ClearBuffer::Input)?;
        }
        let client = OpenOptions::new()
            .read(true)
            .custom_flags(OFlag::O_NOCTTY.bits())
            .open(&self.client);
        if let Ok(client) = &client {
            // Replies already delivered to the client end, but not read.
            tcflush(client.as_raw_fd(), FlushArg::TCIFLUSH)?;
        }
        // The lock can also belong to a client that has just opened the port.
        if client.is_err() && self.is_closed() {
            (self.device, self.client) = open_pair()?;
            match &self.link {
                Some(link) => replace_link(&self.client, link)?,
                None => eprintln!(
                    "The last client left the port locked. Now listening on {}",
                    self.client.display()
                ),
            }
        }
        Ok(())
    }

    /// Reading, even nothing, is a broken pipe while no client is connected.
    fn is_closed(&mut self) -> bool {
        matches!(self.device.read(&mut []), Err(error) if error.kind() == ErrorKind::BrokenPipe)
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if let Some(link) = &self.link
            && fs::read_link(link).is_ok_and(|target| target == self.client)
        {
            let _ = fs::remove_file(link);
        }
    }
}

fn open_pair() -> io::Result<(TTYPort, PathBuf)> {
    // The client end starts in raw mode and is closed here, so the device end
    // can tell when a client has it open.
    let (mut device, client) = TTYPort::pair()?;
    let path = client.name().ok_or(ErrorKind::NotFound)?;
    device.set_timeout(POLL_INTERVAL)?;
    set_nonblocking(&device)?;
    Ok((device, path.into()))
}

/// Point `link` at `target`, replacing only a link to another pseudo-terminal,
/// such as one left by a killed process.
fn replace_link(target: &Path, link: &Path) -> io::Result<()> {
    if fs::read_link(link).is_ok_and(|old| old.starts_with("/dev/pts")) {
        fs::remove_file(link)?;
    }
    symlink(target, link).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot create {}: {error}", link.display()),
        )
    })
}
