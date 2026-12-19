// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Page tools: merge, split, reorder, rotate, delete, compress.
//!
//! All of these run the `qpdf` program (Apache-2.0) as a separate process.
//! Nothing here edits an input file: every job writes a new file, and the
//! fence in `pdf::guard_not_original` is checked against every input.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Inputs in order -> one file.
    Merge { inputs: Vec<PathBuf> },
    /// Keep these pages, in this order (reorder and extract are the same job).
    Pick { pages: Vec<u32> },
    /// Drop these pages.
    Delete { pages: Vec<u32> },
    /// Rotate these pages clockwise by 90, 180 or 270.
    Rotate { pages: Vec<u32>, degrees: u32 },
    /// One file per `every` pages, into a folder.
    Split { every: u32 },
    /// Lossless: object streams + recompressed Flate. Images are left alone.
    Compress,
}

/// The qpdf program: the AppImage's bundled copy when running from one,
/// otherwise whatever `qpdf` is on PATH.
pub fn qpdf_cmd() -> Command {
    if let Some(dir) = std::env::var_os("APPDIR") {
        let bundled = Path::new(&dir).join("usr/bin/qpdf");
        if bundled.is_file() {
            return Command::new(bundled);
        }
    }
    Command::new("qpdf")
}

pub fn qpdf_available() -> bool {
    qpdf_cmd()
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Parse "1-3, 5, 8-z" (1-based, z = last page) into page numbers, in order.
pub fn parse_ranges(spec: &str, n_pages: u32) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    let num = |s: &str| -> Result<u32, String> {
        let s = s.trim();
        if s.eq_ignore_ascii_case("z") || s.eq_ignore_ascii_case("end") {
            return Ok(n_pages);
        }
        let v: u32 = s
            .parse()
            .map_err(|_| format!("\"{s}\" isn't a page number."))?;
        if v == 0 || v > n_pages {
            return Err(format!("Page {v} doesn't exist (this file has {n_pages})."));
        }
        Ok(v)
    };
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let (a, b) = (num(a)?, num(b)?);
            if a <= b {
                out.extend(a..=b);
            } else {
                out.extend((b..=a).rev());
            }
        } else {
            out.push(num(part)?);
        }
    }
    if out.is_empty() {
        return Err("Type at least one page, like 1-3, 5.".into());
    }
    Ok(out)
}

/// qpdf's page-range syntax for a list of pages.
fn qpdf_ranges(pages: &[u32]) -> String {
    pages
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub struct Run {
    pub input: PathBuf,
    pub password: Option<String>,
    pub n_pages: u32,
    /// Output file, or output folder for Split.
    pub output: PathBuf,
}

/// Run a job. Returns the files written.
pub fn run(job: &Job, r: &Run) -> Result<Vec<PathBuf>, String> {
    let mut inputs = vec![r.input.clone()];
    if let Job::Merge { inputs: more } = job {
        inputs = more.clone();
    }
    if !matches!(job, Job::Split { .. }) {
        for i in &inputs {
            crate::pdf::guard_not_original(i, &r.output)?;
        }
    }
    let mut cmd = qpdf_cmd();
    // Never let qpdf decide anything interactively, never warn-as-success silently.
    cmd.arg("--no-warn");
    let mut stdin_pw: Option<String> = None;
    if let Some(pw) = &r.password {
        // Password via stdin, never on the command line (visible in `ps`).
        cmd.arg("--password-file=-");
        stdin_pw = Some(pw.clone());
    }
    let input = r.input.as_os_str();
    let mut written = vec![r.output.clone()];
    match job {
        Job::Merge { inputs } => {
            if inputs.len() < 2 {
                return Err("Pick at least two files to merge.".into());
            }
            cmd.arg("--empty").arg("--pages");
            for i in inputs {
                cmd.arg(i);
            }
            cmd.arg("--").arg(&r.output);
        }
        Job::Pick { pages } => {
            cmd.arg(input)
                .arg("--pages")
                .arg(input)
                .arg(qpdf_ranges(pages))
                .arg("--")
                .arg(&r.output);
        }
        Job::Delete { pages } => {
            let keep: Vec<u32> = (1..=r.n_pages).filter(|p| !pages.contains(p)).collect();
            if keep.is_empty() {
                return Err("That would delete every page.".into());
            }
            cmd.arg(input)
                .arg("--pages")
                .arg(input)
                .arg(qpdf_ranges(&keep))
                .arg("--")
                .arg(&r.output);
        }
        Job::Rotate { pages, degrees } => {
            if ![90, 180, 270].contains(degrees) {
                return Err("Rotate by 90, 180 or 270 degrees.".into());
            }
            cmd.arg(input)
                .arg(&r.output)
                .arg(format!("--rotate=+{degrees}:{}", qpdf_ranges(pages)));
        }
        Job::Split { every } => {
            let every = (*every).max(1);
            let stem = r
                .input
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "document".into());
            std::fs::create_dir_all(&r.output).map_err(|e| e.to_string())?;
            let pattern = r.output.join(format!("{stem} part %d.pdf"));
            cmd.arg(input)
                .arg(format!("--split-pages={every}"))
                .arg(&pattern);
            written = split_names(&r.output, &stem, r.n_pages, every);
            for w in &written {
                crate::pdf::guard_not_original(&r.input, w)?;
                if w.exists() {
                    return Err(format!(
                        "{} already exists. Pick an empty folder.",
                        w.display()
                    ));
                }
            }
        }
        Job::Compress => {
            cmd.arg(input)
                .arg(&r.output)
                .arg("--object-streams=generate")
                .arg("--compress-streams=y")
                .arg("--recompress-flate")
                .arg("--compression-level=9");
        }
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Couldn't run qpdf ({e}). Install the qpdf package."))?;
    if let Some(mut si) = child.stdin.take()
        && let Some(pw) = stdin_pw
    {
        let _ = si.write_all(pw.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    // qpdf: 0 = ok, 3 = ok with warnings, 2 = error.
    match out.status.code() {
        Some(0) | Some(3) => {
            for w in &written {
                restrict(w);
            }
            Ok(written)
        }
        _ => Err(format!(
            "qpdf stopped: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// qpdf zero-pads %d to the width of the last part number.
fn split_names(dir: &Path, stem: &str, n_pages: u32, every: u32) -> Vec<PathBuf> {
    let parts = n_pages.div_ceil(every);
    let width = n_pages.to_string().len();
    (0..parts)
        .map(|i| {
            let first = i * every + 1;
            let last = ((i + 1) * every).min(n_pages);
            let label = if every == 1 {
                format!("{first:0width$}")
            } else {
                format!("{first:0width$}-{last:0width$}")
            };
            dir.join(format!("{stem} part {label}.pdf"))
        })
        .collect()
}

fn restrict(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_ranges("1-3, 5", 9).unwrap(), vec![1, 2, 3, 5]);
        assert_eq!(parse_ranges("3-1", 9).unwrap(), vec![3, 2, 1]);
        assert_eq!(parse_ranges("8-z", 9).unwrap(), vec![8, 9]);
        assert!(parse_ranges("0", 9).is_err());
        assert!(parse_ranges("10", 9).is_err());
        assert!(parse_ranges("", 9).is_err());
        assert!(parse_ranges("a", 9).is_err());
    }

    #[test]
    fn split_naming_matches_qpdf() {
        let n = split_names(Path::new("/x"), "doc", 12, 1);
        assert_eq!(n[0], Path::new("/x/doc part 01.pdf"));
        assert_eq!(n.len(), 12);
        let n = split_names(Path::new("/x"), "doc", 5, 2);
        assert_eq!(n[2], Path::new("/x/doc part 5-5.pdf"));
    }
}
