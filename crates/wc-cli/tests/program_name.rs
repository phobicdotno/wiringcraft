//! The command-line program is called `wiringcraft-cli` (#1948), and its usage and help say so,
//! whatever the file it was started from is called.

use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn usage_names_the_program_wiringcraft_cli() -> TestResult {
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("--help")
        .output()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let help = String::from_utf8(out.stdout)?;
    assert!(help.contains("Usage: wiringcraft-cli [OPTIONS] <COMMAND>"), "{help}");

    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("--version")
        .output()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8(out.stdout)?.starts_with("wiringcraft-cli "));
    Ok(())
}
