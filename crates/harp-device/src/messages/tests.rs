extern crate std;

use self::std::vec::Vec;
use super::*;

const TIMESTAMP: Timestamp = Timestamp {
    seconds: 12,
    ticks: 4,
};

#[test]
fn full_count_saturates_and_disconnect_discards_pending_messages() {
    let mut messages = Messages::<_, 2>::new();
    assert_eq!(messages.send(1, TIMESTAMP), Err(SendError::Inactive));
    assert_eq!(
        messages.schedule(1, TIMESTAMP, 0, 1),
        Err(SendError::Inactive)
    );
    assert_eq!(messages.dropped(), 0);

    messages.set_active(true);
    messages.send(2, TIMESTAMP).unwrap();
    messages.schedule(3, TIMESTAMP, 0, 1).unwrap();
    assert_eq!(messages.send(4, TIMESTAMP), Err(SendError::Full));
    assert_eq!(messages.dropped(), 1);
    messages.dropped = u32::MAX - 1;
    assert_eq!(messages.send(4, TIMESTAMP), Err(SendError::Full));
    assert_eq!(messages.send(4, TIMESTAMP), Err(SendError::Full));
    assert_eq!(messages.dropped(), u32::MAX);

    messages.set_active(false);
    assert_eq!(messages.pop_due(1), None);
    messages.set_active(true);
    assert_eq!(messages.pop_due(1), None);
    assert_eq!(messages.dropped(), u32::MAX);
    messages.send(5, TIMESTAMP).unwrap();
    assert_eq!(messages.pop_due(1), Some((5, TIMESTAMP)));

    let mut no_slots = Messages::<u8, 0>::new();
    no_slots.set_active(true);
    assert_eq!(no_slots.send(1, TIMESTAMP), Err(SendError::Full));
    assert_eq!(no_slots.pop_due(1), None);
    assert_eq!(no_slots.dropped(), 1);
}

#[test]
fn deadlines_are_ordered_across_rollover_and_keep_original_timestamps() {
    let mut messages = Messages::<_, 8>::new();
    let start = u64::MAX - 2;
    let changed = Timestamp {
        seconds: 7,
        ticks: 0,
    };
    messages.set_active(true);
    messages.schedule(1, TIMESTAMP, start, 9).unwrap();
    messages.send(2, TIMESTAMP).unwrap();
    messages.schedule(3, TIMESTAMP, start, 2).unwrap();
    messages.schedule(4, changed, start, 2).unwrap();
    messages.schedule(5, changed, start, 4).unwrap();
    messages.send(6, changed).unwrap();
    messages.send(7, changed).unwrap();
    messages.schedule(8, changed, start, 7).unwrap();

    assert_eq!(messages.pop_due(start), Some((2, TIMESTAMP)));
    assert_eq!(messages.pop_due(1), Some((3, TIMESTAMP)));
    assert_eq!(messages.pop_due(1), Some((4, changed)));
    assert_eq!(messages.pop_due(1), Some((5, changed)));
    messages.retain(|&message| message != 6 && message != 8);
    assert_eq!(messages.pop_due(1), Some((7, changed)));
    assert_eq!(messages.pop_due(5), None);
    assert_eq!(messages.pop_due(6), Some((1, TIMESTAMP)));
}

#[test]
fn queue_wraparound_keeps_immediate_fifo_when_removing_a_scheduled_message() {
    let mut messages = Messages::<_, 3>::new();
    messages.set_active(true);
    for message in [1, 2, 3] {
        messages.send(message, TIMESTAMP).unwrap();
    }
    assert_eq!(messages.pop_due(0), Some((1, TIMESTAMP)));
    assert_eq!(messages.pop_due(0), Some((2, TIMESTAMP)));
    messages.schedule(4, TIMESTAMP, 0, 1).unwrap();
    messages.send(5, TIMESTAMP).unwrap();

    assert_eq!(messages.pop_due(1), Some((4, TIMESTAMP)));
    messages.send(6, TIMESTAMP).unwrap();
    for message in [3, 5, 6] {
        assert_eq!(messages.pop_due(1), Some((message, TIMESTAMP)));
    }
    assert_eq!(messages.pop_due(1), None);
}

#[test]
fn delay_boundary_and_zero_delay() {
    let mut messages = Messages::<_, 1>::new();
    messages.set_active(true);
    let now = u64::MAX - 2;
    for delay in [HALF_COUNTER_RANGE, u64::MAX] {
        assert_eq!(
            messages.schedule(1, TIMESTAMP, now, delay),
            Err(SendError::InvalidDelay)
        );
    }
    assert_eq!(messages.dropped(), 0);
    let delay = HALF_COUNTER_RANGE - 1;
    messages.schedule(2, TIMESTAMP, now, delay).unwrap();
    assert_eq!(messages.pop_due(now), None);
    assert_eq!(messages.pop_due(now.wrapping_add(delay - 1)), None);
    assert_eq!(
        messages.pop_due(now.wrapping_add(delay)),
        Some((2, TIMESTAMP))
    );
    let now = now.wrapping_add(delay);
    messages.schedule(3, TIMESTAMP, now, 0).unwrap();
    assert_eq!(messages.pop_due(now), Some((3, TIMESTAMP)));
}

#[test]
fn queue_matches_an_unwrapped_reference_clock() {
    const CAPACITY: usize = 5;
    let mut messages = Messages::<_, CAPACITY>::new();
    let mut expected = Vec::<(u32, Option<u128>)>::new();
    let mut active = false;
    let mut dropped = 0;
    let mut now = u128::from(u64::MAX) - 200;
    let mut random = 54u32;

    for id in 0..2048 {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        now += u128::from(random >> 29);
        match (random >> 16) % 16 {
            0 | 1 => {
                active = random & 1 == 0;
                messages.set_active(active);
                if !active {
                    expected.clear();
                }
            }
            2 | 3 => {
                messages.retain(|&message| message % 2 == id % 2);
                expected.retain(|&(message, _)| message % 2 == id % 2);
            }
            4..=7 => {
                let due = expected
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &(_, deadline))| {
                        let deadline = deadline?;
                        (deadline <= now).then_some((deadline, index))
                    })
                    .min()
                    .map(|(_, index)| index);
                let popped = due
                    .or_else(|| {
                        expected
                            .iter()
                            .position(|&(_, deadline)| deadline.is_none())
                    })
                    .map(|index| (expected.remove(index).0, TIMESTAMP));
                assert_eq!(messages.pop_due(now as u64), popped);
            }
            operation => {
                let delay = u64::from(random & 63);
                let (result, deadline) = if operation & 1 == 0 {
                    (messages.send(id, TIMESTAMP), None)
                } else {
                    (
                        messages.schedule(id, TIMESTAMP, now as u64, delay),
                        Some(now + u128::from(delay)),
                    )
                };
                if !active {
                    assert_eq!(result, Err(SendError::Inactive));
                } else if expected.len() == CAPACITY {
                    assert_eq!(result, Err(SendError::Full));
                    dropped += 1;
                } else {
                    assert_eq!(result, Ok(()));
                    expected.push((id, deadline));
                }
            }
        }
        assert_eq!(messages.dropped(), dropped);
    }
}

#[test]
fn interval_coalesces_late_polls_without_losing_phase() {
    let start = u64::MAX - 1;
    let mut interval = Interval::new(start, 0, NonZeroU64::new(5).unwrap());
    assert!(interval.poll(start));
    assert!(!interval.poll(start));
    assert!(!interval.poll(2));
    assert!(interval.poll(18));
    assert!(!interval.poll(18));
    assert!(!interval.poll(22));
    assert!(interval.poll(23));
}

#[test]
fn interval_accepts_full_width_delays_and_periods() {
    let mut interval = Interval::new(2, u64::MAX, NonZeroU64::MAX);
    assert!(!interval.poll(0));
    assert!(interval.poll(1));
    assert!(!interval.poll(1));
    assert!(!interval.poll(u64::MAX));
    assert!(interval.poll(0));
}
