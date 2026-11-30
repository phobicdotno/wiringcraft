//! `wiringcraft-cli panel rails`: how full the DIN rails on a plate are.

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
fn each_rail_says_how_much_of_it_its_devices_take() -> TestResult {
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
        r#"{"id": "acme.relay", "manufacturer": "Acme", "order_number": "R", "properties": {"Width": "45", "Height": "90"}}"#,
    )?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    for tag in ["-K1", "-K2", "-K3"] {
        run(&dir, &["device", "--part", "acme.relay", "--", tag])?;
    }
    assert_eq!(run(&dir, &["panel", "rails"])?, "no rails\n");
    // Two rows: rail 1 at y 110 and rail 2 at y 290, each 510 mm long from x 45.
    run(&dir, &["panel", "new", "main", "--width", "600", "--height", "400"])?;
    run(&dir, &["panel", "device", "main", "-K1", "--at", "100,65"])?;
    run(&dir, &["panel", "device", "main", "-K2", "--at", "145,65"])?;
    run(&dir, &["panel", "device", "main", "-K3", "--at", "100,245"])?;
    assert_eq!(
        run(&dir, &["panel", "rails"])?,
        "main\trail 1\t510 mm\t90 mm used\t420 mm free\t18% full\t-K1 -K2\n\
         main\trail 2\t510 mm\t45 mm used\t465 mm free\t9% full\t-K3\n"
    );
    // A plate lower than 205 mm starts without rails.
    run(&dir, &["panel", "new", "door", "--width", "200", "--height", "200"])?;
    assert_eq!(run(&dir, &["panel", "rails", "door"])?, "no rails\n");
    assert!(run(&dir, &["panel", "rails", "main"])?.starts_with("main\trail 1\t"));
    let err = run(&dir, &["panel", "rails", "other"])
        .err()
        .ok_or("an unknown layout taken")?;
    assert!(err.to_string().contains("no panel \"other\""), "{err}");
    Ok(())
}
