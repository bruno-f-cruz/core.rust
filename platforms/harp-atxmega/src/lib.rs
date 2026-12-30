#![no_std]

//! UART and timing runtime for 32 MHz Harp ATxmega boards.

#[cfg(any(doc, target_arch = "avr"))]
mod runtime;

#[cfg(any(doc, target_arch = "avr"))]
pub use runtime::run;

#[cfg(any(all(any(doc, target_arch = "avr"), feature = "time-code"), test))]
mod baud;

#[cfg(all(
    feature = "behavior-hw2",
    any(feature = "clock-output", feature = "time-code")
))]
compile_error!("Behavior HW2 uses the optional output pins for its application I/O");
