//! Nonblocking host USART transport with active-low RTS/CTS.

use harp_device::runtime::{Action, Application, Device};
use harp_protocol::MAX_FRAME_LEN;

unsafe extern "C" {
    fn harp_avr_host_read() -> i16;
    fn harp_avr_host_ready() -> u8;
    fn harp_avr_host_clear(closed: bool);
    fn harp_avr_host_write(byte: u8) -> u8;
    fn harp_avr_host_idle() -> u8;
}

pub(crate) struct UartTransport {
    reply: [u8; MAX_FRAME_LEN],
    sent: usize,
    len: usize,
    transmitting: bool,
    action: Option<Action>,
    blocked_since: Option<u64>,
    closed: bool,
}

impl UartTransport {
    pub(crate) fn new() -> Self {
        Self {
            reply: [0; MAX_FRAME_LEN],
            sent: 0,
            len: 0,
            transmitting: false,
            action: None,
            blocked_since: None,
            closed: false,
        }
    }

    pub(crate) fn check_connection<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &mut Device<A, N, Q>,
        now: u64,
    ) {
        // SAFETY: These calls sample CTS and reset only the host RX queue.
        if unsafe { harp_avr_host_ready() } != 0 {
            self.blocked_since = None;
            if self.closed {
                unsafe { harp_avr_host_clear(false) };
                self.closed = false;
            }
        } else if !self.closed
            && now.wrapping_sub(*self.blocked_since.get_or_insert(now)) >= 3_000_000
        {
            device.disconnect_at(now);
            self.len = self.sent;
            self.action = None;
            unsafe { harp_avr_host_clear(true) };
            self.closed = true;
        }
    }

    /// Move one byte, retaining a pending reply until it is fully sent.
    pub(crate) fn poll<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &mut Device<A, N, Q>,
        now: u64,
    ) -> bool {
        if self.closed {
            return false;
        }
        let mut dirty = false;
        if self.sent < self.len {
            // SAFETY: The shim tests CTS and the TX data register.
            if unsafe { harp_avr_host_write(self.reply[self.sent]) } != 0 {
                self.sent += 1;
                self.transmitting = true;
            }
        } else if let Some(action) = &self.action {
            // The last write must leave the shift register before RESET.
            // SAFETY: Only this transport writes to the host USART.
            if !self.transmitting || unsafe { harp_avr_host_idle() } != 0 {
                crate::runtime::reset(action);
            }
        } else if self.queue_response(device, now) {
            dirty = true;
        } else {
            // SAFETY: The shim synchronizes the interrupt-owned receive queue.
            let byte = unsafe { harp_avr_host_read() };
            let frame = match byte {
                -2 => {
                    device.disconnect_at(now);
                    None
                }
                -1 => None,
                byte => {
                    dirty = true;
                    device.receive(byte as u8, now)
                }
            };
            if let Some(frame) = frame {
                self.sent = 0;
                self.len = frame.len();
                self.reply[..self.len].copy_from_slice(frame);
            }
            self.action = device.take_action();
        }

        dirty
    }

    #[inline(never)]
    fn queue_response<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &mut Device<A, N, Q>,
        now: u64,
    ) -> bool {
        self.sent = 0;
        self.len = copy_frame(device.next_dump(now), &mut self.reply)
            .or_else(|| copy_frame(device.next_response(now), &mut self.reply))
            .unwrap_or(0);
        self.action = device.take_action();
        self.len != 0 || self.action.is_some()
    }

    pub(crate) fn queue_events<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &mut Device<A, N, Q>,
        now: u64,
    ) {
        if !self.closed
            && self.sent == self.len
            && self.action.is_none()
            && !self.queue_response(device, now)
        {
            self.sent = 0;
            self.len = copy_frame(device.periodic(now), &mut self.reply)
                .or_else(|| copy_frame(device.next_event(now), &mut self.reply))
                .unwrap_or(0);
        }
    }
}

fn copy_frame(frame: Option<&[u8]>, reply: &mut [u8]) -> Option<usize> {
    let frame = frame?;
    reply[..frame.len()].copy_from_slice(frame);
    Some(frame.len())
}
