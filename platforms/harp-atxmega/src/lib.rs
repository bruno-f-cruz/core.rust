#![no_std]

//! UART and timing runtime for 32 MHz Harp ATxmega boards.
//!
//! The foreground loop owns the host UART and the Harp synchronization receiver.
//! Enable `clock-output` to generate or repeat the synchronization clock and
//! `time-code` to transmit whole seconds on a separate USART.

#[cfg(all(any(doc, target_arch = "avr"), feature = "clock-output"))]
mod clock_output;
#[cfg(any(doc, target_arch = "avr"))]
mod runtime;
#[cfg(any(doc, target_arch = "avr"))]
mod sync;
#[cfg(all(any(doc, target_arch = "avr"), feature = "time-code"))]
mod time_code;
#[cfg(any(test, doc, target_arch = "avr"))]
mod timer;
#[cfg(any(doc, target_arch = "avr"))]
mod uart;

#[cfg(any(doc, target_arch = "avr"))]
pub use runtime::run;

#[cfg(any(all(any(doc, target_arch = "avr"), feature = "time-code"), test))]
mod baud;

#[cfg(all(
    feature = "behavior-hw2",
    any(feature = "clock-output", feature = "time-code")
))]
compile_error!("Behavior HW2 uses the optional output pins for its application I/O");
