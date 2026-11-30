//! `panel new --door`: a cabinet door that `panel arrange` fills with the door-mounted parts.

use std::path::Path;
use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn run(dir: &Path, args: &[&str]) -> Result<(String, String), Box<dyn std::error::Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8(out.stderr)?.into());
    }
    Ok((String::from_utf8(out.stdout)?, String::from_utf8(out.stderr)?))
}

#[test]
fn a_door_layout_takes_the_door_mounted_devices() -> TestResult {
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
        lib.join("parts/acme.button.json"),
        r#"{"id": "acme.button", "manufacturer": "Acme", "order_number": "B", "properties": {"Mounting": "Door"}}"#,
    )?;
    std::fs::write(
        lib.join("parts/acme.relay.json"),
        r#"{"id": "acme.relay", "manufacturer": "Acme", "order_number": "R", "properties": {"Width": "20", "Height": "80"}}"#,
    )?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    run(&dir, &["device", "--part", "acme.button", "--", "-S1"])?;
    run(&dir, &["device", "--part", "acme.relay", "--", "-K1"])?;

    let (out, _) = run(
        &dir,
        &["panel", "new", "door", "--door", "--width", "400", "--height", "500"],
    )?;
    assert_eq!(out.trim(), "panel door: 400 x 500 mm, 0 rail(s)");
    let (shown, _) = run(&dir, &["panel", "show", "door"])?;
    assert!(shown.starts_with("door door (door, 400 x 500 mm)\n"), "{shown}");
    let (out, err) = run(&dir, &["panel", "arrange", "door"])?;
    assert!(out.starts_with("placed 1 device(s): -S1"), "{out}");
    assert!(
        err.contains("warning: no Width/Height on the part, drawn 30 x 30 mm: -S1"),
        "{err}"
    );
    let (out, _) = run(&dir, &["panel", "new", "plate"])?;
    assert!(out.starts_with("panel plate: "), "{out}");
    let (out, _) = run(&dir, &["panel", "arrange", "plate"])?;
    assert!(out.starts_with("placed 1 device(s): -K1"), "{out}");
    Ok(())
}
