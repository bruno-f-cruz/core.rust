#![no_std]

//! ESP32-C3 serial transport and timing for the shared Harp device runtime.

#[cfg(all(target_arch = "riscv32", feature = "clock-output"))]
mod clock_output;
#[cfg(any(target_arch = "riscv32", test))]
mod counter;
#[cfg(target_arch = "riscv32")]
mod runtime;
#[cfg(target_arch = "riscv32")]
mod sync;
#[cfg(all(target_arch = "riscv32", feature = "time-code"))]
mod time_code;

#[cfg(target_arch = "riscv32")]
pub use esp_hal as hal;
#[cfg(target_arch = "riscv32")]
pub use runtime::{Outputs, host_uart, now_us, run};
#[cfg(target_arch = "riscv32")]
pub use sync::SyncInput;

#[cfg(all(target_arch = "riscv32", feature = "clock-output"))]
pub use clock_output::ClockOutput;
#[cfg(all(target_arch = "riscv32", feature = "time-code"))]
pub use time_code::TimeCodeOutput;
