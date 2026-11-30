//! A panel layout's location: `panel new/edit --location`, `panel show`, `panel arrange` taking
//! only that location's devices, and the check's warning about a device of another location.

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
fn a_layout_with_a_location_arranges_only_that_location_s_devices() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("new")
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());
    let lib = tmp.path().join("lib");
    std::fs::create_dir_all(lib.join("parts"))?;
    std::fs::write(
        lib.join("parts/acme.relay.json"),
        r#"{"id": "acme.relay", "manufacturer": "Acme", "order_number": "R", "properties": {"Width": "20", "Height": "80"}}"#,
    )?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    for tag in ["+CAB1-K1", "+CAB1-K2", "+CAB2-K3"] {
        run(&dir, &["device", "--part", "acme.relay", "--", tag])?;
    }

    let out = run(&dir, &["panel", "new", "one", "--location", "+CAB1"])?;
    assert!(out.starts_with("panel one: "), "{out}");
    assert!(run(&dir, &["panel", "show", "one"])?.starts_with("one one (600 x 800 mm, in +CAB1)\n"));
    assert!(run(&dir, &["panel", "list"])?.contains("one (600 x 800 mm, 0 device(s), in +CAB1)"));
    let out = run(&dir, &["panel", "arrange", "one"])?;
    assert!(out.starts_with("placed 2 device(s): +CAB1-K1, +CAB1-K2"), "{out}");

    run(&dir, &["panel", "new", "two"])?;
    let out = run(&dir, &["panel", "edit", "two", "--location", "CAB2"])?;
    assert_eq!(out.trim(), "panel two: two (600 x 800 mm), in +CAB2");
    let out = run(&dir, &["panel", "arrange", "two"])?;
    assert!(out.starts_with("placed 1 device(s): +CAB2-K3"), "{out}");

    // Moved to the other cabinet's location, the plates' devices are named by the check.
    run(&dir, &["panel", "edit", "two", "--location", "+CAB1"])?;
    let check = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .arg("check")
        .output()?;
    let text = format!(
        "{}{}",
        String::from_utf8(check.stdout)?,
        String::from_utf8(check.stderr)?
    );
    assert!(
        text.contains("panel two: +CAB2-K3 is in +CAB2, not in the plate's location +CAB1"),
        "{text}"
    );

    // `""` takes every location again.
    let out = run(&dir, &["panel", "edit", "two", "--location", ""])?;
    assert_eq!(out.trim(), "panel two: two (600 x 800 mm)");
    // A copy of layout one keeps its plate, rails and location, but none of its devices.
    let out = run(&dir, &["panel", "copy", "one", "three", "--location", "+CAB3"])?;
    assert_eq!(
        out.trim(),
        "panel three: one (copy) (600 x 800 mm), in +CAB3, copied from one without its devices"
    );
    let shown = run(&dir, &["panel", "show", "three"])?;
    let one = run(&dir, &["panel", "show", "one"])?;
    assert!(!shown.contains("-K1"), "{shown}");
    assert_eq!(
        shown
            .lines()
            .filter(|l| l.starts_with("rail ") || l.starts_with("duct "))
            .count(),
        one.lines()
            .filter(|l| l.starts_with("rail ") || l.starts_with("duct "))
            .count()
    );
    assert!(
        run(&dir, &["panel", "copy", "one", "three"]).is_err(),
        "the id is taken"
    );
    assert!(
        run(&dir, &["panel", "copy", "nothing", "four"]).is_err(),
        "no such layout"
    );
    run(&dir, &["panel", "remove", "three"])?;

    // Every location again, but +CAB1's devices are mounted on layout one already.
    let arranged = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .args(["panel", "arrange", "two"])
        .output()?;
    assert!(arranged.status.success());
    let out = String::from_utf8(arranged.stdout)?;
    assert!(out.starts_with("placed 0 device(s)"), "{out}");
    let err = String::from_utf8(arranged.stderr)?;
    assert!(
        err.contains("warning: already on another layout, left off: +CAB1-K1, +CAB1-K2"),
        "{err}"
    );
    Ok(())
}
