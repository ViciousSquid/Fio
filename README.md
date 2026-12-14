<img src="https://github.com/user-attachments/assets/946ba690-52e7-4f7c-bbd2-f92a7442bca8" width="375">

<img src="https://img.shields.io/badge/license-MIT-green?style=for-the-badge" alt="MIT License">  <img src="https://img.shields.io/badge/status-Active%20Development-orange?style=for-the-badge" alt="Status">

### Unified World Editor, Real-Time Engine & Game Creation Toolkit

<br>

This branch: 

## (`fio-rs` folder)
Complete rewrite of Fio in the Rust language 

- Experimental work in progress
- Play simulation reproduces the Python engine's `tools/trace_play.py` digest bit for bit on all eight trace maps (`cd fio-rs && cargo run -p fio-diff`)
- Not yet ported: full renderers, editor UI, GUI screens, stepped rigid bodies, plugins, Android — see `fio-rs/STATUS.md`

> cargo run -p fio-app -- --map ../maps/Office_1970s.json
