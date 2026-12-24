//! Debug Tables comparison: two `fio-debug-tables-v1` exports (Python's
//! Debug > Debug Tables > Export, or `diff/python/export_debug_tables.py`,
//! against `fio-app --debug-tables-export` / [`fio_sim::debug_tables`]),
//! table by table and column by column.
//!
//! Rows are matched by authored id (`row_ids.json`, which both headless
//! exporters write) where a row has one, else by position among the rows
//! without one; only the live rows (`memory.json`'s `count`) are compared,
//! so the capacity either side allocated does not matter. Floats compare
//! within `atol + rtol * max(|a|, |b|)` (NaN equals NaN); integers and
//! booleans exactly. A table or column one side does not have is listed,
//! not failed (absence is explicit; `tests/diff/DEBUG_TABLES.md` maps them);
//! [`Comparison::failures`] counts what both have and disagree on.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use fio_format::npy::{Array, Dtype};
use fio_format::zip::ZipArchive;
use fio_json::Value;

/// One table of an export.
#[derive(Clone, Debug, Default)]
pub struct ExTable {
    /// Live rows.
    pub count: usize,
    pub fields: Vec<(String, Array)>,
    /// Per live row, its authored id (`row_ids.json`), when written.
    pub ids: Option<Vec<Option<String>>>,
}

impl ExTable {
    pub fn field(&self, name: &str) -> Option<&Array> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, a)| a)
    }
}

/// A read export.
#[derive(Clone, Debug, Default)]
pub struct Export {
    pub tables: BTreeMap<String, ExTable>,
    pub pipeline: Value,
    pub visible_brush_slots: Option<Array>,
    /// `producer` from the manifest (`fio-rs`), else `python`.
    pub producer: String,
}

/// Read an export from its zip bytes.
pub fn read(bytes: Vec<u8>) -> Result<Export, String> {
    let mut z = ZipArchive::from_bytes(bytes).map_err(|e| format!("zip: {e:?}"))?;
    let names: Vec<String> = z.names().map(String::from).collect();
    let text = |z: &mut ZipArchive<_>, name: &str| -> Result<Option<Value>, String> {
        if !names.iter().any(|n| n == name) {
            return Ok(None);
        }
        let b = z.read(name).map_err(|e| format!("{name}: {e:?}"))?;
        fio_json::parse_bytes(&b).map(Some).map_err(|e| format!("{name}: {e:?}"))
    };
    let manifest = text(&mut z, "manifest.json")?.ok_or("not a Debug Tables export: no manifest.json")?;
    if manifest.get("format").and_then(Value::as_str) != Some(fio_sim::debug_tables::FORMAT) {
        return Err("manifest.json: not fio-debug-tables-v1".into());
    }
    let producer = manifest.get("producer").and_then(Value::as_str).unwrap_or("python").to_string();
    let pipeline = text(&mut z, "pipeline.json")?.unwrap_or(Value::Null);
    let memory = text(&mut z, "memory.json")?.ok_or("no memory.json")?;
    let row_ids = text(&mut z, "row_ids.json")?;
    let mut ex = Export { pipeline, producer, ..Default::default() };
    if let Some(tables) = memory.get("tables").and_then(Value::as_object) {
        for (label, t) in tables.iter() {
            let count = t.get("count").and_then(Value::as_f64).unwrap_or(0.0) as usize;
            let mut table = ExTable { count, ..Default::default() };
            if let Some(fields) = t.get("fields").and_then(Value::as_object) {
                for (name, _) in fields.iter() {
                    let member = format!("{}/{}.npy", label.as_str(), name.as_str());
                    if !names.contains(&member) {
                        continue;
                    }
                    let b = z.read(&member).map_err(|e| format!("{member}: {e:?}"))?;
                    let a = Array::from_npy(&b).map_err(|e| format!("{member}: {e}"))?;
                    table.fields.push((name.to_string(), a));
                }
            }
            // Python's field order is its column order; memory.json was
            // written sorted, so take the zip's member order instead.
            let order: HashMap<&str, usize> = names
                .iter()
                .enumerate()
                .filter_map(|(i, n)| n.strip_prefix(&format!("{}/", label.as_str())).map(|f| (f, i)))
                .filter_map(|(f, i)| f.strip_suffix(".npy").map(|f| (f, i)))
                .collect();
            table.fields.sort_by_key(|(n, _)| order.get(n.as_str()).copied().unwrap_or(usize::MAX));
            if let Some(ids) = row_ids.as_ref().and_then(|r| r.get(label.as_str())).and_then(Value::as_array) {
                table.ids = Some(ids.iter().map(|v| v.as_str().map(String::from)).collect());
            }
            ex.tables.insert(label.to_string(), table);
        }
    }
    if names.iter().any(|n| n == "visible_brush_slots.npy") {
        let b = z.read("visible_brush_slots.npy").map_err(|e| format!("{e:?}"))?;
        ex.visible_brush_slots = Some(Array::from_npy(&b)?);
    }
    Ok(ex)
}

pub fn read_file(path: &Path) -> Result<Export, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    read(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Tolerances.
#[derive(Clone, Debug)]
pub struct Opts {
    pub atol: f64,
    pub rtol: f64,
    /// Rows shown per differing column.
    pub show: usize,
    /// `Table/column` or `Table` entries not compared.
    pub ignore: Vec<String>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { atol: 1e-6, rtol: 1e-6, show: 3, ignore: Vec::new() }
    }
}

/// What the comparison found for one column both sides have.
#[derive(Clone, Debug, PartialEq)]
pub enum ColumnVerdict {
    Equal,
    /// The dtypes differ (values are still compared).
    Dtype(Dtype, Dtype),
    /// The trailing shapes differ: not compared.
    Shape(Vec<usize>, Vec<usize>),
    /// `differing` of `rows` matched rows differ; the largest difference
    /// and the first few `(row a, id, a values, b values)`.
    Values {
        differing: usize,
        rows: usize,
        max_abs: f64,
        first: Vec<(usize, Option<String>, String, String)>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct TableReport {
    pub label: String,
    /// Live rows on each side.
    pub count: (usize, usize),
    /// Rows paired, and how (by id / by position).
    pub matched: usize,
    pub by_id: bool,
    /// Ids only on one side.
    pub only_a: Vec<String>,
    pub only_b: Vec<String>,
    pub columns: Vec<(String, ColumnVerdict)>,
    pub missing_in_a: Vec<String>,
    pub missing_in_b: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub names: (String, String),
    pub tables: Vec<TableReport>,
    /// Tables only one side has.
    pub only_a: Vec<String>,
    pub only_b: Vec<String>,
    pub is_play: (bool, bool),
}

impl TableReport {
    /// Differences in what both sides have: rows that do not pair, and
    /// columns that disagree.
    pub fn failures(&self) -> usize {
        let cols = self.columns.iter().filter(|(_, v)| *v != ColumnVerdict::Equal).count();
        cols + usize::from(self.count.0 != self.count.1)
    }
}

impl Comparison {
    pub fn failures(&self) -> usize {
        self.tables.iter().map(TableReport::failures).sum::<usize>()
            + usize::from(self.is_play.0 != self.is_play.1)
    }

    /// `Table/column` of every column both sides have and agree on.
    pub fn equal_columns(&self) -> Vec<String> {
        self.tables
            .iter()
            .flat_map(|t| {
                t.columns
                    .iter()
                    .filter(|(_, v)| *v == ColumnVerdict::Equal)
                    .map(move |(c, _)| format!("{}/{c}", t.label))
            })
            .collect()
    }

    /// `Table/column` of every column both sides have and disagree on.
    pub fn differing_columns(&self) -> Vec<String> {
        self.tables
            .iter()
            .flat_map(|t| {
                t.columns
                    .iter()
                    .filter(|(_, v)| *v != ColumnVerdict::Equal)
                    .map(move |(c, _)| format!("{}/{c}", t.label))
            })
            .collect()
    }
}

/// Pair the live rows of two tables: by id where both sides have the id;
/// then a row without an id on one side pairs, in row order, with a row
/// left over on the other (Python's brush bodies have no id in Soma's
/// index, Rust's carry their brush's). Rows with different ids on both
/// sides stay unpaired and are listed.
fn pair_rows(a: &ExTable, b: &ExTable) -> (Vec<(usize, usize)>, bool, Vec<String>, Vec<String>) {
    let (Some(ia), Some(ib)) = (&a.ids, &b.ids) else {
        return ((0..a.count.min(b.count)).map(|r| (r, r)).collect(), false, vec![], vec![]);
    };
    let id_at = |ids: &[Option<String>], r: usize| ids.get(r).cloned().flatten();
    let mut of_b: HashMap<String, usize> = HashMap::new();
    for r in 0..b.count {
        if let Some(id) = id_at(ib, r) {
            of_b.entry(id).or_insert(r);
        }
    }
    let mut pairs = Vec::new();
    let mut used_a = vec![false; a.count];
    let mut used_b = vec![false; b.count];
    for r in 0..a.count {
        if let Some(&rb) = id_at(ia, r).and_then(|id| of_b.get(&id)) {
            if !used_b[rb] {
                used_b[rb] = true;
                used_a[r] = true;
                pairs.push((r, rb));
            }
        }
    }
    let left = |used: &[bool], ids: &[Option<String>], anon: bool| -> Vec<usize> {
        (0..used.len()).filter(|&r| !used[r] && id_at(ids, r).is_none() == anon).collect()
    };
    // Anonymous rows of A with whatever B has left, then the reverse.
    let mut rest_b = left(&used_b, ib, true);
    rest_b.extend(left(&used_b, ib, false));
    rest_b.sort_unstable();
    for (x, y) in left(&used_a, ia, true).into_iter().zip(rest_b) {
        used_a[x] = true;
        used_b[y] = true;
        pairs.push((x, y));
    }
    for (x, y) in left(&used_a, ia, false).into_iter().zip(left(&used_b, ib, true)) {
        used_a[x] = true;
        used_b[y] = true;
        pairs.push((x, y));
    }
    pairs.sort_unstable();
    let only_a = (0..a.count).filter(|&r| !used_a[r]).filter_map(|r| id_at(ia, r)).collect();
    let only_b = (0..b.count).filter(|&r| !used_b[r]).filter_map(|r| id_at(ib, r)).collect();
    (pairs, true, only_a, only_b)
}

fn close(x: f64, y: f64, o: &Opts) -> bool {
    if x.is_nan() || y.is_nan() {
        return x.is_nan() && y.is_nan();
    }
    if x == y {
        return true;
    }
    (x - y).abs() <= o.atol + o.rtol * x.abs().max(y.abs())
}

fn cells(a: &Array, row: usize) -> String {
    let w = a.row_len();
    let v: Vec<String> = (row * w..row * w + w).map(|i| fio_sim::debug_tables::fmt_cell(a, i)).collect();
    if w == 1 {
        v[0].clone()
    } else {
        format!("[{}]", v.join(" "))
    }
}

fn compare_column(a: &Array, b: &Array, pairs: &[(usize, usize)], ids: Option<&Vec<Option<String>>>, o: &Opts) -> ColumnVerdict {
    if a.shape.get(1..) != b.shape.get(1..) {
        return ColumnVerdict::Shape(a.shape.get(1..).unwrap_or(&[]).to_vec(), b.shape.get(1..).unwrap_or(&[]).to_vec());
    }
    let w = a.row_len();
    let float = a.dtype.is_float() || b.dtype.is_float();
    let wide = matches!(a.dtype, Dtype::I64 | Dtype::U64) || matches!(b.dtype, Dtype::I64 | Dtype::U64);
    let mut differing = 0;
    let mut max_abs = 0.0f64;
    let mut first = Vec::new();
    let mut rows = 0;
    for &(ra, rb) in pairs {
        if ra >= a.rows() || rb >= b.rows() {
            continue;
        }
        rows += 1;
        let mut bad = false;
        for k in 0..w {
            let (i, j) = (ra * w + k, rb * w + k);
            let same = if float {
                let (x, y) = (a.get_f64(i), b.get_f64(j));
                if !(x.is_nan() || y.is_nan()) {
                    max_abs = max_abs.max((x - y).abs());
                }
                close(x, y, o)
            } else if wide {
                a.get_i64(i) == b.get_i64(j)
            } else {
                a.get_f64(i) == b.get_f64(j)
            };
            bad |= !same;
        }
        if bad {
            differing += 1;
            if first.len() < o.show {
                let id = ids.and_then(|ids| ids.get(ra).cloned().flatten());
                first.push((ra, id, cells(a, ra), cells(b, rb)));
            }
        }
    }
    if differing > 0 {
        ColumnVerdict::Values { differing, rows, max_abs, first }
    } else if a.dtype != b.dtype {
        ColumnVerdict::Dtype(a.dtype, b.dtype)
    } else {
        ColumnVerdict::Equal
    }
}

/// A slot list (`all_slots`, `_shown_slots`, `_alert_rows`, ...): row
/// numbers, not one value per row, so compared whole and in order.
fn is_list(name: &str) -> bool {
    name.ends_with("_slots") || name.ends_with("_rows")
}

fn compare_list(a: &Array, b: &Array) -> ColumnVerdict {
    // Slot lists are exported at their length (never padded).
    let (na, nb) = (a.rows(), b.rows());
    let differing = (0..na.max(nb))
        .filter(|&i| i >= na || i >= nb || a.get_i64(i) != b.get_i64(i))
        .count();
    if differing == 0 {
        return if a.dtype != b.dtype { ColumnVerdict::Dtype(a.dtype, b.dtype) } else { ColumnVerdict::Equal };
    }
    let first = (0..na.max(nb))
        .find(|&i| i >= na || i >= nb || a.get_i64(i) != b.get_i64(i))
        .unwrap_or(0);
    let at = |x: &Array, n: usize| if first < n { x.get_i64(first).to_string() } else { "-".into() };
    ColumnVerdict::Values {
        differing,
        rows: na.max(nb),
        max_abs: f64::NAN,
        first: vec![(first, Some(format!("lengths {na}/{nb}")), at(a, na), at(b, nb))],
    }
}

/// Compare `a` (the reference: Python) against `b` (Rust).
pub fn compare(a: &Export, b: &Export, names: (&str, &str), o: &Opts) -> Comparison {
    let ignored = |s: &str| o.ignore.iter().any(|i| i == s);
    let play = |e: &Export| e.pipeline.get("is_play_mode").is_some_and(Value::truthy);
    let mut c = Comparison {
        names: (names.0.to_string(), names.1.to_string()),
        is_play: (play(a), play(b)),
        ..Default::default()
    };
    for (label, ta) in &a.tables {
        if ignored(label) {
            continue;
        }
        let Some(tb) = b.tables.get(label) else {
            c.only_a.push(label.clone());
            continue;
        };
        let (pairs, by_id, only_a, only_b) = pair_rows(ta, tb);
        let mut r = TableReport {
            label: label.clone(),
            count: (ta.count, tb.count),
            matched: pairs.len(),
            by_id,
            only_a,
            only_b,
            ..Default::default()
        };
        for (name, ca) in &ta.fields {
            let key = format!("{label}/{name}");
            if ignored(&key) {
                continue;
            }
            match tb.field(name) {
                None => r.missing_in_b.push(name.clone()),
                Some(cb) if is_list(name) => r.columns.push((name.clone(), compare_list(ca, cb))),
                Some(cb) => r.columns.push((name.clone(), compare_column(ca, cb, &pairs, ta.ids.as_ref(), o))),
            }
        }
        for (name, _) in &tb.fields {
            if ta.field(name).is_none() && !ignored(&format!("{label}/{name}")) {
                r.missing_in_a.push(name.clone());
            }
        }
        c.tables.push(r);
    }
    for label in b.tables.keys() {
        if !a.tables.contains_key(label) && !ignored(label) {
            c.only_b.push(label.clone());
        }
    }
    c
}

/// The report: per table, rows and columns; then the verdict.
pub fn render(c: &Comparison, verbose: bool) -> String {
    let (na, nb) = (&c.names.0, &c.names.1);
    let mut s = String::new();
    if c.is_play.0 != c.is_play.1 {
        s += &format!("MODE DIFFERS: {na} play={} {nb} play={}\n", c.is_play.0, c.is_play.1);
    }
    for t in &c.tables {
        let equal = t.columns.iter().filter(|(_, v)| *v == ColumnVerdict::Equal).count();
        s += &format!(
            "{:<15} rows {na} {} {nb} {}  matched {}{}  columns: {equal} equal, {} differ, {} only {na}, {} only {nb}\n",
            t.label,
            t.count.0,
            t.count.1,
            t.matched,
            if t.by_id { " (by id)" } else { " (by row)" },
            t.columns.len() - equal,
            t.missing_in_b.len(),
            t.missing_in_a.len()
        );
        if !t.only_a.is_empty() || !t.only_b.is_empty() {
            s += &format!(
                "    ids only in {na}: {}   only in {nb}: {}\n",
                head(&t.only_a, 5),
                head(&t.only_b, 5)
            );
        }
        for (name, v) in &t.columns {
            match v {
                ColumnVerdict::Equal => {}
                ColumnVerdict::Dtype(x, y) => s += &format!("    DTYPE  {name}: {na} {x} {nb} {y} (values equal)\n"),
                ColumnVerdict::Shape(x, y) => s += &format!("    SHAPE  {name}: {na} {x:?} {nb} {y:?}\n"),
                ColumnVerdict::Values { differing, rows, max_abs, first } => {
                    s += &format!("    DIFF   {name}: {differing} of {rows} rows (max |d| {max_abs:.3e})\n");
                    for (row, id, va, vb) in first {
                        let id = id.as_deref().map(|i| format!(" id={i}")).unwrap_or_default();
                        s += &format!("             row {row}{id}: {na} {va}\n             {:>width$}  {nb} {vb}\n", "", width = row.to_string().len() + 4 + id.len());
                    }
                }
            }
        }
        if verbose {
            if !t.missing_in_b.is_empty() {
                s += &format!("    only {na}: {}\n", t.missing_in_b.join(", "));
            }
            if !t.missing_in_a.is_empty() {
                s += &format!("    only {nb}: {}\n", t.missing_in_a.join(", "));
            }
        }
    }
    if !c.only_a.is_empty() {
        s += &format!("tables only in {na}: {}\n", c.only_a.join(", "));
    }
    if !c.only_b.is_empty() {
        s += &format!("tables only in {nb}: {}\n", c.only_b.join(", "));
    }
    let f = c.failures();
    s += &format!(
        "{}: {} column(s) equal, {f} difference(s)\n",
        if f == 0 { "SAME" } else { "DIFFERENT" },
        c.equal_columns().len()
    );
    s
}

fn head(v: &[String], n: usize) -> String {
    if v.is_empty() {
        return "-".into();
    }
    let mut s = v.iter().take(n).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > n {
        s += &format!(" (+{})", v.len() - n);
    }
    s
}
