use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use offsed::{Hit, Package};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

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
    /// Open a Word file in the editor model and save it again (for testing)
    #[command(hide = true)]
    DocxRoundtrip {
        input: PathBuf,
        output: PathBuf,
        /// Print the editor model as JSON instead
        #[arg(long)]
        model: bool,
    },
    #[command(hide = true)]
    PptxRoundtrip {
        input: PathBuf,
        output: PathBuf,
        #[arg(long)]
        model: bool,
    },
    /// Make one file per row by filling {{column}} placeholders in a template
    Fill {
        /// Template .docx / .pptx / .xlsx containing {{column}} placeholders
        template: PathBuf,
        /// The data: a CSV or tab-separated file, or an Excel workbook (first sheet).
        /// The first row holds the column names.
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
            let finder = offsed::replace_finder(&find, &replace, regex, ignore_case)?;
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
        Cmd::DocxRoundtrip {
            input,
            output,
            model,
        } => {
            let mut d = offsed::docx::WordDoc::open(std::fs::read(&input)?)?;
            let m = d.model()?;
            if model {
                println!("{}", serde_json::to_string_pretty(&m)?);
            }
            std::fs::write(&output, d.save(&m["doc"])?)?;
            Ok(())
        }
        Cmd::PptxRoundtrip {
            input,
            output,
            model,
        } => {
            // every shape marked as moved and retyped: the strongest test of writing back
            let mut d = offsed::pptx::PptDoc::open(std::fs::read(&input)?)?;
            let m = d.model()?;
            if model {
                println!("{}", serde_json::to_string_pretty(&m)?);
            }
            let slides: Vec<serde_json::Value> = m["slides"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    let shapes: Vec<serde_json::Value> = s["shapes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|sh| {
                            let mut sh = sh.clone();
                            if sh["locked"].as_bool() != Some(true) {
                                sh["moved"] = serde_json::json!(true);
                            }
                            if let Some(doc) = sh["text"].get("doc").cloned() {
                                sh["text"] = serde_json::json!(true);
                                sh["doc"] = doc;
                            }
                            sh
                        })
                        .collect();
                    serde_json::json!({"key": s["key"], "shapes": shapes})
                })
                .collect();
            std::fs::write(&output, d.save(&serde_json::json!({ "slides": slides }))?)?;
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

/// Apply `finder` to a file. Writes to `dest` when given and something changed
/// (or always, with `always_write`).
fn edit_file(
    src: &Path,
    dest: Option<&Path>,
    masters: bool,
    always_write: bool,
    finder: &dyn Fn(&str) -> Vec<Hit>,
) -> Result<usize> {
    let pkg = Package::open(src)?;
    let (changed, count) = offsed::edit(&pkg, masters, finder)?;
    if let Some(dest) = dest
        && (!changed.is_empty() || always_write)
    {
        pkg.save(dest, &changed)?;
    }
    Ok(count)
}

fn dump(file: &Path, json: bool, masters: bool) -> Result<()> {
    let pkg = Package::open(file)?;
    for item in offsed::dump(&pkg, masters)? {
        if json {
            println!(
                "{}",
                serde_json::json!({ "at": item.at, "text": item.text })
            );
        } else {
            println!("[{}] {}", item.at, item.text);
        }
    }
    Ok(())
}

fn fill(
    template: &Path,
    data: &Path,
    out_dir: &Path,
    name: Option<String>,
    masters: bool,
) -> Result<()> {
    let bytes = std::fs::read(data).with_context(|| format!("cannot read {}", data.display()))?;
    let table = offsed::read_table(&bytes).with_context(|| data.display().to_string())?;

    // Warn about placeholders in the template that the data does not provide.
    let pkg = Package::open(template)?;
    let found = offsed::placeholders(&pkg, masters)?;
    if found.is_empty() {
        bail!("no {{{{placeholders}}}} found in {}", template.display());
    }
    let missing: Vec<_> = found
        .iter()
        .filter(|k| *k != "_n" && !table.headers.contains(k))
        .collect();
    if !missing.is_empty() {
        eprintln!("warning: no column for {missing:?}; those placeholders are left as is");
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
    for i in 0..table.rows.len() {
        let row = table.row_map(i);
        let base = match &name {
            Some(p) => offsed::safe_name(&offsed::fill_text(p, &row)),
            None => format!("{stem}-{:03}", i + 1),
        };
        // Avoid overwriting when two rows produce the same name.
        let mut file = format!("{base}.{ext}");
        let mut k = 2;
        while !used.insert(file.clone()) {
            file = format!("{base} ({k}).{ext}");
            k += 1;
        }
        let finder = offsed::fill_finder(&row);
        let (changed, _) = offsed::edit(&pkg, masters, &finder)?;
        pkg.save(&out_dir.join(&file), &changed)?;
    }
    println!("made {} file(s) in {}", table.rows.len(), out_dir.display());
    Ok(())
}
