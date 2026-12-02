//! File > Archive project and File > Unarchive (#2036): the project folder as one `.zip` file,
//! and such a zip back into a new folder next to it.
//!
//! The zip holds the project's files under one folder named after the project, so unpacking
//! it by hand does not spill the files into wherever it lies. Left out: the project's history
//! (`.git`), what WiringCraft writes and can write again (`export/`, `*.tmp`) and the lock file
//! of a running command. Links are left out too, so an archive never takes in files from
//! outside the project.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use wc_core::store::PROJECT_FILE;

/// The file dialogs' filter for a project zip.
pub const FILTER: (&str, &[&str]) = ("Zip archive", &["zip"]);

/// Folders at the top of a project that do not go into its archive: its history and its
/// export output.
const SKIPPED_DIRS: &[&str] = &[".git", "export"];

/// Files at the top of a project that do not go into its archive: the lock a running
/// wiringcraft command holds.
const SKIPPED_FILES: &[&str] = &[".wiringcraft.lock"];

/// The most an archive may unpack to. A zip can claim little and inflate to far more; past
/// this, Unarchive stops and removes what it wrote.
const MAX_UNPACKED: u64 = 8 << 30;

/// Why an archive or unpacking stopped when Cancel was pressed (#2108).
pub const CANCELLED: &str = "it was cancelled.";

/// Asked between the entries of an archive or unpacking: true stops it, as Cancel does.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// What Archive project wrote.
#[derive(Debug)]
pub struct Archived {
    /// The files in the zip.
    pub files: usize,
    /// The links found in the project and left out, as their paths in it.
    pub links: Vec<PathBuf>,
}

/// Write the project in `dir` to the zip file `to`, replacing it. The zip is written next to
/// `to` and renamed into place once complete, so a failure leaves any file already there as it
/// was. `to` may lie in the project: it is never put into itself. Once `stop` answers true it
/// ends with [`CANCELLED`], leaving no temporary file and any zip already at `to` as it was.
pub fn archive(dir: &Path, to: &Path, stop: Stop) -> Result<Archived, String> {
    let dir = fs::canonicalize(dir).map_err(|e| format!("{} cannot be read: {e}", dir.display()))?;
    if !dir.join(PROJECT_FILE).is_file() {
        return Err(format!("{} holds no project ({PROJECT_FILE})", dir.display()));
    }
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "project".to_owned());
    let parent = to
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("{} cannot be made: {e}", parent.display()))?;
    let parent = fs::canonicalize(parent).map_err(|e| format!("{} cannot be used: {e}", parent.display()))?;
    let Some(file_name) = to.file_name() else {
        return Err(format!("{} is not a file name", to.display()));
    };
    let target = parent.join(file_name);
    let (tmp, file) = temp_file(&parent, file_name)?;
    let written = write_zip(&dir, &name, file, &[&target, &tmp], stop);
    // A Cancel pressed while the last entry was copied is seen here, before the zip replaces
    // the one at `to`.
    let written = written.and_then(|a| if stop() { Err(CANCELLED.into()) } else { Ok(a) });
    let done = written.and_then(|a| {
        fs::rename(&tmp, &target)
            .map(|()| a)
            .map_err(|e| format!("{} cannot be written: {e}", target.display()))
    });
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// A new file next to the archive to write it in first.
fn temp_file(parent: &Path, name: &std::ffi::OsStr) -> Result<(PathBuf, fs::File), String> {
    let base = name.to_string_lossy();
    for n in 0..100u32 {
        let p = parent.join(format!(".{base}.{}-{n}.tmp", std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{} cannot be written: {e}", parent.join(name).display())),
        }
    }
    Err(format!(
        "no file could be made in {} to write the archive in",
        parent.display()
    ))
}

/// Put the project in `dir` into `file` as a zip, under the folder `name`, leaving out the
/// files at `skip` (the archive itself when it lies in the project), until `stop` says so.
fn write_zip(dir: &Path, name: &str, file: fs::File, skip: &[&Path], stop: Stop) -> Result<Archived, String> {
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    let mut out = Archived {
        files: 0,
        links: Vec::new(),
    };
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let here = dir.join(&rel);
        let mut entries = fs::read_dir(&here)
            .and_then(|r| r.collect::<Result<Vec<_>, _>>())
            .map_err(|e| format!("{} cannot be read: {e}", here.display()))?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if stop() {
                return Err(CANCELLED.into());
            }
            let file_name = entry.file_name();
            let path = rel.join(&file_name);
            let top = rel.as_os_str().is_empty();
            let kind = entry
                .file_type()
                .map_err(|e| format!("{} cannot be read: {e}", entry.path().display()))?;
            if kind.is_dir() {
                if !(top && SKIPPED_DIRS.iter().any(|s| file_name == *s)) {
                    zip.add_directory(zip_name(name, &path), options)
                        .map_err(|e| format!("The archive cannot be written: {e}"))?;
                    todo.push(path);
                }
            } else if kind.is_file() {
                let full = entry.path();
                let skipped = (top && SKIPPED_FILES.iter().any(|s| file_name == *s))
                    || file_name.to_string_lossy().ends_with(".tmp")
                    || skip.iter().any(|s| *s == full);
                if !skipped {
                    let mut from =
                        fs::File::open(&full).map_err(|e| format!("{} cannot be read: {e}", full.display()))?;
                    zip.start_file(zip_name(name, &path), options)
                        .map_err(|e| format!("The archive cannot be written: {e}"))?;
                    std::io::copy(&mut from, &mut zip)
                        .map_err(|e| format!("{} cannot be archived: {e}", full.display()))?;
                    out.files += 1;
                }
            } else {
                out.links.push(path);
            }
        }
    }
    let mut inner = zip
        .finish()
        .map_err(|e| format!("The archive cannot be written: {e}"))?;
    inner
        .flush()
        .map_err(|e| format!("The archive cannot be written: {e}"))?;
    let file = inner
        .into_inner()
        .map_err(|e| format!("The archive cannot be written: {}", e.error()))?;
    file.sync_all()
        .map_err(|e| format!("The archive cannot be written: {e}"))?;
    out.links.sort();
    Ok(out)
}

/// A path in the project as the zip names it: under the project's folder, `/` between parts.
fn zip_name(project: &str, rel: &Path) -> String {
    let mut s = project.to_owned();
    for part in rel.components() {
        s.push('/');
        s.push_str(&part.as_os_str().to_string_lossy());
    }
    s
}

/// Unpack the project zip `file` into a new folder next to it, named after it (`Plant.zip`
/// gives `Plant`, then `Plant-2`... when that is taken), and return that folder. The zip holds
/// one project: its `project.toml` at the top or in its one top folder, as Archive project
/// writes it. On any failure, or once `stop` answers true ([`CANCELLED`]), the folder made is
/// removed again.
pub fn unarchive(file: &Path, stop: Stop) -> Result<PathBuf, String> {
    unarchive_within(file, MAX_UNPACKED, stop)
}

/// [`unarchive`], refusing an archive that unpacks to more than `limit` bytes.
fn unarchive_within(file: &Path, limit: u64, stop: Stop) -> Result<PathBuf, String> {
    let reader = fs::File::open(file).map_err(|e| format!("{} cannot be read: {e}", file.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(reader))
        .map_err(|e| format!("{} is not a zip file that can be read: {e}", file.display()))?;
    let prefix = project_prefix(&mut zip).ok_or_else(|| {
        format!(
            "{} holds no WiringCraft project: no {PROJECT_FILE} in it",
            file.display()
        )
    })?;
    let into = crate::imports::make_project_dir(file)?;
    match unpack(&mut zip, &prefix, &into, limit, stop) {
        Ok(()) => Ok(into),
        Err(e) => Err(match fs::remove_dir_all(&into) {
            Ok(()) => e,
            Err(r) => format!("{e} {} could not be removed again: {r}", into.display()),
        }),
    }
}

/// `limit` bytes as the refusal names it: whole GB, else bytes.
fn size_text(limit: u64) -> String {
    if limit >= 1 << 30 && limit.is_multiple_of(1 << 30) {
        format!("{} GB", limit >> 30)
    } else {
        format!("{limit} bytes")
    }
}

/// Where the project lies in the zip: `""` with its `project.toml` at the top, `<folder>/`
/// when every entry is in one top folder holding it, `None` otherwise.
fn project_prefix<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Option<String> {
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    if names.iter().any(|n| n == PROJECT_FILE) {
        return is_plain_file(zip, PROJECT_FILE).then(String::new);
    }
    let first = names.first()?;
    let top = first.split('/').next().filter(|t| !t.is_empty())?;
    let prefix = format!("{top}/");
    let all_in = names.iter().all(|n| n.starts_with(&prefix) || *n == top);
    let manifest = format!("{prefix}{PROJECT_FILE}");
    (all_in && names.contains(&manifest) && is_plain_file(zip, &manifest)).then_some(prefix)
}

/// Whether entry `name` is a file [`unpack`] writes: not a folder and not a link, which is
/// skipped, so a project whose `project.toml` is a link would unpack without one.
fn is_plain_file<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> bool {
    zip.by_name(name).is_ok_and(|e| e.is_file())
}

/// Write the zip's entries under `prefix` into the folder `into`. An entry whose name would
/// leave the folder is refused; links are not made.
fn unpack<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    prefix: &str,
    into: &Path,
    limit: u64,
    stop: Stop,
) -> Result<(), String> {
    let mut left = limit;
    for i in 0..zip.len() {
        if stop() {
            return Err(CANCELLED.into());
        }
        let mut entry = zip
            .by_index(i)
            .map_err(|e| format!("The archive cannot be read: {e}"))?;
        let raw = entry.name().to_owned();
        let Some(rel) = raw.strip_prefix(prefix) else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        let rel = Path::new(rel);
        let safe = entry.enclosed_name().is_some() && rel.components().all(|c| matches!(c, Component::Normal(_)));
        if !safe {
            return Err(format!(
                "The archive is refused: {raw} would be written outside the project folder."
            ));
        }
        if entry.is_symlink() {
            continue;
        }
        let dest = into.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&dest).map_err(|e| format!("{} cannot be made: {e}", dest.display()))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{} cannot be made: {e}", parent.display()))?;
        }
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
            .map_err(|e| format!("{} cannot be written: {e}", dest.display()))?;
        let copied = std::io::copy(&mut (&mut entry).take(left.saturating_add(1)), &mut out)
            .map_err(|e| format!("{raw} cannot be unpacked: {e}"))?;
        if copied > left {
            return Err(format!(
                "The archive is refused: it unpacks to more than {}.",
                size_text(limit)
            ));
        }
        left -= copied;
    }
    // A Cancel pressed while the last entry was copied: the folder is removed all the same.
    if stop() {
        return Err(CANCELLED.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(dir: &Path) {
        let files: &[(&str, &str)] = &[
            (PROJECT_FILE, "name = \"Plant\"\n"),
            ("pages/001.toml", "page\n"),
            ("comments/c.toml", "comment\n"),
            ("export/Plant.pdf", "pdf\n"),
            (".git/HEAD", "ref\n"),
            (".wiringcraft.lock", ""),
            ("pages/002.toml.tmp", "half\n"),
        ];
        for (rel, text) in files {
            let p = dir.join(rel);
            let Some(parent) = p.parent() else { unreachable!() };
            assert!(fs::create_dir_all(parent).is_ok());
            assert!(fs::write(&p, text).is_ok());
        }
    }

    fn names(file: &Path) -> Vec<String> {
        let Ok(f) = fs::File::open(file) else {
            unreachable!("no zip")
        };
        let Ok(z) = zip::ZipArchive::new(f) else {
            unreachable!("not a zip")
        };
        let mut n: Vec<String> = z.file_names().map(str::to_owned).collect();
        n.sort();
        n
    }

    #[test]
    fn archive_holds_the_project_under_its_folder_without_history_exports_and_temporary_files() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("Plant");
        project(&dir);
        let zip = t.path().join("Plant.zip");
        let Ok(a) = archive(&dir, &zip, &|| false) else {
            unreachable!("not archived")
        };
        assert_eq!(a.files, 3);
        assert!(a.links.is_empty());
        assert_eq!(
            names(&zip),
            [
                "Plant/comments/",
                "Plant/comments/c.toml",
                "Plant/pages/",
                "Plant/pages/001.toml",
                "Plant/project.toml"
            ]
        );
        // Nothing is left next to it.
        let Ok(rd) = fs::read_dir(t.path()) else { unreachable!() };
        assert_eq!(rd.count(), 2);
    }

    #[test]
    fn an_archive_written_into_the_project_does_not_take_itself_in() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("Plant");
        project(&dir);
        let zip = dir.join("Plant.zip");
        assert!(fs::write(&zip, "old").is_ok());
        assert!(archive(&dir, &zip, &|| false).is_ok());
        assert!(!names(&zip).iter().any(|n| n.ends_with(".zip") || n.ends_with(".tmp")));
    }

    #[test]
    fn a_folder_without_a_project_is_not_archived() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let zip = t.path().join("x.zip");
        assert!(archive(t.path(), &zip, &|| false).is_err());
        assert!(!zip.exists());
    }

    #[test]
    fn unarchive_gives_back_the_project_in_a_new_folder_next_to_the_zip() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("src").join("Plant");
        project(&dir);
        let zip = t.path().join("Plant.zip");
        assert!(archive(&dir, &zip, &|| false).is_ok());
        let Ok(first) = unarchive(&zip, &|| false) else {
            unreachable!("not unarchived")
        };
        assert_eq!(first, t.path().join("Plant"));
        assert_eq!(
            fs::read_to_string(first.join(PROJECT_FILE)).ok().as_deref(),
            Some("name = \"Plant\"\n")
        );
        assert_eq!(
            fs::read_to_string(first.join("pages/001.toml")).ok().as_deref(),
            Some("page\n")
        );
        assert!(!first.join("export").exists());
        // Again: the name is taken, so the next one.
        let Ok(second) = unarchive(&zip, &|| false) else {
            unreachable!("not unarchived")
        };
        assert_eq!(second, t.path().join("Plant-2"));
    }

    /// A stop that answers true from its `n`th question on, as a Cancel pressed part way.
    fn stop_after(n: usize) -> impl Fn() -> bool {
        let asked = std::cell::Cell::new(0);
        move || {
            asked.set(asked.get() + 1);
            asked.get() > n
        }
    }

    /// Archive project cancelled part way (#2108) says so, leaves the zip already at the
    /// target as it was and no temporary file next to it.
    #[test]
    fn a_cancelled_archive_leaves_the_old_zip_and_no_temporary_file() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("src").join("Plant");
        project(&dir);
        let out = t.path().join("out");
        assert!(fs::create_dir_all(&out).is_ok());
        let zip = out.join("Plant.zip");
        assert!(fs::write(&zip, "old").is_ok());
        let stop = stop_after(2);
        assert_eq!(archive(&dir, &zip, &stop).err().as_deref(), Some(CANCELLED));
        assert_eq!(fs::read_to_string(&zip).ok().as_deref(), Some("old"));
        let Ok(rd) = fs::read_dir(&out) else { unreachable!() };
        assert_eq!(rd.count(), 1, "only the old zip is left");
    }

    /// Unarchive cancelled part way (#2108) says so and removes the folder it was writing.
    #[test]
    fn a_cancelled_unarchive_removes_the_folder_it_was_writing() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("src").join("Plant");
        project(&dir);
        let zip = t.path().join("Plant.zip");
        assert!(archive(&dir, &zip, &|| false).is_ok());
        let stop = stop_after(3);
        assert_eq!(unarchive(&zip, &stop).err().as_deref(), Some(CANCELLED));
        assert!(!t.path().join("Plant").exists(), "the folder it was writing is gone");
        let Ok(rd) = fs::read_dir(t.path()) else { unreachable!() };
        assert_eq!(rd.count(), 2, "only the source and the zip are left");
    }

    /// The entries Archive project walks in `dir`, one `stop` question each: everything in it
    /// but what lies in its history and export folders.
    fn walked(dir: &Path) -> usize {
        let mut n = 0;
        let mut todo = vec![(dir.to_path_buf(), true)];
        while let Some((here, top)) = todo.pop() {
            let Ok(rd) = fs::read_dir(&here) else { unreachable!() };
            for entry in rd.flatten() {
                n += 1;
                let name = entry.file_name();
                let skipped = top && SKIPPED_DIRS.iter().any(|s| name == *s);
                if entry.file_type().is_ok_and(|k| k.is_dir()) && !skipped {
                    todo.push((entry.path(), false));
                }
            }
        }
        n
    }

    /// Cancel pressed while the last entry is copied (#2108): the archive still says so and
    /// leaves the old zip at the target, and the unpacking still removes its folder. The stop
    /// answers true only after every entry was asked about, so only the check after the
    /// last entry can see it.
    #[test]
    fn a_cancel_during_the_last_entry_is_not_lost() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let dir = t.path().join("src").join("Plant");
        project(&dir);
        let out = t.path().join("out");
        assert!(fs::create_dir_all(&out).is_ok());
        let zip = out.join("Plant.zip");
        assert!(fs::write(&zip, "old").is_ok());
        let stop = stop_after(walked(&dir));
        assert_eq!(archive(&dir, &zip, &stop).err().as_deref(), Some(CANCELLED));
        assert_eq!(fs::read_to_string(&zip).ok().as_deref(), Some("old"));
        let Ok(rd) = fs::read_dir(&out) else { unreachable!() };
        assert_eq!(rd.count(), 1, "only the old zip is left");

        let packed = t.path().join("Packed.zip");
        assert!(archive(&dir, &packed, &|| false).is_ok());
        let stop = stop_after(names(&packed).len());
        assert_eq!(unarchive(&packed, &stop).err().as_deref(), Some(CANCELLED));
        assert!(!t.path().join("Packed").exists(), "the folder it was writing is gone");
    }

    fn write_zip_with(file: &Path, entries: &[(&str, &str)]) {
        let Ok(f) = fs::File::create(file) else { unreachable!() };
        let mut z = zip::ZipWriter::new(f);
        for (name, text) in entries {
            assert!(z.start_file(*name, zip::write::SimpleFileOptions::default()).is_ok());
            assert!(z.write_all(text.as_bytes()).is_ok());
        }
        assert!(z.finish().is_ok());
    }

    #[test]
    fn a_zip_with_the_project_at_its_top_unarchives_too() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let zip = t.path().join("Flat.zip");
        write_zip_with(&zip, &[(PROJECT_FILE, "x"), ("pages/1.toml", "p")]);
        let Ok(dir) = unarchive(&zip, &|| false) else {
            unreachable!("not unarchived")
        };
        assert!(dir.join(PROJECT_FILE).is_file());
        assert!(dir.join("pages/1.toml").is_file());
    }

    #[test]
    fn a_zip_without_a_project_or_leaving_its_folder_is_refused_and_leaves_nothing() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let none = t.path().join("None.zip");
        write_zip_with(&none, &[("readme.txt", "x")]);
        assert!(unarchive(&none, &|| false).is_err_and(|e| e.contains("no project.toml")));
        assert!(!t.path().join("None").exists());

        let evil = t.path().join("Evil.zip");
        write_zip_with(&evil, &[(PROJECT_FILE, "x"), ("../escaped.txt", "x")]);
        assert!(unarchive(&evil, &|| false).is_err_and(|e| e.contains("outside the project folder")));
        assert!(!t.path().join("Evil").exists());
        assert!(!t.path().join("escaped.txt").exists());

        let text = t.path().join("Text.zip");
        assert!(fs::write(&text, "not a zip").is_ok());
        assert!(unarchive(&text, &|| false).is_err());
        assert!(!t.path().join("Text").exists());
    }

    fn write_zip_with_link(file: &Path, files: &[(&str, &str)], link: &str) {
        let Ok(f) = fs::File::create(file) else { unreachable!() };
        let mut z = zip::ZipWriter::new(f);
        for (name, text) in files {
            assert!(z.start_file(*name, zip::write::SimpleFileOptions::default()).is_ok());
            assert!(z.write_all(text.as_bytes()).is_ok());
        }
        assert!(
            z.add_symlink(link, "elsewhere.toml", zip::write::SimpleFileOptions::default())
                .is_ok()
        );
        assert!(z.finish().is_ok());
    }

    /// A `project.toml` that is a link is not unpacked, so the zip holds no project (#2076
    /// review): refused, at the top and in one top folder, and nothing is left behind.
    #[test]
    fn a_zip_whose_project_file_is_a_link_is_refused() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let flat = t.path().join("Flat.zip");
        write_zip_with_link(&flat, &[("pages/1.toml", "p")], PROJECT_FILE);
        assert!(unarchive(&flat, &|| false).is_err_and(|e| e.contains("no project.toml")));
        assert!(!t.path().join("Flat").exists());

        let wrapped = t.path().join("Wrapped.zip");
        write_zip_with_link(&wrapped, &[("Plant/pages/1.toml", "p")], "Plant/project.toml");
        assert!(unarchive(&wrapped, &|| false).is_err_and(|e| e.contains("no project.toml")));
        assert!(!t.path().join("Wrapped").exists());
    }

    /// The unpacked size is capped: an archive of exactly the limit unpacks, one byte more is
    /// refused after an earlier entry was written, and the folder made is removed again.
    #[test]
    fn an_archive_over_the_unpacked_limit_is_refused_and_leaves_nothing() {
        let Ok(t) = tempfile::tempdir() else { unreachable!() };
        let zip = t.path().join("Big.zip");
        // 1 + 3 + 4 = 8 bytes in all.
        write_zip_with(
            &zip,
            &[(PROJECT_FILE, "x"), ("pages/1.toml", "abc"), ("pages/2.toml", "defg")],
        );
        let Ok(dir) = unarchive_within(&zip, 8, &|| false) else {
            unreachable!("exactly the limit unpacks")
        };
        assert!(dir.join("pages/2.toml").is_file());
        assert!(fs::remove_dir_all(&dir).is_ok());

        let err = unarchive_within(&zip, 7, &|| false);
        assert!(err.is_err_and(|e| e.contains("more than 7 bytes")));
        assert!(!t.path().join("Big").exists(), "the folder made is removed");
        assert_eq!(size_text(8 << 30), "8 GB");
    }
}
