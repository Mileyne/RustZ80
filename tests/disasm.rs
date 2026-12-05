//! Disassembler: lengths cross-checked against the CPU for every opcode
//! form, and mnemonics for a representative set.

use rustz80::{Bus, Cpu, disassemble};

/// Records the addresses of every opcode fetch / memory read, in order.
struct ReadLog {
    ram: Vec<u8>,
    reads: Vec<u16>,
}

impl Bus for ReadLog {
    fn read(&mut self, addr: u16) -> u8 {
        self.reads.push(addr);
        self.ram[addr as usize]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
    }
}

/// Number of bytes the CPU consumes for the instruction at 0: its reads of
/// addresses 0, 1, 2… in sequence. All pointers (HL, IX, SP…) and operands
/// point to 8000h±80h, so no data read can be mistaken for an opcode byte.
fn cpu_len(code: &[u8]) -> usize {
    let mut ram = vec![0x80; 0x10000];
    ram[..code.len()].copy_from_slice(code);
    let mut bus = ReadLog { ram, reads: Vec::new() };
    let mut cpu = Cpu::new();
    cpu.pc = 0;
    let v = 0x8000;
    cpu.set_bc(v);
    cpu.set_de(v);
    cpu.set_hl(v);
    cpu.ix = v;
    cpu.iy = v;
    cpu.sp = v;
    cpu.step(&mut bus);
    bus.reads
        .iter()
        .enumerate()
        .take_while(|&(i, &a)| a as usize == i)
        .count()
}

fn dis(code: &[u8]) -> (String, usize) {
    let mut ram = vec![0x80u8; 0x10000];
    ram[..code.len()].copy_from_slice(code);
    let i = disassemble(|a| ram[a as usize], 0);
    (i.text, i.len as usize)
}

#[test]
fn lengths_match_the_cpu_for_every_opcode() {
    let mut forms: Vec<Vec<u8>> = Vec::new();
    for op in 0..=255u8 {
        forms.push(vec![op]);
        forms.push(vec![0xCB, op]);
        forms.push(vec![0xED, op]);
        for prefix in [0xDD, 0xFD] {
            forms.push(vec![prefix, op]);
            forms.push(vec![prefix, 0xCB, 0x05, op]);
            forms.push(vec![0xDD, 0xFD, prefix, op]);
        }
    }
    let mut checked = 0;
    for code in &forms {
        let (text, len) = dis(code);
        assert_eq!(len, cpu_len(code), "{code:02X?} → {text}");
        checked += 1;
    }
    assert_eq!(checked, 256 * 9);
}

#[test]
fn mnemonics() {
    let cases: &[(&[u8], &str)] = &[
        (&[0x00], "NOP"),
        (&[0x01, 0x34, 0x12], "LD BC,$1234"),
        (&[0x08], "EX AF,AF'"),
        (&[0x18, 0x10], "JR $0012"),
        (&[0x20, 0xFE], "JR NZ,$0000"),
        (&[0x22, 0x00, 0x40], "LD ($4000),HL"),
        (&[0x36, 0x7F], "LD (HL),$7F"),
        (&[0x3A, 0xCD, 0xAB], "LD A,($ABCD)"),
        (&[0x46], "LD B,(HL)"),
        (&[0x76], "HALT"),
        (&[0x86], "ADD A,(HL)"),
        (&[0x9F], "SBC A,A"),
        (&[0xC7], "RST $00"),
        (&[0xD3, 0xBE], "OUT ($BE),A"),
        (&[0xE3], "EX (SP),HL"),
        (&[0xEB], "EX DE,HL"),
        (&[0xF1], "POP AF"),
        (&[0xFE, 0x0A], "CP $0A"),
        (&[0xCB, 0x06], "RLC (HL)"),
        (&[0xCB, 0x37], "SLL A"),
        (&[0xCB, 0x7E], "BIT 7,(HL)"),
        (&[0xED, 0x40], "IN B,(C)"),
        (&[0xED, 0x70], "IN (C)"),
        (&[0xED, 0x71], "OUT (C),0"),
        (&[0xED, 0x4A], "ADC HL,BC"),
        (&[0xED, 0x73, 0x00, 0x80], "LD ($8000),SP"),
        (&[0xED, 0x4D], "RETI"),
        (&[0xED, 0x55], "RETN"),
        (&[0xED, 0x5E], "IM 2"),
        (&[0xED, 0x57], "LD A,I"),
        (&[0xED, 0x6F], "RLD"),
        (&[0xED, 0xB0], "LDIR"),
        (&[0xED, 0xBB], "OTDR"),
        (&[0xED, 0x77], "DB $ED,$77"),
        (&[0xED, 0x00], "DB $ED,$00"),
        (&[0xDD, 0x21, 0x34, 0x12], "LD IX,$1234"),
        (&[0xDD, 0x7E, 0x05], "LD A,(IX+$05)"),
        (&[0xFD, 0x77, 0xFB], "LD (IY-$05),A"),
        (&[0xDD, 0x66, 0x00], "LD H,(IX+$00)"),
        (&[0xDD, 0x36, 0x80, 0x42], "LD (IX-$80),$42"),
        (&[0xDD, 0x34, 0x01], "INC (IX+$01)"),
        (&[0xDD, 0x44], "LD B,IXH"),
        (&[0xFD, 0x6F], "LD IYL,A"),
        (&[0xDD, 0x65], "LD IXH,IXL"),
        (&[0xDD, 0x84], "ADD A,IXH"),
        (&[0xDD, 0x09], "ADD IX,BC"),
        (&[0xDD, 0x29], "ADD IX,IX"),
        (&[0xDD, 0xE9], "JP (IX)"),
        (&[0xFD, 0xF9], "LD SP,IY"),
        (&[0xDD, 0xE3], "EX (SP),IX"),
        (&[0xDD, 0xE5], "PUSH IX"),
        (&[0xDD, 0xEB], "EX DE,HL"),
        (&[0xDD, 0x00], "NOP"),
        (&[0xDD, 0xCB, 0x05, 0x06], "RLC (IX+$05)"),
        (&[0xDD, 0xCB, 0x05, 0x00], "RLC (IX+$05),B"),
        (&[0xFD, 0xCB, 0xFF, 0x46], "BIT 0,(IY-$01)"),
        (&[0xFD, 0xCB, 0x02, 0xFF], "SET 7,(IY+$02),A"),
        (&[0xDD, 0xFD, 0x21, 0x00, 0x10], "LD IY,$1000"),
        (&[0xFD, 0xED, 0xB0], "LDIR"),
    ];
    for (code, want) in cases {
        let (text, len) = dis(code);
        assert_eq!(text, *want, "{code:02X?}");
        assert_eq!(len, code.len(), "length of {want}");
    }
}
