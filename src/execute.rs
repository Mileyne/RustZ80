//! Instruction decoding and execution.
//!
//! Opcodes are decoded with the classic `x/y/z/p/q` field split
//! (`x = op[7:6]`, `y = op[5:3]`, `z = op[2:0]`, `p = y >> 1`, `q = y & 1`).
//! Every bus cycle is issued in hardware order through the primitives of
//! `cpu.rs`, which is what makes the core T-state exact.

use crate::bus::Bus;
use crate::cpu::flags::*;
use crate::cpu::{Cpu, Model, SZXY, SZXYP, parity};

/// Which register plays the role of HL (DD/FD prefixes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Idx {
    Hl,
    Ix,
    Iy,
}

impl Cpu {
    /// Executes the instruction whose first opcode byte `op` has just been
    /// fetched. `prev_q` is the Q latch left by the previous instruction.
    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B, mut op: u8, mut prev_q: u8) {
        let mut idx = Idx::Hl;
        loop {
            match op {
                // Chained prefixes: the last one wins (interrupts cannot be
                // accepted between a prefix and its opcode).
                0xDD => idx = Idx::Ix,
                0xFD => idx = Idx::Iy,
                0xCB => {
                    if idx == Idx::Hl {
                        self.exec_cb(bus);
                    } else {
                        self.exec_index_cb(bus, idx);
                    }
                    return;
                }
                0xED => {
                    self.exec_ed(bus);
                    return;
                }
                _ => {
                    self.exec_main(bus, op, idx, prev_q);
                    return;
                }
            }
            // A prefix behaves as an instruction of its own that leaves
            // the flags untouched: the Q latch seen by SCF/CCF is cleared.
            prev_q = 0;
            op = self.fetch_opcode(bus);
        }
    }

    // ── Register access helpers ─────────────────────────────────────────────

    /// HL, IX or IY.
    #[inline]
    fn get_hl(&self, idx: Idx) -> u16 {
        match idx {
            Idx::Hl => self.hl(),
            Idx::Ix => self.ix,
            Idx::Iy => self.iy,
        }
    }

    #[inline]
    fn set_hl_idx(&mut self, idx: Idx, v: u16) {
        match idx {
            Idx::Hl => self.set_hl(v),
            Idx::Ix => self.ix = v,
            Idx::Iy => self.iy = v,
        }
    }

    /// 8-bit register `r` (0..7, 6 excluded) where H/L become
    /// IXH/IXL/IYH/IYL under a DD/FD prefix.
    #[inline]
    fn get_r(&self, r: u8, idx: Idx) -> u8 {
        match r {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => (self.get_hl(idx) >> 8) as u8,
            5 => self.get_hl(idx) as u8,
            _ => self.a,
        }
    }

    #[inline]
    fn set_r(&mut self, r: u8, idx: Idx, v: u8) {
        match r {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => {
                let hl = self.get_hl(idx);
                self.set_hl_idx(idx, (hl & 0x00FF) | (v as u16) << 8);
            }
            5 => {
                let hl = self.get_hl(idx);
                self.set_hl_idx(idx, (hl & 0xFF00) | v as u16);
            }
            _ => self.a = v,
        }
    }

    /// Register pair table `rp`: BC DE HL SP.
    #[inline]
    fn get_rp(&self, p: u8, idx: Idx) -> u16 {
        match p {
            0 => self.bc(),
            1 => self.de(),
            2 => self.get_hl(idx),
            _ => self.sp,
        }
    }

    #[inline]
    fn set_rp(&mut self, p: u8, idx: Idx, v: u16) {
        match p {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_hl_idx(idx, v),
            _ => self.sp = v,
        }
    }

    /// Register pair table `rp2`: BC DE HL AF.
    #[inline]
    fn get_rp2(&self, p: u8, idx: Idx) -> u16 {
        if p == 3 { self.af() } else { self.get_rp(p, idx) }
    }

    #[inline]
    fn set_rp2(&mut self, p: u8, idx: Idx, v: u16) {
        if p == 3 { self.set_af(v) } else { self.set_rp(p, idx, v) }
    }

    /// Condition `cc` (NZ Z NC C PO PE P M).
    #[inline]
    fn cond(&self, cc: u8) -> bool {
        let f = self.f;
        match cc {
            0 => f & Z == 0,
            1 => f & Z != 0,
            2 => f & C == 0,
            3 => f & C != 0,
            4 => f & PV == 0,
            5 => f & PV != 0,
            6 => f & S == 0,
            _ => f & S != 0,
        }
    }

    /// Effective address of a `(HL)` operand: HL, or `(IX+d)`/`(IY+d)`
    /// (displacement read + 5 internal T-states, WZ = address).
    #[inline]
    fn mem_operand<B: Bus>(&mut self, bus: &mut B, idx: Idx) -> u16 {
        if idx == Idx::Hl {
            self.hl()
        } else {
            let d = self.read_imm(bus) as i8;
            self.internal(bus, 5);
            let addr = self.get_hl(idx).wrapping_add(d as u16);
            self.wz = addr;
            addr
        }
    }

    // ── Unprefixed (and DD/FD-prefixed) opcodes ─────────────────────────────

    fn exec_main<B: Bus>(&mut self, bus: &mut B, op: u8, idx: Idx, prev_q: u8) {
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;

        match x {
            0 => match z {
                0 => match y {
                    0 => {} // NOP
                    1 => {
                        // EX AF,AF'
                        let af = self.af();
                        self.set_af(self.af_alt);
                        self.af_alt = af;
                    }
                    2 => {
                        // DJNZ e
                        self.internal(bus, 1);
                        self.b = self.b.wrapping_sub(1);
                        let d = self.read_imm(bus) as i8;
                        if self.b != 0 {
                            self.jump_relative(bus, d);
                        }
                    }
                    3 => {
                        // JR e
                        let d = self.read_imm(bus) as i8;
                        self.jump_relative(bus, d);
                    }
                    _ => {
                        // JR cc,e
                        let d = self.read_imm(bus) as i8;
                        if self.cond(y - 4) {
                            self.jump_relative(bus, d);
                        }
                    }
                },
                1 => {
                    if q == 0 {
                        // LD rr,nn
                        let v = self.read_imm16(bus);
                        self.set_rp(p, idx, v);
                    } else {
                        // ADD HL,rr
                        let hl = self.get_hl(idx);
                        let v = self.get_rp(p, idx);
                        self.internal(bus, 7);
                        self.wz = hl.wrapping_add(1);
                        let r = self.add16(hl, v);
                        self.set_hl_idx(idx, r);
                    }
                }
                2 => match (q, p) {
                    (0, 0 | 1) => {
                        // LD (BC),A / LD (DE),A
                        let addr = if p == 0 { self.bc() } else { self.de() };
                        self.write(bus, addr, self.a);
                        self.wz = u16::from_be_bytes([self.a, addr.wrapping_add(1) as u8]);
                    }
                    (0, 2) => {
                        // LD (nn),HL
                        let nn = self.read_imm16(bus);
                        let v = self.get_hl(idx);
                        self.write16(bus, nn, v);
                        self.wz = nn.wrapping_add(1);
                    }
                    (0, _) => {
                        // LD (nn),A
                        let nn = self.read_imm16(bus);
                        self.write(bus, nn, self.a);
                        self.wz = u16::from_be_bytes([self.a, nn.wrapping_add(1) as u8]);
                    }
                    (_, 0 | 1) => {
                        // LD A,(BC) / LD A,(DE)
                        let addr = if p == 0 { self.bc() } else { self.de() };
                        self.a = self.read(bus, addr);
                        self.wz = addr.wrapping_add(1);
                    }
                    (_, 2) => {
                        // LD HL,(nn)
                        let nn = self.read_imm16(bus);
                        let v = self.read16(bus, nn);
                        self.set_hl_idx(idx, v);
                        self.wz = nn.wrapping_add(1);
                    }
                    _ => {
                        // LD A,(nn)
                        let nn = self.read_imm16(bus);
                        self.a = self.read(bus, nn);
                        self.wz = nn.wrapping_add(1);
                    }
                },
                3 => {
                    // INC rr / DEC rr
                    self.internal(bus, 2);
                    let v = self.get_rp(p, idx);
                    let v = if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                    self.set_rp(p, idx, v);
                }
                4 | 5 => {
                    // INC r / DEC r / INC (HL) / DEC (HL)
                    if y == 6 {
                        let addr = self.mem_operand(bus, idx);
                        let v = self.read(bus, addr);
                        self.internal(bus, 1);
                        let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                        self.write(bus, addr, r);
                    } else {
                        let v = self.get_r(y, idx);
                        let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                        self.set_r(y, idx, r);
                    }
                }
                6 => {
                    // LD r,n / LD (HL),n
                    if y == 6 {
                        let addr = if idx == Idx::Hl {
                            self.hl()
                        } else {
                            let d = self.read_imm(bus) as i8;
                            let addr = self.get_hl(idx).wrapping_add(d as u16);
                            self.wz = addr;
                            addr
                        };
                        let n = self.read_imm(bus);
                        if idx != Idx::Hl {
                            self.internal(bus, 2);
                        }
                        self.write(bus, addr, n);
                    } else {
                        let n = self.read_imm(bus);
                        self.set_r(y, idx, n);
                    }
                }
                _ => match y {
                    0..=3 => self.rot_a(y),
                    4 => self.daa(),
                    5 => self.cpl(),
                    6 => self.scf(prev_q),
                    _ => self.ccf(prev_q),
                },
            },
            1 => {
                if op == 0x76 {
                    // HALT
                    self.halted = true;
                } else if y == 6 {
                    // LD (HL),r — the source is never IXH/IXL.
                    let addr = self.mem_operand(bus, idx);
                    let v = self.get_r(z, Idx::Hl);
                    self.write(bus, addr, v);
                } else if z == 6 {
                    // LD r,(HL) — the destination is never IXH/IXL.
                    let addr = self.mem_operand(bus, idx);
                    let v = self.read(bus, addr);
                    self.set_r(y, Idx::Hl, v);
                } else {
                    // LD r,r'
                    let v = self.get_r(z, idx);
                    self.set_r(y, idx, v);
                }
            }
            2 => {
                // ALU A,r / ALU A,(HL)
                let v = if z == 6 {
                    let addr = self.mem_operand(bus, idx);
                    self.read(bus, addr)
                } else {
                    self.get_r(z, idx)
                };
                self.alu(y, v);
            }
            _ => match z {
                0 => {
                    // RET cc
                    self.internal(bus, 1);
                    if self.cond(y) {
                        self.pc = self.pop(bus);
                        self.wz = self.pc;
                    }
                }
                1 => {
                    if q == 0 {
                        // POP rr
                        let v = self.pop(bus);
                        self.set_rp2(p, idx, v);
                    } else {
                        match p {
                            0 => {
                                // RET
                                self.pc = self.pop(bus);
                                self.wz = self.pc;
                            }
                            1 => {
                                // EXX
                                let (bc, de, hl) = (self.bc(), self.de(), self.hl());
                                self.set_bc(self.bc_alt);
                                self.set_de(self.de_alt);
                                self.set_hl(self.hl_alt);
                                self.bc_alt = bc;
                                self.de_alt = de;
                                self.hl_alt = hl;
                            }
                            2 => self.pc = self.get_hl(idx), // JP (HL)
                            _ => {
                                // LD SP,HL
                                self.internal(bus, 2);
                                self.sp = self.get_hl(idx);
                            }
                        }
                    }
                }
                2 => {
                    // JP cc,nn
                    let nn = self.read_imm16(bus);
                    self.wz = nn;
                    if self.cond(y) {
                        self.pc = nn;
                    }
                }
                3 => match y {
                    0 => {
                        // JP nn
                        let nn = self.read_imm16(bus);
                        self.wz = nn;
                        self.pc = nn;
                    }
                    // 1 (CB) is handled by `execute`.
                    2 => {
                        // OUT (n),A
                        let n = self.read_imm(bus);
                        let port = u16::from_be_bytes([self.a, n]);
                        self.output(bus, port, self.a);
                        self.wz = u16::from_be_bytes([self.a, n.wrapping_add(1)]);
                    }
                    3 => {
                        // IN A,(n)
                        let n = self.read_imm(bus);
                        let port = u16::from_be_bytes([self.a, n]);
                        self.a = self.input(bus, port);
                        self.wz = port.wrapping_add(1);
                    }
                    4 => {
                        // EX (SP),HL
                        let sp = self.sp;
                        let lo = self.read(bus, sp);
                        let hi = self.read(bus, sp.wrapping_add(1));
                        self.internal(bus, 1);
                        let [hl_hi, hl_lo] = self.get_hl(idx).to_be_bytes();
                        self.write(bus, sp.wrapping_add(1), hl_hi);
                        self.write(bus, sp, hl_lo);
                        self.internal(bus, 2);
                        let v = u16::from_le_bytes([lo, hi]);
                        self.set_hl_idx(idx, v);
                        self.wz = v;
                    }
                    5 => {
                        // EX DE,HL (never affected by DD/FD)
                        let de = self.de();
                        self.set_de(self.hl());
                        self.set_hl(de);
                    }
                    6 => {
                        // DI
                        self.iff1 = false;
                        self.iff2 = false;
                    }
                    _ => {
                        // EI
                        self.iff1 = true;
                        self.iff2 = true;
                        self.ei = true;
                    }
                },
                4 => {
                    // CALL cc,nn
                    let nn = self.read_imm16(bus);
                    self.wz = nn;
                    if self.cond(y) {
                        self.internal(bus, 1);
                        self.push(bus, self.pc);
                        self.pc = nn;
                    }
                }
                5 => {
                    if q == 0 {
                        // PUSH rr
                        self.internal(bus, 1);
                        let v = self.get_rp2(p, idx);
                        self.push(bus, v);
                    } else {
                        // CALL nn (p == 0; DD/ED/FD are handled by `execute`)
                        let nn = self.read_imm16(bus);
                        self.wz = nn;
                        self.internal(bus, 1);
                        self.push(bus, self.pc);
                        self.pc = nn;
                    }
                }
                6 => {
                    // ALU A,n
                    let n = self.read_imm(bus);
                    self.alu(y, n);
                }
                _ => {
                    // RST
                    self.internal(bus, 1);
                    self.push(bus, self.pc);
                    self.pc = (y as u16) * 8;
                    self.wz = self.pc;
                }
            },
        }
    }

    #[inline]
    fn jump_relative<B: Bus>(&mut self, bus: &mut B, d: i8) {
        self.internal(bus, 5);
        self.pc = self.pc.wrapping_add(d as u16);
        self.wz = self.pc;
    }

    // ── CB prefix ───────────────────────────────────────────────────────────

    fn exec_cb<B: Bus>(&mut self, bus: &mut B) {
        let op = self.fetch_opcode(bus);
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;

        if z == 6 {
            let addr = self.hl();
            let v = self.read(bus, addr);
            self.internal(bus, 1);
            if x == 1 {
                let xy = (self.wz >> 8) as u8;
                self.bit(y, v, xy);
            } else {
                let r = self.cb_op(x, y, v);
                self.write(bus, addr, r);
            }
        } else {
            let v = self.get_r(z, Idx::Hl);
            if x == 1 {
                self.bit(y, v, v);
            } else {
                let r = self.cb_op(x, y, v);
                self.set_r(z, Idx::Hl, r);
            }
        }
    }

    /// Shift/rotate (x = 0), RES (x = 2) or SET (x = 3).
    #[inline]
    fn cb_op(&mut self, x: u8, y: u8, v: u8) -> u8 {
        match x {
            0 => self.shift(y, v),
            2 => v & !(1 << y),
            _ => v | (1 << y),
        }
    }

    /// `DD CB d op` / `FD CB d op`. The displacement and the final opcode
    /// byte are plain memory reads (not M1 cycles: R is not incremented).
    fn exec_index_cb<B: Bus>(&mut self, bus: &mut B, idx: Idx) {
        let d = self.read_imm(bus) as i8;
        let op = self.read_imm(bus);
        self.internal(bus, 2);
        let addr = self.get_hl(idx).wrapping_add(d as u16);
        self.wz = addr;
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;

        let v = self.read(bus, addr);
        self.internal(bus, 1);
        if x == 1 {
            self.bit(y, v, (addr >> 8) as u8);
        } else {
            let r = self.cb_op(x, y, v);
            self.write(bus, addr, r);
            // Undocumented: the result is also copied into register z.
            if z != 6 {
                self.set_r(z, Idx::Hl, r);
            }
        }
    }

    // ── ED prefix ───────────────────────────────────────────────────────────

    fn exec_ed<B: Bus>(&mut self, bus: &mut B) {
        let op = self.fetch_opcode(bus);
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;

        match x {
            1 => match z {
                0 => {
                    // IN r,(C) / IN (C)
                    let bc = self.bc();
                    let v = self.input(bus, bc);
                    self.wz = bc.wrapping_add(1);
                    self.set_flags((self.f & C) | SZXYP[v as usize]);
                    if y != 6 {
                        self.set_r(y, Idx::Hl, v);
                    }
                }
                1 => {
                    // OUT (C),r / OUT (C),0 (FFh on CMOS)
                    let bc = self.bc();
                    let v = match (y, self.model) {
                        (6, Model::Nmos) => 0x00,
                        (6, Model::Cmos) => 0xFF,
                        _ => self.get_r(y, Idx::Hl),
                    };
                    self.output(bus, bc, v);
                    self.wz = bc.wrapping_add(1);
                }
                2 => {
                    // SBC HL,rr / ADC HL,rr
                    let hl = self.hl();
                    let v = self.get_rp(p, Idx::Hl);
                    self.internal(bus, 7);
                    self.wz = hl.wrapping_add(1);
                    let r = if q == 0 { self.sbc16(hl, v) } else { self.adc16(hl, v) };
                    self.set_hl(r);
                }
                3 => {
                    let nn = self.read_imm16(bus);
                    if q == 0 {
                        // LD (nn),rr
                        let v = self.get_rp(p, Idx::Hl);
                        self.write16(bus, nn, v);
                    } else {
                        // LD rr,(nn)
                        let v = self.read16(bus, nn);
                        self.set_rp(p, Idx::Hl, v);
                    }
                    self.wz = nn.wrapping_add(1);
                }
                4 => {
                    // NEG
                    let a = self.a;
                    self.a = 0;
                    self.sub8(a, 0);
                }
                5 => {
                    // RETN / RETI (both copy IFF2 into IFF1)
                    self.iff1 = self.iff2;
                    self.pc = self.pop(bus);
                    self.wz = self.pc;
                    if y == 1 {
                        bus.reti();
                    }
                }
                6 => self.im = [0, 0, 1, 2, 0, 0, 1, 2][y as usize],
                _ => match y {
                    0 => {
                        // LD I,A
                        self.internal(bus, 1);
                        self.i = self.a;
                    }
                    1 => {
                        // LD R,A
                        self.internal(bus, 1);
                        self.r = self.a;
                    }
                    2 | 3 => {
                        // LD A,I / LD A,R
                        self.internal(bus, 1);
                        self.a = if y == 2 { self.i } else { self.r };
                        let f = (self.f & C)
                            | SZXY[self.a as usize]
                            | if self.iff2 { PV } else { 0 };
                        self.set_flags(f);
                        self.p = true;
                    }
                    4 => self.rrd_rld(bus, false),
                    5 => self.rrd_rld(bus, true),
                    _ => {} // NOP
                },
            },
            2 if z <= 3 && y >= 4 => {
                let dec = y & 1 != 0;
                let repeat = y & 2 != 0;
                match z {
                    0 => self.block_ld(bus, dec, repeat),
                    1 => self.block_cp(bus, dec, repeat),
                    2 => self.block_in(bus, dec, repeat),
                    _ => self.block_out(bus, dec, repeat),
                }
            }
            _ => {} // Undefined ED opcodes: 8 T-state NOP.
        }
    }

    fn rrd_rld<B: Bus>(&mut self, bus: &mut B, left: bool) {
        let hl = self.hl();
        let v = self.read(bus, hl);
        self.internal(bus, 4);
        let a = self.a;
        let (new_v, new_a) = if left {
            ((v << 4) | (a & 0x0F), (a & 0xF0) | (v >> 4))
        } else {
            ((a << 4) | (v >> 4), (a & 0xF0) | (v & 0x0F))
        };
        self.write(bus, hl, new_v);
        self.a = new_a;
        self.wz = hl.wrapping_add(1);
        self.set_flags((self.f & C) | SZXYP[new_a as usize]);
    }

    // ── Block instructions ──────────────────────────────────────────────────

    /// Repeat step of LDIR/CPIR/INIR/OTIR and friends: PC rewinds to the
    /// instruction, WZ = PC + 1, and X/Y leak bits 11 and 13 of PC.
    #[inline]
    fn block_repeat<B: Bus>(&mut self, bus: &mut B) {
        self.internal(bus, 5);
        self.pc = self.pc.wrapping_sub(2);
        self.wz = self.pc.wrapping_add(1);
        let f = (self.f & !XY) | ((self.pc >> 8) as u8 & XY);
        self.set_flags(f);
    }

    #[inline]
    fn step_hl(&mut self, dec: bool) {
        let hl = self.hl();
        self.set_hl(if dec { hl.wrapping_sub(1) } else { hl.wrapping_add(1) });
    }

    /// LDI LDD LDIR LDDR.
    fn block_ld<B: Bus>(&mut self, bus: &mut B, dec: bool, repeat: bool) {
        let v = self.read(bus, self.hl());
        let de = self.de();
        self.write(bus, de, v);
        self.internal(bus, 2);
        self.step_hl(dec);
        self.set_de(if dec { de.wrapping_sub(1) } else { de.wrapping_add(1) });
        let bc = self.bc().wrapping_sub(1);
        self.set_bc(bc);
        let n = self.a.wrapping_add(v);
        let f = (self.f & (S | Z | C))
            | if bc != 0 { PV } else { 0 }
            | (n & X)
            | ((n << 4) & Y);
        self.set_flags(f);
        if repeat && bc != 0 {
            self.block_repeat(bus);
        }
    }

    /// CPI CPD CPIR CPDR.
    fn block_cp<B: Bus>(&mut self, bus: &mut B, dec: bool, repeat: bool) {
        let v = self.read(bus, self.hl());
        self.internal(bus, 5);
        self.step_hl(dec);
        let bc = self.bc().wrapping_sub(1);
        self.set_bc(bc);
        self.wz = if dec { self.wz.wrapping_sub(1) } else { self.wz.wrapping_add(1) };
        let a = self.a;
        let r = a.wrapping_sub(v);
        let h = (a ^ v ^ r) & H;
        let n = r.wrapping_sub(h >> 4);
        let f = (self.f & C)
            | (SZXY[r as usize] & (S | Z))
            | h
            | N
            | if bc != 0 { PV } else { 0 }
            | (n & X)
            | ((n << 4) & Y);
        self.set_flags(f);
        if repeat && bc != 0 && r != 0 {
            self.block_repeat(bus);
        }
    }

    /// Common flag computation of INI/IND/OUTI/OUTD. `k` = value + the
    /// adjusted C (IN) or L (OUT).
    #[inline]
    fn block_io_flags(&mut self, v: u8, k: u16) {
        let b = self.b;
        let f = SZXY[b as usize]
            | if v & 0x80 != 0 { N } else { 0 }
            | if k > 0xFF { H | C } else { 0 }
            | parity((k as u8 & 7) ^ b);
        self.set_flags(f);
    }

    /// Extra flag changes when INIR/INDR/OTIR/OTDR repeat (the ALU
    /// pre-computes B - 1 / B + 1 for the next iteration).
    #[inline]
    fn block_io_repeat<B: Bus>(&mut self, bus: &mut B) {
        self.internal(bus, 5);
        self.pc = self.pc.wrapping_sub(2);
        self.wz = self.pc.wrapping_add(1);
        let b = self.b;
        let mut f = (self.f & !(XY)) | ((self.pc >> 8) as u8 & XY);
        if f & C != 0 {
            f &= !H;
            if f & N != 0 {
                f ^= (parity(b.wrapping_sub(1) & 7) ^ PV) & PV;
                if b & 0x0F == 0x00 {
                    f |= H;
                }
            } else {
                f ^= (parity(b.wrapping_add(1) & 7) ^ PV) & PV;
                if b & 0x0F == 0x0F {
                    f |= H;
                }
            }
        } else {
            f ^= (parity(b & 7) ^ PV) & PV;
        }
        self.set_flags(f);
    }

    /// INI IND INIR INDR.
    fn block_in<B: Bus>(&mut self, bus: &mut B, dec: bool, repeat: bool) {
        self.internal(bus, 1);
        let bc = self.bc();
        let v = self.input(bus, bc);
        self.wz = if dec { bc.wrapping_sub(1) } else { bc.wrapping_add(1) };
        self.b = self.b.wrapping_sub(1);
        self.write(bus, self.hl(), v);
        self.step_hl(dec);
        let c = if dec { self.c.wrapping_sub(1) } else { self.c.wrapping_add(1) };
        self.block_io_flags(v, v as u16 + c as u16);
        if repeat && self.b != 0 {
            self.block_io_repeat(bus);
        }
    }

    /// OUTI OUTD OTIR OTDR.
    fn block_out<B: Bus>(&mut self, bus: &mut B, dec: bool, repeat: bool) {
        self.internal(bus, 1);
        let v = self.read(bus, self.hl());
        self.b = self.b.wrapping_sub(1);
        let bc = self.bc();
        self.wz = if dec { bc.wrapping_sub(1) } else { bc.wrapping_add(1) };
        self.output(bus, bc, v);
        self.step_hl(dec);
        self.block_io_flags(v, v as u16 + self.l as u16);
        if repeat && self.b != 0 {
            self.block_io_repeat(bus);
        }
    }
}
