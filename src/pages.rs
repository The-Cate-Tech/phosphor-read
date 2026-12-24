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

/// Where the RPM for Rocky and RHEL puts its own qpdf, which those systems don't
/// offer by default.
const CARRIED: &str = "/usr/libexec/phosphor-read";

/// The qpdf program: the AppImage's copy when running from one, then the
/// system's (it gets the system's updates), then the one the RPM carries.
pub fn qpdf_cmd() -> Command {
    if let Some(dir) = std::env::var_os("APPDIR") {
        let bundled = Path::new(&dir).join("usr/bin/qpdf");
        if bundled.is_file() {
            return Command::new(bundled);
        }
    }
    let on_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("qpdf").is_file()));
    let carried = Path::new(CARRIED).join("qpdf");
    if !on_path && carried.is_file() {
        let mut c = Command::new(carried);
        // Only for qpdf itself: its library sits beside it.
        c.env("LD_LIBRARY_PATH", CARRIED);
        return c;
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

/// What Read needs to know about a file that poppler has no call for.
#[derive(Default, Debug, Clone, Copy)]
pub struct Facts {
    pub xfa: bool,
    pub signed: bool,
}

/// qpdf's JSON view of one object ("trailer" or "12,0"): (header, value).
fn qpdf_object(
    file: &Path,
    password: Option<&str>,
    object: &str,
) -> Option<(serde_json::Value, serde_json::Value)> {
    let mut cmd = qpdf_cmd();
    cmd.args(["--no-warn", "--json=2", "--json-key=qpdf"])
        .arg(format!("--json-object={object}"));
    if password.is_some() {
        cmd.arg("--password-file=-");
    }
    let out = run_qpdf(cmd.arg(file), password.map(str::as_bytes)).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let parts = v.get("qpdf")?.as_array()?;
    let value = parts.get(1)?.as_object()?.values().next()?.get("value")?;
    Some((parts.first()?.clone(), value.clone()))
}

/// "12 0 R" -> "12,0", the way qpdf wants it.
fn reference(v: &serde_json::Value) -> Option<String> {
    let mut it = v.as_str()?.split_whitespace();
    let (n, g, r) = (it.next()?, it.next()?, it.next()?);
    (r == "R" && n.parse::<u32>().is_ok() && g.parse::<u32>().is_ok()).then(|| format!("{n},{g}"))
}

/// Does the file hold XFA data, or someone's digital signature?
///
/// XFA is looked up through qpdf, because form dictionaries usually sit inside
/// compressed object streams (IRS forms do), where a plain search can't see
/// them. Without qpdf the plain search is still better than nothing.
pub fn inspect(file: &Path, password: Option<&str>) -> Facts {
    let (raw_xfa, byte_ranges) = scan(file);
    let root = qpdf_object(file, password, "trailer")
        .and_then(|(_, t)| reference(t.get("/Root")?))
        .and_then(|r| qpdf_object(file, password, &r));
    let Some((_, root)) = root else {
        return Facts {
            xfa: raw_xfa,
            signed: byte_ranges > 0,
        };
    };
    let form = root.get("/AcroForm").and_then(|f| match reference(f) {
        Some(r) => qpdf_object(file, password, &r).map(|x| x.1),
        None => Some(f.clone()),
    });
    // Adobe "usage rights" are signed the same way but nobody signed anything.
    let usage_rights = root
        .get("/Perms")
        .and_then(|p| match reference(p) {
            Some(r) => qpdf_object(file, password, &r).map(|x| x.1),
            None => Some(p.clone()),
        })
        .is_some_and(|p| p.get("/UR3").is_some() || p.get("/UR").is_some());
    Facts {
        xfa: form.is_some_and(|f| f.get("/XFA").is_some()),
        signed: byte_ranges > usize::from(usage_rights),
    }
}

/// Look for "/XFA" and count "/ByteRange" without loading the whole file.
fn scan(file: &Path) -> (bool, usize) {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(file) else {
        return (false, 0);
    };
    const KEEP: usize = 9; // one less than the longest marker
    let mut buf = vec![0u8; 1 << 20];
    let (mut have, mut xfa, mut ranges) = (0, false, 0);
    loop {
        let n = match f.read(&mut buf[have..]) {
            Ok(0) | Err(_) => return (xfa, ranges),
            Ok(n) => n,
        };
        let end = have + n;
        xfa |= buf[..end].windows(4).any(|w| w == b"/XFA");
        ranges += buf[..end]
            .windows(10)
            .filter(|w| *w == b"/ByteRange")
            .count();
        have = end.min(KEEP);
        buf.copy_within(end - have..end, 0);
    }
}

/// Compress a saved copy and, if asked, take out its XFA data. Returns false
/// (and leaves `to` unwritten or unusable) when qpdf can't do it.
pub fn tidy(from: &Path, to: &Path, password: Option<&str>, drop_xfa: bool) -> bool {
    if !qpdf_available() {
        return false;
    }
    let update = if drop_xfa {
        without_xfa(from, password)
    } else {
        None
    };
    let json = update.and_then(|v| {
        let p = to.with_extension("json");
        write_private(&p, v.to_string().as_bytes()).ok().map(|_| p)
    });
    let mut cmd = qpdf_cmd();
    cmd.arg("--no-warn");
    if password.is_some() {
        cmd.arg("--password-file=-");
    }
    cmd.arg(from)
        .arg(to)
        .args(["--object-streams=generate", "--compress-streams=y"]);
    if let Some(j) = &json {
        let mut a = std::ffi::OsString::from("--update-from-json=");
        a.push(j);
        cmd.arg(a);
    }
    let ok = run_qpdf(&mut cmd, password.map(str::as_bytes)).is_ok();
    if let Some(j) = json {
        let _ = std::fs::remove_file(j);
    }
    ok
}

/// A qpdf JSON update that removes /XFA from the form, and the usage-rights
/// entry that would make Adobe Reader refuse the edited copy.
fn without_xfa(file: &Path, password: Option<&str>) -> Option<serde_json::Value> {
    let (_, trailer) = qpdf_object(file, password, "trailer")?;
    let root_ref = trailer.get("/Root")?.as_str()?.to_owned();
    let (header, mut root) = qpdf_object(file, password, &reference(trailer.get("/Root")?)?)?;
    let mut objects = serde_json::Map::new();
    root.as_object_mut()?.remove("/Perms");
    let form = root.get("/AcroForm")?.clone();
    match reference(&form) {
        Some(r) => {
            let (_, mut f) = qpdf_object(file, password, &r)?;
            f.as_object_mut()?.remove("/XFA");
            objects.insert(
                format!("obj:{}", form.as_str()?),
                serde_json::json!({"value": f}),
            );
        }
        None => {
            root.get_mut("/AcroForm")?.as_object_mut()?.remove("/XFA");
        }
    }
    objects.insert(
        format!("obj:{root_ref}"),
        serde_json::json!({"value": root}),
    );
    Some(serde_json::json!({"qpdf": [header, objects]}))
}

fn write_private(p: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(p)?
        .write_all(data)
}

/// Run qpdf, feeding it stdin if there is any. 0 is fine, 3 is fine with
/// warnings; anything else is an error in qpdf's own words.
fn run_qpdf(cmd: &mut Command, stdin: Option<&[u8]>) -> Result<std::process::Output, String> {
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Couldn't run qpdf ({e}). Install the qpdf package."))?;
    if let (Some(mut si), Some(data)) = (child.stdin.take(), stdin) {
        let _ = si.write_all(data);
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    match out.status.code() {
        Some(0) | Some(3) => Ok(out),
        _ => Err(format!(
            "qpdf stopped: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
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
    let merging = matches!(job, Job::Merge { .. });
    if let Some(pw) = r.password.as_ref().filter(|_| !merging) {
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
            cmd.arg("--empty");
            match &r.password {
                // The open file is locked. qpdf reads its arguments from stdin
                // here (one per line), so the password stays out of `ps`.
                Some(pw) => {
                    let mut lines = String::from("--pages\n");
                    for i in inputs {
                        let name = i
                            .to_str()
                            .filter(|n| !n.contains('\n'))
                            .ok_or("One of these file names can't be used with a locked PDF. Rename it and try again.")?;
                        lines.push_str(name);
                        lines.push('\n');
                        if *i == r.input {
                            lines.push_str(&format!("--password={pw}\n"));
                        }
                    }
                    lines.push_str("--\n");
                    cmd.arg("@-");
                    stdin_pw = Some(lines);
                }
                None => {
                    cmd.arg("--pages");
                    cmd.args(inputs);
                    cmd.arg("--");
                }
            }
            cmd.arg(&r.output);
        }
        Job::Pick { pages } => {
            cmd.arg(input)
                .arg("--pages")
                .arg(".")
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
                .arg(".")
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
                // qpdf puts the page numbers at the first %d, which must be ours
                .map(|s| s.to_string_lossy().replace('%', "_"))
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
    run_qpdf(&mut cmd, stdin_pw.as_deref().map(str::as_bytes)).map_err(|e| {
        if e.contains("invalid password") {
            "One of these files is locked with a password. Open it in Read first, then run the page tool from there.".to_string()
        } else {
            e
        }
    })?;
    for w in &written {
        restrict(w);
    }
    Ok(written)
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
