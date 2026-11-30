//! A `vcs` command in a project that is not under version control says so and how to start
//! (#1067), instead of git's own "not a git repository" or its diff usage text.

use std::path::Path;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Runs wiringcraft in `dir`, with git kept from looking above `dir`'s parent for a repository
/// (the temporary folder could be inside one).
fn run(dir: &Path, args: &[&str]) -> Result<Output, Box<dyn std::error::Error>> {
    let ceiling = dir.parent().unwrap_or(dir);
    Ok(Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .current_dir(dir)
        .env("GIT_CEILING_DIRECTORIES", ceiling)
        .args(args)
        .output()?)
}

#[test]
fn vcs_commands_without_a_repository_say_to_run_vcs_init() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let Some(dir_arg) = dir.to_str() else {
        unreachable!("temporary path is not UTF-8")
    };
    assert!(run(tmp.path(), &["new", "--no-git", dir_arg])?.status.success());
    for args in [
        &["vcs", "commit", "-m", "x"][..],
        &["vcs", "log"],
        &["vcs", "branch"],
        &["vcs", "changes"],
        &["vcs", "page-log", "1"],
    ] {
        let out = run(&dir, args)?;
        assert!(!out.status.success(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("is not under version control"), "{args:?}: {err}");
        assert!(err.contains("wiringcraft-cli vcs init"), "{args:?}: {err}");
        assert!(!err.contains("fatal:") && !err.contains("usage:"), "{args:?}: {err}");
        assert!(!dir.join(".git").exists(), "{args:?}");
    }
    // `vcs init` itself still makes the repository, and the commands work after it.
    assert!(run(&dir, &["vcs", "init"])?.status.success());
    let out = run(&dir, &["vcs", "log"])?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    Ok(())
}

#[test]
fn vcs_commands_say_when_git_cannot_be_run() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("p");
    let Some(dir_arg) = dir.to_str() else {
        unreachable!("temporary path is not UTF-8")
    };
    assert!(run(tmp.path(), &["new", "--no-git", dir_arg])?.status.success());
    // A search path with nothing on it: git cannot be started, and that is the error, not
    // "run vcs init" (the project may well have a repository).
    let empty = tmp.path().join("no-programs");
    std::fs::create_dir(&empty)?;
    let out = Command::new(env!("CARGO_BIN_EXE_wiringcraft-cli"))
        .current_dir(&dir)
        .env("PATH", &empty)
        .args(["vcs", "log"])
        .output()?;
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("cannot run git"), "{err}");
    assert!(!err.contains("vcs init"), "{err}");
    Ok(())
}

#[test]
fn the_vcs_init_hint_names_an_ordinary_folder_as_it_is() -> TestResult {
    // Portable: on Windows the temporary path's backslashes must print as they are.
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("plain project");
    std::fs::create_dir(&dir)?;
    let Some(dir_arg) = dir.to_str() else {
        unreachable!("temporary path is not UTF-8")
    };
    let out = run(tmp.path(), &["-C", dir_arg, "vcs", "log"])?;
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    let want = format!("{dir_arg} is not under version control");
    assert!(err.contains(&want), "{err}");
    Ok(())
}

/// Windows refuses line breaks, ESC and backslashes in a folder name; Linux and macOS take them.
#[cfg(unix)]
#[test]
fn the_folder_name_in_the_vcs_init_hint_is_escaped() -> TestResult {
    let tmp = tempfile::tempdir()?;
    // A newline would split the message and ESC could steer the terminal; a backslash is kept.
    let dir = tmp.path().join("a\nb\u{1b}[31mc\\d");
    std::fs::create_dir(&dir)?;
    let Some(dir_arg) = dir.to_str() else {
        unreachable!("temporary path is not UTF-8")
    };
    let out = run(tmp.path(), &["-C", dir_arg, "vcs", "log"])?;
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("is not under version control"), "{err}");
    assert!(err.contains("a\\u{a}b\\u{1b}[31mc\\d is not"), "{err}");
    assert!(!err.contains('\u{1b}'), "{err:?}");
    assert_eq!(err.trim_end().lines().count(), 1, "{err:?}");
    Ok(())
}
