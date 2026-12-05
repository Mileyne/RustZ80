# RustZ80

**Zilog Z80** (NMOS) emulator in Rust — **T-state exact**, 100% compliant
with the [SingleStepTests/z80](https://github.com/SingleStepTests/z80) suite
(CPU state, internal registers **and** bus activity cycle by cycle), and
passes ZEXDOC and ZEXALL. No dependencies. See [ETAT.md](ETAT.md) for the
detailed status.

## Architecture

- **`Cpu`** — the full processor state: main and shadow registers, IX/IY,
  SP/PC, I/R, IFF1/IFF2, IM, plus the internal state that leaks into
  observable behaviour: **WZ** (MEMPTR), the **Q** latch (SCF/CCF X/Y
  flags), the **P** flag (`LD A,I`/`LD A,R` interrupted), the **EI** delay
  and **HALT**.
- **`Bus`** — a *trait* implemented by the caller for its system. The CPU
  holds no memory: every machine cycle is reported, in hardware order, through
  exactly one hook call covering a fixed number of T-states:

  | Hook           | T-states | Cycle                                |
  |----------------|----------|--------------------------------------|
  | `fetch_opcode` | 2        | M1 T1–T2 (opcode read at PC)         |
  | `refresh`      | 2        | M1 T3–T4 (refresh address I:R)       |
  | `read`/`write` | 3        | memory read / write                  |
  | `input`/`output` | 4      | I/O read / write (incl. auto TW)     |
  | `int_ack`      | 4        | interrupt acknowledge (incl. 2 TW)   |
  | `int_data`     | 2 or 3   | IM 0: further bytes from the device  |
  | `internal`     | n        | internal operation (address held)    |

  `wait_states` stretches any cycle (/WAIT), `int_line`/`nmi_line` model the
  interrupt pins, `reti` serves the Z80 peripheral daisy chain. Only `read`
  and `write` are mandatory.
- **`FlatBus`** — 64 KB of flat RAM, no I/O, for tests and prototyping.
- **`Model`** — NMOS (default) or CMOS Z84C00 (`Cpu::with_model`).
- **`disassemble`** — Zilog-syntax disassembler, undocumented opcodes
  included, decoding exactly like the CPU.
- **`serde` feature** (optional) — `Cpu` implements `Serialize` /
  `Deserialize` for save states.

This granularity is what systems with bus contention need (ZX Spectrum ULA,
MSX M1 wait state, ColecoVision…): the bus knows the exact T-state and the
address on the bus for every cycle, including internal ones.

## Example

```rust
use rustz80::{Cpu, FlatBus};

let mut bus = FlatBus::new();
bus.ram[0x0000] = 0x3E; // LD A,42h
bus.ram[0x0001] = 0x42;
bus.ram[0x0002] = 0x3C; // INC A

let mut cpu = Cpu::new();
assert_eq!(cpu.step(&mut bus), 7); // T-states
assert_eq!(cpu.step(&mut bus), 4);
assert_eq!(cpu.a, 0x43);
```

## Tests

```sh
cargo test --release
```

1. **SingleStepTests** (`tests/singlestep.rs`) — 1604 files × 1000 tests
   (every opcode, including undocumented ones and all DD/FD/CB/ED/DDCB/FDCB
   forms). For each test: all registers (WZ, Q, P, EI, R included), RAM,
   **every T-state of bus activity** (address, data, /RD /WR /MREQ /IORQ)
   and the I/O transactions are compared. The data (~1.6 GB) is not
   version-controlled:

   ```sh
   git clone --depth 1 https://github.com/SingleStepTests/z80 testdata/z80
   cargo test --release --test singlestep -- --nocapture
   FOCUS="ed b0,dd cb __ 06" cargo test --release --test singlestep -- --nocapture
   ```

   Without the data the test is skipped cleanly.
2. **Interrupts** (`tests/interrupts.rs`) — NMI, IM 0/1/2 (IM 0 `CALL`
   included), EI delay, HALT, `LD A,I` P/V bug, RETN/RETI, reset: behaviour
   the single-step suite does not exercise. `tests/cmos.rs` covers the CMOS
   differences, `tests/disasm.rs` checks the disassembler's length of every
   opcode form against the CPU, `tests/serde.rs` (`--features serde`) the
   save-state round trip.
3. **ZEXDOC / ZEXALL** (`tests/zex.rs`, `#[ignore]`, ~30 s) — put
   `zexdoc.com`/`zexall.com` in `testdata/zex/`, then
   `cargo test --release --test zex -- --ignored --nocapture`.

## License

[GNU General Public License v3.0 or later](LICENSE) (GPL-3.0-or-later).
