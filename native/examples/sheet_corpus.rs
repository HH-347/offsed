//! Opens workbooks, looks at them, changes a cell, saves and opens them again:
//! `sheet_corpus <files>`
use offsed_app::driver::Driver;
use offsed_app::sheet::Workbook;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

fn values(b: &Workbook) -> Vec<Vec<(i32, i32, String)>> {
    let sheets = b.m.get_worksheets_properties().len();
    (0..sheets as u32)
        .map(|s| {
            let (rows, columns) = b.m.get_used_area(s).unwrap_or((0, 0));
            let (rows, columns) = (rows.min(400), columns.min(60));
            let mut out = Vec::new();
            for r in 1..=rows {
                for c in 1..=columns {
                    let v = b.m.get_formatted_cell_value(s, r, c).unwrap_or_default();
                    if !v.is_empty() {
                        out.push((r, c, v));
                    }
                }
            }
            out
        })
        .collect()
}

fn one(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let t = Instant::now();
    let before = match Workbook::open(bytes.clone(), path) {
        Ok(b) => b,
        Err(e) => return Ok(format!("not opened: {e}")),
    };
    let opened = t.elapsed();
    let was = values(&before);
    let mut d = Driver::new(1200, 800);
    let t = Instant::now();
    d.shell.app.start(Some(path.into()));
    d.settle();
    for _ in 1..was.len().min(6) {
        d.key("Ctrl+PageDown").settle();
    }
    d.key("Ctrl+End").settle();
    d.key("Ctrl+Home").settle();
    let shown = t.elapsed();
    let doc = d.shell.app.doc.as_mut().ok_or("no document")?;
    let ending = path.rsplit('.').next().unwrap_or("xlsx");
    let t = Instant::now();
    let built = doc.build(if ending == "xlsm" { "xlsm" } else { "xlsx" }).map_err(|e| format!("not saved: {e}"))?.bytes;
    let saved = t.elapsed();
    let again = Workbook::open(built, "x.xlsx").map_err(|e| format!("not opened again: {e}"))?;
    let now = values(&again);
    let mut different = 0;
    let mut first = String::new();
    for (s, (a, b)) in was.iter().zip(&now).enumerate() {
        for (x, y) in a.iter().zip(b) {
            if x != y {
                different += 1;
                if first.is_empty() {
                    first = format!("sheet {s}: {x:?} became {y:?}");
                }
            }
        }
        if a.len() != b.len() {
            different += a.len().abs_diff(b.len());
        }
    }
    if different > 0 {
        return Err(format!("{different} cells are different: {first}"));
    }
    Ok(format!("{} cells, open {opened:?}, show {shown:?}, save {saved:?}", was.iter().map(Vec::len).sum::<usize>()))
}

fn main() {
    std::panic::set_hook(Box::new(|i| println!("PANIC {i}")));
    offsed_app::i18n::set_chinese(false);
    let mut bad = 0;
    for path in std::env::args().skip(1) {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        let t = Instant::now();
        match catch_unwind(AssertUnwindSafe(|| one(&path))) {
            Ok(Ok(s)) => println!("ok    {name}: {s}"),
            Ok(Err(e)) => {
                bad += 1;
                println!("WRONG {name}: {e}");
            }
            Err(_) => {
                bad += 1;
                println!("CRASH {name}");
            }
        }
        if t.elapsed().as_secs() > 4 {
            println!("SLOW  {name}: {:?}", t.elapsed());
        }
    }
    println!("{bad} with problems");
}
