//! `wiringcraft-cli panel fill`: how full the wire ducts on a plate are.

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
fn the_ducts_wires_run_along_are_filled() -> TestResult {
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
    let (k1, k2) = (k1.trim(), k2.trim());
    let w1 = run(
        &dir,
        &[
            "wire",
            &page,
            &format!("{k1}:A1"),
            &format!("{k2}:A1"),
            "--section",
            "2.5 mm²",
        ],
    )?;
    let w2 = run(&dir, &["wire", &page, &format!("{k1}:A2"), &format!("{k2}:A2")])?;
    run(&dir, &["device", "--description", "Relay", "--", "-K1"])?;
    run(&dir, &["device", "--description", "Relay", "--", "-K2"])?;
    // A plain plate with one duct across the top, and the two devices under it.
    run(&dir, &["panel", "new", "main", "--width", "600", "--height", "400"])?;
    let shown = run(&dir, &["panel", "show", "main"])?;
    for _ in shown.lines().filter(|l| l.starts_with("duct ")) {
        run(&dir, &["panel", "duct", "main", "--remove", "1"])?;
    }
    run(
        &dir,
        &[
            "panel", "duct", "main", "--at", "0,0", "--length", "600", "--width", "40",
        ],
    )?;
    run(&dir, &["panel", "device", "main", "-K1", "--at", "100,100"])?;
    run(&dir, &["panel", "device", "main", "-K2", "--at", "300,100"])?;

    let out = run(&dir, &["panel", "fill"])?;
    // Two wires: 3.5 mm and (no section, 1.5 mm² taken) 2.9 mm across, in a 40 x 60 mm duct:
    // 20.66 of 2400 mm², 1 %.
    assert_eq!(
        out,
        "main\tduct 1\t40 x 60 mm\t2 wire(s) (1 without a cross-section, 1.5 mm² taken)\t1% full\n"
    );
    let out = run(&dir, &["panel", "fill", "main", "--depth", "5"])?;
    assert!(out.ends_with("\t10% full\n"), "{out}");
    // The project's depth is the default; --depth still wins.
    assert_eq!(run(&dir, &["panel", "depth"])?, "no depth set: 60 mm\n");
    assert_eq!(run(&dir, &["panel", "depth", "5"])?, "5 mm\n");
    assert!(run(&dir, &["panel", "fill"])?.ends_with("\t10% full\n"));
    assert!(run(&dir, &["panel", "fill", "--depth", "60"])?.ends_with("\t1% full\n"));
    let err = run(&dir, &["panel", "depth", "--", "-3"])
        .err()
        .ok_or("depth -3 taken")?;
    assert!(err.to_string().contains("-3: give a depth above 0 mm"), "{err}");
    assert_eq!(run(&dir, &["panel", "depth", "--clear"])?, "no depth set: 60 mm\n");
    assert!(run(&dir, &["panel", "fill"])?.ends_with("\t1% full\n"));
    let err = run(&dir, &["panel", "fill", "main", "--depth", "0"])
        .err()
        .ok_or("depth 0 taken")?;
    assert!(err.to_string().contains("--depth 0: give a depth above 0 mm"), "{err}");
    let err = run(&dir, &["panel", "fill", "other"])
        .err()
        .ok_or("unknown panel taken")?;
    assert!(err.to_string().contains("no panel \"other\""), "{err}");

    // Both wires as cores of -W1, a cable 10 mm across: it takes 100 of 2400 mm² once.
    run(&dir, &["wire-set", &page, w1.trim(), w2.trim(), "--cable", "-W1"])?;
    let mut p = wc_core::store::load(&dir)?;
    let cable = wc_core::DeviceTag::parse("-W1")?;
    p.devices
        .entry(cable)
        .or_default()
        .properties
        .insert("Outer diameter".into(), "10 mm".into());
    wc_core::store::save(&dir, &p)?;
    assert_eq!(
        run(&dir, &["panel", "fill"])?,
        "main\tduct 1\t40 x 60 mm\t2 wire(s) (1 cable(s) by outer diameter)\t4% full\n"
    );
    Ok(())
}
