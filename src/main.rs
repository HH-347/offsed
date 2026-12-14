mod ooxml;
mod text;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use ooxml::{Kind, Package};
use regex::{Regex, RegexBuilder};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use text::Hit;

/// sed for Office files: read, find-and-replace and mail-merge .docx / .pptx / .xlsx
/// without Microsoft Office, keeping every font, colour and layout intact.
#[derive(Parser)]
#[command(name = "offsed", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print all visible text (Excel: every cell with its address)
    Dump {
        file: PathBuf,
        /// Output JSON lines instead of plain text
        #[arg(long)]
        json: bool,
        /// PowerPoint: include slide masters and layouts
        #[arg(long)]
        masters: bool,
    },
    /// Find and replace text in one or more files, keeping formatting
    Replace {
        /// Text to find (a regular expression with --regex)
        find: String,
        /// Replacement (with --regex, $1 / ${name} insert capture groups)
        replace: String,
        /// Files to edit
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Treat FIND as a regular expression
        #[arg(short, long)]
        regex: bool,
        /// Ignore upper/lower case
        #[arg(short, long)]
        ignore_case: bool,
        /// Overwrite the original files (default: write NAME-edited.EXT)
        #[arg(long, conflicts_with = "out_dir")]
        in_place: bool,
        /// Write results into this folder instead
        #[arg(short, long)]
        out_dir: Option<PathBuf>,
        /// Only count matches, write nothing
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// PowerPoint: also edit slide masters and layouts
        #[arg(long)]
        masters: bool,
    },
    /// Make one file per CSV row by filling {{column}} placeholders in a template
    Fill {
        /// Template .docx / .pptx / .xlsx containing {{column}} placeholders
        template: PathBuf,
        /// CSV file; the first row holds the column names
        data: PathBuf,
        /// Output folder
        #[arg(short, long, default_value = "out")]
        out_dir: PathBuf,
        /// File name pattern, e.g. "{{name}} invitation" (default: TEMPLATE-001, -002, ...)
        #[arg(long)]
        name: Option<String>,
        /// PowerPoint: also fill slide masters and layouts
        #[arg(long)]
        masters: bool,
    },
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Dump {
            file,
            json,
            masters,
        } => dump(&file, json, masters),
        Cmd::Replace {
            find,
            replace,
            files,
            regex,
            ignore_case,
            in_place,
            out_dir,
            dry_run,
            masters,
        } => {
            let pat = if regex {
                find.clone()
            } else {
                regex::escape(&find)
            };
            let re = RegexBuilder::new(&pat)
                .case_insensitive(ignore_case)
                .build()
                .context("invalid pattern")?;
            let finder = move |s: &str| -> Vec<Hit> {
                re.captures_iter(s)
                    .map(|c| {
                        let m = c.get(0).unwrap();
                        let mut out = String::new();
                        if regex {
                            c.expand(&replace, &mut out);
                        } else {
                            out.push_str(&replace);
                        }
                        (m.start(), m.end(), out)
                    })
                    .collect()
            };
            let files = expand_globs(files)?;
            if let Some(d) = &out_dir {
                std::fs::create_dir_all(d)?;
            }
            let mut total = 0;
            let mut failed = 0;
            for f in &files {
                let dest = if in_place {
                    f.clone()
                } else if let Some(d) = &out_dir {
                    d.join(f.file_name().context("bad file name")?)
                } else {
                    sibling(f, "-edited")
                };
                match edit_file(
                    f,
                    (!dry_run).then_some(dest.as_path()),
                    masters,
                    false,
                    &finder,
                ) {
                    Ok(n) => {
                        total += n;
                        let note = if dry_run || n == 0 {
                            String::new()
                        } else {
                            format!(" -> {}", dest.display())
                        };
                        println!("{}: {n} replacement(s){note}", f.display());
                    }
                    Err(e) => {
                        failed += 1;
                        eprintln!("{}: error: {e:#}", f.display());
                    }
                }
            }
            if files.len() > 1 {
                println!(
                    "total: {total} replacement(s) in {} file(s)",
                    files.len() - failed
                );
            }
            if failed > 0 {
                bail!("{failed} file(s) failed");
            }
            Ok(())
        }
        Cmd::Fill {
            template,
            data,
            out_dir,
            name,
            masters,
        } => fill(&template, &data, &out_dir, name, masters),
    }
}

/// Expand `*.docx`-style patterns ourselves, because Windows shells pass them through as is.
fn expand_globs(args: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for a in args {
        let s = a.to_string_lossy();
        if a.exists() || !s.contains(['*', '?', '[']) {
            out.push(a);
            continue;
        }
        let before = out.len();
        for m in glob::glob(&s).with_context(|| format!("bad pattern {s}"))? {
            out.push(m?);
        }
        if out.len() == before {
            bail!("no files match {s}");
        }
    }
    Ok(out)
}

/// `report.docx` -> `report-edited.docx`
fn sibling(f: &Path, suffix: &str) -> PathBuf {
    let stem = f
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match f.extension() {
        Some(ext) => format!("{stem}{suffix}.{}", ext.to_string_lossy()),
        None => format!("{stem}{suffix}"),
    };
    f.with_file_name(name)
}

/// Apply `finder` to every text part. Writes to `dest` when given and something changed.
fn edit_file(
    src: &Path,
    dest: Option<&Path>,
    masters: bool,
    always_write: bool,
    finder: &dyn Fn(&str) -> Vec<Hit>,
) -> Result<usize> {
    let pkg = Package::open(src)?;
    let mut changed = HashMap::new();
    let mut count = 0;
    for part in pkg.text_parts(masters) {
        let xml = pkg.read(&part)?;
        let (new, n) = text::rewrite(&xml, finder).with_context(|| format!("in {part}"))?;
        count += n;
        if let Some(new) = new {
            changed.insert(part, new);
        }
    }
    if let Some(dest) = dest
        && (!changed.is_empty() || always_write)
    {
        pkg.save(dest, &changed)?;
    }
    Ok(count)
}

fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

fn cell_text(v: &calamine::Data) -> String {
    match v {
        calamine::Data::DateTime(dt) if dt.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = dt.to_ymd_hms_milli();
            if (h, mi, s) == (0, 0, 0) {
                format!("{y:04}-{mo:02}-{d:02}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        other => other.to_string(),
    }
}

fn emit(json: bool, place: &str, text: &str) {
    if json {
        println!("{}", serde_json::json!({ "at": place, "text": text }));
    } else {
        println!("[{place}] {text}");
    }
}

fn dump(file: &Path, json: bool, masters: bool) -> Result<()> {
    use calamine::{Reader, open_workbook_auto};
    let pkg = Package::open(file)?;
    if pkg.kind == Kind::Excel {
        let mut wb = open_workbook_auto(file)?;
        for sheet in wb.sheet_names() {
            let range = wb.worksheet_range(&sheet)?;
            let (r0, c0) = range.start().unwrap_or((0, 0));
            for (r, c, v) in range.cells() {
                let s = cell_text(v);
                if !s.is_empty() {
                    let at = format!("{sheet}!{}{}", col_name(c0 + c as u32), r0 + r as u32 + 1);
                    emit(json, &at, &s);
                }
            }
        }
    }
    for part in pkg.text_parts(masters) {
        // Excel cells were printed above; only shapes and charts remain.
        if pkg.kind == Kind::Excel
            && (part.starts_with("xl/worksheets/") || part == "xl/sharedStrings.xml")
        {
            continue;
        }
        let xml = pkg.read(&part)?;
        let label = part
            .trim_end_matches(".xml")
            .rsplit('/')
            .next()
            .unwrap_or(&part)
            .to_string();
        for g in text::scan(&xml)? {
            let t = text::joined(&g);
            if !t.trim().is_empty() {
                emit(json, &label, &t);
            }
        }
    }
    Ok(())
}

fn safe_name(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "untitled".into() } else { s }
}

fn fill(
    template: &Path,
    data: &Path,
    out_dir: &Path,
    name: Option<String>,
    masters: bool,
) -> Result<()> {
    let ph = Regex::new(r"\{\{\s*([^{}]+?)\s*\}\}").unwrap();
    let mut rdr =
        csv::Reader::from_path(data).with_context(|| format!("cannot read {}", data.display()))?;
    const CSV_HINT: &str = "if the CSV came from Excel, save it as \"CSV UTF-8\"";
    let headers: Vec<String> = rdr
        .headers()
        .context(CSV_HINT)?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_string())
        .collect();

    // Warn about placeholders in the template that the CSV does not provide.
    let pkg = Package::open(template)?;
    let mut found = BTreeSet::new();
    for part in pkg.text_parts(masters) {
        for g in text::scan(&pkg.read(&part)?)? {
            for c in ph.captures_iter(&text::joined(&g)) {
                found.insert(c[1].to_string());
            }
        }
    }
    if found.is_empty() {
        bail!("no {{{{placeholders}}}} found in {}", template.display());
    }
    let missing: Vec<_> = found
        .iter()
        .filter(|k| *k != "_n" && !headers.contains(k))
        .collect();
    if !missing.is_empty() {
        eprintln!("warning: no CSV column for {missing:?}; those placeholders are left as is");
    }

    std::fs::create_dir_all(out_dir)?;
    let stem = template
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let ext = template
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut used = BTreeSet::new();
    let mut n = 0;
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.context(CSV_HINT)?;
        let mut row: HashMap<String, String> = headers
            .iter()
            .cloned()
            .zip(rec.iter().map(str::to_string))
            .collect();
        row.insert("_n".into(), format!("{}", i + 1));
        let sub = |s: &str| -> String {
            ph.replace_all(s, |c: &regex::Captures| {
                row.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string())
            })
            .into_owned()
        };
        let base = match &name {
            Some(p) => safe_name(&sub(p)),
            None => format!("{stem}-{:03}", i + 1),
        };
        // Avoid overwriting when two rows produce the same name.
        let mut file = format!("{base}.{ext}");
        let mut k = 2;
        while !used.insert(file.clone()) {
            file = format!("{base} ({k}).{ext}");
            k += 1;
        }
        let finder = |s: &str| -> Vec<Hit> {
            ph.captures_iter(s)
                .filter_map(|c| {
                    let m = c.get(0).unwrap();
                    row.get(&c[1]).map(|v| (m.start(), m.end(), v.clone()))
                })
                .collect()
        };
        edit_file(template, Some(&out_dir.join(&file)), masters, true, &finder)?;
        n += 1;
    }
    println!("made {n} file(s) in {}", out_dir.display());
    Ok(())
}
