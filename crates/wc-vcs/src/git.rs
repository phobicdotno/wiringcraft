use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Error, Result};

/// Lines written to `.gitattributes` in a new project: line endings fixed so Windows and Linux
/// users produce identical files.
const GITATTRIBUTES: &str = "\
# WiringCraft project files are text with LF line endings everywhere.
*.json text eol=lf
*.toml text eol=lf
library.lock text eol=lf
*.pdf binary
";

const GITIGNORE: &str = "\
# WiringCraft temporary and generated files
*.tmp
/export/
/.wiringcraft.lock
";

/// The variable every git command this crate runs gets, naming the project folder it runs
/// for. A wiringcraft command that git starts in turn (from a hook) on the same project sees
/// that the command which started git already holds the project, and does not wait for it.
pub const PARENT_PROJECT_ENV: &str = "WIRINGCRAFT_GIT_PARENT_PROJECT";

/// The file in a project folder that wiringcraft commands lock so they take turns on the
/// project. Never part of the project's history: new projects' `.gitignore` lists it, and
/// [`Git::exclude_locally`] keeps it out of repositories whose `.gitignore` does not.
pub const LOCK_FILE: &str = ".wiringcraft.lock";

/// Put before a branch name or revision the user gave, so git takes one that starts with `-`
/// (`--detach`, `--output=file`) as a name it then refuses, never as an option.
const END_OF_OPTIONS: &str = "--end-of-options";

/// Where [`Git::exclude_locally`] writes the new exclude list before renaming it over `at`:
/// beside it, named after this process so two processes never write the same file.
pub(crate) fn exclude_scratch(at: &Path) -> PathBuf {
    let mut name = at.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.new", std::process::id()));
    at.with_file_name(name)
}

/// A path from git's `-z` output as the OS string it names, to hand back to git: its bytes
/// as they are on Unix, where a file name may hold any bytes. Elsewhere names are Unicode and
/// git prints them as UTF-8, so they are read as text.
fn os_path(bytes: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(bytes.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// A path from git's `-z` output as text: as it is when it is UTF-8. A name that is not (a
/// Unix file name may hold any bytes) comes back in git's own quoted form, `"`, the name with
/// `"` and `\` escaped and each byte that is not UTF-8 as a `\` and three octal digits, then
/// `"` (`"pages/\377.page.json"`). Two names that differ in such a byte so stay two entries,
/// where reading them lossily would give both the same text. The quoted form names no file:
/// such an entry can be listed, not opened. A UTF-8 name made of exactly that quoted text (a file
/// literally named `"a\377.txt"` beside `a\xff.txt`) reads the same; telling those two apart
/// needs the paths kept as bytes, as [`os_path`] keeps the ones handed back to git (#1223).
pub(crate) fn path_text(bytes: &[u8]) -> String {
    use std::fmt::Write;
    // A UTF-8 name is always its own text, so it can be opened and handed back to git.
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let mut out = String::from("\"");
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c => out.push(c),
            }
        }
        for b in chunk.invalid() {
            let _ = write!(out, "\\{b:03o}");
        }
    }
    out.push('"');
    out
}

/// A project folder's git repository.
#[derive(Debug, Clone)]
pub struct Git {
    pub dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// Nothing to do: already contains the other branch.
    UpToDate,
    /// Merged and committed.
    Merged,
    /// Stopped with conflicts in these files; resolve, then [`Git::commit`], or [`Git::abort_merge`].
    Conflicts(Vec<String>),
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// [`Git::run`] that stops git and returns [`Error::Cancelled`] once `cancel` is set,
    /// checked a few times a second while it runs (a clone from a slow server, say).
    pub(crate) fn run_until(&self, args: &[&str], cancel: &std::sync::atomic::AtomicBool) -> Result<String> {
        use std::io::Read;
        use std::process::Stdio;
        use std::sync::atomic::Ordering;
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&self.dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(PARENT_PROJECT_ENV, self.full_dir())
            // This project's repository, whatever a caller (a git hook) points git at.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(Error::Spawn)?;
        // Read both streams as they come, so a full pipe never holds git up.
        // Bytes, read to the end even when they are not UTF-8, as [`Git::run`] does.
        let read = |s: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || -> std::io::Result<String> {
                let mut bytes = Vec::new();
                if let Some(mut s) = s {
                    s.read_to_end(&mut bytes)?;
                }
                Ok(String::from_utf8_lossy(&bytes).into_owned())
            })
        };
        let out = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
        let err = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
        let status = loop {
            if let Some(status) = child.try_wait().map_err(Error::Spawn)? {
                break status;
            }
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        };
        let joined = |t: std::thread::JoinHandle<std::io::Result<String>>| {
            t.join()
                .unwrap_or_else(|_| Err(std::io::Error::other("the reader stopped")))
                .map_err(Error::Spawn)
        };
        let out = joined(out)?;
        let err = joined(err)?;
        if status.success() {
            Ok(out)
        } else {
            let mut message = err.trim().to_owned();
            if message.is_empty() {
                message = out.trim().to_owned();
            }
            Err(Error::Git {
                args: args.join(" "),
                message,
            })
        }
    }

    pub(crate) fn run(&self, args: &[&str]) -> Result<String> {
        self.run_bytes(args)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// [`Git::run`] for `-z` output that lists paths: its NUL-ended fields, each read with
    /// [`path_text`], so a name that is not UTF-8 never comes back as another name's text.
    pub(crate) fn run_paths(&self, args: &[&str]) -> Result<Vec<String>> {
        Ok(self
            .run_bytes(args)?
            .split(|&b| b == 0)
            .filter(|field| !field.is_empty())
            .map(path_text)
            .collect())
    }

    /// [`Git::run`] with git's output as the bytes it printed. The arguments are OS strings,
    /// so a path read back from git as bytes ([`os_path`]) is handed to it byte for byte.
    fn run_bytes<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<Vec<u8>> {
        self.run_bytes_env(args, &[])
    }

    /// [`Git::run_bytes`] with these extra variables set for git.
    fn run_bytes_env<S: AsRef<OsStr>>(&self, args: &[S], envs: &[(&str, &str)]) -> Result<Vec<u8>> {
        let out = Command::new("git")
            .args(args)
            .envs(envs.iter().copied())
            .current_dir(&self.dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(PARENT_PROJECT_ENV, self.full_dir())
            // This project's repository, whatever a caller (a git hook) points git at.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .map_err(Error::Spawn)?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            let mut message = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            if message.is_empty() {
                message = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            }
            Err(Error::Git {
                args: args
                    .iter()
                    .map(|a| a.as_ref().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
                message,
            })
        }
    }

    /// The project folder as an absolute path, for [`PARENT_PROJECT_ENV`]: git runs hooks from
    /// the work tree, where a relative path would point somewhere else. As given when it
    /// cannot be resolved (git then fails on the folder itself and says why).
    fn full_dir(&self) -> PathBuf {
        std::fs::canonicalize(&self.dir).unwrap_or_else(|_| self.dir.clone())
    }

    /// Keep `name` (a file at the top of the work tree) out of this repository's history
    /// without changing a tracked file: listed in git's own exclude list (`info/exclude`, as
    /// `git rev-parse --git-path` names it, so a linked work tree uses the shared one). Nothing
    /// changes when it is listed already; the list's other lines are kept byte for byte.
    pub fn exclude_locally(&self, name: &str) -> Result<()> {
        let at = self.run(&["rev-parse", "--git-path", "info/exclude"])?;
        let at = self.dir.join(at.trim_end_matches(['\r', '\n']));
        let io = |source: std::io::Error| Error::Io {
            path: at.display().to_string(),
            source,
        };
        let mut bytes = match std::fs::read(&at) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(io(e)),
        };
        let line = format!("/{name}");
        if bytes.split(|b| *b == b'\n').any(|l| l.trim_ascii() == line.as_bytes()) {
            return Ok(());
        }
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        // Written whole to a file beside it, then renamed over it: a failed write leaves the
        // list as it was, and a command reading it meanwhile never sees it cut short.
        let new = exclude_scratch(&at);
        if let Err(err) = std::fs::write(&new, bytes) {
            let _ = std::fs::remove_file(&new);
            return Err(io(err));
        }
        std::fs::rename(&new, &at).map_err(|err| {
            let _ = std::fs::remove_file(&new);
            io(err)
        })
    }

    pub fn is_repo(&self) -> bool {
        self.dir.join(".git").exists()
    }

    /// Whether git can keep versions here: the project folder is in a work tree, its own
    /// repository's or that of a larger one it sits in. `false` only when git ran and found
    /// none; a folder that is not there, git that cannot be started, or any other refusal of
    /// git's is an error with its reason.
    pub fn in_work_tree(&self) -> Result<bool> {
        // Checked first: git started in a missing folder fails like git that is not installed.
        std::fs::metadata(&self.dir).map_err(|source| Error::Io {
            path: self.dir.display().to_string(),
            source,
        })?;
        // Git's own words, untranslated, so its "not a git repository" is recognised. A `.git`
        // file pointing nowhere is no repository either: older git says "not a git
        // repository" for it, newer git "gitfile does not point to a valid repository".
        match self.run_bytes_env(
            &["rev-parse", "--is-inside-work-tree"],
            &[("LC_ALL", "C"), ("LANGUAGE", "C")],
        ) {
            Ok(out) => Ok(String::from_utf8_lossy(&out).trim() == "true"),
            Err(Error::Git { message, .. })
                if message.contains("not a git repository")
                    || message.contains("gitfile does not point to a valid repository") =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Make the project folder a repository (no-op when it is one) and record a first version.
    pub fn init(&self) -> Result<()> {
        if !self.is_repo() {
            self.run(&["init", "-q", "-b", "main"])?;
        }
        // Before the first commit, so a lock file there already is not recorded in it.
        self.exclude_locally(LOCK_FILE)?;
        for (name, content) in [(".gitattributes", GITATTRIBUTES), (".gitignore", GITIGNORE)] {
            let p: &Path = &self.dir.join(name);
            if !p.exists() {
                wc_core::store::write_if_changed(p, content)?;
            }
        }
        if self.head().is_none() {
            self.commit("New project")?;
        }
        Ok(())
    }

    /// The current commit, if any.
    pub fn head(&self) -> Option<String> {
        self.run(&["rev-parse", "--verify", "-q", "HEAD"])
            .ok()
            .map(|s| s.trim().to_owned())
    }

    /// Record every change in the folder. Returns the new commit, or `None` when nothing changed.
    pub fn commit(&self, message: &str) -> Result<Option<String>> {
        self.commit_inner(message, None, None)
    }

    /// Like [`Git::commit`], but recorded as written by `author` (`Name <email>`), for example
    /// another participant of a shared session. The committer stays the local user.
    pub fn commit_as(&self, message: &str, author: &str) -> Result<Option<String>> {
        self.commit_inner(message, Some(author), None)
    }

    /// Like [`Git::commit_as`], but records only the changes under `paths` (files or folders,
    /// relative to the project folder; ones that do not exist are fine). Every other change in
    /// the folder, staged or not, stays as it is for a later commit. Returns `None` when nothing
    /// under `paths` changed.
    ///
    /// While a merge is being finished, a commit cannot leave anything out, so it records every
    /// change like [`Git::commit_as`].
    pub fn commit_paths_as(&self, message: &str, author: &str, paths: &[&str]) -> Result<Option<String>> {
        if self.git_path("MERGE_HEAD")?.exists() {
            return self.commit_as(message, author);
        }
        let changed = self.changed_under(paths)?;
        if changed.commit.is_empty() {
            return Ok(None);
        }
        self.commit_inner(message, Some(author), Some(&changed))
    }

    /// The paths with a change (staged, unstaged or untracked) under `paths`, as git names them.
    /// Renames are not paired up, so a moved file is its removal and its addition.
    fn changed_under(&self, paths: &[&str]) -> Result<Changed> {
        if paths.is_empty() {
            return Ok(Changed::default());
        }
        let mut args = vec![
            "--literal-pathspecs",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
        ];
        args.extend(paths);
        // Bytes, not text: these paths go back to git, so a name that is not UTF-8 must stay
        // the name it is (#1223).
        let out = self.run_bytes(&args)?;
        let mut changed = Changed::default();
        for entry in out.split(|&b| b == 0) {
            let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else {
                continue;
            };
            if path.is_empty() {
                continue;
            }
            changed.commit.push(os_path(path));
            // A removal staged already (`git rm`) is in neither the index nor the folder, so
            // `git add` would not find it; the commit takes it as it is staged.
            if code != b"D " {
                changed.add.push(os_path(path));
            }
        }
        changed.commit.sort();
        changed.commit.dedup();
        changed.add.sort();
        changed.add.dedup();
        Ok(changed)
    }

    /// Commit every change (`only` is `None`), or only the changes in `only`
    /// ([`Git::changed_under`], with at least one path to commit).
    fn commit_inner(&self, message: &str, author: Option<&str>, only: Option<&Changed>) -> Result<Option<String>> {
        // What was staged before, so a failed commit can put the index back as it was. This can
        // fail (an unmerged index while resolving a merge has no tree); the commit still goes on,
        // and the reason is kept for the error if the commit then fails.
        let index_before = self.run(&["write-tree"]).map(|t| t.trim().to_owned());
        self.refuse_unresolved_markers()?;
        match only {
            None => {
                self.run(&["add", "-A"])?;
                let staged = self.run(&["status", "--porcelain"])?;
                let merging = self.git_path("MERGE_HEAD")?.exists();
                if staged.trim().is_empty() && !merging && self.head().is_some() {
                    return Ok(None);
                }
            }
            Some(changed) => {
                if !changed.add.is_empty() {
                    let mut add: Vec<&OsStr> = ["--literal-pathspecs", "add", "-A", "--"]
                        .into_iter()
                        .map(OsStr::new)
                        .collect();
                    add.extend(changed.add.iter().map(OsString::as_os_str));
                    self.run_bytes(&add)?;
                }
            }
        }
        // What staging left to record under the paths, against the last commit: a file added
        // and removed again is gone, and one changed back to its committed content has nothing
        // left. Nothing left is no commit.
        let selected = match only {
            None => None,
            Some(changed) => {
                let head = self.head();
                let mut diff: Vec<&OsStr> = [
                    "--literal-pathspecs",
                    "diff",
                    "--cached",
                    "--name-only",
                    "--no-renames",
                    "-z",
                ]
                .into_iter()
                .map(OsStr::new)
                .collect();
                if let Some(h) = &head {
                    diff.push(OsStr::new(h));
                }
                diff.push(OsStr::new("--"));
                diff.extend(changed.commit.iter().map(OsString::as_os_str));
                let out = self.run_bytes(&diff)?;
                let paths: Vec<OsString> = out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(os_path).collect();
                if paths.is_empty() {
                    return Ok(None);
                }
                Some(paths)
            }
        };
        let author_arg = author.map(|a| format!("--author={a}"));
        let mut args: Vec<&OsStr> = Vec::new();
        // Commit as the configured user; fall back to a neutral identity so a fresh machine works.
        if self.run(&["config", "user.email"]).is_err() {
            args.extend(["-c", "user.name=WiringCraft", "-c", "user.email=wiringcraft@localhost"].map(OsStr::new));
        }
        if only.is_some() {
            args.push(OsStr::new("--literal-pathspecs"));
        }
        args.extend(["commit", "-q", "--allow-empty", "-m", message].map(OsStr::new));
        if let Some(a) = &author_arg {
            args.push(OsStr::new(a));
        }
        // Only these paths' changes, whatever else is staged.
        if let Some(paths) = &selected {
            args.push(OsStr::new("--only"));
            args.push(OsStr::new("--"));
            args.extend(paths.iter().map(OsString::as_os_str));
        }
        if let Err(e) = self.run_bytes(&args) {
            let undo = match &index_before {
                Ok(tree) => self.run(&["read-tree", tree]).err(),
                Err(snapshot) => Some(Error::Git {
                    args: "write-tree".into(),
                    message: format!("no copy of the staged files was taken: {snapshot}"),
                }),
            };
            return Err(match undo {
                None => e,
                Some(undo) => Error::Git {
                    args: "commit".into(),
                    message: format!("{e}; the staged files could not be put back: {undo}"),
                },
            });
        }
        Ok(self.head())
    }

    /// While a merge is being finished, refuse to commit when a file git still lists as
    /// conflicted holds a conflict marker line (`<<<<<<<` or `>>>>>>>`): committing would stage
    /// it as resolved and record the markers. Nothing is staged, so the merge stays as it was.
    /// A conflicted file that is gone (resolved by removing it) is fine, and so is a conflicted
    /// directory (a submodule), which holds no text; any other file that cannot be read is an
    /// error naming it. Paths are the worktree's (`--no-relative`), so this also holds for a
    /// project inside a parent repository.
    fn refuse_unresolved_markers(&self) -> Result<()> {
        if !self.git_path("MERGE_HEAD")?.exists() {
            return Ok(());
        }
        // As bytes, without only git's line end: a root can end in a space or not be UTF-8, and
        // on Unix in a CR, so a CR is only part of the line end on Windows.
        let top = self.run_bytes(&["rev-parse", "--show-toplevel"])?;
        let mut top = top.strip_suffix(b"\n").unwrap_or(&top);
        if cfg!(windows) {
            top = top.strip_suffix(b"\r").unwrap_or(top);
        }
        let root = self.dir.join(os_path(top));
        let out = self.run_bytes(&["diff", "--no-relative", "--name-only", "--diff-filter=U", "-z"])?;
        let mut left = Vec::new();
        for path in out.split(|&b| b == 0).filter(|p| !p.is_empty()) {
            let file = root.join(os_path(path));
            let bytes = match std::fs::read(&file) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound || file.is_dir() => continue,
                Err(source) => {
                    return Err(Error::Io {
                        path: file.display().to_string(),
                        source,
                    });
                }
            };
            let marked = bytes
                .split(|&b| b == b'\n')
                .any(|line| line.starts_with(b"<<<<<<<") || line.starts_with(b">>>>>>>"));
            if marked {
                left.push(path_text(path));
            }
        }
        if left.is_empty() {
            return Ok(());
        }
        Err(Error::Git {
            args: "commit".into(),
            message: format!(
                "these files still have merge conflict markers; resolve them first, or abort the merge: {}",
                left.join(", ")
            ),
        })
    }

    /// Undo one earlier commit with a new commit that reverses it (the history keeps both).
    /// Returns the new commit. Fails, leaving nothing half done, when later commits changed the
    /// same lines.
    pub fn revert(&self, commit: &str) -> Result<Option<String>> {
        let mut args: Vec<&str> = Vec::new();
        if self.run(&["config", "user.email"]).is_err() {
            args.extend(["-c", "user.name=WiringCraft", "-c", "user.email=wiringcraft@localhost"]);
        }
        let mut busy = None;
        for f in ["REVERT_HEAD", "CHERRY_PICK_HEAD", "MERGE_HEAD", "sequencer"] {
            if self.git_path(f)?.exists() {
                busy = Some(f);
                break;
            }
        }
        if let Some(f) = busy {
            return Err(Error::Git {
                args: format!("revert {commit}"),
                message: format!("another revert, cherry-pick or merge is in progress ({f}); finish or abort it first"),
            });
        }
        // Resolved to one commit first: `git revert` hands what follows `--end-of-options` to
        // its revision walk, which still reads `--all` there as every branch.
        let resolved = self.run(&[
            "rev-parse",
            "--verify",
            "--quiet",
            END_OF_OPTIONS,
            &format!("{commit}^{{commit}}"),
        ]);
        let commit = match resolved {
            Ok(id) if !id.trim().is_empty() => id.trim().to_owned(),
            // `--quiet`: an unknown version fails with nothing said. Any other failure (git
            // could not run, a broken repository) keeps its own reason.
            Ok(_) => return Err(no_such_version(commit)),
            Err(Error::Git { message, .. }) if message.is_empty() => return Err(no_such_version(commit)),
            Err(e) => return Err(e),
        };
        args.extend(["revert", "--no-edit", END_OF_OPTIONS, &commit]);
        if let Err(e) = self.run(&args) {
            // Only this call's revert can be in progress here (checked above), so aborting it
            // cannot throw away earlier work.
            // When the lookup itself fails, try the abort anyway (no other operation was running)
            // and keep the lookup's reason with the error.
            let (mid_revert, lookup) = match self.git_path("REVERT_HEAD") {
                Ok(p) => (p.exists(), None),
                Err(l) => (true, Some(l)),
            };
            let abort = if mid_revert {
                self.run(&["revert", "--abort"]).err()
            } else {
                None
            };
            if abort.is_none() && lookup.is_none() {
                return Err(e);
            }
            let mut message = e.to_string();
            if let Some(l) = lookup {
                message.push_str(&format!("; could not tell whether the revert was left half done: {l}"));
            }
            if let Some(a) = abort {
                message.push_str(&format!(
                    "; undoing the failed revert also failed, so the folder is mid-revert: {a}"
                ));
            }
            return Err(Error::Git {
                args: format!("revert {commit}"),
                message,
            });
        }
        Ok(self.head())
    }

    /// Where git keeps an operation file such as `REVERT_HEAD`. In a linked worktree `.git` is a
    /// file pointing elsewhere, so git is asked.
    /// Where git keeps `name` (`MERGE_HEAD`, `REVERT_HEAD`, ...) for this checkout. Read as the
    /// bytes git printed, so a linked worktree of a repository in a folder whose name is not
    /// UTF-8, or ends in a space, still gets its real path. Only git's line end is taken off.
    pub(crate) fn git_path(&self, name: &str) -> Result<PathBuf> {
        let out = self.run_bytes(&["rev-parse", "--git-path", name])?;
        let out = out.strip_suffix(b"\n").unwrap_or(&out);
        #[cfg(windows)]
        let out = out.strip_suffix(b"\r").unwrap_or(out);
        Ok(self.dir.join(os_path(out)))
    }

    /// When the project folder was first and last committed, and by whom: `(created,
    /// modified)`, each as (`YYYY-MM-DD`, author name), from the commits that touch the folder.
    /// `Ok(None)` when the folder has no history: it is in no repository, the repository has
    /// no commits yet, or none touches the folder. Git that cannot be started or that fails
    /// otherwise (a damaged repository) is an error with its reason.
    #[allow(clippy::type_complexity)]
    pub fn first_and_last_commit(&self) -> Result<Option<((String, String), (String, String))>> {
        if !self.in_work_tree()? || self.head().is_none() {
            return Ok(None);
        }
        // Newest first; the folder as a path, so a project inside a larger repository only
        // counts the commits that changed it.
        let out = self.run(&["log", "--format=%as%x09%an", "--", "."])?;
        let stamp = |line: &str| {
            let (date, by) = line.split_once('\t').unwrap_or((line, ""));
            (date.trim().to_owned(), by.trim().to_owned())
        };
        let mut lines = out.lines().filter(|l| !l.trim().is_empty());
        let Some(newest) = lines.next() else {
            return Ok(None);
        };
        let last = stamp(newest);
        let first = lines.next_back().map_or_else(|| last.clone(), stamp);
        Ok(Some((first, last)))
    }

    /// The author (`Name <email>`) and subject of a commit.
    pub fn author_and_subject(&self, rev: &str) -> Result<(String, String)> {
        let out = self.run(&["log", "-1", "--format=%an <%ae>%n%s", END_OF_OPTIONS, rev])?;
        let mut lines = out.lines();
        let author = lines.next().unwrap_or_default().to_owned();
        let subject = lines.next().unwrap_or_default().to_owned();
        Ok((author, subject))
    }

    pub fn current_branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--short", "-q", "HEAD"])
            .ok()
            .map(|s| s.trim().to_owned())
    }

    pub fn branches(&self) -> Result<Vec<String>> {
        Ok(self
            .run(&["branch", "--format=%(refname:short)"])?
            .lines()
            .map(str::to_owned)
            .collect())
    }

    /// Create a branch at the current version and switch to it. Changes not yet recorded come
    /// along unchanged, so there is no need (and, with such changes, no way) to [`Git::switch`]
    /// to it afterwards.
    pub fn create_branch(&self, name: &str) -> Result<()> {
        self.run(&["check-ref-format", "--branch", name])?;
        self.run(&["switch", "-q", "-c", name])?;
        Ok(())
    }

    /// Switch branches. Refuses when there are unrecorded changes, so nothing is lost.
    pub fn switch(&self, name: &str) -> Result<()> {
        if !self.run(&["status", "--porcelain"])?.trim().is_empty() {
            return Err(Error::Git {
                args: format!("switch {name}"),
                message: "record or discard your changes first (commit)".into(),
            });
        }
        self.run(&["switch", "-q", END_OF_OPTIONS, name])?;
        Ok(())
    }

    /// Merge another branch into the current one. Refuses while an earlier merge is still
    /// being finished, so that merge's conflicts are never reported as this one's. Refuses too
    /// when there are unrecorded changes, like [`Git::switch`]: committing a merge that stopped
    /// on conflicts records every change, so they would end up inside the merge, and aborting
    /// it cannot always bring them back.
    pub fn merge(&self, other: &str) -> Result<MergeOutcome> {
        if self.git_path("MERGE_HEAD")?.exists() {
            return Err(Error::Git {
                args: format!("merge {other}"),
                message: "another merge is in progress; resolve its conflicts and commit, or abort it first".into(),
            });
        }
        if !self.run(&["status", "--porcelain"])?.trim().is_empty() {
            return Err(Error::Git {
                args: format!("merge {other}"),
                message: "record or discard your changes first (commit)".into(),
            });
        }
        let before = self.head();
        let msg = format!("Merge {other}");
        let mut args = vec!["merge", "--no-ff", "-m", msg.as_str(), END_OF_OPTIONS, other];
        if self.run(&["config", "user.email"]).is_err() {
            args.splice(
                0..0,
                ["-c", "user.name=WiringCraft", "-c", "user.email=wiringcraft@localhost"],
            );
        }
        match self.run(&args) {
            Ok(_) => Ok(if self.head() == before {
                MergeOutcome::UpToDate
            } else {
                MergeOutcome::Merged
            }),
            Err(e) => {
                // `-z`: paths as they are (no quoting of accents, tabs or quotes), NUL-ended.
                let conflicts = self
                    .run_paths(&["diff", "--name-only", "--diff-filter=U", "-z"])
                    .unwrap_or_default();
                if conflicts.is_empty() {
                    Err(e)
                } else {
                    Ok(MergeOutcome::Conflicts(conflicts))
                }
            }
        }
    }

    /// Undo a merge that stopped on conflicts, bringing the files back to how they were before
    /// it. Says so plainly when no merge is in progress.
    pub fn abort_merge(&self) -> Result<()> {
        if !self.git_path("MERGE_HEAD")?.exists() {
            return Err(Error::Git {
                args: "merge --abort".into(),
                message: "no merge in progress".into(),
            });
        }
        self.run(&["merge", "--abort"])?;
        Ok(())
    }

    /// A file's content at a revision, or `None` when it did not exist there.
    pub fn show(&self, rev: &str, path: &str) -> Option<String> {
        self.run(&["show", END_OF_OPTIONS, &format!("{rev}:{path}")]).ok()
    }
}

/// [`Git::revert`]'s refusal of a name that is no version.
fn no_such_version(commit: &str) -> Error {
    Error::Git {
        args: format!("revert {commit}"),
        message: format!("no such version: {commit}"),
    }
}

/// What [`Git::commit_paths_as`] records: every path with a change, and the ones of them
/// `git add` can take (all but removals staged already).
#[derive(Debug, Default)]
struct Changed {
    commit: Vec<OsString>,
    add: Vec<OsString>,
}
