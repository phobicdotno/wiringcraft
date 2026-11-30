//! `wiringcraft-cli potential-spec`, run as a program: the table of wire values by potential is
//! kept in project.toml, listed, changed and applied to the wires.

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

#[test]
fn potential_specs_are_kept_listed_and_applied() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("new")
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());
    wiringcraft(&dir, &["page", "add", "p1", "--number", "2"])?;
    wiringcraft(&dir, &["wire", "p1", "10,10", "50,10", "--potential", "24V"])?;
    wiringcraft(
        &dir,
        &["wire", "p1", "10,20", "50,20", "--potential", "pe", "--colour", "BK"],
    )?;
    wiringcraft(&dir, &["wire", "p1", "10,30", "50,30", "--potential", "L1"])?;

    assert_eq!(wiringcraft(&dir, &["potential-spec"])?, "");
    assert!(
        wiringcraft(&dir, &["potential-spec", "apply"]).is_err(),
        "an empty table"
    );
    wiringcraft(
        &dir,
        &[
            "potential-spec",
            "set",
            "24V",
            "--section",
            " 0.75 mm² ",
            "--colour",
            "BU",
        ],
    )?;
    wiringcraft(
        &dir,
        &[
            "potential-spec",
            "set",
            "PE",
            "--colour",
            "GNYE",
            "--to-end",
            "ring lug M5",
        ],
    )?;
    // Changing one value keeps the others, whatever the case of the name.
    wiringcraft(&dir, &["potential-spec", "set", "24v", "--type", "H05V-K"])?;
    assert!(
        wiringcraft(&dir, &["potential-spec", "set", "24V"]).is_err(),
        "nothing to set"
    );
    let list = wiringcraft(&dir, &["potential-spec", "list"])?;
    assert_eq!(list, "24V\t0.75 mm²\tBU\tH05V-K\t\t\nPE\t\tGNYE\t\t\tring lug M5\n");
    let toml = std::fs::read_to_string(dir.join("project.toml"))?;
    assert!(toml.contains("[[potential_spec]]"), "{toml}");

    assert_eq!(
        wiringcraft(&dir, &["potential-spec", "apply"])?.trim(),
        "2 wire(s) changed"
    );
    let page: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("pages/p1.page.json"))?)?;
    let wires = page["wires"].as_array().ok_or("wires")?;
    assert_eq!(wires[0]["section"], "0.75 mm²");
    assert_eq!(wires[0]["colour"], "BU");
    assert_eq!(wires[0]["type"], "H05V-K");
    // PE keeps its own colour without --overwrite, and gets the lug.
    assert_eq!(wires[1]["colour"], "BK");
    assert_eq!(wires[1]["to_end"], "ring lug M5");
    assert!(wires[2].get("colour").is_none());
    assert_eq!(
        wiringcraft(&dir, &["potential-spec", "apply", "--overwrite"])?.trim(),
        "1 wire(s) changed"
    );

    // Clearing every value, or removing, takes a potential out.
    let out = wiringcraft(&dir, &["potential-spec", "set", "PE", "--colour", "", "--to-end", ""])?;
    assert!(out.contains("taken out"), "{out}");
    wiringcraft(&dir, &["potential-spec", "remove", " 24v "])?;
    assert_eq!(wiringcraft(&dir, &["potential-spec"])?, "");
    assert!(wiringcraft(&dir, &["potential-spec", "remove", "24V"]).is_err());
    Ok(())
}
