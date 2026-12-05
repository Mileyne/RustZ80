//! Save-state round trip (`cargo test --features serde`).
#![cfg(feature = "serde")]

use rustz80::{Cpu, FlatBus};

#[test]
fn cpu_state_round_trips_through_json() {
    // Run a bit so that every kind of internal state is non-trivial.
    let mut bus = FlatBus::new();
    let program = [0x31, 0x00, 0x80, 0x3E, 0x12, 0xED, 0x47, 0x37, 0xFB, 0x76];
    bus.ram[..program.len()].copy_from_slice(&program);
    let mut cpu = Cpu::new();
    for _ in 0..8 {
        cpu.step(&mut bus);
    }
    assert!(cpu.halted);

    let json = serde_json::to_string(&cpu).unwrap();
    let restored: Cpu = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, cpu);

    // Both copies continue identically.
    let (mut a, mut b) = (cpu, restored);
    let (mut bus_a, mut bus_b) = (FlatBus::new(), FlatBus::new());
    for _ in 0..4 {
        assert_eq!(a.step(&mut bus_a), b.step(&mut bus_b));
    }
    assert_eq!(a, b);
}
