//! ZEXDOC / ZEXALL (Frank Cringle's Z80 instruction exerciser) under a
//! minimal CP/M BDOS shim.
//!
//! ZEXDOC checks documented flags only, ZEXALL also checks the undocumented
//! X/Y flags. They are long-running (several billion T-states), hence
//! `#[ignore]`:
//!
//! ```sh
//! mkdir -p testdata/zex   # put zexdoc.com and zexall.com there
//! cargo test --release --test zex -- --ignored --nocapture
//! ```
//!
//! Binaries: <https://github.com/agn453/ZEXALL> (GPL-2.0).

use std::path::Path;

use rustz80::{Cpu, FlatBus};

fn run_cpm(file: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/zex")
        .join(file);
    let Ok(program) = std::fs::read(&path) else {
        eprintln!("{} not found — skipped. See tests/zex.rs.", path.display());
        return;
    };

    let mut bus = FlatBus::new();
    bus.ram[0x100..0x100 + program.len()].copy_from_slice(&program);
    // 0x0000: warm boot = end of program. 0x0005: BDOS entry, a RET (the
    // call is intercepted below). 0x0006: top of TPA, read to set SP.
    bus.ram[0x0005] = 0xC9;
    bus.ram[0x0006] = 0x00;
    bus.ram[0x0007] = 0xF0;

    let mut cpu = Cpu::new();
    cpu.pc = 0x0100;
    cpu.sp = 0xF000;

    let mut out = String::new();
    loop {
        match cpu.pc {
            0x0000 => break,
            0x0005 => match cpu.c {
                // C_WRITE
                2 => {
                    print!("{}", cpu.e as char);
                    out.push(cpu.e as char);
                }
                // C_WRITESTR: '$'-terminated string at DE.
                9 => {
                    let mut addr = cpu.de();
                    while bus.ram[addr as usize] != b'$' {
                        let c = bus.ram[addr as usize] as char;
                        print!("{c}");
                        out.push(c);
                        addr = addr.wrapping_add(1);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        cpu.step(&mut bus);
    }
    println!("\n{} T-states", cpu.cycles);
    assert!(!out.contains("ERROR"), "{file} reported errors");
    assert!(out.contains("Tests complete"), "{file} did not complete");
}

#[test]
#[ignore = "long-running (~1 min in release)"]
fn zexdoc() {
    run_cpm("zexdoc.com");
}

#[test]
#[ignore = "long-running (~1 min in release)"]
fn zexall() {
    run_cpm("zexall.com");
}
