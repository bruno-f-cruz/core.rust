//! Decode the timestamped bytes captured by the synchronization USART.

use harp_device::runtime::{Application, Device};
use harp_device::sync::Decoder;

unsafe extern "C" {
    fn harp_avr_sync_read(now: *mut u64) -> i16;
}

pub(crate) struct SyncReceiver {
    decoder: Decoder,
}

impl SyncReceiver {
    pub(crate) fn new() -> Self {
        Self {
            decoder: Decoder::new(),
        }
    }

    /// Apply every pending capture before the runtime reads the counter.
    pub(crate) fn poll<A: Application, const N: usize, const Q: usize>(
        &mut self,
        device: &mut Device<A, N, Q>,
    ) -> bool {
        let mut dirty = false;
        loop {
            let mut captured = 0;
            // SAFETY: The out pointer is writable for one u64.
            match unsafe { harp_avr_sync_read(&mut captured) } {
                -1 => break,
                -2 => self.decoder.reset(),
                byte => {
                    if let Some(second) = self.decoder.push(byte as u8, captured) {
                        device.synchronize(captured, second);
                        dirty = true;
                    }
                }
            }
        }
        dirty
    }
}
