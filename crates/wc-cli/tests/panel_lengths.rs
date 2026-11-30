//! `wiringcraft-cli panel lengths`: wire lengths from where the devices sit on a plate (#1917).

use std::path::Path;
use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn run(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8(out.stderr)?.into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

#[test]
fn wires_between_devices_on_a_plate_are_measured() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("new")
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());
    let coil = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library/symbols/wc.coil.json");
    let lib = tmp.path().join("lib");
    std::fs::create_dir_all(lib.join("symbols"))?;
    std::fs::copy(coil, lib.join("symbols/wc.coil.json"))?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    let page = wc_core::store::load(&dir)?.pages[0].id.clone();
    let k1 = run(&dir, &["place", &page, "wc.coil", "--at", "50,50", "--tag", "-K1"])?;
    let k2 = run(&dir, &["place", &page, "wc.coil", "--at", "100,50", "--tag", "-K2"])?;
    run(&dir, &["place", &page, "wc.coil", "--at", "150,50", "--tag", "-K3"])?;
    let (k1, k2) = (k1.trim(), k2.trim());
    run(
        &dir,
        &[
            "wire",
            &page,
            &format!("{k1}:A1"),
            &format!("{k2}:A1"),
            "--from-end",
            " ferrule 1.5 mm² 8 mm ",
            "--to-end",
            "ring lug M5",
        ],
    )?;
    run(&dir, &["device", "--description", "Relay", "--", "-K1"])?;
    run(&dir, &["device", "--description", "Relay", "--", "-K2"])?;
    run(&dir, &["panel", "new", "main"])?;
    run(&dir, &["panel", "device", "main", "-K1", "--at", "100,100"])?;
    run(&dir, &["panel", "device", "main", "-K2", "--at", "300,100"])?;

    let out = run(&dir, &["panel", "lengths"])?;
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    let cells: Vec<&str> = lines[0].split('\t').collect();
    assert_eq!(&cells[..5], ["1", "w1", "-K1", "-K2", "main"], "{out}");
    let plain: f64 = cells[5].parse()?;
    assert!(plain >= 200.0, "{out}");
    assert!(lines[1].starts_with("1 wire(s), "), "{out}");
    assert!(
        lines[1].ends_with("; 0 not measured (an end on no device, or its devices not on one plate)"),
        "{out}"
    );
    // The reserve is added to each wire.
    let out = run(&dir, &["panel", "lengths", "main", "--reserve", "150"])?;
    let with: f64 = out
        .lines()
        .next()
        .ok_or("no line")?
        .split('\t')
        .nth(5)
        .ok_or("no length")?
        .parse()?;
    assert!((with - plain - 150.0).abs() < 1.0, "{out}");
    // The cut list has the wire with its length and the reserve, as a `;` CSV for Excel.
    let csv = tmp.path().join("cut.csv");
    let out = run(
        &dir,
        &["export", "cut-list", csv.to_str().ok_or("path")?, "--reserve", "150"],
    )?;
    assert!(
        out.starts_with("wrote ") && out.contains("(1 wires; 0 not measured"),
        "{out}"
    );
    let text = std::fs::read_to_string(&csv)?;
    let text = text.strip_prefix('\u{feff}').ok_or("no byte order mark")?;
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("Wire;From;To;Section;Colour;Type;Length;From end;To end")
    );
    let row: Vec<&str> = lines.next().ok_or("no row")?.split(';').collect();
    assert_eq!(
        row.get(6).copied(),
        Some(format!("{}", plain + 150.0).as_str()),
        "{text}"
    );
    // The end treatments, stored trimmed.
    assert_eq!(&row[7..], ["ferrule 1.5 mm² 8 mm", "ring lug M5"], "{text}");
    // The same list as a report, with the project's reserve (none yet); the PDF prints it only
    // when named.
    let out = run(&dir, &["report", "cut-list", "--format", "csv"])?;
    assert!(out.contains("From end"), "{out}");
    assert!(out.contains(&format!("{plain}")), "{out}");
    let hex: String = std::iter::once("<".to_owned())
        .chain("Cut list".bytes().map(|b| format!("{b:02X}")))
        .chain(std::iter::once(">".to_owned()))
        .collect();
    let pdf = |args: &[&str]| -> Result<String, Box<dyn std::error::Error>> {
        let out = tmp.path().join("out.pdf");
        let mut all = vec!["pdf", out.to_str().ok_or("path")?];
        all.extend_from_slice(args);
        run(&dir, &all)?;
        Ok(String::from_utf8_lossy(&std::fs::read(&out)?).into_owned())
    };
    assert!(!pdf(&[])?.contains(&hex), "not printed unnamed");
    assert!(!pdf(&["--report", "all"])?.contains(&hex), "not in all");
    assert!(pdf(&["--report", "cut-list"])?.contains(&hex), "printed when named");

    // The project's reserve: printed, used when --reserve is left out, and cleared.
    assert_eq!(run(&dir, &["panel", "reserve"])?.trim(), "no reserve: 0 mm");
    assert_eq!(run(&dir, &["panel", "reserve", "120"])?.trim(), "120 mm");
    assert!(run(&dir, &["panel", "reserve", "--", "-5"]).is_err());
    let length = |out: &str| -> Result<f64, Box<dyn std::error::Error>> {
        Ok(out
            .lines()
            .next()
            .ok_or("no line")?
            .split('\t')
            .nth(5)
            .ok_or("no length")?
            .parse()?)
    };
    let with = length(&run(&dir, &["panel", "lengths"])?)?;
    assert!((with - plain - 120.0).abs() < 1.0, "{with}");
    let given = length(&run(&dir, &["panel", "lengths", "--reserve", "0"])?)?;
    assert!((given - plain).abs() < 1.0, "--reserve wins: {given}");
    run(&dir, &["export", "cut-list", csv.to_str().ok_or("path")?])?;
    let text = std::fs::read_to_string(&csv)?;
    let row: Vec<String> = text
        .lines()
        .nth(1)
        .ok_or("no row")?
        .split(';')
        .map(str::to_owned)
        .collect();
    assert_eq!(row[6], format!("{}", plain + 120.0), "{text}");
    let out = run(&dir, &["report", "cut-list", "--format", "csv"])?;
    assert!(out.contains(&format!("{}", plain + 120.0)), "{out}");
    assert_eq!(run(&dir, &["panel", "reserve", "--clear"])?.trim(), "no reserve: 0 mm");
    assert!(
        run(
            &dir,
            &["export", "cut-list", csv.to_str().ok_or("path")?, "--reserve", "-1"]
        )
        .is_err()
    );
    // The same devices on a second plate: `panel lengths <second>` measures them there.
    run(&dir, &["panel", "new", "second"])?;
    run(&dir, &["panel", "device", "second", "-K1", "--at", "100,100"])?;
    run(&dir, &["panel", "device", "second", "-K2", "--at", "100,300"])?;
    let out = run(&dir, &["panel", "lengths", "second"])?;
    let cells: Vec<&str> = out.lines().next().ok_or("no line")?.split('\t').collect();
    assert_eq!(cells.get(4), Some(&"second"), "{out}");
    // An unknown plate and a negative reserve are refused.
    assert!(run(&dir, &["panel", "lengths", "other"]).is_err());
    assert!(run(&dir, &["panel", "lengths", "--reserve", "-5"]).is_err());
    Ok(())
}
