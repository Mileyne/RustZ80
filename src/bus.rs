//! CPU bus interface.
//!
//! The Z80 has no knowledge of the system it lives in: every memory, I/O and
//! interrupt-acknowledge transaction goes through a [`Bus`] that the caller
//! implements (ColecoVision, ZX Spectrum, MSX, test harness…).
//!
//! ## Timing model
//!
//! The core is **T-state exact**: every machine cycle (M-cycle) of every
//! instruction is reported to the bus, in order, through exactly one hook
//! call, and each hook covers a fixed, documented number of T-states:
//!
//! | Hook                        | T-states | Machine cycle                           |
//! |-----------------------------|----------|-----------------------------------------|
//! | [`Bus::fetch_opcode`]       | 2        | M1 T1–T2 (address = PC, /M1 /MREQ /RD)  |
//! | [`Bus::refresh`]            | 2        | M1 T3–T4 (address = I:R, /RFSH /MREQ)   |
//! | [`Bus::read`]               | 3        | memory read                             |
//! | [`Bus::write`]              | 3        | memory write                            |
//! | [`Bus::input`]              | 4        | I/O read (includes the automatic TW)    |
//! | [`Bus::output`]             | 4        | I/O write (includes the automatic TW)   |
//! | [`Bus::int_ack`]            | 4        | INTA M1 T1–T2 + the 2 automatic TW      |
//! | [`Bus::int_data`]           | 2 or 3   | IM 0: further bytes from the device     |
//! | [`Bus::internal`]           | `n`      | internal operation, no bus request      |
//!
//! A system that needs to know *when* each access happens (contended memory,
//! floating bus, video timing…) simply advances its own clock by these
//! amounts inside each hook. [`Bus::wait_states`] lets it stretch any
//! memory/I/O cycle by asserting /WAIT.
//!
//! During internal operations the address bus keeps the last address the CPU
//! drove (the refresh address `I:R` after an opcode fetch); it is passed to
//! [`Bus::internal`] because some systems (ZX Spectrum ULA contention) depend
//! on it.

/// Kind of bus cycle, passed to [`Bus::wait_states`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cycle {
    /// Opcode fetch (M1).
    OpcodeFetch,
    /// Memory read.
    MemRead,
    /// Memory write.
    MemWrite,
    /// I/O read.
    IoRead,
    /// I/O write.
    IoWrite,
    /// Interrupt acknowledge (M1 + /IORQ).
    IntAck,
}

/// Bus as seen by the Z80.
///
/// Only [`Bus::read`] and [`Bus::write`] are mandatory. Everything else has a
/// sensible default: unconnected I/O reads `0xFF`, no interrupt sources, no
/// wait states.
pub trait Bus {
    /// Memory read (3 T-states).
    fn read(&mut self, addr: u16) -> u8;

    /// Memory write (3 T-states).
    fn write(&mut self, addr: u16, value: u8);

    /// Opcode fetch, M1 T1–T2 (2 T-states). Default: a plain [`Bus::read`].
    fn fetch_opcode(&mut self, addr: u16) -> u8 {
        self.read(addr)
    }

    /// Memory refresh, M1 T3–T4 (2 T-states). `ir` = `I << 8 | R` (R as it
    /// was *before* this fetch incremented it).
    fn refresh(&mut self, ir: u16) {
        let _ = ir;
    }

    /// I/O read (4 T-states). `port` is the full 16-bit address placed on
    /// the bus (e.g. `A << 8 | n` for `IN A,(n)`, `BC` for `IN r,(C)`).
    fn input(&mut self, port: u16) -> u8 {
        let _ = port;
        0xFF
    }

    /// I/O write (4 T-states).
    fn output(&mut self, port: u16, value: u8) {
        let _ = (port, value);
    }

    /// `tstates` T-states of internal CPU activity. `addr` is the value held
    /// on the address bus during that time.
    fn internal(&mut self, addr: u16, tstates: u32) {
        let _ = (addr, tstates);
    }

    /// Extra wait states (/WAIT asserted) inserted into the bus cycle about
    /// to happen at `addr`. Called right before the corresponding hook.
    fn wait_states(&mut self, cycle: Cycle, addr: u16) -> u32 {
        let _ = (cycle, addr);
        0
    }

    /// Level of the /INT line (`true` = asserted), sampled at the end of
    /// every instruction.
    fn int_line(&mut self) -> bool {
        false
    }

    /// Level of the /NMI line (`true` = asserted). The CPU latches the
    /// falling edge (transition from not asserted to asserted).
    fn nmi_line(&mut self) -> bool {
        false
    }

    /// Interrupt acknowledge cycle (4 T-states): returns the byte the
    /// interrupting device places on the data bus (opcode in IM 0, vector
    /// low byte in IM 2, ignored in IM 1). Default: `0xFF` (floating bus,
    /// i.e. `RST 38h`).
    fn int_ack(&mut self, pc: u16) -> u8 {
        let _ = pc;
        0xFF
    }

    /// IM 0 only: the bytes following the first one of the instruction the
    /// interrupting device supplies (e.g. the address of a `CALL nn`). Called
    /// in place of [`Bus::fetch_opcode`]/[`Bus::read`] for those cycles, with
    /// the same timing; `pc` (not incremented) is on the address bus. Default:
    /// `0xFF` (floating bus).
    fn int_data(&mut self, pc: u16) -> u8 {
        let _ = pc;
        0xFF
    }

    /// Called when the CPU executes `RETI` (Z80 peripheral daisy chain).
    fn reti(&mut self) {}
}

/// Flat 64 KB RAM, no I/O devices. Handy for tests and prototyping.
pub struct FlatBus {
    /// The 64 KB address space.
    pub ram: Box<[u8; 0x10000]>,
}

impl FlatBus {
    /// Creates a zero-filled 64 KB bus.
    pub fn new() -> Self {
        FlatBus {
            ram: Box::new([0; 0x10000]),
        }
    }
}

impl Default for FlatBus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus for FlatBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
    }
}
