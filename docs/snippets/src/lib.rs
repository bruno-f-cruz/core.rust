//! The binaries hold the snippets that run on a computer. This library holds
//! the ones for the RP2040, checked with `--lib --target thumbv6m-none-eabi`.
#![no_std]

#[cfg(target_os = "none")]
pub mod rp;
