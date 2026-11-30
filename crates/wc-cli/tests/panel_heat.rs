//! `wiringcraft panel heat`: how much heat the devices on a plate give off.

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
fn each_plate_adds_up_its_devices_power_loss() -> TestResult {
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
        lib.join("parts/acme.psu.json"),
        r#"{"id": "acme.psu", "manufacturer": "Acme", "order_number": "PSU", "properties": {"Power loss": "18,5 W"}}"#,
    )?;
    std::fs::write(
        lib.join("parts/acme.relay.json"),
        r#"{"id": "acme.relay", "manufacturer": "Acme", "order_number": "RELAY"}"#,
    )?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    run(&dir, &["device", "--part", "acme.psu", "--", "-T1"])?;
    run(&dir, &["device", "--part", "acme.relay", "--", "-K1"])?;
    run(&dir, &["panel", "new", "main", "--width", "600", "--height", "400"])?;
    run(&dir, &["panel", "device", "main", "-T1", "--at", "100,100"])?;
    run(&dir, &["panel", "device", "main", "-K1", "--at", "300,100"])?;

    assert_eq!(
        run(&dir, &["panel", "heat"])?,
        "main\t-T1\t18.5 W\nmain\t-K1\tno power loss\nmain\ttotal\t18.5 W (1 device(s) without a power loss)\n"
    );
    assert!(run(&dir, &["panel", "heat", "main"])?.ends_with("\ttotal\t18.5 W (1 device(s) without a power loss)\n"));
    // In a 600 x 800 x 250 mm steel enclosure (1.434 m²): 18.5 / (5.5 x 1.434) = 2.3 K.
    let out = run(&dir, &["panel", "heat", "main", "--enclosure", "600x800x250"])?;
    assert!(
        out.ends_with("main\tenclosure\t600 x 800 x 250 mm, 1.43 m², 2.3 K warmer inside\n"),
        "{out}"
    );
    let out = run(&dir, &["panel", "heat", "--enclosure", "600 X 800 X 250", "--k", "3.7"])?;
    assert!(out.ends_with(", 3.5 K warmer inside\n"), "{out}");
    // In 100 x 100 x 100 mm (0.05 m²): 67.3 K, more than 20 K; the walls give off 5.5 W of it at
    // 20 K, a fan the other 13 W: 3.1 x 13 / 20 = 2.015 m³/h, shown
    // rounded up.
    let out = run(&dir, &["panel", "heat", "--enclosure", "100x100x100"])?;
    assert!(
        out.ends_with(
            "main\tenclosure\t100 x 100 x 100 mm, 0.05 m², 67.3 K warmer inside, more than 20 K: a fan of 2.1 m³/h keeps it at 20 K\n"
        ),
        "{out}"
    );
    // Kept with the layout, it is the default; --enclosure still wins.
    assert_eq!(run(&dir, &["panel", "enclosure", "main"])?, "no enclosure set\n");
    assert_eq!(
        run(&dir, &["panel", "enclosure", "main", "600x800x250"])?,
        "600 x 800 x 250 mm\n"
    );
    assert!(run(&dir, &["panel", "heat"])?.ends_with(", 2.3 K warmer inside\n"));
    assert!(run(&dir, &["panel", "heat", "--k", "3.7"])?.ends_with(", 3.5 K warmer inside\n"));
    assert!(run(&dir, &["panel", "heat", "--enclosure", "1200x2000x500"])?.contains("1200 x 2000 x 500 mm"));
    let err = run(&dir, &["panel", "enclosure", "main", "600x-1x250"])
        .err()
        .ok_or("height -1 taken")?;
    assert!(err.to_string().contains("\"600x-1x250\": the height is -1"), "{err}");
    assert!(run(&dir, &["panel", "enclosure", "other", "600x800x250"]).is_err());
    // A hand-edited size not above 0 is left out with a warning.
    let mut p = wc_core::store::load(&dir)?;
    p.panels[0].enclosure = Some(wc_core::panel::Enclosure {
        width: 600.0,
        height: 0.0,
        depth: 250.0,
    });
    wc_core::store::save(&dir, &p)?;
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .args(["panel", "heat"])
        .output()?;
    assert!(out.status.success());
    assert!(!String::from_utf8(out.stdout)?.contains("enclosure"));
    let warned = String::from_utf8(out.stderr)?;
    assert!(
        warned.contains("panel main: its enclosure is left out: the height is 0"),
        "{warned}"
    );
    assert_eq!(
        run(&dir, &["panel", "enclosure", "main", "--clear"])?,
        "no enclosure set\n"
    );
    assert!(run(&dir, &["panel", "heat"])?.ends_with("without a power loss)\n"));
    let err = run(&dir, &["panel", "heat", "--enclosure", "600x0x250"])
        .err()
        .ok_or("height 0 taken")?;
    assert!(
        err.to_string()
            .contains("the height is 0; each size must be above 0 mm"),
        "{err}"
    );
    for bad in [
        &["--enclosure", "600x800"][..],
        &["--enclosure", "600x0x250"],
        &["--enclosure", "600x800x250", "--k", "0"],
    ] {
        let mut args = vec!["panel", "heat"];
        args.extend_from_slice(bad);
        assert!(run(&dir, &args).is_err(), "{bad:?} taken");
    }

    // A symbol without its vendored copy: terminals drawn with it cannot be counted, and the
    // command says so.
    let quiet = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .args(["panel", "heat"])
        .output()?;
    assert!(String::from_utf8(quiet.stderr)?.is_empty());
    let coil = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library/symbols/wc.coil.json");
    std::fs::create_dir_all(lib.join("symbols"))?;
    std::fs::copy(coil, lib.join("symbols/wc.coil.json"))?;
    let page = wc_core::store::load(&dir)?.pages[0].id.clone();
    run(&dir, &["place", &page, "wc.coil", "--at", "50,50", "--tag", "-K1"])?;
    std::fs::remove_file(dir.join("vendor/symbols/wc.coil.json"))?;
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .args(["panel", "heat"])
        .output()?;
    assert!(out.status.success());
    let warned = String::from_utf8(out.stderr)?;
    assert!(
        warned.contains("symbol wc.coil has no vendored copy") && warned.contains("power loss may be too low"),
        "{warned}"
    );
    // With stderr closed (its reader gone before the command starts) the warning is dropped
    // and the result still printed.
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .arg("-C")
        .arg(&dir)
        .args(["panel", "heat"])
        .stdout(std::process::Stdio::piped())
        .stderr(writer)
        .output()?;
    assert!(out.status.success(), "{:?}", out.status);
    assert!(String::from_utf8(out.stdout)?.contains("\ttotal\t18.5 W"));
    let err = run(&dir, &["panel", "heat", "other"])
        .err()
        .ok_or("unknown panel taken")?;
    assert!(err.to_string().contains("no panel \"other\""), "{err}");
    Ok(())
}

/// The plate's heat line is printed on its PDF sheet and drawn on its SVG drawing.
#[test]
fn a_layout_s_sheet_and_drawing_say_its_heat() -> TestResult {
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
        lib.join("parts/acme.psu.json"),
        r#"{"id": "acme.psu", "manufacturer": "Acme", "order_number": "PSU", "properties": {"Power loss": "18.5 W"}}"#,
    )?;
    run(&dir, &["lib", "add", "mine", "folder", lib.to_str().ok_or("path")?])?;
    run(&dir, &["device", "--part", "acme.psu", "--", "-T1"])?;
    run(&dir, &["panel", "new", "main", "--width", "600", "--height", "400"])?;
    run(&dir, &["panel", "device", "main", "-T1", "--at", "100,100"])?;
    run(&dir, &["panel", "enclosure", "main", "100x100x100"])?;
    let note = "18.5 W power loss  ·  +67.3 K inside its 100 x 100 x 100 mm enclosure, over 20 K: fan 2.1 m³/h";

    // The PDF writes it with the font's WinAnsi codes, as hex.
    let pdf = tmp.path().join("out.pdf");
    run(&dir, &["pdf", pdf.to_str().ok_or("path")?])?;
    let hex: String = note
        .chars()
        .map(|c| match c {
            '·' => "B7".to_owned(),
            '³' => "B3".to_owned(),
            c => format!("{:02X}", c as u32),
        })
        .collect();
    let bytes = std::fs::read(&pdf)?;
    assert!(
        String::from_utf8_lossy(&bytes).contains(&format!("<{hex}> Tj")),
        "the PDF sheet lacks the heat line"
    );

    let out = tmp.path().join("drawings");
    run(&dir, &["drawing", out.to_str().ok_or("path")?, "--format", "svg"])?;
    let svg = std::fs::read_to_string(out.join("panel-main.svg"))?;
    assert!(svg.contains(note), "the SVG drawing lacks the heat line");
    Ok(())
}
