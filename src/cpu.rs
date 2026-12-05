//! Z80 processor state, bus-cycle primitives and interrupt handling.

use crate::bus::{Bus, Cycle};

/// Bits of the F register.
pub mod flags {
    /// Carry.
    pub const C: u8 = 0x01;
    /// Add/Subtract.
    pub const N: u8 = 0x02;
    /// Parity/Overflow.
    pub const PV: u8 = 0x04;
    /// Undocumented bit 3 (often called X or F3).
    pub const X: u8 = 0x08;
    /// Half carry.
    pub const H: u8 = 0x10;
    /// Undocumented bit 5 (often called Y or F5).
    pub const Y: u8 = 0x20;
    /// Zero.
    pub const Z: u8 = 0x40;
    /// Sign.
    pub const S: u8 = 0x80;
    /// Both undocumented bits.
    pub const XY: u8 = X | Y;
}

use flags::*;

/// `SZXY[v]`: S, Z, X and Y flags for a result `v`.
pub(crate) const SZXY: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let v = i as u8;
        t[i] = (v & (S | XY)) | if v == 0 { Z } else { 0 };
        i += 1;
    }
    t
};

/// `SZXYP[v]`: S, Z, X, Y and parity (P/V) flags for a result `v`.
pub(crate) const SZXYP: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let v = i as u8;
        t[i] = SZXY[i] | if v.count_ones().is_multiple_of(2) { PV } else { 0 };
        i += 1;
    }
    t
};

/// Even parity of `v` as the P/V flag bit.
#[inline]
pub(crate) fn parity(v: u8) -> u8 {
    SZXYP[v as usize] & PV
}

/// Silicon variant. The default, [`Model::Nmos`], is the original Z80 found
/// in most 8-bit machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Model {
    /// Zilog Z80 / Z0840 NMOS.
    #[default]
    Nmos,
    /// Zilog Z84C00 CMOS: `OUT (C),0` outputs `FFh`, and an interrupt
    /// accepted right after `LD A,I`/`LD A,R` no longer resets P/V. SCF/CCF
    /// keep the Zilog `(Q ^ F) | A` X/Y behaviour.
    Cmos,
}

/// Z80 processor state.
///
/// All fields are public so that a debugger, a save state or a test harness
/// can inspect and set them freely. With the `serde` feature, `Cpu`
/// implements `Serialize`/`Deserialize`, private internal state included
/// (NMI edge detector, address bus), so a restored CPU resumes exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Cpu {
    /// Silicon variant (NMOS by default).
    #[cfg_attr(feature = "serde", serde(default))]
    pub model: Model,
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    /// Shadow register pairs (AF', BC', DE', HL').
    pub af_alt: u16,
    pub bc_alt: u16,
    pub de_alt: u16,
    pub hl_alt: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    /// Interrupt vector base.
    pub i: u8,
    /// Memory refresh counter (bit 7 is only changed by `LD R,A`).
    pub r: u8,
    /// Internal temporary register WZ, a.k.a. MEMPTR. Leaks into the X/Y
    /// flags of `BIT n,(HL)` and a few other instructions.
    pub wz: u16,
    pub iff1: bool,
    pub iff2: bool,
    /// Interrupt mode (0, 1 or 2).
    pub im: u8,
    /// Internal "Q" latch: the value of F if the last instruction modified
    /// the flags, 0 otherwise. Leaks into the X/Y flags of `SCF`/`CCF`.
    pub q: u8,
    /// The last instruction was `LD A,I` or `LD A,R`. If a maskable
    /// interrupt is accepted right after one of those, P/V is reset (NMOS
    /// bug: IFF2 was already cleared when the flag was sampled).
    pub p: bool,
    /// The last instruction was `EI`: maskable interrupts are not accepted
    /// before the next instruction completes.
    pub ei: bool,
    /// The CPU is executing `HALT` (fetching NOPs until an interrupt).
    pub halted: bool,
    /// Total T-states elapsed since creation.
    pub cycles: u64,
    /// Latched NMI request (falling edge seen, not yet serviced).
    pub nmi_pending: bool,
    /// Previous level of the /NMI line, for edge detection.
    nmi_prev: bool,
    /// Value currently held on the address bus.
    pub(crate) addr_bus: u16,
    /// Executing the instruction supplied by an IM 0 interrupt: the bytes
    /// after the first come from the device (`Bus::int_data`), PC frozen.
    /// Only ever true inside `step`.
    #[cfg_attr(feature = "serde", serde(skip))]
    im0: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    /// Creates an NMOS CPU in the post-/RESET state.
    pub fn new() -> Self {
        Self::with_model(Model::Nmos)
    }

    /// Creates a CPU of the given variant in the post-/RESET state.
    pub fn with_model(model: Model) -> Self {
        Cpu {
            model,
            a: 0xFF,
            f: 0xFF,
            b: 0xFF,
            c: 0xFF,
            d: 0xFF,
            e: 0xFF,
            h: 0xFF,
            l: 0xFF,
            af_alt: 0xFFFF,
            bc_alt: 0xFFFF,
            de_alt: 0xFFFF,
            hl_alt: 0xFFFF,
            ix: 0xFFFF,
            iy: 0xFFFF,
            sp: 0xFFFF,
            pc: 0,
            i: 0,
            r: 0,
            wz: 0,
            iff1: false,
            iff2: false,
            im: 0,
            q: 0,
            p: false,
            ei: false,
            halted: false,
            cycles: 0,
            nmi_pending: false,
            nmi_prev: false,
            addr_bus: 0,
            im0: false,
        }
    }

    /// /RESET: clears PC, I, R, IFF1/IFF2, interrupt mode and HALT. Other
    /// registers keep their (undefined on real hardware) value.
    pub fn reset(&mut self) {
        self.pc = 0;
        self.i = 0;
        self.r = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.im = 0;
        self.halted = false;
        self.ei = false;
        self.p = false;
        self.q = 0;
        self.nmi_pending = false;
        self.wz = 0;
    }

    // ── Register pairs ──────────────────────────────────────────────────────

    #[inline]
    pub fn af(&self) -> u16 {
        u16::from_be_bytes([self.a, self.f])
    }
    #[inline]
    pub fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }
    #[inline]
    pub fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }
    #[inline]
    pub fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }
    #[inline]
    pub fn ir(&self) -> u16 {
        u16::from_be_bytes([self.i, self.r])
    }
    #[inline]
    pub fn set_af(&mut self, v: u16) {
        [self.a, self.f] = v.to_be_bytes();
    }
    #[inline]
    pub fn set_bc(&mut self, v: u16) {
        [self.b, self.c] = v.to_be_bytes();
    }
    #[inline]
    pub fn set_de(&mut self, v: u16) {
        [self.d, self.e] = v.to_be_bytes();
    }
    #[inline]
    pub fn set_hl(&mut self, v: u16) {
        [self.h, self.l] = v.to_be_bytes();
    }

    /// Writes F as the result of a flag-affecting operation (updates Q).
    #[inline]
    pub(crate) fn set_flags(&mut self, f: u8) {
        self.f = f;
        self.q = f;
    }

    #[inline]
    fn inc_r(&mut self) {
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
    }

    // ── Bus-cycle primitives ────────────────────────────────────────────────

    /// M1 cycle (4 T-states + waits): fetches the opcode at PC, increments
    /// PC and R.
    #[inline]
    pub(crate) fn fetch_opcode<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let pc = self.pc;
        let op = self.m1_at(bus, pc);
        if !self.im0 {
            self.pc = pc.wrapping_add(1);
        }
        op
    }

    /// M1 cycle at `addr` without touching PC (used by HALT).
    #[inline]
    fn m1_at<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u8 {
        let waits = bus.wait_states(Cycle::OpcodeFetch, addr);
        let op = if self.im0 {
            bus.int_data(addr)
        } else {
            bus.fetch_opcode(addr)
        };
        let ir = self.ir();
        bus.refresh(ir);
        self.addr_bus = ir;
        self.inc_r();
        self.cycles += 4 + waits as u64;
        op
    }

    /// Memory read cycle (3 T-states + waits).
    #[inline]
    pub(crate) fn read<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u8 {
        let waits = bus.wait_states(Cycle::MemRead, addr);
        self.addr_bus = addr;
        self.cycles += 3 + waits as u64;
        bus.read(addr)
    }

    /// Memory write cycle (3 T-states + waits).
    #[inline]
    pub(crate) fn write<B: Bus>(&mut self, bus: &mut B, addr: u16, value: u8) {
        let waits = bus.wait_states(Cycle::MemWrite, addr);
        self.addr_bus = addr;
        self.cycles += 3 + waits as u64;
        bus.write(addr, value);
    }

    /// I/O read cycle (4 T-states + waits).
    #[inline]
    pub(crate) fn input<B: Bus>(&mut self, bus: &mut B, port: u16) -> u8 {
        let waits = bus.wait_states(Cycle::IoRead, port);
        self.addr_bus = port;
        self.cycles += 4 + waits as u64;
        bus.input(port)
    }

    /// I/O write cycle (4 T-states + waits).
    #[inline]
    pub(crate) fn output<B: Bus>(&mut self, bus: &mut B, port: u16, value: u8) {
        let waits = bus.wait_states(Cycle::IoWrite, port);
        self.addr_bus = port;
        self.cycles += 4 + waits as u64;
        bus.output(port, value);
    }

    /// `n` T-states of internal operation.
    #[inline]
    pub(crate) fn internal<B: Bus>(&mut self, bus: &mut B, n: u32) {
        bus.internal(self.addr_bus, n);
        self.cycles += n as u64;
    }

    /// Reads the byte at PC and increments PC (in IM 0: the next byte
    /// supplied by the interrupting device, PC unchanged).
    #[inline]
    pub(crate) fn read_imm<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let pc = self.pc;
        if self.im0 {
            let waits = bus.wait_states(Cycle::MemRead, pc);
            self.addr_bus = pc;
            self.cycles += 3 + waits as u64;
            return bus.int_data(pc);
        }
        self.pc = pc.wrapping_add(1);
        self.read(bus, pc)
    }

    /// Reads a little-endian word at PC and advances PC by 2.
    #[inline]
    pub(crate) fn read_imm16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.read_imm(bus);
        let hi = self.read_imm(bus);
        u16::from_le_bytes([lo, hi])
    }

    #[inline]
    pub(crate) fn read16<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u16 {
        let lo = self.read(bus, addr);
        let hi = self.read(bus, addr.wrapping_add(1));
        u16::from_le_bytes([lo, hi])
    }

    #[inline]
    pub(crate) fn write16<B: Bus>(&mut self, bus: &mut B, addr: u16, v: u16) {
        let [lo, hi] = v.to_le_bytes();
        self.write(bus, addr, lo);
        self.write(bus, addr.wrapping_add(1), hi);
    }

    #[inline]
    pub(crate) fn push<B: Bus>(&mut self, bus: &mut B, v: u16) {
        let [lo, hi] = v.to_le_bytes();
        self.sp = self.sp.wrapping_sub(1);
        self.write(bus, self.sp, hi);
        self.sp = self.sp.wrapping_sub(1);
        self.write(bus, self.sp, lo);
    }

    #[inline]
    pub(crate) fn pop<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.read(bus, self.sp);
        self.sp = self.sp.wrapping_add(1);
        let hi = self.read(bus, self.sp);
        self.sp = self.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    // ── Execution ───────────────────────────────────────────────────────────

    /// Executes one instruction (a prefixed instruction such as `DD CB d op`
    /// counts as one), or services a pending interrupt. Returns the number
    /// of T-states elapsed.
    ///
    /// Interrupts are sampled at instruction boundaries, i.e. at the start of
    /// each call: NMI has priority, then /INT if IFF1 is set and the previous
    /// instruction was not `EI`.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let start = self.cycles;

        let nmi = bus.nmi_line();
        if nmi && !self.nmi_prev {
            self.nmi_pending = true;
        }
        self.nmi_prev = nmi;

        if self.nmi_pending {
            self.nmi_pending = false;
            self.take_nmi(bus);
        } else if self.iff1 && !self.ei && bus.int_line() {
            self.take_int(bus);
        } else {
            let prev_q = self.q;
            self.q = 0;
            self.ei = false;
            self.p = false;
            if self.halted {
                // HALT: keep fetching (and discarding) the byte at PC.
                let pc = self.pc;
                self.m1_at(bus, pc);
            } else {
                let op = self.fetch_opcode(bus);
                self.execute(bus, op, prev_q);
            }
        }
        (self.cycles - start) as u32
    }

    fn leave_halt(&mut self) {
        self.halted = false;
    }

    /// Non-maskable interrupt: 11 T-states (5 + 3 + 3).
    fn take_nmi<B: Bus>(&mut self, bus: &mut B) {
        self.leave_halt();
        self.q = 0;
        self.ei = false;
        self.p = false;
        // An opcode fetch whose result is discarded, + 1 internal T-state.
        let pc = self.pc;
        self.m1_at(bus, pc);
        self.internal(bus, 1);
        self.iff1 = false;
        self.push(bus, pc);
        self.pc = 0x0066;
        self.wz = 0x0066;
    }

    /// Maskable interrupt acceptance.
    fn take_int<B: Bus>(&mut self, bus: &mut B) {
        self.leave_halt();
        if self.p && self.model == Model::Nmos {
            // LD A,I / LD A,R interrupted: P/V reflects the cleared IFF2
            // (NMOS bug, fixed on CMOS).
            self.f &= !PV;
        }
        let prev_q = self.q;
        self.q = 0;
        self.ei = false;
        self.p = false;
        self.iff1 = false;
        self.iff2 = false;

        // INTA: M1 with /IORQ instead of /MREQ, 2 automatic wait states.
        let pc = self.pc;
        let waits = bus.wait_states(Cycle::IntAck, pc);
        let data = bus.int_ack(pc);
        let ir = self.ir();
        bus.refresh(ir);
        self.addr_bus = ir;
        self.inc_r();
        self.cycles += 6 + waits as u64;

        match self.im {
            // IM 0: the byte on the data bus is executed as an opcode
            // (almost always an RST: 13 T-states). The following bytes of a
            // multi-byte instruction (CALL nn: 19 T-states) are also supplied
            // by the device, and PC does not advance: CALL pushes the
            // address of the interrupted instruction.
            0 => {
                self.im0 = true;
                self.execute(bus, data, prev_q);
                self.im0 = false;
            }
            // IM 1: RST 38h. 13 T-states.
            1 => {
                self.internal(bus, 1);
                self.push(bus, pc);
                self.pc = 0x0038;
                self.wz = 0x0038;
            }
            // IM 2: vector table at I:data. 19 T-states.
            _ => {
                self.internal(bus, 1);
                self.push(bus, pc);
                let vector = u16::from_be_bytes([self.i, data]);
                self.pc = self.read16(bus, vector);
                self.wz = self.pc;
            }
        }
    }
}
