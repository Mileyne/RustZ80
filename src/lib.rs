//! # RustZ80
//!
//! Zilog Z80 (NMOS) emulator written in Rust, T-state exact.
//!
//! ## Architecture
//!
//! - [`Cpu`] models the full processor state, including the internal
//!   registers that leak into observable behaviour: WZ (MEMPTR), the Q latch,
//!   IFF1/IFF2, the EI delay and the `LD A,I`/`LD A,R` P/V quirk.
//! - The CPU holds no memory: every bus cycle goes through a [`Bus`] that the
//!   caller implements for its system, one hook call per machine cycle, in
//!   hardware order (see the [`bus`](crate::Bus) module docs for the timing
//!   contract).
//! - [`Cpu::step`] executes one instruction (or services an interrupt) and
//!   returns the number of T-states elapsed.
//!
//! ## Example
//!
//! ```
//! use rustz80::{Bus, Cpu, FlatBus};
//!
//! let mut bus = FlatBus::new();
//! bus.ram[0x0000] = 0x3E; // LD A,42h
//! bus.ram[0x0001] = 0x42;
//! bus.ram[0x0002] = 0x3C; // INC A
//!
//! let mut cpu = Cpu::new();
//! assert_eq!(cpu.step(&mut bus), 7);
//! assert_eq!(cpu.step(&mut bus), 4);
//! assert_eq!(cpu.a, 0x43);
//! assert_eq!(cpu.pc, 0x0003);
//! ```

mod alu;
mod bus;
mod cpu;
mod disasm;
mod execute;

pub use bus::{Bus, Cycle, FlatBus};
pub use cpu::{Cpu, Model, flags};
pub use disasm::{Instruction, disassemble};
