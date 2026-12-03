//! File > Print, Page setup and Print setup (#2075). A print is the PDF an export makes, put
//! on the sheet Page setup chooses and handed to the system's print command: `lp` (CUPS) on
//! Linux and macOS, the PDF reader's Print verb on Windows. Page setup and Print setup are this
//! user's settings, kept with the other preferences.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

/// The sheet a print goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sheet {
    /// Each page on a sheet of its own size, as the PDF export makes it.
    #[default]
    AsDrawn,
    A4,
    A3,
    Letter,
    Legal,
}

impl Sheet {
    pub const ALL: [Sheet; 5] = [Sheet::AsDrawn, Sheet::A4, Sheet::A3, Sheet::Letter, Sheet::Legal];

    /// Width and height in mm, upright; `None` for [`Sheet::AsDrawn`].
    pub fn upright_mm(self) -> Option<(f64, f64)> {
        match self {
            Sheet::AsDrawn => None,
            Sheet::A4 => Some((210.0, 297.0)),
            Sheet::A3 => Some((297.0, 420.0)),
            Sheet::Letter => Some((215.9, 279.4)),
            Sheet::Legal => Some((215.9, 355.6)),
        }
    }

    /// The media name CUPS takes for this sheet (`lp -o media=...`); `None` for
    /// [`Sheet::AsDrawn`], which leaves the queue's own setting.
    pub fn cups_media(self) -> Option<&'static str> {
        match self {
            Sheet::AsDrawn => None,
            Sheet::A4 => Some("A4"),
            Sheet::A3 => Some("A3"),
            Sheet::Letter => Some("Letter"),
            Sheet::Legal => Some("Legal"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sheet::AsDrawn => "As drawn (each page's own size)",
            Sheet::A4 => "A4",
            Sheet::A3 => "A3",
            Sheet::Letter => "Letter",
            Sheet::Legal => "Legal",
        }
    }
}

/// Which way the sheet is turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Landscape,
    Portrait,
}

/// File > Page setup: the sheet, which way it is turned, and whether pages are fitted onto it
/// or printed at a scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSetup {
    pub sheet: Sheet,
    pub orientation: Orientation,
    /// Fit each page onto the sheet; off, print it at `percent`.
    pub fit: bool,
    /// The scale in percent when not fitted (full size is 100).
    pub percent: u32,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            sheet: Sheet::AsDrawn,
            orientation: Orientation::Landscape,
            fit: true,
            percent: 100,
        }
    }
}

/// The smallest and largest scale Page setup takes, in percent.
pub const PERCENT_LIMITS: (u32, u32) = (10, 400);

impl PageSetup {
    /// The sheet the PDF writer puts every page on; `None` keeps each page's own size, as an
    /// export does.
    pub fn paper(&self) -> Option<wc_pdf::Paper> {
        let (w, h) = self.sheet.upright_mm()?;
        let size_mm = match self.orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => (h, w),
        };
        let scale = (!self.fit).then(|| f64::from(self.percent.clamp(PERCENT_LIMITS.0, PERCENT_LIMITS.1)) / 100.0);
        Some(wc_pdf::Paper { size_mm, scale })
    }

    /// What the setup does, in a few words, for the Print dialog.
    pub fn summary(&self) -> String {
        if self.sheet == Sheet::AsDrawn {
            return "each page on a sheet of its own size".into();
        }
        let turn = match self.orientation {
            Orientation::Landscape => "landscape",
            Orientation::Portrait => "portrait",
        };
        let scale = if self.fit {
            "fitted".to_owned()
        } else {
            format!("at {} %", self.percent.clamp(PERCENT_LIMITS.0, PERCENT_LIMITS.1))
        };
        format!("{} {turn}, {scale}", self.sheet.label())
    }
}

/// File > Print setup: the printer prints go to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintSetup {
    /// The printer's name as the system knows it; empty for the system's default printer.
    pub printer: String,
}

impl PrintSetup {
    pub fn shown(&self) -> String {
        match self.printer.trim() {
            "" => "the default printer".into(),
            p => format!("printer {p}"),
        }
    }
}

/// The command that prints the PDF `file` on `printer` (empty: the default one). With CUPS a
/// chosen `sheet` is asked for as the job's media, so a queue set to another size still prints
/// on it; the Windows reader prints on its own setting.
pub fn command(file: &Path, printer: &str, sheet: Sheet) -> Command {
    let printer = printer.trim();
    if cfg!(windows) {
        // The PDF reader's Print (default printer) or PrintTo verb. Single quotes in a
        // PowerShell string are doubled; the printer name goes to the reader in double quotes.
        let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
        let script = if printer.is_empty() {
            format!(
                "Start-Process -FilePath {} -Verb Print",
                quote(&file.display().to_string())
            )
        } else {
            format!(
                "Start-Process -FilePath {} -Verb PrintTo -ArgumentList {}",
                quote(&file.display().to_string()),
                quote(&format!("\"{}\"", printer.replace('"', "")))
            )
        };
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        c
    } else {
        let mut c = Command::new("lp");
        if !printer.is_empty() {
            c.arg("-d").arg(printer);
        }
        if let Some(media) = sheet.cups_media() {
            c.arg("-o").arg(format!("media={media}"));
        }
        c.arg("--").arg(file);
        c
    }
}

/// The printers the system knows, for Print setup to offer, or why the system could not be
/// asked (the name can still be typed either way).
pub fn printers() -> Result<Vec<String>, String> {
    let out = if cfg!(windows) {
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-Printer | Select-Object -ExpandProperty Name",
            ])
            .output()
    } else {
        Command::new("lpstat").arg("-e").output()
    };
    let program = if cfg!(windows) { "Get-Printer" } else { "lpstat" };
    match out {
        Ok(o) if o.status.success() => Ok(printer_names(&String::from_utf8_lossy(&o.stdout))),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_owned();
            Err(if err.is_empty() {
                format!("{program} ended with {}", o.status)
            } else {
                format!("{program}: {err}")
            })
        }
        Err(e) => Err(format!("{program} could not be started: {e}")),
    }
}

/// One printer name per non-blank line.
fn printer_names(listing: &str) -> Vec<String> {
    listing
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Where a print's PDF is written before it goes to the printer: a new name in the temporary
/// folder, so prints sent one after another do not overwrite a file still being read.
pub fn spool_file(stem: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let stem: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let stem = if stem.is_empty() { "project".to_owned() } else { stem };
    std::env::temp_dir().join(format!("wiringcraft-print-{}-{n}-{stem}.pdf", std::process::id()))
}

/// Write a print's PDF to its spool file, made new: an existing file or a link at that name
/// (the temporary folder is shared) is refused rather than written through, and on Unix only
/// this user can read it.
pub fn write_spool(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)?.write_all(bytes)
}

/// Run `cmd` and say whether the print went to the system: the command's own error output
/// when it refuses.
pub fn run(mut cmd: Command) -> Result<(), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    match cmd.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_owned();
            Err(if err.is_empty() {
                format!("{program} ended with {}", o.status)
            } else {
                format!("{program}: {err}")
            })
        }
        Err(e) => Err(format!("{program} could not be started: {e}")),
    }
}

/// Work that waits on the system (the print command, the printer lookup) run on a worker
/// thread, so a stalled print server or a slow PowerShell start does not freeze the window
/// (#2128). The window polls it each frame.
pub struct Pending<T> {
    done: mpsc::Receiver<T>,
}

impl<T: Send + 'static> Pending<T> {
    /// Start `work` on a worker thread.
    pub fn start(work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, done) = mpsc::channel();
        std::thread::spawn(move || {
            // The window may have stopped waiting (it closed): nobody to tell then.
            let _ = tx.send(work());
        });
        Self { done }
    }

    /// The work's result once it has ended: `Some(Err(..))` when the worker stopped without
    /// one (it panicked); `None` while it still runs.
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.done.try_recv() {
            Ok(t) => Some(Ok(t)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("the worker stopped without an answer".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_says_when_its_worker_stopped_without_an_answer() {
        let pending = Pending::<u32>::start(|| std::panic::resume_unwind(Box::new("the worker gives up")));
        let answer = (0..500).find_map(|_| {
            let r = pending.poll();
            if r.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r
        });
        assert_eq!(answer, Some(Err("the worker stopped without an answer".to_owned())));
        let done = Pending::start(|| 7_u32);
        let answer = (0..500).find_map(|_| {
            let r = done.poll();
            if r.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r
        });
        assert_eq!(answer, Some(Ok(7)));
    }

    #[test]
    fn page_setup_chooses_the_sheet_its_turn_and_the_scale() {
        assert_eq!(PageSetup::default().paper(), None, "as drawn: each page's own size");
        let a4 = PageSetup {
            sheet: Sheet::A4,
            ..PageSetup::default()
        };
        assert_eq!(
            a4.paper(),
            Some(wc_pdf::Paper {
                size_mm: (297.0, 210.0),
                scale: None
            })
        );
        let upright = PageSetup {
            orientation: Orientation::Portrait,
            fit: false,
            percent: 50,
            ..a4
        };
        assert_eq!(
            upright.paper(),
            Some(wc_pdf::Paper {
                size_mm: (210.0, 297.0),
                scale: Some(0.5)
            })
        );
        assert_eq!(upright.summary(), "A4 portrait, at 50 %");
        // A hand-edited scale out of range is held to the limits.
        let tiny = PageSetup { percent: 0, ..upright };
        assert_eq!(tiny.paper().and_then(|p| p.scale), Some(0.1));
        // Old preference files without the settings read the defaults.
        let read: PageSetup = toml::from_str("sheet = \"a3\"").unwrap_or_default();
        assert_eq!(
            read,
            PageSetup {
                sheet: Sheet::A3,
                ..PageSetup::default()
            }
        );
    }

    #[test]
    fn the_print_command_names_the_printer_only_when_one_is_chosen() {
        let file = Path::new("/tmp/x y.pdf");
        let args = |c: &Command| -> Vec<String> { c.get_args().map(|a| a.to_string_lossy().into_owned()).collect() };
        let plain = command(file, " ", Sheet::AsDrawn);
        let named = command(file, "Office 2", Sheet::AsDrawn);
        if cfg!(windows) {
            assert_eq!(plain.get_program(), "powershell");
            assert!(
                args(&plain)
                    .iter()
                    .any(|a| a.contains("-Verb Print") && a.contains("'/tmp/x y.pdf'"))
            );
            assert!(
                args(&named)
                    .iter()
                    .any(|a| a.contains("-Verb PrintTo") && a.contains("'\"Office 2\"'"))
            );
        } else {
            assert_eq!(plain.get_program(), "lp");
            assert_eq!(args(&plain), ["--", "/tmp/x y.pdf"]);
            assert_eq!(args(&named), ["-d", "Office 2", "--", "/tmp/x y.pdf"]);
            // A chosen sheet is asked for, whatever size the queue is set to.
            let a3 = command(file, "Office 2", Sheet::A3);
            assert_eq!(args(&a3), ["-d", "Office 2", "-o", "media=A3", "--", "/tmp/x y.pdf"]);
        }
        assert_eq!(PrintSetup::default().shown(), "the default printer");
        assert_eq!(
            PrintSetup {
                printer: "Office 2".into()
            }
            .shown(),
            "printer Office 2"
        );
    }

    #[test]
    fn printer_names_are_read_one_per_line() {
        assert_eq!(printer_names("Office\r\n\n  Plotter A0 \n"), ["Office", "Plotter A0"]);
        assert!(printer_names("").is_empty());
    }

    #[test]
    fn each_print_gets_its_own_spool_file() {
        let (a, b) = (spool_file("My plant"), spool_file(""));
        assert_ne!(a, b);
        assert!(a.starts_with(std::env::temp_dir()));
        let name = a
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        assert!(name.ends_with("My_plant.pdf"), "{name}");
    }

    #[test]
    fn the_spool_file_is_made_new_and_private() {
        let file = spool_file("spool test");
        assert!(write_spool(&file, b"%PDF").is_ok());
        assert!(
            write_spool(&file, b"again").is_err(),
            "an existing file is not written over"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).map(|m| m.permissions().mode()).unwrap_or(0);
            assert_eq!(mode & 0o077, 0, "{mode:o}");
            // A link put at the name is not followed.
            let link = spool_file("spool link");
            let target = spool_file("spool target");
            assert!(std::os::unix::fs::symlink(&target, &link).is_ok());
            assert!(write_spool(&link, b"%PDF").is_err());
            assert!(!target.exists());
            let _ = std::fs::remove_file(&link);
        }
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_refused_print_says_why() {
        let missing = Command::new("wiringcraft-no-such-print-command");
        assert!(run(missing).err().unwrap_or_default().contains("could not be started"));
    }
}
