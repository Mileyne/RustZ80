//! Interrupt, HALT and reset behaviour (not covered by SingleStepTests).

use rustz80::{Bus, Cpu, Model, flags};

struct IntBus {
    ram: Vec<u8>,
    int: bool,
    nmi: bool,
    /// Byte placed on the data bus during INTA.
    vector: u8,
    acks: u32,
    retis: u32,
    /// IM 0: bytes the device supplies after the first one.
    im0_bytes: Vec<u8>,
}

impl IntBus {
    fn new(program: &[u8]) -> Self {
        let mut ram = vec![0; 0x10000];
        ram[..program.len()].copy_from_slice(program);
        IntBus {
            ram,
            int: false,
            nmi: false,
            vector: 0xFF,
            acks: 0,
            retis: 0,
            im0_bytes: Vec::new(),
        }
    }
}

impl Bus for IntBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
    }
    fn int_line(&mut self) -> bool {
        self.int
    }
    fn nmi_line(&mut self) -> bool {
        self.nmi
    }
    fn int_ack(&mut self, _pc: u16) -> u8 {
        self.acks += 1;
        self.vector
    }
    fn reti(&mut self) {
        self.retis += 1;
    }
    fn int_data(&mut self, _pc: u16) -> u8 {
        self.im0_bytes.remove(0)
    }
}

fn cpu_at(pc: u16) -> Cpu {
    let mut cpu = Cpu::new();
    cpu.pc = pc;
    cpu.sp = 0x8000;
    cpu
}

fn stacked_pc(bus: &IntBus, sp: u16) -> u16 {
    u16::from_le_bytes([bus.ram[sp as usize], bus.ram[sp as usize + 1]])
}

#[test]
fn im1_takes_13_tstates_and_jumps_to_38h() {
    let mut bus = IntBus::new(&[0x00; 16]);
    let mut cpu = cpu_at(0x0005);
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 13);
    assert_eq!(cpu.pc, 0x0038);
    assert_eq!(cpu.wz, 0x0038);
    assert_eq!(cpu.sp, 0x7FFE);
    assert_eq!(stacked_pc(&bus, 0x7FFE), 0x0005);
    assert!(!cpu.iff1 && !cpu.iff2);
    assert_eq!(cpu.r, 1, "INTA is an M1 cycle: R increments");
    assert_eq!(bus.acks, 1);
}

#[test]
fn im2_takes_19_tstates_and_reads_vector_table() {
    let mut bus = IntBus::new(&[]);
    bus.ram[0x40FE] = 0x34;
    bus.ram[0x40FF] = 0x12;
    bus.vector = 0xFE;
    let mut cpu = cpu_at(0x0100);
    cpu.iff1 = true;
    cpu.im = 2;
    cpu.i = 0x40;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 19);
    assert_eq!(cpu.pc, 0x1234);
    assert_eq!(stacked_pc(&bus, cpu.sp), 0x0100);
}

#[test]
fn im0_executes_rst_from_data_bus_in_13_tstates() {
    let mut bus = IntBus::new(&[]);
    bus.vector = 0xD7; // RST 10h
    let mut cpu = cpu_at(0x0200);
    cpu.iff1 = true;
    cpu.im = 0;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 13);
    assert_eq!(cpu.pc, 0x0010);
    assert_eq!(stacked_pc(&bus, cpu.sp), 0x0200);
}

#[test]
fn im0_call_takes_operands_from_the_device_and_pushes_unchanged_pc() {
    // Memory at PC holds garbage that must NOT be used as the operand.
    let mut bus = IntBus::new(&[]);
    bus.ram[0x0300] = 0xAA;
    bus.ram[0x0301] = 0xBB;
    bus.vector = 0xCD; // CALL nn
    bus.im0_bytes = vec![0x34, 0x12];
    let mut cpu = cpu_at(0x0300);
    cpu.iff1 = true;
    cpu.im = 0;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 19);
    assert_eq!(cpu.pc, 0x1234);
    assert_eq!(cpu.wz, 0x1234);
    assert_eq!(stacked_pc(&bus, cpu.sp), 0x0300, "returns to the interrupted instruction");
    assert!(bus.im0_bytes.is_empty());
    assert_eq!(cpu.r, 1, "only the INTA cycle is an M1");
}

#[test]
fn im0_jp_nn() {
    let mut bus = IntBus::new(&[]);
    bus.vector = 0xC3; // JP nn
    bus.im0_bytes = vec![0x00, 0x40];
    let mut cpu = cpu_at(0x0300);
    cpu.iff1 = true;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 6 + 3 + 3);
    assert_eq!(cpu.pc, 0x4000);
    assert_eq!(cpu.sp, 0x8000, "nothing pushed");
}

#[test]
fn im0_prefixed_instruction_fetches_every_byte_from_the_device() {
    // DD 21 34 12 = LD IX,1234h: INTA (6) + M1 (4) + 2 reads (6).
    let mut bus = IntBus::new(&[]);
    bus.vector = 0xDD;
    bus.im0_bytes = vec![0x21, 0x34, 0x12];
    let mut cpu = cpu_at(0x0300);
    cpu.iff1 = true;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 16);
    assert_eq!(cpu.ix, 0x1234);
    assert_eq!(cpu.pc, 0x0300);
    assert_eq!(cpu.r, 2, "INTA + the second M1");
    // Back to normal execution afterwards.
    bus.int = false;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.pc, 0x0301);
}

#[test]
fn nmi_is_edge_triggered_and_preserves_iff2() {
    let mut bus = IntBus::new(&[0x00; 0x100]);
    let mut cpu = cpu_at(0x0010);
    cpu.iff1 = true;
    cpu.iff2 = true;
    bus.nmi = true;
    assert_eq!(cpu.step(&mut bus), 11);
    assert_eq!(cpu.pc, 0x0066);
    assert!(!cpu.iff1);
    assert!(cpu.iff2, "NMI keeps IFF2 so RETN can restore IFF1");
    assert_eq!(stacked_pc(&bus, cpu.sp), 0x0010);
    // Line still held low: no new edge, normal execution (NOP).
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.pc, 0x0067);
}

#[test]
fn nmi_ignores_iff1() {
    let mut bus = IntBus::new(&[0x00; 0x100]);
    let mut cpu = cpu_at(0x0010);
    bus.nmi = true;
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, 0x0066);
}

#[test]
fn retn_restores_iff1_from_iff2() {
    // At 0x66: RETN.
    let mut bus = IntBus::new(&[]);
    bus.ram[0x66] = 0xED;
    bus.ram[0x67] = 0x45;
    let mut cpu = cpu_at(0x0010);
    cpu.iff1 = true;
    cpu.iff2 = true;
    bus.nmi = true;
    cpu.step(&mut bus);
    bus.nmi = false;
    assert!(!cpu.iff1);
    assert_eq!(cpu.step(&mut bus), 14);
    assert!(cpu.iff1);
    assert_eq!(cpu.pc, 0x0010);
}

#[test]
fn ei_delays_acceptance_by_one_instruction() {
    // EI ; NOP ; NOP
    let mut bus = IntBus::new(&[0xFB, 0x00, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.im = 1;
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 4); // EI
    assert_eq!(cpu.step(&mut bus), 4); // NOP still executes
    assert_eq!(cpu.pc, 2);
    assert_eq!(cpu.step(&mut bus), 13); // now the interrupt
    assert_eq!(cpu.pc, 0x38);
    assert_eq!(stacked_pc(&bus, cpu.sp), 2);
}

#[test]
fn consecutive_ei_keep_blocking() {
    let mut bus = IntBus::new(&[0xFB, 0xFB, 0xFB, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.im = 1;
    bus.int = true;
    for _ in 0..3 {
        assert_eq!(cpu.step(&mut bus), 4);
    }
    assert_eq!(cpu.step(&mut bus), 4); // NOP after the last EI
    assert_eq!(cpu.step(&mut bus), 13);
}

#[test]
fn di_masks_interrupts() {
    let mut bus = IntBus::new(&[0xF3, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    cpu.step(&mut bus); // DI (interrupt line not yet asserted)
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.pc, 2);
}

#[test]
fn no_interrupt_between_prefix_and_opcode() {
    // DD 21 34 12 : LD IX,1234h — executed as a whole by one step.
    let mut bus = IntBus::new(&[0xDD, 0x21, 0x34, 0x12]);
    let mut cpu = cpu_at(0);
    cpu.iff1 = true;
    cpu.im = 1;
    bus.int = false;
    assert_eq!(cpu.step(&mut bus), 14);
    assert_eq!(cpu.ix, 0x1234);
}

#[test]
fn halt_repeats_m1_until_interrupt() {
    // HALT at 0x10.
    let mut bus = IntBus::new(&[]);
    bus.ram[0x10] = 0x76;
    let mut cpu = cpu_at(0x10);
    cpu.iff1 = true;
    cpu.im = 1;
    assert_eq!(cpu.step(&mut bus), 4);
    assert!(cpu.halted);
    assert_eq!(cpu.pc, 0x11, "PC points past HALT");
    let r = cpu.r;
    for _ in 0..10 {
        assert_eq!(cpu.step(&mut bus), 4);
        assert_eq!(cpu.pc, 0x11);
    }
    assert_eq!(cpu.r, r + 10, "each halted M1 refreshes");
    bus.int = true;
    assert_eq!(cpu.step(&mut bus), 13);
    assert!(!cpu.halted);
    assert_eq!(stacked_pc(&bus, cpu.sp), 0x11, "returns after HALT");
}

#[test]
fn ld_a_i_interrupted_reports_cleared_iff2() {
    // LD A,I then the interrupt is accepted: P/V must read as 0.
    let mut bus = IntBus::new(&[0xED, 0x57, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    cpu.step(&mut bus); // LD A,I with /INT not yet asserted
    assert_ne!(cpu.f & flags::PV, 0, "P/V = IFF2 = 1");
    bus.int = true;
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, 0x38);
    assert_eq!(cpu.f & flags::PV, 0, "NMOS bug: P/V reset");
}

#[test]
fn cmos_ld_a_i_interrupted_keeps_pv() {
    let mut bus = IntBus::new(&[0xED, 0x57, 0x00]);
    let mut cpu = Cpu::with_model(Model::Cmos);
    cpu.sp = 0x8000;
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    cpu.step(&mut bus);
    bus.int = true;
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, 0x38);
    assert_ne!(cpu.f & flags::PV, 0, "bug fixed on CMOS");
}

#[test]
fn ld_a_i_not_interrupted_keeps_pv() {
    let mut bus = IntBus::new(&[0xED, 0x57, 0x00, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    cpu.step(&mut bus);
    cpu.step(&mut bus); // NOP
    bus.int = true;
    cpu.step(&mut bus);
    assert_ne!(cpu.f & flags::PV, 0);
}

#[test]
fn reti_notifies_the_daisy_chain() {
    let mut bus = IntBus::new(&[0xED, 0x4D]);
    let mut cpu = cpu_at(0);
    bus.ram[0x8000] = 0x00;
    bus.ram[0x8001] = 0x20;
    assert_eq!(cpu.step(&mut bus), 14);
    assert_eq!(cpu.pc, 0x2000);
    assert_eq!(bus.retis, 1);
}

#[test]
fn reset_state() {
    let mut cpu = cpu_at(0x1234);
    cpu.iff1 = true;
    cpu.im = 2;
    cpu.i = 0x55;
    cpu.halted = true;
    cpu.reset();
    assert_eq!(cpu.pc, 0);
    assert_eq!(cpu.i, 0);
    assert_eq!(cpu.r, 0);
    assert_eq!(cpu.im, 0);
    assert!(!cpu.iff1 && !cpu.iff2 && !cpu.halted);
}

#[test]
fn cycles_counter_accumulates() {
    let mut bus = IntBus::new(&[0x00, 0x3E, 0x01, 0xC3, 0x00, 0x00]);
    let mut cpu = cpu_at(0);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.cycles, 4 + 7 + 10);
}
