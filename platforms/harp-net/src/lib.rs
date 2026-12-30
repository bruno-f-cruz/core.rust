#![no_std]

//! Single-controller Harp TCP transport for firmware using Embassy networking.

use core::{
    future::{Future, poll_fn},
    pin::{Pin, pin},
    task::Poll,
};

use embassy_net::{Stack, tcp::TcpSocket};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use harp_device::runtime::{Action, Application, Device, Events};
use harp_protocol::{MAX_FRAME_LEN, MIN_FRAME_LEN};

pub const PORT: u16 = 4000;
pub const SOCKET_BUFFER: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(2);

/// Serve one controller at a time. The caller owns the device and socket buffers.
/// Return a reset action after queued bytes receive TCP acknowledgement.
pub async fn serve<A: Application, const N: usize>(
    stack: Stack<'_>,
    device: &mut Device<A, N>,
    rx: &mut [u8],
    tx: &mut [u8],
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message, N>),
) -> Action {
    device.disconnect_at(now_us());
    loop {
        let mut socket = TcpSocket::new(stack, rx, tx);
        socket.set_nagle_enabled(false);
        socket.set_keep_alive(Some(Duration::from_secs(5)));
        socket.set_timeout(Some(Duration::from_secs(30)));

        // Keep a single accept future while servicing the application.
        let accepted = {
            let mut accept = pin!(socket.accept(PORT));
            loop {
                if let Poll::Ready(result) = poll_once(accept.as_mut()).await {
                    break result.is_ok();
                }
                device.service(now_us(), &mut service);
                Timer::after_millis(10).await;
            }
        };
        if !accepted {
            Timer::after_millis(10).await;
            continue;
        }
        let action = session(&mut socket, stack, device, &mut service).await;
        socket.abort();
        let _ = with_timeout(TIMEOUT, socket.flush()).await;
        device.disconnect_at(now_us());
        if let Some(action) = action {
            return action;
        }
    }
}

async fn session<A: Application, const N: usize>(
    socket: &mut TcpSocket<'_>,
    stack: Stack<'_>,
    device: &mut Device<A, N>,
    service: &mut impl FnMut(&mut A, &mut Events<'_, A::Message, N>),
) -> Option<Action> {
    let mut input = Request::new();
    let mut output = [0; MAX_FRAME_LEN];
    let mut frame_started = Instant::now();
    let mut pending = 0..0;
    let mut sent_at = Instant::now();
    let mut dump = false;
    let mut action = None;
    let config = stack.config_v4();
    loop {
        let now = now_us();
        device.service(now, &mut *service);
        if !stack.is_link_up() || stack.config_v4() != config || !socket.may_recv() {
            return None;
        }
        if !pending.is_empty() {
            match poll_once(pin!(socket.write(&output[pending.clone()]))).await {
                Poll::Ready(Ok(written)) if written > 0 => {
                    pending.start += written;
                    sent_at = Instant::now();
                }
                Poll::Ready(Err(_)) => return None,
                _ => {}
            }
            if sent_at.elapsed() >= TIMEOUT {
                return None;
            }
        } else if action.is_some() {
            match poll_once(pin!(socket.flush())).await {
                Poll::Ready(Ok(())) => return action,
                Poll::Ready(Err(_)) => return None,
                Poll::Pending => {}
            }
            if sent_at.elapsed() >= TIMEOUT {
                return None;
            }
        } else if dump {
            pending = copy(device.next_dump(now), &mut output);
            dump = !pending.is_empty();
            sent_at = Instant::now();
        } else {
            if input.used != 0 && frame_started.elapsed() >= TIMEOUT {
                return None;
            }
            let count = match poll_once(pin!(socket.read(input.remaining()?))).await {
                Poll::Ready(Ok(count)) if count > 0 => count,
                Poll::Ready(_) => return None,
                Poll::Pending => 0,
            };
            if count != 0 {
                if input.used == 0 {
                    frame_started = Instant::now();
                }
                if let Some(request) = input.advance(count).ok()? {
                    for &byte in request {
                        if let Some(reply) = device.receive(byte, now) {
                            pending = copy(Some(reply), &mut output);
                        }
                    }
                    dump = true;
                    action = device.take_action();
                    sent_at = Instant::now();
                    continue;
                }
            }
            pending = copy(device.periodic(now), &mut output);
            if pending.is_empty() {
                pending = copy(device.next_event(now), &mut output);
            }
            sent_at = Instant::now();
        }
        Timer::after_millis(1).await;
    }
}

#[derive(Debug)]
struct InvalidLength;

struct Request {
    bytes: [u8; MAX_FRAME_LEN],
    used: usize,
}

impl Request {
    const fn new() -> Self {
        Self {
            bytes: [0; MAX_FRAME_LEN],
            used: 0,
        }
    }

    fn frame_end(&self) -> Option<usize> {
        if self.used < 2 {
            return Some(2);
        }
        let end = usize::from(self.bytes[1]) + 2;
        (end >= MIN_FRAME_LEN).then_some(end)
    }

    fn remaining(&mut self) -> Option<&mut [u8]> {
        let end = self.frame_end()?;
        Some(&mut self.bytes[self.used..end])
    }

    // An impossible frame length ends the session.
    fn advance(&mut self, count: usize) -> Result<Option<&[u8]>, InvalidLength> {
        self.used += count;
        let end = self.frame_end().ok_or(InvalidLength)?;
        if self.used < 2 || self.used != end {
            return Ok(None);
        }
        self.used = 0;
        Ok(Some(&self.bytes[..end]))
    }
}

fn copy(frame: Option<&[u8]>, output: &mut [u8]) -> core::ops::Range<usize> {
    let Some(frame) = frame else { return 0..0 };
    output[..frame.len()].copy_from_slice(frame);
    0..frame.len()
}

pub fn now_us() -> u64 {
    Instant::now().as_micros()
}

// Read/write only change socket state when they return Ready. Keep Accept pinned
// across polls because its first poll also starts the listener.
async fn poll_once<F: Future>(mut future: Pin<&mut F>) -> Poll<F::Output> {
    poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maximum_frame_can_arrive_one_byte_at_a_time() {
        let mut input = Request::new();
        let mut packet = [42; MAX_FRAME_LEN];
        packet[1] = 255;
        for (index, byte) in packet.into_iter().enumerate() {
            input.remaining().unwrap()[0] = byte;
            let frame = input.advance(1).unwrap();
            if index == MAX_FRAME_LEN - 1 {
                assert_eq!(frame, Some(packet.as_slice()));
            } else {
                assert!(frame.is_none());
            }
        }
        assert_eq!(input.remaining().unwrap().len(), 2);
    }

    #[test]
    fn impossible_lengths_close_the_stream() {
        let mut input = Request::new();
        input.remaining().unwrap().copy_from_slice(&[1, 0]);
        assert!(input.advance(2).is_err());
    }
}
