<img src="https://github.com/user-attachments/assets/946ba690-52e7-4f7c-bbd2-f92a7442bca8" width="375">

<img src="https://img.shields.io/badge/license-MIT-green?style=for-the-badge" alt="MIT License">  <img src="https://img.shields.io/badge/status-Active%20Development-orange?style=for-the-badge" alt="Status">

### Unified World Editor, Real-Time Engine & Game Creation Toolkit

<br>

Fio 4.0, written in Rust. Unstable, work in progress.

```bash
cd fio-rs
cargo run --release -p fio-app -- --map ../maps/_SHOWCASE.json
```

The maps are in `maps/`; `Office_1970s`, the Big World demonstration, is in
`assets/theme_1970s.fiopak` and is opened from inside Fio.

* What works, and what differs from Fio 3.6: [fio-rs/PARITY.md](fio-rs/PARITY.md)
* How it is built: [fio-rs/ARCHITECTURE.md](fio-rs/ARCHITECTURE.md),
  [fio-rs/DATA_LAYOUT.md](fio-rs/DATA_LAYOUT.md)
* How fast it is: [fio-rs/PERFORMANCE.md](fio-rs/PERFORMANCE.md)

```bash
cd fio-rs && cargo test --workspace
```

The Python Fio is on the branch `3.6.0.0_Latest`. It was removed from this one
in December 2026.
