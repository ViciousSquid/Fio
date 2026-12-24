//! The simulation crates call no platform transcendental function: each
//! `x.sin()`, `y.atan2(x)`, `x.powf(e)`, ... there goes through
//! `fio_math::det` (see its docs), so the game gives the same bits on every
//! OS and CPU. A source scan, as Rust has no lint for it that CI runs: a
//! comment, a string or a non-float receiver can trip it; write it
//! differently.

use std::path::{Path, PathBuf};

/// Crates whose results feed the simulation, saved maps or savegames. The
/// renderer, UI and audio (`fio-app`, `fio-render`, `fio-audio`) may use the
/// platform's functions: a last-bit difference there changes nothing kept.
const CRATES: [&str; 10] = [
    "engine/fio-physics",
    "engine/fio-sim",
    "engine/fio-ai",
    "engine/fio-geometry",
    "engine/fio-logic",
    "editor/fio-editor",
    "engine/fio-world",
    "engine/fio-entities",
    "engine/fio-nav",
    "engine/fio-game",
];

const CALLS: [&str; 19] = [
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sin_cos", "exp", "exp2", "exp_m1", "ln",
    "log2", "log10", "ln_1p", "powf", "powi", "hypot", "tanh",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn simulation_crates_use_the_portable_functions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for krate in CRATES {
        let mut files = Vec::new();
        rust_files(&root.join(krate).join("src"), &mut files);
        assert!(!files.is_empty(), "{krate}: no sources");
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for call in CALLS {
                    if code.contains(&format!(".{call}(")) {
                        found.push(format!(
                            "{}:{}: .{call}(): use fio_math::det::{call}",
                            f.display(),
                            n + 1
                        ));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "platform maths in the simulation:\n  {}",
        found.join("\n  ")
    );
}
