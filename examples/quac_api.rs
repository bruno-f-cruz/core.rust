//! Phase 0 API sketch. Handwritten stand-in for generated bindings.
#![no_std]

pub mod quac {
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct AnalogOutputs(u8);

    impl AnalogOutputs {
        pub const NONE: Self = Self(0);
        pub const AO0: Self = Self(1);
        pub const AO1: Self = Self(2);
        pub const AO2: Self = Self(4);
        pub const AO3: Self = Self(8);

        pub fn from_bits(bits: u8) -> Option<Self> {
            (bits & !15 == 0).then_some(Self(bits))
        }

        pub fn contains(self, other: Self) -> bool {
            self.0 & other.0 == other.0
        }
    }

    pub trait Handlers {
        fn read_dac_ready(&self) -> AnalogOutputs;
        fn write_dac_start(&mut self, requested: AnalogOutputs) -> AnalogOutputs;
    }

    #[derive(Debug, PartialEq, Clone, Copy)]
    pub enum Event {
        DacStart(AnalogOutputs),
        DacFinished(AnalogOutputs),
    }

    #[derive(Debug, PartialEq, Clone, Copy)]
    pub struct CapturedAt(pub u64);

    pub trait Events {
        // Return ownership on backpressure. Never repeat the hardware action.
        fn emit_at(&mut self, at: CapturedAt, event: Event) -> Result<(), (CapturedAt, Event)>;
    }
}

use quac::{AnalogOutputs, CapturedAt, Event, Events, Handlers};

pub trait Player {
    fn ready(&self) -> AnalogOutputs;
    // Check and start atomically. Return the actual applied mask.
    fn try_start_all(&mut self, requested: AnalogOutputs) -> Option<AnalogOutputs>;
}

pub struct Board<P>(pub P);

impl<P: Player> Handlers for Board<P> {
    fn read_dac_ready(&self) -> AnalogOutputs {
        self.0.ready()
    }

    fn write_dac_start(&mut self, requested: AnalogOutputs) -> AnalogOutputs {
        self.0.try_start_all(requested).unwrap_or(AnalogOutputs::NONE)
    }
}

// Called with hardware observations, even if the event is queued much later.
pub fn triggered(events: &mut impl Events, at: CapturedAt, started: AnalogOutputs)
    -> Result<(), (CapturedAt, Event)>
{
    events.emit_at(at, Event::DacStart(started))
}

pub fn finished(events: &mut impl Events, at: CapturedAt, done: AnalogOutputs)
    -> Result<(), (CapturedAt, Event)>
{
    events.emit_at(at, Event::DacFinished(done))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake(AnalogOutputs);
    impl Player for Fake {
        fn ready(&self) -> AnalogOutputs { self.0 }
        fn try_start_all(&mut self, requested: AnalogOutputs) -> Option<AnalogOutputs> {
            if !self.0.contains(requested) { return None; }
            // Single ready channel fixture.
            if requested != AnalogOutputs::NONE { self.0 = AnalogOutputs::NONE; }
            Some(requested)
        }
    }

    #[test]
    fn no_partial_start() {
        let mut board = Board(Fake(AnalogOutputs::AO0));
        assert!(AnalogOutputs::from_bits(16).is_none());
        assert_eq!(board.write_dac_start(AnalogOutputs::from_bits(3).unwrap()), AnalogOutputs::NONE);
        assert_eq!(board.read_dac_ready(), AnalogOutputs::AO0);
        assert_eq!(board.write_dac_start(AnalogOutputs::AO0), AnalogOutputs::AO0);
        assert_eq!(board.read_dac_ready(), AnalogOutputs::NONE);
    }

    #[test]
    fn delayed_events_retain_capture_time() {
        #[derive(Default)]
        struct Slot(Option<(CapturedAt, Event)>);
        impl Events for Slot {
            fn emit_at(&mut self, at: CapturedAt, event: Event) -> Result<(), (CapturedAt, Event)> {
                if self.0.is_some() { return Err((at, event)); }
                self.0 = Some((at, event));
                Ok(())
            }
        }
        let mut slot = Slot::default();
        triggered(&mut slot, CapturedAt(10), AnalogOutputs::AO1).unwrap();
        let pending = finished(&mut slot, CapturedAt(11), AnalogOutputs::AO1).unwrap_err();
        assert_eq!(slot.0.take(), Some((CapturedAt(10), Event::DacStart(AnalogOutputs::AO1))));
        assert_eq!(pending, (CapturedAt(11), Event::DacFinished(AnalogOutputs::AO1)));
    }
}
