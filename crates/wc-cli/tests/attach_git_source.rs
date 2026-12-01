//! `wiringcraft-cli import footprint-dxf` on a part from a git library source, run as a program
//! so the cache folder can be set: the source's clone is reset on the next `lib sync`, so the
//! footprint is refused rather than written there and lost (#2081).

use std::path::Path;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn wiringcraft(dir: &Path, cache: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("WIRINGCRAFT_CACHE", cache)
        .output()
}

#[test]
fn a_footprint_for_a_part_from_a_git_source_is_refused() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let cache = tmp.path().join("cache");
    let status = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("new")
        .arg(&dir)
        .arg("--no-git")
        .status()?;
    assert!(status.success());
    let repo = tmp.path().join("parts-repo").to_string_lossy().into_owned();
    let out = wiringcraft(&dir, &cache, &["lib", "add", "shared", "git", repo.as_str()])?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    // The source's clone as `lib sync` leaves it: the part in the cache's git folder.
    let clone = cache.join("git").join("shared");
    let part = wc_core::Part {
        id: "maker.relay".into(),
        manufacturer: "Maker".into(),
        order_number: "R-1".into(),
        ..wc_core::Part::default()
    };
    let file = wc_library::write_part(&clone, &part)?;
    let before = std::fs::read(&file)?;

    // A 22.5 x 100 mm outline.
    let dxf = tmp.path().join("relay.dxf");
    std::fs::write(
        &dxf,
        "0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n\
         10\n0\n20\n0\n10\n22.5\n20\n0\n10\n22.5\n20\n100\n10\n0\n20\n100\n\
         0\nENDSEC\n0\nEOF\n",
    )?;
    let dxf = dxf.to_string_lossy().into_owned();
    let lib = clone.to_string_lossy().into_owned();
    // Found through the project's sources, and named with --lib: both refused.
    for args in [
        vec!["import", "footprint-dxf", dxf.as_str(), "--part", "maker.relay"],
        vec![
            "import",
            "footprint-dxf",
            dxf.as_str(),
            "--part",
            "maker.relay",
            "--lib",
            lib.as_str(),
        ],
    ] {
        let out = wiringcraft(&dir, &cache, &args)?;
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} was not refused");
        assert!(err.contains("git library source \"shared\""), "{err}");
        assert!(err.contains("next sync"), "{err}");
        assert_eq!(std::fs::read(&file)?, before, "{args:?} changed the clone");
    }
    Ok(())
}
