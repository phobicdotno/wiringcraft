use super::*;

fn io(e: std::io::Error) -> Error {
    Error::Core(wc_core::Error::io("tmp", e))
}

fn io_msg(message: String) -> Error {
    Error::Source {
        name: "test".into(),
        message,
    }
}

fn src(name: &str, kind: &str, location: &str, reference: Option<&str>) -> LibrarySource {
    LibrarySource {
        name: name.into(),
        kind: kind.into(),
        location: location.into(),
        reference: reference.map(str::to_owned),
    }
}

/// Runs git in `dir` with a fixed identity, so tests do not depend on the user's git config.
fn run_git(dir: &Path, args: &[&str]) -> Result<()> {
    let mut all = vec![
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "tag.gpgsign=false",
    ];
    all.extend_from_slice(args);
    git(&all, Some(dir), "test")
}

fn commit_file(repo: &Path, text: &str) -> Result<()> {
    std::fs::write(repo.join("lib.txt"), text).map_err(io)?;
    run_git(repo, &["add", "lib.txt"])?;
    run_git(repo, &["commit", "-q", "-m", text])
}

/// One source synced through [`sync_all`], as the project's sync does it.
fn sync_one(project_dir: &Path, s: &LibrarySource) -> Result<String> {
    let mut outcomes = sync_all(project_dir, std::slice::from_ref(s))?;
    assert_eq!(outcomes.len(), 1);
    outcomes.pop().unwrap_or_else(|| unreachable!())
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(io)
}

fn source_message(r: Result<impl std::fmt::Debug>) -> (String, String) {
    match r {
        Err(Error::Source { name, message }) => (name, message),
        other => unreachable!("expected a source error, got {other:?}"),
    }
}

#[test]
fn unknown_kind_is_an_error_naming_the_kind() {
    let s = src("odd", "ftp", "somewhere", None);
    let (name, message) = source_message(Source::resolve(Path::new("."), &s));
    assert_eq!(name, "odd");
    assert!(message.contains("\"ftp\""), "{message}");
    let (name, message) = source_message(sync_one(Path::new("."), &s));
    assert_eq!(name, "odd");
    assert!(message.contains("\"ftp\""), "{message}");
}

#[test]
fn missing_folder_is_reported_as_not_reachable() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let s = src("gone", "folder", "no-such-folder", None);
    let msg = sync_one(tmp.path(), &s)?;
    assert!(msg.starts_with("gone: folder "), "{msg}");
    assert!(msg.ends_with(" is not reachable"), "{msg}");
    assert!(msg.contains("no-such-folder"), "{msg}");

    std::fs::create_dir(tmp.path().join("here")).map_err(io)?;
    let msg = sync_one(tmp.path(), &src("here", "folder", "here", None))?;
    assert!(!msg.contains("not reachable"), "{msg}");
    Ok(())
}

#[test]
fn git_source_with_an_invalid_name_is_rejected() {
    for bad in ["../escape", ".hidden", "a/b", ""] {
        let s = src(bad, "git", "/nowhere", None);
        let (name, message) = source_message(Source::resolve(Path::new("."), &s));
        assert_eq!(name, bad);
        assert!(message.contains("must be"), "{message}");
        let (_, message) = source_message(sync_one(Path::new("."), &s));
        assert!(message.contains("must be"), "{message}");
    }
}

#[test]
fn cache_root_order() {
    let os = |s: &str| Some(OsString::from(s));
    assert_eq!(
        cache_root_from(os("/c/wc"), os("/c/xdg"), os("/c/home")),
        Some(PathBuf::from("/c/wc"))
    );
    assert_eq!(
        cache_root_from(None, os("/c/xdg"), os("/c/home")),
        Some(PathBuf::from("/c/xdg/wiringcraft"))
    );
    assert_eq!(
        cache_root_from(None, None, os("/c/home")),
        Some(PathBuf::from("/c/home/.cache/wiringcraft"))
    );
    assert_eq!(cache_root_from(None, None, None), None);
}

#[test]
fn git_source_clones_then_updates() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let upstream = tmp.path().join("upstream");
    let cache = tmp.path().join("cache");
    std::fs::create_dir(&upstream).map_err(io)?;

    // main is one commit ahead of the v1 tag, so a pinned clone differs from a default one.
    run_git(&upstream, &["init", "-q", "-b", "main"])?;
    commit_file(&upstream, "v1")?;
    run_git(&upstream, &["tag", "v1"])?;
    commit_file(&upstream, "v2")?;

    let loc = upstream.to_string_lossy().into_owned();
    let latest = src("latest", "git", &loc, None);
    let pinned = src("pinned", "git", &loc, Some("v1"));
    let proj = tmp.path();
    let sync = |s: &LibrarySource| sync_one_in(proj, s, Some(&cache));

    // Resolving a git source points at its folder in the cache.
    assert_eq!(
        Source::resolve_in(proj, &latest, Some(&cache))?.root,
        cache.join("git").join("latest")
    );

    // First sync clones: without a reference it takes the default branch, with one that tag.
    assert_eq!(sync(&latest)?, format!("latest: cloned {loc}"));
    assert_eq!(sync(&pinned)?, format!("pinned: cloned {loc}"));
    assert_eq!(read(&cache.join("git/latest/lib.txt"))?, "v2");
    assert_eq!(read(&cache.join("git/pinned/lib.txt"))?, "v1");

    // A new upstream commit: the next sync fetches and resets; the pinned source stays on v1.
    commit_file(&upstream, "v3")?;
    assert_eq!(sync(&latest)?, format!("latest: updated from {loc}"));
    assert_eq!(sync(&pinned)?, format!("pinned: updated from {loc}"));
    assert_eq!(read(&cache.join("git/latest/lib.txt"))?, "v3");
    assert_eq!(read(&cache.join("git/pinned/lib.txt"))?, "v1");
    Ok(())
}

#[test]
fn a_git_sync_is_refused_while_another_sync_of_the_source_holds_its_lock() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let upstream = tmp.path().join("upstream");
    let cache = tmp.path().join("cache");
    std::fs::create_dir(&upstream).map_err(io)?;
    run_git(&upstream, &["init", "-q", "-b", "main"])?;
    commit_file(&upstream, "v1")?;
    let loc = upstream.to_string_lossy().into_owned();
    let shop = src("shop", "git", &loc, None);

    // Another sync (the app's or `lib sync`'s, here this test) holds the source's lock: the
    // sync is refused with a message saying why, and nothing is cloned.
    let held = lock_git_cache("shop", Some(&cache))?;
    let (name, message) = source_message(sync_one_in(tmp.path(), &shop, Some(&cache)));
    assert_eq!(name, "shop");
    assert!(message.contains("another sync of this source is running"), "{message}");
    assert!(!cache.join("git/shop").exists());
    // Another source is not held up by it.
    let other = src("other", "git", &loc, None);
    assert_eq!(
        sync_one_in(tmp.path(), &other, Some(&cache))?,
        format!("other: cloned {loc}")
    );

    // Once that sync is done, the source syncs, and lets go of the lock again when done.
    drop(held);
    let first = sync_one_in(tmp.path(), &shop, Some(&cache)).map_err(|e| format!("{e:?}"));
    assert_eq!(first, Ok(format!("shop: cloned {loc}")));
    let again = sync_one_in(tmp.path(), &shop, Some(&cache)).map_err(|e| format!("{e:?}"));
    assert_eq!(again, Ok(format!("shop: updated from {loc}")));
    Ok(())
}

#[test]
fn git_source_follows_a_changed_location() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let cache = tmp.path().join("cache");
    let (old, new) = (tmp.path().join("old"), tmp.path().join("new"));
    for (repo, text) in [(&old, "old"), (&new, "new")] {
        std::fs::create_dir(repo).map_err(io)?;
        run_git(repo, &["init", "-q", "-b", "main"])?;
        commit_file(repo, text)?;
    }
    let sync = |loc: &Path| {
        sync_one_in(
            tmp.path(),
            &src("lib", "git", &loc.to_string_lossy(), None),
            Some(&cache),
        )
    };

    sync(&old)?;
    assert_eq!(read(&cache.join("git/lib/lib.txt"))?, "old");
    // The user points the source at another repository: the next sync takes that one.
    assert_eq!(sync(&new)?, format!("lib: updated from {}", new.display()));
    assert_eq!(read(&cache.join("git/lib/lib.txt"))?, "new");
    Ok(())
}

#[test]
fn a_failing_source_does_not_stop_the_ones_after_it() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let cache = tmp.path().join("cache");
    let upstream = tmp.path().join("upstream");
    std::fs::create_dir(&upstream).map_err(io)?;
    run_git(&upstream, &["init", "-q", "-b", "main"])?;
    commit_file(&upstream, "v1")?;
    let loc = upstream.to_string_lossy().into_owned();
    let missing = tmp.path().join("no-such-repo").to_string_lossy().into_owned();
    let sources = [
        src("gone", "git", &missing, None),
        src("odd", "ftp", "somewhere", None),
        src("good", "git", &loc, None),
    ];

    let outcomes = sync_all_in(tmp.path(), &sources, Some(&cache))?;
    assert_eq!(outcomes.len(), 3);
    let mut outcomes = outcomes.into_iter();
    let (name, _) = source_message(outcomes.next().unwrap_or_else(|| unreachable!()));
    assert_eq!(name, "gone");
    let (name, message) = source_message(outcomes.next().unwrap_or_else(|| unreachable!()));
    assert_eq!(name, "odd");
    assert!(message.contains("\"ftp\""), "{message}");
    // The source after the failing ones is still cloned.
    assert_eq!(
        outcomes.next().unwrap_or_else(|| unreachable!())?,
        format!("good: cloned {loc}")
    );
    assert_eq!(read(&cache.join("git/good/lib.txt"))?, "v1");
    Ok(())
}

#[test]
fn two_sources_with_one_name_are_refused_before_anything_is_synced() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let cache = tmp.path().join("cache");
    let upstream = tmp.path().join("upstream");
    std::fs::create_dir(&upstream).map_err(io)?;
    run_git(&upstream, &["init", "-q", "-b", "main"])?;
    commit_file(&upstream, "v1")?;
    let loc = upstream.to_string_lossy().into_owned();
    // The names differ only in case: on Windows and macOS they would share one cache folder.
    let sources = [src("lib", "git", &loc, None), src("Lib", "git", &loc, None)];

    let (name, message) = source_message(sync_all_in(tmp.path(), &sources, Some(&cache)));
    assert_eq!(name, "Lib");
    assert!(message.contains("two library sources"), "{message}");
    assert!(!cache.join("git").exists(), "nothing was synced");
    Ok(())
}

#[test]
fn redact_location_hides_the_user_and_password_of_a_url() {
    assert_eq!(
        redact_location("https://user:token@example.com/lib.git"),
        "https://***@example.com/lib.git"
    );
    assert_eq!(redact_location("https://token@example.com"), "https://***@example.com");
    // An @ after the host is part of the path, not a user name.
    assert_eq!(
        redact_location("https://example.com/a@b/lib.git"),
        "https://example.com/a@b/lib.git"
    );
    assert_eq!(redact_location("git@example.com:lib.git"), "git@example.com:lib.git");
    assert_eq!(redact_location("../lib"), "../lib");
}

#[test]
fn redact_location_hides_the_query_and_fragment_of_a_url() {
    assert_eq!(
        redact_location("https://u:p@host/path?token=x#f"),
        "https://***@host/path?***"
    );
    assert_eq!(redact_location("https://host/path?token=x"), "https://host/path?***");
    assert_eq!(redact_location("https://host/path#f"), "https://host/path#***");
    assert_eq!(redact_location("https://u@host?token=x"), "https://***@host?***");
}

#[test]
fn git_error_text_is_redacted_in_every_form_of_the_url() {
    let location = "https://u:p@host/lib.git?token=x";
    let shown = "https://***@host/lib.git?***";
    for printed in [location, "https://host/lib.git?token=x", "host/lib.git?token=x"] {
        let text = redact_text(&format!("fatal: unable to access '{printed}': refused"), location);
        assert_eq!(text, format!("fatal: unable to access '{shown}': refused"));
    }
}

#[test]
fn git_credential_prompts_do_not_show_the_user_name_or_password() {
    let location = "https://user:pw@host/lib.git";
    for printed in ["https://user:pw@host", "https://user@host", "user:pw@host"] {
        let text = redact_text(
            &format!("fatal: could not read Password for '{printed}': terminal prompts disabled"),
            location,
        );
        assert!(!text.contains("user") && !text.contains("pw"), "{text}");
        assert!(text.contains("***@host"), "{text}");
    }
}

#[test]
fn credentials_with_a_star_are_redacted_too() {
    let location = "https://a*b:c*d@host/lib.git";
    for printed in ["https://a*b:c*d@host", "https://a*b@host", "a*b:c*d@host"] {
        let text = redact_text(&format!("fatal: could not read Password for '{printed}'"), location);
        assert!(!text.contains("a*b") && !text.contains("c*d"), "{text}");
        assert!(
            text.contains("'https://***@host'") || text.contains("'***@host'"),
            "{text}"
        );
    }
}

#[test]
fn percent_encoded_credentials_are_redacted_too() {
    let location = "https://tok*x:p*w@host/lib.git";
    for printed in [
        "https://tok%2Ax@host",
        "https://tok%2ax@host",
        "https://tok%2Ax:p%2Aw@host",
    ] {
        let text = redact_text(&format!("fatal: could not read Password for '{printed}'"), location);
        assert_eq!(text, "fatal: could not read Password for 'https://***@host'");
    }
    // A location that is already encoded is found in its decoded form too.
    let text = redact_text("fatal: for 'https://tok*x@host'", "https://tok%2Ax:p%2Aw@host/lib.git");
    assert_eq!(text, "fatal: for 'https://***@host'");
}

#[test]
fn credentials_git_normalized_are_redacted_too() {
    let location = "https://tok%2Ax*@host/lib.git";
    let text = redact_text("fatal: could not read Password for 'https://tok%2Ax%2A@host'", location);
    assert_eq!(text, "fatal: could not read Password for 'https://***@host'");
    // Without a scheme, the normalized form is found by itself.
    let text = redact_text("for tok%2Ax%2A@host", location);
    assert_eq!(text, "for ***@host");
}

#[test]
fn every_url_in_the_text_has_its_user_name_and_password_hidden() {
    let text = redact_text(
        "fatal: from 'https://a:b@host/lib.git' via \"http://other:secret@proxy:8080\" and ssh://git@host",
        "https://a:b@host/lib.git",
    );
    assert_eq!(
        text,
        "fatal: from 'https://***@host/lib.git' via \"http://***@proxy:8080\" and ssh://***@host"
    );
    // An @ after the host is part of the path and is left alone.
    assert_eq!(mask_url_userinfo("see https://host/a@b"), "see https://host/a@b");
}

// A file URL with a host needs a Unix path after it.
#[cfg(unix)]
#[test]
fn sync_messages_do_not_show_a_password_in_the_location() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let cache = tmp.path().join("cache");
    let upstream = tmp.path().join("upstream");
    std::fs::create_dir(&upstream).map_err(io)?;
    run_git(&upstream, &["init", "-q", "-b", "main"])?;
    commit_file(&upstream, "v1")?;
    let path = upstream.to_string_lossy();
    let url = format!("file://user:secret@localhost{path}");
    let shown = format!("file://***@localhost{path}");
    let missing = format!("file://user:secret@localhost{path}-gone");

    let sync = |s: &LibrarySource| sync_one_in(tmp.path(), s, Some(&cache));
    assert_eq!(sync(&src("lib", "git", &url, None))?, format!("lib: cloned {shown}"));
    assert_eq!(
        sync(&src("lib", "git", &url, None))?,
        format!("lib: updated from {shown}")
    );
    let (_, message) = source_message(sync(&src("gone", "git", &missing, None)));
    assert!(!message.contains("secret"), "{message}");
    Ok(())
}

#[test]
fn list_gives_the_sorted_json_ids_of_one_kind() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let parts = tmp.path().join("parts");
    let symbols = tmp.path().join("symbols");
    std::fs::create_dir(&parts).map_err(io)?;
    std::fs::create_dir(&symbols).map_err(io)?;
    for name in ["relay.json", "button.json", "notes.txt", "fuse.json.bak"] {
        std::fs::write(parts.join(name), "{}").map_err(io)?;
    }
    std::fs::write(symbols.join("lamp.json"), "{}").map_err(io)?;
    let s = Source {
        name: "lib".into(),
        root: tmp.path().to_path_buf(),
    };
    assert_eq!(s.list(ItemKind::Part), ["button", "relay"]);
    assert_eq!(s.list(ItemKind::Symbol), ["lamp"]);
    Ok(())
}

#[test]
fn list_of_a_missing_folder_is_empty() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let s = Source {
        name: "gone".into(),
        root: tmp.path().join("no-such-folder"),
    };
    assert!(s.list(ItemKind::Part).is_empty());
    // A source folder without the kind's folder lists nothing either.
    let s = Source {
        name: "bare".into(),
        root: tmp.path().to_path_buf(),
    };
    assert!(s.list(ItemKind::Symbol).is_empty());
    Ok(())
}

#[test]
fn folder_location_is_taken_from_the_project_unless_absolute() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let proj = tmp.path().join("proj");
    let rel = Source::resolve(&proj, &src("rel", "folder", "../shared", None))?;
    assert_eq!(
        rel,
        Source {
            name: "rel".into(),
            root: proj.join("../shared"),
        }
    );
    let abs_dir = tmp.path().join("abs");
    let abs = Source::resolve(&proj, &src("abs", "folder", &abs_dir.to_string_lossy(), None))?;
    assert_eq!(abs.root, abs_dir);
    Ok(())
}

#[test]
fn git_source_without_a_cache_folder_is_an_error() {
    let s = src("lib", "git", "/nowhere", None);
    let (name, message) = source_message(Source::resolve_in(Path::new("."), &s, None));
    assert_eq!(name, "lib");
    assert!(message.contains("WIRINGCRAFT_CACHE"), "{message}");
    let (_, message) = source_message(sync_one_in(Path::new("."), &s, None));
    assert!(message.contains("WIRINGCRAFT_CACHE"), "{message}");
}

#[test]
fn percent_decode_leaves_what_it_cannot_decode() {
    assert_eq!(percent_decode("a%2Ab%2a"), "a*b*");
    // Not hex, cut short, or at the very end: kept as it is.
    assert_eq!(percent_decode("%zz%4"), "%zz%4");
    assert_eq!(percent_decode("x%"), "x%");
    // A byte that is not UTF-8 by itself: the whole text is kept.
    assert_eq!(percent_decode("a%FFb"), "a%FFb");
    // Multi-byte UTF-8 is decoded.
    assert_eq!(percent_decode("%C3%A9"), "\u{e9}");
}

#[test]
fn percent_encode_and_normalize_differ_only_on_existing_escapes() {
    assert_eq!(percent_encode("a-._~Z9", true), "a-._~Z9");
    assert_eq!(percent_encode("a b*", true), "a%20b%2A");
    assert_eq!(percent_encode("a b*", false), "a%20b%2a");
    // An existing escape is encoded again by percent_encode, kept by percent_normalize.
    assert_eq!(percent_encode("%2a", true), "%252a");
    assert_eq!(percent_normalize("%2a*"), "%2a%2A");
    // A % that does not start a valid escape is encoded.
    assert_eq!(percent_normalize("%zz%4"), "%25zz%254");
    assert_eq!(percent_normalize("\u{e9}"), "%C3%A9");
}

#[test]
fn mask_before_at_takes_the_longest_secret_and_skips_empty_ones() {
    let secrets = ["ab".to_owned(), "abc".to_owned(), String::new()];
    assert_eq!(mask_before_at("abc@h ab@h", &secrets), "***@h ***@h");
    // A secret not followed by @ is left alone, and an empty secret hides nothing.
    assert_eq!(mask_before_at("abc h @x", &secrets), "abc h @x");
    assert_eq!(mask_before_at("caf\u{e9} ab@", &secrets), "caf\u{e9} ***@");
}

#[test]
fn credential_forms_of_a_user_name_alone() {
    let forms = credential_forms("t*k");
    assert_eq!(forms, ["t*k", "t%2Ak", "t%2ak", "t*k", "t%2Ak"]);
    // With a password, the user name alone follows the user:password forms.
    let forms = credential_forms("u:p*");
    assert_eq!(forms.len(), 10);
    assert_eq!(forms.first().map(String::as_str), Some("u:p*"));
    assert!(forms.iter().skip(5).all(|f| f == "u"), "{forms:?}");
}

#[test]
fn a_path_in_a_git_sources_clone_names_that_source() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(io)?;
    let cache = tmp.path().join("cache");
    let part = cache
        .join("git")
        .join("vendor-lib")
        .join("parts")
        .join("maker.relay.json");
    std::fs::create_dir_all(part.parent().unwrap_or(tmp.path())).map_err(io)?;
    std::fs::write(&part, "{}").map_err(io)?;
    assert_eq!(
        git_cache_source_in(&part, Some(&cache)).map_err(io_msg)?.as_deref(),
        Some("vendor-lib")
    );
    // The clone's folder itself, and a path reached through `..`, name it too.
    let clone = cache.join("git").join("vendor-lib");
    assert_eq!(
        git_cache_source_in(&clone, Some(&cache)).map_err(io_msg)?.as_deref(),
        Some("vendor-lib")
    );
    let around = clone.join("parts").join("..").join("parts").join("maker.relay.json");
    assert_eq!(
        git_cache_source_in(&around, Some(&cache)).map_err(io_msg)?.as_deref(),
        Some("vendor-lib")
    );
    // A folder source, the cache's own `git` folder, a missing file and no cache name none.
    let folder = tmp.path().join("lib").join("parts");
    std::fs::create_dir_all(&folder).map_err(io)?;
    assert_eq!(git_cache_source_in(&folder, Some(&cache)), Ok(None));
    assert_eq!(git_cache_source_in(&cache.join("git"), Some(&cache)), Ok(None));
    assert_eq!(
        git_cache_source_in(&clone.join("parts").join("gone.json"), Some(&cache)),
        Ok(None)
    );
    assert_eq!(git_cache_source_in(&part, None), Ok(None));
    // No cache folder made yet: no clone either.
    assert_eq!(
        git_cache_source_in(&folder, Some(&tmp.path().join("no-cache"))),
        Ok(None)
    );
    Ok(())
}
