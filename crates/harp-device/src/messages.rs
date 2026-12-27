//! Bounded delivery of application messages captured with Harp timestamps.

use core::num::NonZeroU64;

use harp_protocol::Timestamp;

const HALF_COUNTER_RANGE: u64 = 1 << 63;

/// The reason a message was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// Application message delivery is disabled.
    Inactive,
    /// Every slot is occupied.
    Full,
    /// The requested delay spans at least half the monotonic counter range.
    InvalidDelay,
}

struct Pending<M> {
    message: M,
    timestamp: Timestamp,
    deadline_us: Option<u64>,
}

/// A fixed-capacity queue shared by immediate and scheduled messages.
///
/// Use a single free-running microsecond counter for scheduling and polling.
/// Counter readings can wrap. Poll within half a counter cycle after a
/// deadline to preserve unambiguous deadline ordering across rollover.
pub struct Messages<M, const N: usize> {
    slots: [Option<Pending<M>>; N],
    head: usize,
    len: usize,
    scheduled: usize,
    active: bool,
    dropped: u32,
}

impl<M, const N: usize> Default for Messages<M, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M, const N: usize> Messages<M, N> {
    /// Creates an empty, inactive queue.
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; N],
            head: 0,
            len: 0,
            scheduled: 0,
            active: false,
            dropped: 0,
        }
    }

    /// Enables delivery or disables it and discards all pending messages.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
        if !active {
            while self.len > 0 {
                self.remove(0);
            }
        }
    }

    /// Counts submissions rejected for lack of space, saturating at `u32::MAX`.
    pub const fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Queues a message for immediate delivery with its captured timestamp.
    pub fn send(&mut self, message: M, timestamp: Timestamp) -> Result<(), SendError> {
        self.push(message, timestamp, None)
    }

    /// Queues a message for delivery at `now_us + delay_us` on the counter.
    /// The supplied Harp timestamp travels with the message unchanged.
    /// A zero delay makes the message due on the current counter reading.
    pub fn schedule(
        &mut self,
        message: M,
        timestamp: Timestamp,
        now_us: u64,
        delay_us: u64,
    ) -> Result<(), SendError> {
        if delay_us >= HALF_COUNTER_RANGE {
            return Err(SendError::InvalidDelay);
        }

        self.push(message, timestamp, Some(now_us.wrapping_add(delay_us)))
    }

    fn push(
        &mut self,
        message: M,
        timestamp: Timestamp,
        deadline_us: Option<u64>,
    ) -> Result<(), SendError> {
        if !self.active {
            return Err(SendError::Inactive);
        }
        if self.len == N {
            self.dropped = self.dropped.saturating_add(1);
            return Err(SendError::Full);
        }

        let tail = self.slot_index(self.len);
        self.slots[tail] = Some(Pending {
            message,
            timestamp,
            deadline_us,
        });
        self.len += 1;
        self.scheduled += usize::from(deadline_us.is_some());
        Ok(())
    }

    /// Takes the earliest due scheduled message, with FIFO order for ties.
    /// If none is due, takes the oldest immediate message.
    pub fn pop_due(&mut self, now_us: u64) -> Option<(M, Timestamp)> {
        if self.len == 0 {
            return None;
        }
        let index = if self.scheduled == 0 {
            0
        } else {
            self.first_due(now_us)?
        };

        let pending = self.remove(index);
        Some((pending.message, pending.timestamp))
    }

    fn first_due(&self, now_us: u64) -> Option<usize> {
        let mut immediate = None;
        let mut scheduled = None;
        let slots = self.slots[self.head..]
            .iter()
            .chain(&self.slots[..self.head]);
        for (index, slot) in slots.take(self.len).enumerate() {
            let pending = slot.as_ref().unwrap();
            match pending.deadline_us {
                Some(deadline) => {
                    let age = now_us.wrapping_sub(deadline);
                    if age < HALF_COUNTER_RANGE && scheduled.is_none_or(|(_, oldest)| age > oldest)
                    {
                        scheduled = Some((index, age));
                    }
                }
                None => {
                    immediate.get_or_insert(index);
                }
            }
        }

        scheduled.map(|(index, _)| index).or(immediate)
    }

    /// Cancels pending immediate and scheduled messages for which `keep`
    /// returns `false`, preserving the order of the remaining messages.
    pub fn retain(&mut self, mut keep: impl FnMut(&M) -> bool) {
        let mut index = 0;
        while index < self.len {
            let pending = self.slots[self.slot_index(index)].as_ref().unwrap();
            if keep(&pending.message) {
                index += 1;
            } else {
                self.remove(index);
            }
        }
    }

    fn remove(&mut self, index: usize) -> Pending<M> {
        let slot = self.slot_index(index);
        let pending = self.slots[slot].take().unwrap();
        if index == 0 {
            self.head = self.slot_index(1);
        } else {
            for offset in index..self.len - 1 {
                let current = self.slot_index(offset);
                let next = self.slot_index(offset + 1);
                self.slots.swap(current, next);
            }
        }
        self.len -= 1;
        self.scheduled -= usize::from(pending.deadline_us.is_some());
        pending
    }

    fn slot_index(&self, offset: usize) -> usize {
        (self.head + offset) % N
    }
}

/// A periodic timer on a free-running microsecond counter.
///
/// Each poll must occur less than one counter cycle after the previous reading.
/// Late polls coalesce elapsed periods into one tick and preserve the phase of
/// the original deadline.
#[derive(Debug, Clone, Copy)]
pub struct Interval {
    last_poll_us: u64,
    remaining_us: u64,
    period_us: NonZeroU64,
}

impl Interval {
    /// Sets the first tick `initial_delay_us` after `now_us`.
    pub const fn new(now_us: u64, initial_delay_us: u64, period_us: NonZeroU64) -> Self {
        Self {
            last_poll_us: now_us,
            remaining_us: initial_delay_us,
            period_us,
        }
    }

    /// Returns whether one or more ticks elapsed since the previous poll.
    pub fn poll(&mut self, now_us: u64) -> bool {
        let elapsed_us = now_us.wrapping_sub(self.last_poll_us);
        self.last_poll_us = now_us;
        if elapsed_us < self.remaining_us {
            self.remaining_us -= elapsed_us;
            return false;
        }

        let period_us = self.period_us.get();
        self.remaining_us = period_us - (elapsed_us - self.remaining_us) % period_us;
        true
    }
}

#[cfg(test)]
mod tests;
