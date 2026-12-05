# RustZ80 — Z80 Emulator Status

> Last updated: 2026-12-05

## Conformance

| Suite | Result |
|-------|--------|
| **SingleStepTests/z80** (state + internal registers + bus per T-state + ports) | **1,604,000 / 1,604,000** |
| ZEXDOC (documented flags) | all OK |
| ZEXALL (all flags, including X/Y) | all OK |
| Interrupt / HALT unit tests | 16 / 16 |

The full SingleStepTests run takes ~1.6 s (`--release`, parallel over all
cores). ZEXALL executes 46.7 G T-states in ~30 s (≈ 430× a 3.5 MHz Z80).

## Code architecture

```
src/
  lib.rs      — public API (Cpu, Bus, Cycle, FlatBus, flags)
  bus.rs      — Bus trait (one hook per M-cycle, timing contract) + FlatBus
  cpu.rs      — state, flag tables, bus-cycle primitives (M1, read, write,
                I/O, internal), step(), NMI / INT IM 0-1-2 acceptance
  alu.rs      — 8/16-bit arithmetic, rotations, DAA, SCF/CCF (Q), BIT
  execute.rs  — x/y/z/p/q decoder: main, CB, ED, DD/FD, DDCB/FDCB; block
                instructions with their repeat-time flag quirks
tests/
  singlestep.rs — SingleStepTests harness (TestBus rebuilds the per-T-state
                  pin samples from the M-cycle hooks)
  interrupts.rs — NMI, IM 0/1/2, EI delay, HALT, LD A,I bug, RETN/RETI
  zex.rs        — ZEXDOC/ZEXALL under a minimal CP/M BDOS shim
```

## Modelled behaviour

- All documented and undocumented opcodes: IXH/IXL/IYH/IYL, `SLL`,
  `DD CB d op` copying the result into a register, `OUT (C),0`, `IN (C)`,
  ED mirrors of NEG/RETN/IM, undefined ED opcodes as 8 T NOPs, chained
  DD/FD prefixes (the last one wins).
- Undocumented X/Y flags everywhere, including `BIT n,(HL)` (from WZ),
  `BIT n,(IX+d)` (from the address), block instructions (from `A + value`),
  SCF/CCF (`(Q ^ F) | A`, NMOS behaviour).
- WZ / MEMPTR for every instruction that touches it.
- 2018+ findings on interrupted block instructions: during the repeat step
  of LDIR/CPIR/INIR/OTIR…, X/Y come from PC bits 11/13, and for the I/O
  variants H and P/V are recomputed from B ± 1.
- R: incremented on every M1 (prefixes included, not on the DDCB
  displacement/opcode reads), bit 7 preserved.
- Interrupts: NMI edge-triggered (11 T), IM 0 executes the data-bus byte
  (13 T for an RST), IM 1 (13 T), IM 2 (19 T), not accepted after EI nor
  between a prefix and its opcode, HALT exit, `LD A,I`/`LD A,R` P/V bug.
- Bus: address held during internal cycles (I:R after an M1, otherwise the
  last address driven), refresh address on T3–T4 of every M1, /WAIT via
  `Bus::wait_states`.

## Known limitations / next steps

- IM 0 with a multi-byte instruction on the data bus: operand bytes are read
  from memory at PC instead of through further INTA cycles (only RST is
  used in practice).
- NMOS only: no CMOS variant (`OUT (C),0` → `OUT (C),FF`, SCF/CCF X/Y).
- No bus-level tests for interrupt acknowledge cycles (no public reference
  data).
- Systems (ColecoVision from Macoleco, ZX Spectrum, MSX…) to be built on
  top of the core behind Cargo features, as in Rust68.
