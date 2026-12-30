//! Bounded captured events. Queue access and transport scheduling belong to the
//! application; interrupt/task synchronization is supplied by the platform.

use crate::{MAX_REPLY_PAYLOAD, RegisterValue};
use harp_protocol::{Error, Frame, LOCAL_PORT, MessageKind, MessageType, Payload, Timestamp};

/// A payload and the Harp timestamp captured with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event<T> {
    /// The register that the event reports.
    pub address: u8,
    /// When the value was captured.
    pub timestamp: Timestamp,
    /// The payload.
    pub value: T,
}

impl<T: RegisterValue + Copy> Event<T> {
    /// Encodes an event without consuming it. A short output leaves it intact.
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        if T::COUNT == 0 {
            return Err(Error::InvalidPayloadLength);
        }
        if T::COUNT > MAX_REPLY_PAYLOAD / T::TYPE.width() {
            return Err(Error::FrameTooLong);
        }
        let mut bytes = [0; MAX_REPLY_PAYLOAD];
        let payload = &mut bytes[..T::COUNT * T::TYPE.width()];
        self.value.encode(payload);
        Frame {
            message_type: MessageType {
                kind: MessageKind::Event,
                error: false,
            },
            address: self.address,
            port: LOCAL_PORT,
            timestamp: Some(self.timestamp),
            payload: Payload::new(Some(T::TYPE), payload)?,
        }
        .encode(output)
    }
}

/// Fixed-capacity FIFO. An event remains at the front until explicitly removed.
/// On a partial transport write, retain the encoded bytes and resume at the
/// written offset; remove the event only once the entire frame has been sent.
///
/// Use an enum of typed event variants as the item to preserve ordering
/// across registers with different payload types.
pub struct EventQueue<T, const N: usize> {
    slots: [Option<T>; N],
    head: usize,
    len: usize,
}

impl<T, const N: usize> Default for EventQueue<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> EventQueue<T, N> {
    /// Creates an empty queue.
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; N],
            head: 0,
            len: 0,
        }
    }

    /// The number of queued events.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no event is queued.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The number of events the queue can hold.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns the original event when full, including for zero capacity.
    pub fn push(&mut self, event: T) -> Result<(), T> {
        if self.len == N {
            return Err(event);
        }
        let index = (self.head + self.len) % N;
        self.slots[index] = Some(event);
        self.len += 1;
        Ok(())
    }

    /// The oldest event, which stays in the queue.
    pub fn front(&self) -> Option<&T> {
        self.slots.get(self.head)?.as_ref()
    }

    /// Acknowledge delivery and return the oldest event.
    pub fn pop(&mut self) -> Option<T> {
        if self.is_empty() {
            return None;
        }
        let event = self.slots[self.head].take();
        self.head = (self.head + 1) % N;
        self.len -= 1;
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use harp_protocol::decode_prefix;

    #[test]
    fn stalled_delivery_preserves_capture_across_resync() {
        let mut clock = Clock::new(0, 4, 31).unwrap();
        let first = Event {
            address: 32,
            timestamp: clock.capture(1),
            value: 123u16,
        };
        let mut queue = EventQueue::<_, 1>::new();
        queue.push(first).unwrap();
        clock.synchronize(3, 70);
        assert_ne!(clock.capture(3), first.timestamp);
        let event = queue.front().unwrap();
        assert_eq!(
            event.encode(&mut [0; 2]),
            Err(Error::OutputTooShort { needed: 14 })
        );
        let mut output = [0; 32];
        let len = queue.front().unwrap().encode(&mut output).unwrap();
        let (frame, _) = decode_prefix(&output[..len]).unwrap();
        assert_eq!(frame.message_type.kind, MessageKind::Event);
        assert!(!frame.message_type.error);
        assert_eq!(frame.address, first.address);
        assert_eq!(frame.timestamp, Some(first.timestamp));
        assert_eq!(frame.payload.as_bytes(), &123u16.to_le_bytes());
        assert_eq!(queue.pop(), Some(first));
        assert!(queue.is_empty());
    }

    #[test]
    fn wraparound_and_backpressure_preserve_order() {
        let mut queue = EventQueue::<_, 2>::new();
        queue.push(1).unwrap();
        queue.push(2).unwrap();
        assert_eq!(queue.push(3), Err(3));
        assert_eq!(queue.pop(), Some(1));
        queue.push(3).unwrap();
        assert_eq!(queue.front(), Some(&2));
        assert_eq!(queue.pop(), Some(2));
        assert_eq!(queue.pop(), Some(3));
        assert_eq!(queue.front(), None);
    }

    #[test]
    fn zero_capacity_returns_event() {
        let mut queue = EventQueue::<u8, 0>::new();
        assert_eq!(queue.push(1), Err(1));
        assert_eq!(queue.front(), None);
        assert_eq!(queue.pop(), None);
    }
}
