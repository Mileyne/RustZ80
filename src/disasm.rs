//! Z80 disassembler (Zilog mnemonics, undocumented opcodes included).
//!
//! Decoding mirrors the CPU exactly: chained DD/FD prefixes are part of the
//! instruction (the last one wins), a DD/FD prefix in front of an opcode that
//! does not use HL is a plain instruction one byte longer, `DD CB d op` forms
//! that also store into a register are shown as `RLC (IX+$05),B`, and
//! undefined ED opcodes (8 T-state NOPs) as `DB $ED,$xx`.
//!
//! Numbers are hexadecimal with a `$` prefix; relative jumps show their
//! absolute target.
//!
//! ```
//! use rustz80::disassemble;
//!
//! let code = [0xDD, 0x36, 0x05, 0x42, 0x10, 0xFE];
//! let peek = |addr: u16| code[addr as usize];
//! let i = disassemble(peek, 0);
//! assert_eq!((i.text.as_str(), i.len), ("LD (IX+$05),$42", 4));
//! let i = disassemble(peek, 4);
//! assert_eq!((i.text.as_str(), i.len), ("DJNZ $0004", 2));
//! ```

/// A decoded instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// Assembly text, e.g. `LD A,(IX+$05)`.
    pub text: String,
    /// Length in bytes, prefixes included (1 to 4, more with chained
    /// prefixes).
    pub len: u8,
}

/// Disassembles the instruction at `addr`. `peek` reads memory without side
/// effects; it is called for each byte of the instruction, in order.
pub fn disassemble(peek: impl FnMut(u16) -> u8, addr: u16) -> Instruction {
    let mut d = Decoder {
        peek,
        addr,
        len: 0,
    };
    let text = d.decode();
    Instruction { text, len: d.len }
}

const R: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const RP: [&str; 4] = ["BC", "DE", "HL", "SP"];
const RP2: [&str; 4] = ["BC", "DE", "HL", "AF"];
const CC: [&str; 8] = ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];
const ALU: [&str; 8] = [
    "ADD A,", "ADC A,", "SUB ", "SBC A,", "AND ", "XOR ", "OR ", "CP ",
];
const ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];
const ROT_A: [&str; 8] = ["RLCA", "RRCA", "RLA", "RRA", "DAA", "CPL", "SCF", "CCF"];
const BLOCK: [[&str; 4]; 4] = [
    ["LDI", "CPI", "INI", "OUTI"],
    ["LDD", "CPD", "IND", "OUTD"],
    ["LDIR", "CPIR", "INIR", "OTIR"],
    ["LDDR", "CPDR", "INDR", "OTDR"],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

impl Idx {
    fn name(self) -> &'static str {
        match self {
            Idx::Hl => "HL",
            Idx::Ix => "IX",
            Idx::Iy => "IY",
        }
    }
}

struct Decoder<F> {
    peek: F,
    addr: u16,
    len: u8,
}

impl<F: FnMut(u16) -> u8> Decoder<F> {
    fn byte(&mut self) -> u8 {
        let b = (self.peek)(self.addr.wrapping_add(self.len as u16));
        self.len += 1;
        b
    }

    fn n(&mut self) -> String {
        format!("${:02X}", self.byte())
    }

    fn nn(&mut self) -> String {
        let lo = self.byte();
        let hi = self.byte();
        format!("${:04X}", u16::from_le_bytes([lo, hi]))
    }

    /// Relative jump target (displacement read now).
    fn rel(&mut self) -> String {
        let d = self.byte() as i8;
        let target = self.addr.wrapping_add(self.len as u16).wrapping_add(d as u16);
        format!("${target:04X}")
    }

    /// `(IX+d)` / `(IY+d)` with the displacement read now.
    fn indexed(&mut self, idx: Idx) -> String {
        let d = self.byte() as i8;
        let sign = if d < 0 { '-' } else { '+' };
        format!("({}{sign}${:02X})", idx.name(), d.unsigned_abs())
    }

    fn decode(&mut self) -> String {
        let mut idx = Idx::Hl;
        loop {
            let op = self.byte();
            match op {
                0xDD => idx = Idx::Ix,
                0xFD => idx = Idx::Iy,
                0xCB if idx == Idx::Hl => return self.cb(),
                0xCB => return self.index_cb(idx),
                0xED => return self.ed(),
                _ => return self.main(op, idx),
            }
        }
    }

    /// 8-bit register name; H/L become IXH/IXL… under a prefix. `mem` is the
    /// already-formatted `(HL)`/`(IX+d)` operand for r = 6.
    fn r(&self, r: u8, idx: Idx, mem: &str) -> String {
        match (r, idx) {
            (6, _) => mem.to_string(),
            (4, Idx::Ix) => "IXH".into(),
            (5, Idx::Ix) => "IXL".into(),
            (4, Idx::Iy) => "IYH".into(),
            (5, Idx::Iy) => "IYL".into(),
            _ => R[r as usize].into(),
        }
    }

    /// The `(HL)` operand, consuming the displacement when indexed.
    fn mem(&mut self, idx: Idx) -> String {
        if idx == Idx::Hl { "(HL)".into() } else { self.indexed(idx) }
    }

    fn rp(&self, p: u8, idx: Idx) -> &'static str {
        if p == 2 { idx.name() } else { RP[p as usize] }
    }

    fn main(&mut self, op: u8, idx: Idx) -> String {
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;
        let hl = idx.name();

        match x {
            0 => match z {
                0 => match y {
                    0 => "NOP".into(),
                    1 => "EX AF,AF'".into(),
                    2 => format!("DJNZ {}", self.rel()),
                    3 => format!("JR {}", self.rel()),
                    _ => format!("JR {},{}", CC[(y - 4) as usize], self.rel()),
                },
                1 if q == 0 => format!("LD {},{}", self.rp(p, idx), self.nn()),
                1 => format!("ADD {hl},{}", self.rp(p, idx)),
                2 => match (q, p) {
                    (0, 0) => "LD (BC),A".into(),
                    (0, 1) => "LD (DE),A".into(),
                    (0, 2) => format!("LD ({}),{hl}", self.nn()),
                    (0, _) => format!("LD ({}),A", self.nn()),
                    (_, 0) => "LD A,(BC)".into(),
                    (_, 1) => "LD A,(DE)".into(),
                    (_, 2) => format!("LD {hl},({})", self.nn()),
                    _ => format!("LD A,({})", self.nn()),
                },
                3 => format!("{} {}", ["INC", "DEC"][q as usize], self.rp(p, idx)),
                4 | 5 => {
                    let mem = if y == 6 { self.mem(idx) } else { String::new() };
                    format!("{} {}", ["INC", "DEC"][z as usize - 4], self.r(y, idx, &mem))
                }
                6 => {
                    let mem = if y == 6 { self.mem(idx) } else { String::new() };
                    let dst = self.r(y, idx, &mem);
                    format!("LD {dst},{}", self.n())
                }
                _ => ROT_A[y as usize].into(),
            },
            1 => {
                if op == 0x76 {
                    "HALT".into()
                } else if y == 6 || z == 6 {
                    // A memory operand: the register side is never IXH/IXL.
                    let mem = self.mem(idx);
                    format!("LD {},{}", self.r(y, Idx::Hl, &mem), self.r(z, Idx::Hl, &mem))
                } else {
                    format!("LD {},{}", self.r(y, idx, ""), self.r(z, idx, ""))
                }
            }
            2 => {
                let mem = if z == 6 { self.mem(idx) } else { String::new() };
                format!("{}{}", ALU[y as usize], self.r(z, idx, &mem))
            }
            _ => match z {
                0 => format!("RET {}", CC[y as usize]),
                1 if q == 0 => format!("POP {}", if p == 2 { hl } else { RP2[p as usize] }),
                1 => match p {
                    0 => "RET".into(),
                    1 => "EXX".into(),
                    2 => format!("JP ({hl})"),
                    _ => format!("LD SP,{hl}"),
                },
                2 => format!("JP {},{}", CC[y as usize], self.nn()),
                3 => match y {
                    0 => format!("JP {}", self.nn()),
                    2 => format!("OUT ({}),A", self.n()),
                    3 => format!("IN A,({})", self.n()),
                    4 => format!("EX (SP),{hl}"),
                    5 => "EX DE,HL".into(),
                    6 => "DI".into(),
                    _ => "EI".into(), // y = 1 (CB) is handled by `decode`.
                },
                4 => format!("CALL {},{}", CC[y as usize], self.nn()),
                5 if q == 0 => format!("PUSH {}", if p == 2 { hl } else { RP2[p as usize] }),
                5 => format!("CALL {}", self.nn()), // DD/ED/FD handled by `decode`.
                6 => format!("{}{}", ALU[y as usize], self.n()),
                _ => format!("RST ${:02X}", y * 8),
            },
        }
    }

    fn cb(&mut self) -> String {
        let op = self.byte();
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let r = R[z as usize];
        match x {
            0 => format!("{} {r}", ROT[y as usize]),
            1 => format!("BIT {y},{r}"),
            2 => format!("RES {y},{r}"),
            _ => format!("SET {y},{r}"),
        }
    }

    fn index_cb(&mut self, idx: Idx) -> String {
        let mem = self.indexed(idx);
        let op = self.byte();
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        // Undocumented: the result is also copied into register z.
        let copy = if z == 6 { String::new() } else { format!(",{}", R[z as usize]) };
        match x {
            0 => format!("{} {mem}{copy}", ROT[y as usize]),
            1 => format!("BIT {y},{mem}"),
            2 => format!("RES {y},{mem}{copy}"),
            _ => format!("SET {y},{mem}{copy}"),
        }
    }

    fn ed(&mut self) -> String {
        let op = self.byte();
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match x {
            1 => match z {
                0 if y == 6 => "IN (C)".into(),
                0 => format!("IN {},(C)", R[y as usize]),
                1 if y == 6 => "OUT (C),0".into(),
                1 => format!("OUT (C),{}", R[y as usize]),
                2 => format!("{} HL,{}", ["SBC", "ADC"][q as usize], RP[p as usize]),
                3 if q == 0 => format!("LD ({}),{}", self.nn(), RP[p as usize]),
                3 => format!("LD {},({})", RP[p as usize], self.nn()),
                4 => "NEG".into(),
                5 => if y == 1 { "RETI" } else { "RETN" }.into(),
                6 => format!("IM {}", [0, 0, 1, 2, 0, 0, 1, 2][y as usize]),
                _ => match y {
                    0 => "LD I,A".into(),
                    1 => "LD R,A".into(),
                    2 => "LD A,I".into(),
                    3 => "LD A,R".into(),
                    4 => "RRD".into(),
                    5 => "RLD".into(),
                    _ => format!("DB $ED,${op:02X}"),
                },
            },
            2 if z <= 3 && y >= 4 => BLOCK[(y - 4) as usize][z as usize].into(),
            _ => format!("DB $ED,${op:02X}"),
        }
    }
}
