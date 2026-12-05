//! Arithmetic/logic operations and their exact flag behaviour (documented
//! and undocumented, NMOS Z80).

use crate::cpu::flags::*;
use crate::cpu::{Cpu, SZXY, SZXYP};

impl Cpu {
    // ── 8-bit arithmetic on A ───────────────────────────────────────────────

    pub(crate) fn add8(&mut self, v: u8, carry: u8) {
        let a = self.a;
        let r16 = a as u16 + v as u16 + carry as u16;
        let r = r16 as u8;
        let f = SZXY[r as usize]
            | ((a ^ v ^ r) & H)
            | (((a ^ r) & (v ^ r) & 0x80) >> 5)
            | (r16 >> 8) as u8;
        self.a = r;
        self.set_flags(f);
    }

    /// `A - v - carry`, returns the result and sets the flags (X/Y from the
    /// result).
    fn sub8_flags(&mut self, v: u8, carry: u8) -> u8 {
        let a = self.a;
        let r16 = (a as u16).wrapping_sub(v as u16).wrapping_sub(carry as u16);
        let r = r16 as u8;
        let f = SZXY[r as usize]
            | N
            | ((a ^ v ^ r) & H)
            | (((a ^ v) & (a ^ r) & 0x80) >> 5)
            | ((r16 >> 8) as u8 & C);
        self.set_flags(f);
        r
    }

    pub(crate) fn sub8(&mut self, v: u8, carry: u8) {
        self.a = self.sub8_flags(v, carry);
    }

    /// CP: like SUB but A is unchanged and X/Y come from the operand.
    pub(crate) fn cp8(&mut self, v: u8) {
        self.sub8_flags(v, 0);
        let f = (self.f & !XY) | (v & XY);
        self.set_flags(f);
    }

    pub(crate) fn and8(&mut self, v: u8) {
        self.a &= v;
        self.set_flags(SZXYP[self.a as usize] | H);
    }

    pub(crate) fn xor8(&mut self, v: u8) {
        self.a ^= v;
        self.set_flags(SZXYP[self.a as usize]);
    }

    pub(crate) fn or8(&mut self, v: u8) {
        self.a |= v;
        self.set_flags(SZXYP[self.a as usize]);
    }

    /// ALU operation `op` (ADD ADC SUB SBC AND XOR OR CP) with operand `v`.
    pub(crate) fn alu(&mut self, op: u8, v: u8) {
        match op & 7 {
            0 => self.add8(v, 0),
            1 => self.add8(v, self.f & C),
            2 => self.sub8(v, 0),
            3 => self.sub8(v, self.f & C),
            4 => self.and8(v),
            5 => self.xor8(v),
            6 => self.or8(v),
            _ => self.cp8(v),
        }
    }

    pub(crate) fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        let f = (self.f & C)
            | SZXY[r as usize]
            | if r & 0x0F == 0 { H } else { 0 }
            | if r == 0x80 { PV } else { 0 };
        self.set_flags(f);
        r
    }

    pub(crate) fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        let f = (self.f & C)
            | N
            | SZXY[r as usize]
            | if v & 0x0F == 0 { H } else { 0 }
            | if v == 0x80 { PV } else { 0 };
        self.set_flags(f);
        r
    }

    // ── 16-bit arithmetic ───────────────────────────────────────────────────

    /// ADD HL/IX/IY,rr. S, Z and P/V are preserved.
    pub(crate) fn add16(&mut self, a: u16, b: u16) -> u16 {
        let r32 = a as u32 + b as u32;
        let r = r32 as u16;
        let f = (self.f & (S | Z | PV))
            | ((r >> 8) as u8 & XY)
            | (((a ^ b ^ r) >> 8) as u8 & H)
            | (r32 >> 16) as u8;
        self.set_flags(f);
        r
    }

    pub(crate) fn adc16(&mut self, a: u16, b: u16) -> u16 {
        let r32 = a as u32 + b as u32 + (self.f & C) as u32;
        let r = r32 as u16;
        let f = ((r >> 8) as u8 & (S | XY))
            | if r == 0 { Z } else { 0 }
            | (((a ^ b ^ r) >> 8) as u8 & H)
            | ((((a ^ r) & (b ^ r)) >> 13) as u8 & PV)
            | (r32 >> 16) as u8;
        self.set_flags(f);
        r
    }

    pub(crate) fn sbc16(&mut self, a: u16, b: u16) -> u16 {
        let r32 = (a as u32)
            .wrapping_sub(b as u32)
            .wrapping_sub((self.f & C) as u32);
        let r = r32 as u16;
        let f = ((r >> 8) as u8 & (S | XY))
            | N
            | if r == 0 { Z } else { 0 }
            | (((a ^ b ^ r) >> 8) as u8 & H)
            | ((((a ^ b) & (a ^ r)) >> 13) as u8 & PV)
            | ((r32 >> 16) as u8 & C);
        self.set_flags(f);
        r
    }

    // ── Accumulator-only operations ─────────────────────────────────────────

    /// RLCA, RRCA, RLA, RRA (`op` = 0..3). S, Z and P/V are preserved.
    pub(crate) fn rot_a(&mut self, op: u8) {
        let a = self.a;
        let (r, c) = match op {
            0 => (a.rotate_left(1), a >> 7),
            1 => (a.rotate_right(1), a & 1),
            2 => ((a << 1) | (self.f & C), a >> 7),
            _ => ((a >> 1) | ((self.f & C) << 7), a & 1),
        };
        self.a = r;
        let f = (self.f & (S | Z | PV)) | (r & XY) | c;
        self.set_flags(f);
    }

    pub(crate) fn daa(&mut self) {
        let a = self.a;
        let lo = a & 0x0F;
        let mut diff = 0u8;
        let mut carry = self.f & C;
        if carry != 0 || a > 0x99 {
            diff = 0x60;
            carry = C;
        }
        if self.f & H != 0 || lo > 9 {
            diff |= 0x06;
        }
        let (r, h) = if self.f & N != 0 {
            (a.wrapping_sub(diff), self.f & H != 0 && lo < 6)
        } else {
            (a.wrapping_add(diff), lo > 9)
        };
        self.a = r;
        let f = SZXYP[r as usize] | (self.f & N) | carry | if h { H } else { 0 };
        self.set_flags(f);
    }

    pub(crate) fn cpl(&mut self) {
        self.a = !self.a;
        let f = (self.f & (S | Z | PV | C)) | H | N | (self.a & XY);
        self.set_flags(f);
    }

    /// SCF. X/Y = ((Q ^ F) | A) on NMOS Zilog parts.
    pub(crate) fn scf(&mut self, prev_q: u8) {
        let f = (self.f & (S | Z | PV)) | C | (((prev_q ^ self.f) | self.a) & XY);
        self.set_flags(f);
    }

    /// CCF. X/Y like SCF, H = old carry.
    pub(crate) fn ccf(&mut self, prev_q: u8) {
        let c = self.f & C;
        let f = (self.f & (S | Z | PV))
            | (c << 4)
            | (c ^ C)
            | (((prev_q ^ self.f) | self.a) & XY);
        self.set_flags(f);
    }

    // ── CB-prefixed operations ──────────────────────────────────────────────

    /// RLC RRC RL RR SLA SRA SLL SRL (`op` = 0..7), full flags.
    pub(crate) fn shift(&mut self, op: u8, v: u8) -> u8 {
        let (r, c) = match op & 7 {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => ((v << 1) | (self.f & C), v >> 7),
            3 => ((v >> 1) | ((self.f & C) << 7), v & 1),
            4 => (v << 1, v >> 7),
            5 => ((v >> 1) | (v & 0x80), v & 1),
            6 => ((v << 1) | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.set_flags(SZXYP[r as usize] | c);
        r
    }

    /// BIT n,v. `xy` supplies the undocumented X/Y bits (the operand for
    /// registers, WZ high byte for memory operands).
    pub(crate) fn bit(&mut self, n: u8, v: u8, xy: u8) {
        let r = v & (1 << n);
        let f = (self.f & C)
            | H
            | (r & S)
            | if r == 0 { Z | PV } else { 0 }
            | (xy & XY);
        self.set_flags(f);
    }
}
