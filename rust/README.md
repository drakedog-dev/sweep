# Sweep in Rust

The next version of Sweep, written anew. It is being built next to Sweep 1.x and does not touch it: the data folder is
`%ProgramData%\Sweep Beta`, and nothing here is released yet.

| Path | What |
|---|---|
| `core/` | Everything Sweep does to a PC, without an interface. Decisions are plain code tested on any system; calls to Windows live only in `core/src/win/` |
| `cli/` | The core from the command line. It only looks and prints JSON |
| `tools/compare.py` | Runs the scans of Sweep 1.x and of this core on one Windows PC and compares what they found |

Inside `core/src/`: `junk`, `drives`, `regclean`, `quarantine`, `history` (cleaning), `privacy`, `guard`, `services`, `startup`,
`tuning`, `boot` (Windows itself), `programs`, `uninstall/`, `apps`, `catalog`, `winget/` (programs), `pc`, `health` (the PC),
`settings`, `actions`, `automatic`, `release` (Sweep). `host.rs` is the door to services and scheduled tasks.

```bash
cargo test                                         # anywhere
cargo clippy -p sweep-core --features wincheck     # type-checks the Windows code on Linux and macOS
cargo run -p sweep-cli -- junk                     # Windows: what would be cleaned
```

Tests that change a real PC (and put it back) run only with `SWEEP_SYSTEM_TESTS=1`; CI sets it.
