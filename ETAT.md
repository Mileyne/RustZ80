# RustZ80 — Z80 Emulator Status

> Last updated: 2026-12-05

## Conformance

| Suite | Result |
|-------|--------|
| **SingleStepTests/z80** (state + internal registers + bus per T-state + ports) | **1,604,000 / 1,604,000** |
| ZEXDOC (documented flags) | all OK |
| ZEXALL (all flags, including X/Y) | all OK |
| Interrupt / HALT / IM 0 unit tests | 20 / 20 |
| NMOS / CMOS differences | 3 / 3 |
| Disassembler: length vs CPU (every opcode form) + mnemonics | 2,304 forms + 59 |
| Save-state round trip (`--features serde`) | 1 / 1 |

The full SingleStepTests run takes ~1.6 s (`--release`, parallel over all
cores). ZEXALL executes 46.7 G T-states in ~30 s (≈ 430× a 3.5 MHz Z80).

## Code architecture

```
src/
  lib.rs      — public API (Cpu, Model, Bus, Cycle, FlatBus, flags,
                disassemble, Instruction)
  bus.rs      — Bus trait (one hook per M-cycle, timing contract) + FlatBus
  cpu.rs      — state, flag tables, bus-cycle primitives (M1, read, write,
                I/O, internal), step(), NMI / INT IM 0-1-2 acceptance
  alu.rs      — 8/16-bit arithmetic, rotations, DAA, SCF/CCF (Q), BIT
  execute.rs  — x/y/z/p/q decoder: main, CB, ED, DD/FD, DDCB/FDCB; block
                instructions with their repeat-time flag quirks
  disasm.rs   — disassembler (Zilog mnemonics, undocumented forms)
tests/
  singlestep.rs — SingleStepTests harness (TestBus rebuilds the per-T-state
                  pin samples from the M-cycle hooks)
  interrupts.rs — NMI, IM 0/1/2 (IM 0 CALL/JP/prefixed), EI delay, HALT,
                  LD A,I bug (NMOS and CMOS), RETN/RETI
  cmos.rs       — OUT (C),0 on NMOS vs CMOS, default model
  disasm.rs     — disassembler lengths vs the CPU, mnemonics
  serde.rs      — save-state round trip (`--features serde`)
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
- Interrupts: NMI edge-triggered (11 T), IM 1 (13 T), IM 2 (19 T), not
  accepted after EI nor between a prefix and its opcode, HALT exit,
  `LD A,I`/`LD A,R` P/V bug (NMOS only).
- IM 0: the data-bus byte is executed (RST: 13 T); the following bytes of a
  multi-byte instruction come from the device through `Bus::int_data`, with
  PC frozen, so `CALL nn` (19 T) pushes the address of the interrupted
  instruction.
- Models (`Cpu::with_model`): NMOS (default) and CMOS Z84C00 —
  `OUT (C),0` outputs FFh, the `LD A,I` P/V bug is fixed; SCF/CCF keep the
  Zilog `(Q ^ F) | A` behaviour.
- Disassembler (`disassemble`): every opcode including undocumented ones,
  decoded exactly like the CPU (chained prefixes, `RLC (IX+d),B` forms,
  undefined ED as `DB $ED,$xx`).
- Optional `serde` feature: `Cpu` (private state included) is serializable
  for save states; files without `model` load as NMOS.
- Bus: address held during internal cycles (I:R after an M1, otherwise the
  last address driven), refresh address on T3–T4 of every M1, /WAIT via
  `Bus::wait_states`.

## Known limitations / next steps

- IM 0 multi-byte instructions: the exact bus cycles used to fetch the
  extra bytes are not documented by Zilog; they are modelled as ordinary M1 /
  read cycles at the frozen PC with the data supplied by `Bus::int_data`.
- Other second-source variants (NEC, Toshiba, ST: different SCF/CCF X/Y)
  are not modelled.
- No bus-level tests for interrupt acknowledge cycles (no public reference
  data).
- Systems (ColecoVision from Macoleco, ZX Spectrum, MSX…) to be built on
  top of the core behind Cargo features, as in Rust68.
