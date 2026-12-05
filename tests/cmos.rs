//! NMOS / CMOS differences outside interrupts.

use rustz80::{Bus, Cpu, Model};

#[derive(Default)]
struct PortBus {
    ram: Vec<u8>,
    out: Vec<(u16, u8)>,
}

impl Bus for PortBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
    }
    fn output(&mut self, port: u16, value: u8) {
        self.out.push((port, value));
    }
}

fn out_c_0(model: Model) -> (u16, u8) {
    let mut bus = PortBus {
        ram: vec![0; 0x10000],
        out: Vec::new(),
    };
    bus.ram[..2].copy_from_slice(&[0xED, 0x71]); // OUT (C),0
    let mut cpu = Cpu::with_model(model);
    cpu.pc = 0;
    cpu.set_bc(0x12A0);
    assert_eq!(cpu.step(&mut bus), 12);
    bus.out[0]
}

#[test]
fn out_c_0_outputs_zero_on_nmos() {
    assert_eq!(out_c_0(Model::Nmos), (0x12A0, 0x00));
}

#[test]
fn out_c_0_outputs_ff_on_cmos() {
    assert_eq!(out_c_0(Model::Cmos), (0x12A0, 0xFF));
}

#[test]
fn default_model_is_nmos() {
    assert_eq!(Cpu::new().model, Model::Nmos);
    assert_eq!(Cpu::default().model, Model::Nmos);
}
