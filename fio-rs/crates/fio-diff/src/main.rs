//! `cargo run -p fio-diff [-- FIXTURE.json ...]`: the trace parity table.

fn main() {
    let args: Vec<std::path::PathBuf> = std::env::args().skip(1).map(Into::into).collect();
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
