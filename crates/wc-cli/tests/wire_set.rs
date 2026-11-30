//! `wiringcraft-cli wire-set`, run as a program: it changes wires drawn before, keeps what it is
//! not given, clears a value given empty, and changes nothing when an id is not on the page.

use std::path::Path;
use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn wiringcraft(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn wires(dir: &Path) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let page: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("pages/p1.page.json"))?)?;
    Ok(page["wires"].as_array().ok_or("wires")?.clone())
}

#[test]
fn wire_set_changes_the_wires_given_and_keeps_the_rest() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("new")
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());
    wiringcraft(&dir, &["page", "add", "p1", "--number", "2"])?;
    let w1 = wiringcraft(
        &dir,
        &["wire", "p1", "10,10", "50,10", "--number", "101", "--colour", "BK"],
    )?;
    let w2 = wiringcraft(&dir, &["wire", "p1", "10,20", "50,20"])?;
    let w3 = wiringcraft(&dir, &["wire", "p1", "10,30", "50,30", "--colour", "RD"])?;
    let (w1, w2, w3) = (w1.trim(), w2.trim(), w3.trim());

    let out = wiringcraft(
        &dir,
        &[
            "wire-set",
            "p1",
            w1,
            w2,
            w2,
            "--section",
            " 1.5 mm² ",
            "--colour",
            "BU",
            "--from-end",
            "ferrule 1.5 mm²",
            "--cable",
            "-W1",
            "--core",
            "BN",
        ],
    )?;
    assert_eq!(out.trim(), "changed 2 of 2 wire(s)");
    let ws = wires(&dir)?;
    for w in &ws[..2] {
        assert_eq!(w["section"], "1.5 mm²", "{w}");
        assert_eq!(w["colour"], "BU", "{w}");
        assert_eq!(w["from_end"], "ferrule 1.5 mm²", "{w}");
        assert_eq!(w["cable"]["core"], "BN", "{w}");
    }
    assert_eq!(ws[0]["number"], "101", "kept");
    assert_eq!(ws[2]["colour"], "RD", "not asked for");
    assert!(ws[2].get("section").is_none());

    // An empty value clears it; only the core changes while the cable stays.
    let out = wiringcraft(&dir, &["wire-set", "p1", w1, "--number", "", "--core", "BK"])?;
    assert_eq!(out.trim(), "changed 1 of 1 wire(s)");
    let ws = wires(&dir)?;
    assert!(ws[0].get("number").is_none(), "{}", ws[0]);
    assert_eq!(ws[0]["cable"]["core"], "BK");
    assert_eq!(ws[0]["cable"]["cable"], ws[1]["cable"]["cable"]);
    let out = wiringcraft(&dir, &["wire-set", "p1", w1, w2, "--cable", ""])?;
    assert_eq!(out.trim(), "changed 2 of 2 wire(s)");
    assert!(wires(&dir)?[..2].iter().all(|w| w.get("cable").is_none()));

    // Nothing to change, an unknown id, or a core without a cable: an error, and the file
    // stays as it was.
    let before = std::fs::read_to_string(dir.join("pages/p1.page.json"))?;
    assert!(wiringcraft(&dir, &["wire-set", "p1", w1]).is_err());
    let err = wiringcraft(&dir, &["wire-set", "p1", w3, "w99", "--colour", "GN"])
        .err()
        .ok_or("no error")?;
    assert!(err.contains("no wire w99 on page p1"), "{err}");
    let err = wiringcraft(&dir, &["wire-set", "p1", w3, "--core", "1"])
        .err()
        .ok_or("no error")?;
    assert!(err.contains("is in no cable"), "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("pages/p1.page.json"))?, before);
    // The same values again change nothing.
    let out = wiringcraft(&dir, &["wire-set", "p1", w3, "--colour", "RD"])?;
    assert_eq!(out.trim(), "changed 0 of 1 wire(s)");

    // Potential, type and the to end: set, then cleared with an empty value.
    wiringcraft(
        &dir,
        &[
            "wire-set",
            "p1",
            w3,
            "--potential",
            " 24V ",
            "--type",
            "H07V-K",
            "--to-end",
            "ring lug M5",
        ],
    )?;
    let w = &wires(&dir)?[2];
    assert_eq!(
        (&w["potential"], &w["type"], &w["to_end"]),
        (&"24V".into(), &"H07V-K".into(), &"ring lug M5".into())
    );
    wiringcraft(
        &dir,
        &["wire-set", "p1", w3, "--potential", "", "--type", "", "--to-end", ""],
    )?;
    let w = &wires(&dir)?[2];
    for key in ["potential", "type", "to_end"] {
        assert!(w.get(key).is_none(), "{key}: {w}");
    }
    assert_eq!(w["colour"], "RD");

    // A new cable without --core: each wire keeps its own core.
    wiringcraft(&dir, &["wire-set", "p1", w1, "--cable", "-W2", "--core", "1"])?;
    wiringcraft(&dir, &["wire-set", "p1", w2, "--cable", "-W2", "--core", "2"])?;
    let out = wiringcraft(&dir, &["wire-set", "p1", w1, w2, "--cable", "-W3"])?;
    assert_eq!(out.trim(), "changed 2 of 2 wire(s)");
    let ws = wires(&dir)?;
    assert_eq!(ws[0]["cable"]["core"], "1");
    assert_eq!(ws[1]["cable"]["core"], "2");
    assert_eq!(ws[0]["cable"]["cable"], ws[1]["cable"]["cable"]);
    assert!(ws[0]["cable"]["cable"].to_string().contains("W3"), "{}", ws[0]);
    Ok(())
}
