//! `cargo run -p fio-diff [-- FIXTURE.json ...]`: the trace parity table.
//!
//! `fio-diff tables PYTHON.zip RUST.zip [--atol X] [--rtol X] [--ignore T/c,...] [-v]`:
//! compare two Debug Tables exports (`fio_diff::tables`); exit 1 on a
//! difference beyond the tolerances.
//!
//! `fio-diff export-tables MAP.json OUT.zip [--ticks N]`: the Rust export of
//! a map, headless: Edit, or Play after N ticks of `tools/trace_play.py`'s
//! input (`fio_sim::debug_tables::scripted`), as
//! `diff/python/export_debug_tables.py` drives Python.

use std::path::PathBuf;

fn tables(args: &[String]) -> i32 {
    let mut o = fio_diff::tables::Opts::default();
    let mut files = Vec::new();
    let mut verbose = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut num = |flag: &str| -> f64 {
            it.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("{flag} needs a number"))
        };
        match a.as_str() {
            "--atol" => o.atol = num("--atol"),
            "--rtol" => o.rtol = num("--rtol"),
            "--show" => o.show = num("--show") as usize,
            "--ignore" => {
                o.ignore.extend(it.next().expect("--ignore needs T/c,...").split(',').map(String::from))
            }
            "-v" | "--verbose" => verbose = true,
            _ => files.push(PathBuf::from(a)),
        }
    }
    let [a, b] = &files[..] else {
        eprintln!("usage: fio-diff tables PYTHON.zip RUST.zip [--atol X] [--rtol X] [--ignore T/c,...] [-v]");
        return 2;
    };
    let read = |p: &PathBuf| {
        fio_diff::tables::read_file(p).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        })
    };
    let (ea, eb) = (read(a), read(b));
    let name = |e: &fio_diff::tables::Export, other: &str| {
        if e.producer == "fio-rs" { "rust" } else if other == "python" { "a" } else { "python" }
    };
    let na = name(&ea, "");
    let nb = name(&eb, na);
    let c = fio_diff::tables::compare(&ea, &eb, (na, nb), &o);
    print!("{}", fio_diff::tables::render(&c, verbose));
    i32::from(c.failures() > 0)
}

fn export_tables(args: &[String]) -> i32 {
    let mut ticks = 0u64;
    let mut paths = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--ticks" => ticks = it.next().and_then(|v| v.parse().ok()).expect("--ticks needs a number"),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    let [map, out] = &paths[..] else {
        eprintln!("usage: fio-diff export-tables MAP.json OUT.zip [--ticks N]");
        return 2;
    };
    match fio_diff::export_tables(map, ticks) {
        Ok(bytes) => {
            std::fs::write(out, &bytes).expect("write the export");
            println!("export: wrote {} ({} bytes)", out.display(), bytes.len());
            0
        }
        Err(e) => {
            eprintln!("export: {e}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("tables") => std::process::exit(tables(&args[1..])),
        Some("export-tables") => std::process::exit(export_tables(&args[1..])),
        _ => {}
    }
    let args: Vec<PathBuf> = args.into_iter().map(Into::into).collect();
    let files = if args.is_empty() {
        fio_diff::fixtures()
    } else {
        args
    };
    if files.is_empty() {
        eprintln!(
            "no trace fixtures; run diff/python/emit_trace_fixtures.py from the Python checkout"
        );
        std::process::exit(2);
    }
    let mut bad = 0;
    for f in files {
        match fio_diff::replay_file(&f) {
            Ok(r) => {
                bad += r
                    .components
                    .iter()
                    .filter(|(_, v)| *v != fio_diff::Verdict::Same)
                    .count();
                print!("{}", fio_diff::render(&r));
            }
            Err(e) => {
                bad += 1;
                println!("{}: error: {e}", f.display());
            }
        }
    }
    std::process::exit(if bad == 0 { 0 } else { 1 });
}
