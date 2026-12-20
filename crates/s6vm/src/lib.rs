//! Shared, allocation-free S6F0M bytecode VM and hardware contract.
//!
//! The host interpreter and the RP2040 firmware execute the same bytecode with
//! different `Board` implementations.
#![no_std]
#[cfg(test)]
extern crate std;

pub mod board;
pub mod spec;
pub mod vm;

pub use board::{BResult, Board, PinMode};
pub use spec::*;
pub use vm::{Module, Opcode, S6Error, Vm};
