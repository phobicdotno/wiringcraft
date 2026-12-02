//! `wiringcraft-cli template show`, run as a program so its printed output is what is checked.

use std::path::Path;
use std::process::Command;

use wc_core::template::PageTemplate;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn wiringcraft(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

#[test]
fn template_show_prints_the_template_in_use_as_toml() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .args(["new"])
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());

    // The built-in layout, when the project has none.
    let shown: PageTemplate = toml::from_str(&wiringcraft(&dir, &["template", "show"])?)?;
    assert_eq!(shown, PageTemplate::default());

    // A changed one, as the project has it.
    wiringcraft(&dir, &["template", "columns", "14"])?;
    let shown: PageTemplate = toml::from_str(&wiringcraft(&dir, &["template", "show"])?)?;
    assert_eq!(shown.columns, 14);
    assert_eq!(shown.boxes, PageTemplate::default().boxes);
    Ok(())
}

/// `new --template NAME` starts from a template saved in the app's templates folder (#2074).
#[test]
fn new_starts_from_a_saved_template_by_name() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let config = tmp.path().join("config");
    let base = tmp.path().join("base");
    wc_core::store::create(&base, "Base")?;
    let mut p = wc_core::store::load(&base)?;
    p.meta.title_block.insert("customer".into(), "ACME".into());
    wc_core::store::save(&base, &p)?;
    let root = wc_core::base::templates_dir(&config.join("wiringcraft"));
    wc_core::base::save_template(&base, &p, &root, "Panel", false)?;

    let new = tmp.path().join("job");
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .current_dir(tmp.path())
        .env("XDG_CONFIG_HOME", &config)
        .arg("new")
        .arg(&new)
        .args(["--no-git", "--name", "Job", "--template", "Panel"])
        .output()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let made = wc_core::store::load(&new)?;
    assert_eq!(made.meta.name, "Job");
    assert_eq!(made.meta.title_block["customer"], "ACME");

    // An ordinary file of that name does not hide the saved template; only a folder would.
    std::fs::write(tmp.path().join("Panel"), "not a project")?;
    let second = tmp.path().join("job2");
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .current_dir(tmp.path())
        .env("XDG_CONFIG_HOME", &config)
        .arg("new")
        .arg(&second)
        .args(["--no-git", "--name", "Job 2", "--template", "Panel"])
        .output()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(wc_core::store::load(&second)?.meta.title_block["customer"], "ACME");

    // An unknown name is neither a folder nor a saved template.
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .current_dir(tmp.path())
        .env("XDG_CONFIG_HOME", &config)
        .arg("new")
        .arg(tmp.path().join("other"))
        .args(["--no-git", "--template", "Missing"])
        .output()?;
    assert!(!out.status.success());
    Ok(())
}
