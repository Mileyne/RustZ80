//! SingleStepTests / z80 conformance suite.
//!
//! Ref.: <https://github.com/SingleStepTests/z80>
//!
//! Each `<opcode>.json` file contains 1000 tests. For each one: install the
//! `initial` CPU + RAM state, execute **one** instruction, then compare:
//!
//! 1. the final CPU state — every register, including WZ (MEMPTR), Q, P,
//!    EI, IFF1/IFF2, IM, R;
//! 2. the final RAM contents;
//! 3. the bus activity **T-state by T-state** (address pins, data pins,
//!    /RD /WR /MREQ /IORQ), which also checks the total cycle count;
//! 4. the I/O transactions (`ports`).
//!
//! ## Usage
//!
//! The test files (~1.6 GB uncompressed) are not version-controlled:
//!
//! ```sh
//! git clone --depth 1 https://github.com/SingleStepTests/z80 testdata/z80
//! cargo test --release --test singlestep -- --nocapture
//! ```
//!
//! `SINGLESTEP_DIR` overrides the default `testdata/z80/v1` location; when
//! the directory does not exist the test is skipped cleanly. `FOCUS=01,ed b0`
//! restricts the run to some files; `VERBOSE=1` prints every file's line.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rustz80::{Bus, Cpu};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct State {
    pc: u16,
    sp: u16,
    a: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    f: u8,
    h: u8,
    l: u8,
    i: u8,
    r: u8,
    ei: u8,
    wz: u16,
    ix: u16,
    iy: u16,
    af_: u16,
    bc_: u16,
    de_: u16,
    hl_: u16,
    im: u8,
    p: u8,
    q: u8,
    iff1: u8,
    iff2: u8,
    ram: Vec<(u16, u8)>,
}

#[derive(Debug, Deserialize)]
struct TestCase {
    name: String,
    initial: State,
    #[serde(rename = "final")]
    final_state: State,
    cycles: Vec<(Option<u16>, Option<u8>, String)>,
    #[serde(default)]
    ports: Vec<(u16, u8, String)>,
}

/// One bus sample, taken between two T-states.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sample {
    addr: u16,
    data: Option<u8>,
    pins: [u8; 4],
}

impl std::fmt::Display for Sample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let data = self.data.map_or("--".into(), |d| format!("{d:02X}"));
        write!(
            f,
            "{:04X} {} {}",
            self.addr,
            data,
            std::str::from_utf8(&self.pins).unwrap()
        )
    }
}

const IDLE: [u8; 4] = *b"----";

/// Test bus: 64 KB RAM, scripted I/O reads, and a recorder that expands
/// every M-cycle hook into the per-T-state samples of the test format.
struct TestBus {
    ram: Box<[u8; 0x10000]>,
    samples: Vec<Sample>,
    /// I/O transactions performed: (port, value, 'r'/'w').
    ports: Vec<(u16, u8, char)>,
    /// Values to return to I/O reads, in order.
    port_inputs: Vec<u8>,
    /// Opcode returned by the last M1 fetch (shown on the bus at T3).
    last_opcode: u8,
}

impl TestBus {
    fn sample(&mut self, addr: u16, data: Option<u8>, pins: &[u8; 4]) {
        self.samples.push(Sample {
            addr,
            data,
            pins: *pins,
        });
    }
}

impl Bus for TestBus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.ram[addr as usize];
        self.sample(addr, None, &IDLE);
        self.sample(addr, None, b"r-m-");
        self.sample(addr, Some(v), &IDLE);
        v
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
        self.sample(addr, None, &IDLE);
        self.sample(addr, Some(value), b"-wm-");
        self.sample(addr, None, &IDLE);
    }

    fn fetch_opcode(&mut self, addr: u16) -> u8 {
        let v = self.ram[addr as usize];
        self.last_opcode = v;
        self.sample(addr, None, &IDLE);
        self.sample(addr, None, b"r-m-");
        v
    }

    fn refresh(&mut self, ir: u16) {
        self.sample(ir, Some(self.last_opcode), &IDLE);
        self.sample(ir, None, &IDLE);
    }

    fn input(&mut self, port: u16) -> u8 {
        let v = if self.port_inputs.is_empty() {
            0xFF
        } else {
            self.port_inputs.remove(0)
        };
        self.ports.push((port, v, 'r'));
        self.sample(port, None, &IDLE);
        self.sample(port, None, &IDLE);
        self.sample(port, None, b"r--i");
        self.sample(port, Some(v), &IDLE);
        v
    }

    fn output(&mut self, port: u16, value: u8) {
        self.ports.push((port, value, 'w'));
        self.sample(port, None, &IDLE);
        self.sample(port, None, &IDLE);
        self.sample(port, Some(value), b"-w-i");
        self.sample(port, None, &IDLE);
    }

    fn internal(&mut self, addr: u16, tstates: u32) {
        for _ in 0..tstates {
            self.sample(addr, None, &IDLE);
        }
    }
}

fn install(s: &State) -> Cpu {
    let mut cpu = Cpu::new();
    cpu.pc = s.pc;
    cpu.sp = s.sp;
    cpu.a = s.a;
    cpu.f = s.f;
    cpu.b = s.b;
    cpu.c = s.c;
    cpu.d = s.d;
    cpu.e = s.e;
    cpu.h = s.h;
    cpu.l = s.l;
    cpu.i = s.i;
    cpu.r = s.r;
    cpu.ei = s.ei != 0;
    cpu.wz = s.wz;
    cpu.ix = s.ix;
    cpu.iy = s.iy;
    cpu.af_alt = s.af_;
    cpu.bc_alt = s.bc_;
    cpu.de_alt = s.de_;
    cpu.hl_alt = s.hl_;
    cpu.im = s.im;
    cpu.p = s.p != 0;
    cpu.q = s.q;
    cpu.iff1 = s.iff1 != 0;
    cpu.iff2 = s.iff2 != 0;
    // The test starts in the middle of a program: interrupts must not be
    // taken (the TestBus never asserts /INT anyway).
    cpu
}

fn compare_state(cpu: &Cpu, bus: &TestBus, s: &State) -> Result<(), String> {
    let mut errs = Vec::new();
    let mut chk = |name: &str, got: u32, want: u32| {
        if got != want {
            errs.push(format!("{name}={got:X} (want {want:X})"));
        }
    };
    chk("pc", cpu.pc.into(), s.pc.into());
    chk("sp", cpu.sp.into(), s.sp.into());
    chk("a", cpu.a.into(), s.a.into());
    chk("f", cpu.f.into(), s.f.into());
    chk("b", cpu.b.into(), s.b.into());
    chk("c", cpu.c.into(), s.c.into());
    chk("d", cpu.d.into(), s.d.into());
    chk("e", cpu.e.into(), s.e.into());
    chk("h", cpu.h.into(), s.h.into());
    chk("l", cpu.l.into(), s.l.into());
    chk("i", cpu.i.into(), s.i.into());
    chk("r", cpu.r.into(), s.r.into());
    chk("ei", cpu.ei.into(), s.ei.into());
    chk("wz", cpu.wz.into(), s.wz.into());
    chk("ix", cpu.ix.into(), s.ix.into());
    chk("iy", cpu.iy.into(), s.iy.into());
    chk("af'", cpu.af_alt.into(), s.af_.into());
    chk("bc'", cpu.bc_alt.into(), s.bc_.into());
    chk("de'", cpu.de_alt.into(), s.de_.into());
    chk("hl'", cpu.hl_alt.into(), s.hl_.into());
    chk("im", cpu.im.into(), s.im.into());
    chk("p", cpu.p.into(), s.p.into());
    chk("q", cpu.q.into(), s.q.into());
    chk("iff1", cpu.iff1.into(), s.iff1.into());
    chk("iff2", cpu.iff2.into(), s.iff2.into());
    for &(addr, want) in &s.ram {
        let got = bus.ram[addr as usize];
        if got != want {
            errs.push(format!("ram[{addr:04X}]={got:02X} (want {want:02X})"));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join(" "))
    }
}

fn compare_bus(bus: &TestBus, case: &TestCase) -> Result<(), String> {
    let want: Vec<Sample> = case
        .cycles
        .iter()
        .map(|(addr, data, pins)| Sample {
            addr: addr.unwrap_or(0),
            data: *data,
            pins: pins.as_bytes().try_into().expect("4-char pin string"),
        })
        .collect();
    if bus.samples.len() != want.len() {
        return Err(format!(
            "{} T-states (want {})",
            bus.samples.len(),
            want.len()
        ));
    }
    for (t, (got, want)) in bus.samples.iter().zip(&want).enumerate() {
        if got != want {
            return Err(format!("T{t}: bus {got} (want {want})"));
        }
    }
    let want_ports: Vec<(u16, u8, char)> = case
        .ports
        .iter()
        .map(|(p, v, d)| (*p, *v, d.chars().next().unwrap_or('?')))
        .collect();
    if bus.ports != want_ports {
        return Err(format!("ports {:?} (want {:?})", bus.ports, want_ports));
    }
    Ok(())
}

/// Runs one test case; returns (state error, bus error).
fn run_case(case: &TestCase) -> (Option<String>, Option<String>) {
    let mut cpu = install(&case.initial);
    let mut bus = TestBus {
        ram: Box::new([0; 0x10000]),
        samples: Vec::with_capacity(32),
        ports: Vec::new(),
        port_inputs: case
            .ports
            .iter()
            .filter(|(_, _, d)| d == "r")
            .map(|(_, v, _)| *v)
            .collect(),
        last_opcode: 0,
    };
    for &(addr, v) in &case.initial.ram {
        bus.ram[addr as usize] = v;
    }
    let cycles = cpu.step(&mut bus);

    let state = compare_state(&cpu, &bus, &case.final_state).err();
    let mut bus_err = compare_bus(&bus, case).err();
    if bus_err.is_none() && cycles as usize != case.cycles.len() {
        bus_err = Some(format!(
            "step() returned {cycles} (want {})",
            case.cycles.len()
        ));
    }
    (state, bus_err)
}

struct FileResult {
    name: String,
    total: usize,
    ok: usize,
    state_fail: usize,
    bus_fail: usize,
    first_errors: Vec<String>,
}

fn run_file(path: &Path) -> FileResult {
    let data = std::fs::read(path).expect("failed to read test file");
    let cases: Vec<TestCase> = serde_json::from_slice(&data).expect("invalid test JSON");
    let mut r = FileResult {
        name: path.file_stem().unwrap().to_string_lossy().into_owned(),
        total: cases.len(),
        ok: 0,
        state_fail: 0,
        bus_fail: 0,
        first_errors: Vec::new(),
    };
    for case in &cases {
        let (state, bus) = run_case(case);
        if state.is_some() {
            r.state_fail += 1;
        }
        if bus.is_some() {
            r.bus_fail += 1;
        }
        if state.is_none() && bus.is_none() {
            r.ok += 1;
        } else if r.first_errors.len() < 3 {
            let mut msg = format!("[{}]", case.name);
            if let Some(s) = state {
                msg += &format!(" state: {s}");
            }
            if let Some(b) = bus {
                msg += &format!(" bus: {b}");
            }
            r.first_errors.push(msg);
        }
    }
    r
}

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const DIM: &str = "\x1b[2m";

#[test]
fn singlestep_conformance() {
    let dir = std::env::var("SINGLESTEP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/z80/v1"));
    if !dir.is_dir() {
        eprintln!(
            "{} not found — conformance test skipped. See tests/singlestep.rs.",
            dir.display()
        );
        return;
    }

    let focus: Option<Vec<String>> = std::env::var("FOCUS")
        .ok()
        .map(|s| s.split(',').map(|p| p.trim().to_lowercase()).collect());
    let verbose = std::env::var("VERBOSE").is_ok();

    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("test directory unreadable")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .filter(|p| match &focus {
            Some(list) => {
                let stem = p.file_stem().unwrap().to_string_lossy().to_lowercase();
                list.contains(&stem)
            }
            None => true,
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .json file in {}", dir.display());

    // Parallel run over all cores, results re-sorted by file name.
    let queue = Mutex::new(files.clone());
    let results = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some(path) = queue.lock().unwrap().pop() else {
                        break;
                    };
                    let r = run_file(&path);
                    results.lock().unwrap().push(r);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.name.cmp(&b.name));

    let (mut total, mut ok, mut state_fail, mut bus_fail, mut bad_files) = (0, 0, 0, 0, 0);
    for r in &results {
        total += r.total;
        ok += r.ok;
        state_fail += r.state_fail;
        bus_fail += r.bus_fail;
        let failed = r.ok != r.total;
        if failed {
            bad_files += 1;
        }
        if failed || verbose {
            let color = if failed { RED } else { GREEN };
            eprintln!(
                "{color}{:<14}{RESET} {:>5}/{:<5} state-fail {:>4}  bus-fail {:>4}",
                r.name, r.ok, r.total, r.state_fail, r.bus_fail
            );
            for e in &r.first_errors {
                eprintln!("    {DIM}{e}{RESET}");
            }
        }
    }
    eprintln!();
    eprintln!(
        "{BOLD}SingleStepTests z80: {ok}/{total} passed — {} files, {bad_files} with failures \
         (state {state_fail}, bus/cycles {bus_fail}){RESET}",
        results.len()
    );
    assert_eq!(ok, total, "conformance failures");
}
