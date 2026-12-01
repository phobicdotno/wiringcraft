//! The global library: stacked sources of symbols and parts, pinned per project.
//!
//! A source is a folder with `symbols/*.json` and `parts/*.json`. It can be a local or network
//! folder, or a git repository that [`sync`] clones into a cache. Sources listed first in
//! `project.toml` win when two sources hold the same id.
//!
//! A project never reads the library directly while drawing: it reads its own `vendor/` copies,
//! pinned by `library.lock`. [`status`] compares those pins with the sources, and [`update`]
//! takes newer versions on request. That keeps projects stable, reproducible and offline-safe.

mod diff;
mod source;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use wc_core::lock::ItemKind;
use wc_core::{LockEntry, Part, Project, Symbol, store};

pub use diff::{diff_parts, diff_symbols};
pub use source::{Source, cache_root, git_cache_source, redact_location};

/// How many times [`Library::open`] ran in this process, see [`times_opened`].
static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many times this process opened the library ([`Library::open`], also the calls that
/// failed). Lets a command report it, so a test can check that a run opens the library once.
pub fn times_opened() -> usize {
    OPENED.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] wc_core::Error),
    #[error("library source {name:?}: {message}")]
    Source { name: String, message: String },
    #[error("{kind:?} {id:?} is not in any library source")]
    NotFound { kind: ItemKind, id: String },
    /// An update named ids the project neither uses nor pins. `ids` are the unknown ones,
    /// `known` the ids it does use or pin (as listed by `lib status`).
    #[error("{}", unknown_message(ids, known))]
    NotInProject { ids: Vec<String>, known: Vec<String> },
    /// An update failed and could not put back every file it had changed. `written` is how
    /// many of the items, in the order given, it had started to write.
    #[error("{error}; putting back the files the update changed failed too: {failed}")]
    NotPutBack {
        error: Box<Error>,
        failed: String,
        written: usize,
    },
    /// An item to be taken has an id that differs only in case from one the project already
    /// pins (`pinned`). On a folder that ignores case (macOS and Windows) both copies would be
    /// one file, so the pinned item's copy would be written over.
    #[error(
        "{} ids {pinned:?} and {id:?} differ only in case, so their copies would be one file on macOS and Windows; rename one of them",
        kind_name(*kind)
    )]
    CaseTwin { kind: ItemKind, pinned: String, id: String },
}

/// `kind` as messages name it.
fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Symbol => "symbol",
        ItemKind::Part => "part",
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Refuse to change part `id` in place at `path`, found in library source `source` of
/// `project`, when that is a git source's local clone: `lib sync` resets the clone to the
/// remote, so the change (`what`, such as "footprint") would be lost from the library on the
/// next sync (#2081). The error says to make the change in the source's repository instead.
/// A folder source of the project is never refused; a path outside the project's sources is
/// refused when it is inside a git source's clone in the cache ([`git_cache_source`]).
pub fn refuse_git_clone_write(
    project: Option<&Project>,
    source: Option<&str>,
    id: &str,
    path: &Path,
    what: &str,
) -> std::result::Result<(), String> {
    let listed = project
        .zip(source)
        .and_then(|(p, name)| p.meta.libraries.iter().find(|s| s.name == name));
    let git = match listed {
        Some(s) if s.kind == "git" => Some(s.name.clone()),
        // A folder source is the user's own folder, even one kept under the cache's `git`
        // folder: `lib sync` does not touch it.
        Some(_) => None,
        // A folder named with `--lib`, outside the project's sources: refused when it is
        // inside a git source's clone.
        None => git_cache_source(path)?,
    };
    match git {
        Some(name) => Err(format!(
            "part {id} comes from git library source {name:?}, whose local copy is reset to the remote on the next sync, so the {what} would be lost there; add the {what} to the part in that source's repository (commit and push there), then sync and update"
        )),
        None => Ok(()),
    }
}

/// Where one item version lives.
#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    pub source: String,
    pub path: PathBuf,
}

/// All sources of a project, opened (read from disk; no network).
#[derive(Debug, Clone)]
pub struct Library {
    pub sources: Vec<Source>,
}

impl Library {
    /// Open the sources listed in the project. Git sources must have been synced once.
    pub fn open(project_dir: &Path, project: &Project) -> Result<Self> {
        OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sources = project
            .meta
            .libraries
            .iter()
            .map(|s| Source::resolve(project_dir, s))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { sources })
    }

    /// The first source holding `id` wins.
    pub fn locate(&self, kind: ItemKind, id: &str) -> Option<Located> {
        store::check_id(id).ok()?;
        self.sources.iter().find_map(|s| {
            let path = s.root.join(kind.dir()).join(format!("{id}.json"));
            path.is_file().then(|| Located {
                source: s.name.clone(),
                path,
            })
        })
    }

    pub fn symbol(&self, id: &str) -> Result<(Symbol, String)> {
        let loc = self.locate(ItemKind::Symbol, id).ok_or_else(|| Error::NotFound {
            kind: ItemKind::Symbol,
            id: id.into(),
        })?;
        let s: Symbol = store::read_json(&loc.path)?;
        Ok((s, loc.source))
    }

    pub fn part(&self, id: &str) -> Result<(Part, String)> {
        let loc = self.locate(ItemKind::Part, id).ok_or_else(|| Error::NotFound {
            kind: ItemKind::Part,
            id: id.into(),
        })?;
        let p: Part = store::read_json(&loc.path)?;
        Ok((p, loc.source))
    }

    /// Part `id` as source `source` has it (not necessarily the source that wins for it).
    pub fn part_in(&self, source: &str, id: &str) -> Result<Part> {
        self.item_in(ItemKind::Part, source, id)
    }

    /// Symbol `id` as source `source` has it (not necessarily the source that wins for it).
    pub fn symbol_in(&self, source: &str, id: &str) -> Result<Symbol> {
        self.item_in(ItemKind::Symbol, source, id)
    }

    /// Item `id` of `kind` in a version `fits` accepts (or says why not): the source named
    /// `first` is tried first, then every other source in order. The reason it is not found
    /// names what each source had (why `fits` refused it, or why it could not be read).
    pub fn find_version<T: serde::de::DeserializeOwned>(
        &self,
        kind: ItemKind,
        id: &str,
        first: &str,
        fits: impl Fn(&T) -> std::result::Result<(), String>,
    ) -> std::result::Result<T, String> {
        let order = self
            .sources
            .iter()
            .filter(|s| s.name == first)
            .chain(self.sources.iter().filter(|s| s.name != first));
        let mut seen = Vec::new();
        for s in order {
            // Each source read from its own folder: two may share a name.
            match Self::item_at::<T>(kind, s, id) {
                Ok(item) => match fits(&item) {
                    Ok(()) => return Ok(item),
                    Err(why) => seen.push(format!("{}: {why}", s.name)),
                },
                Err(Error::NotFound { .. }) => {}
                Err(e) => seen.push(format!("{}: {e}", s.name)),
            }
        }
        Err(if seen.is_empty() {
            "no library has it".to_owned()
        } else {
            seen.join("; ")
        })
    }

    fn item_in<T: serde::de::DeserializeOwned>(&self, kind: ItemKind, source: &str, id: &str) -> Result<T> {
        store::check_id(id)?;
        let not_found = || Error::NotFound { kind, id: id.into() };
        let s = self.sources.iter().find(|s| s.name == source).ok_or_else(not_found)?;
        Self::item_at(kind, s, id)
    }

    /// Item `id` read from source `s`'s folder.
    fn item_at<T: serde::de::DeserializeOwned>(kind: ItemKind, s: &Source, id: &str) -> Result<T> {
        store::check_id(id)?;
        let not_found = || Error::NotFound { kind, id: id.into() };
        let path = s.root.join(kind.dir()).join(format!("{id}.json"));
        // An entry that is there but cannot be followed (a link to nothing) says so.
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(not_found()),
            Err(e) => return Err(wc_core::Error::io(&path, e).into()),
            Ok(_) => {}
        }
        match std::fs::metadata(&path) {
            Err(e) => return Err(wc_core::Error::io(&path, e).into()),
            Ok(m) if !m.is_file() => {
                return Err(wc_core::Error::io(&path, std::io::Error::other("it is not a file")).into());
            }
            Ok(_) => {}
        }
        Ok(store::read_json(&path)?)
    }

    /// Every item id per kind, with the source that wins for it.
    pub fn index(&self, kind: ItemKind) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for s in self.sources.iter().rev() {
            for id in s.list(kind) {
                out.insert(id, s.name.clone());
            }
        }
        out
    }

    /// Macros in the sources' `macros/` folders: (source name, macro id, file), in source order.
    pub fn macros(&self) -> Vec<(String, String, PathBuf)> {
        self.sources
            .iter()
            .flat_map(|s| {
                wc_core::macros::list_macros(&s.root)
                    .into_iter()
                    .map(|(id, path)| (s.name.clone(), id, path))
            })
            .collect()
    }

    /// Case-insensitive search over symbol ids, names, categories, letter codes and
    /// descriptions, and part ids, manufacturer, order number, description and properties.
    /// An item matches when every whitespace-separated word of the query is found in its
    /// text, in any order; an empty query matches everything.
    pub fn search(&self, query: &str) -> Vec<SearchHit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let matches = |hay: &str| words.iter().all(|w| hay.contains(w.as_str()));
        let mut hits = Vec::new();
        for (id, source) in self.index(ItemKind::Symbol) {
            if let Ok((s, _)) = self.symbol(&id) {
                let hay =
                    format!("{} {} {} {} {}", s.id, s.name, s.category, s.letter_code, s.description).to_lowercase();
                if matches(&hay) {
                    hits.push(SearchHit {
                        kind: ItemKind::Symbol,
                        id,
                        source,
                        title: s.name,
                    });
                }
            }
        }
        for (id, source) in self.index(ItemKind::Part) {
            if let Ok((p, _)) = self.part(&id) {
                let props: Vec<String> = p.properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let hay = format!(
                    "{} {} {} {} {}",
                    p.id,
                    p.manufacturer,
                    p.order_number,
                    p.description,
                    props.join(" ")
                )
                .to_lowercase();
                if matches(&hay) {
                    let title = format!("{} {} {}", p.manufacturer, p.order_number, p.description)
                        .trim()
                        .to_owned();
                    hits.push(SearchHit {
                        kind: ItemKind::Part,
                        id,
                        source,
                        title,
                    });
                }
            }
        }
        hits
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub kind: ItemKind,
    pub id: String,
    pub source: String,
    pub title: String,
}

/// Fetch or refresh every git source into the local cache. Folder sources need nothing.
/// Returns one outcome per source, in the project's order: a source that fails (an
/// unreachable remote, say) does not stop the ones after it from being synced. Two sources
/// with the same name (ignoring case) are an error, and then nothing is synced.
pub fn sync(project_dir: &Path, project: &Project) -> Result<Vec<Result<String>>> {
    source::sync_all(project_dir, &project.meta.libraries)
}

/// Fetch or refresh one source, as [`sync`] does for each (the Library manager's Sync button).
/// A folder source needs nothing and says so.
pub fn sync_source(project_dir: &Path, source: &wc_core::project::LibrarySource) -> Result<String> {
    source::sync_all(project_dir, std::slice::from_ref(source))?
        .pop()
        .unwrap_or_else(|| Ok(String::new()))
}

/// Add `source` after the sources in `sources`, as `wiringcraft-cli lib add` and the Library
/// manager do: its name must be a valid id that no source has yet (ignoring case, since a git
/// source's cache folder is named after it), and its kind `folder` or `git`. Sources listed
/// earlier win, so the new one loses to them. Says why when it is refused; `sources` is then
/// left as it was.
pub fn add_source(
    sources: &mut Vec<wc_core::project::LibrarySource>,
    source: wc_core::project::LibrarySource,
) -> std::result::Result<(), String> {
    store::check_id(&source.name).map_err(|e| e.to_string())?;
    if sources.iter().any(|l| l.name.eq_ignore_ascii_case(&source.name)) {
        return Err(format!("source {:?} exists; pick another name", source.name));
    }
    if source.kind != "folder" && source.kind != "git" {
        return Err(format!("unknown source kind {:?}: use folder or git", source.kind));
    }
    sources.push(source);
    Ok(())
}

/// How a project's pinned item compares to the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    UpToDate,
    /// The library holds a different version than the project pins.
    Changed,
    /// Used by the project but not pinned yet (for example after a hand edit).
    NotLocked,
    /// Pinned, but no source holds it any more. The vendored copy keeps working.
    GoneFromLibrary,
    /// The library's file for it declares another id, so it cannot be taken (see `changes`).
    /// The vendored copy, if any, keeps working.
    WrongId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemStatus {
    pub kind: ItemKind,
    pub id: String,
    pub state: State,
    pub locked: Option<LockEntry>,
    pub library_hash: Option<String>,
    pub library_source: Option<String>,
    /// Display numbers of the pages using it (symbols) or the device tags (parts).
    pub used_by: Vec<String>,
    /// Human-readable differences between the pinned and the library version.
    pub changes: Vec<String>,
}

/// The library's version of an item: (hash, source, the id its file declares).
fn library_version(lib: &Library, kind: ItemKind, id: &str) -> Option<(String, String, String)> {
    match kind {
        ItemKind::Symbol => lib.symbol(id).ok().map(|(s, src)| (s.hash(), src, s.id)),
        ItemKind::Part => lib.part(id).ok().map(|(p, src)| (p.hash(), src, p.id)),
    }
}

/// Compare every item the project uses or pins with the library.
pub fn status(project_dir: &Path, project: &Project, lib: &Library) -> Vec<ItemStatus> {
    let mut out = Vec::new();
    for kind in [ItemKind::Symbol, ItemKind::Part] {
        let used: std::collections::BTreeSet<String> = match kind {
            ItemKind::Symbol => project.used_symbols(),
            ItemKind::Part => project.used_parts(),
        };
        let mut ids: std::collections::BTreeSet<String> = used.clone();
        ids.extend(project.lock.map(kind).keys().cloned());
        for id in ids {
            let locked = project.lock.get(kind, &id).cloned();
            let lib_v = library_version(lib, kind, &id);
            // A file declaring another id is no version of this item: `take` refuses it, so it
            // is neither an update nor something to pin.
            let wrong_id = lib_v
                .as_ref()
                .filter(|(_, _, inside)| *inside != id)
                .map(|(_, src, inside)| {
                    let what = if kind == ItemKind::Symbol { "symbol" } else { "part" };
                    format!("the {what} file for {id:?} in {src:?} declares id {inside:?}; fix the library file")
                });
            let library_source = lib_v.as_ref().map(|v| v.1.clone());
            let lib_v = lib_v.filter(|_| wrong_id.is_none());
            let state = match (&locked, &lib_v) {
                _ if wrong_id.is_some() => State::WrongId,
                (None, _) => State::NotLocked,
                (Some(_), None) => State::GoneFromLibrary,
                (Some(l), Some((h, _, _))) if &l.hash == h => State::UpToDate,
                _ => State::Changed,
            };
            let used_by = match kind {
                ItemKind::Symbol => project
                    .pages_using_symbol(&id)
                    .iter()
                    .map(|p| p.number.clone())
                    .collect(),
                ItemKind::Part => project
                    .devices
                    .iter()
                    .filter(|(_, d)| d.uses_part(&id))
                    .map(|(t, _)| t.to_string())
                    .chain(
                        project
                            .meta
                            .jumpers
                            .iter()
                            .filter(|j| j.part.as_deref() == Some(id.as_str()))
                            .map(|j| format!("{} jumper {}", j.strip, j.terminals.join("-"))),
                    )
                    .collect(),
            };
            let changes = if state == State::Changed {
                match kind {
                    ItemKind::Symbol => match (store::read_vendored_symbol(project_dir, &id), lib.symbol(&id)) {
                        (Ok(old), Ok((new, _))) => diff_symbols(&old, &new),
                        _ => vec!["vendored copy missing".into()],
                    },
                    ItemKind::Part => match (store::read_vendored_part(project_dir, &id), lib.part(&id)) {
                        (Ok(old), Ok((new, _))) => diff_parts(&old, &new),
                        _ => vec!["vendored copy missing".into()],
                    },
                }
            } else {
                wrong_id.into_iter().collect()
            };
            out.push(ItemStatus {
                kind,
                id,
                state,
                locked,
                library_hash: lib_v.as_ref().map(|v| v.0.clone()),
                library_source,
                used_by,
                changes,
            });
        }
    }
    out
}

/// Copy the library's current version of an item into the project and pin it.
/// Returns the new lock entry.
pub fn take(project_dir: &Path, project: &mut Project, lib: &Library, kind: ItemKind, id: &str) -> Result<LockEntry> {
    let item = fetch(lib, kind, id, None)?;
    store_item(project_dir, project, id, item)
}

/// [`take`], but only the version with `hash`, which the caller has looked at: a library that
/// holds another version by now is refused and nothing is written.
pub fn take_version(
    project_dir: &Path,
    project: &mut Project,
    lib: &Library,
    kind: ItemKind,
    id: &str,
    hash: &str,
) -> Result<LockEntry> {
    let item = fetch(lib, kind, id, None)?;
    let (what, entry) = match &item {
        Fetched::Symbol(_, entry) => ("symbol", entry),
        Fetched::Part(_, entry) => ("part", entry),
    };
    if entry.hash != hash {
        return Err(Error::Source {
            name: entry.source.clone(),
            message: format!("the {what} {id} changed in the library while it was being read; run the command again"),
        });
    }
    store_item(project_dir, project, id, item)
}

/// An item read from the library to be written into a project, with its lock entry.
enum Fetched {
    Symbol(Symbol, LockEntry),
    Part(Part, LockEntry),
}

/// Read item `id` from the library and check that its file holds that id and, when `hash` is
/// given, that it is that version.
fn fetch(lib: &Library, kind: ItemKind, id: &str, hash: Option<&str>) -> Result<Fetched> {
    let moved = |source: &str, what: &str| Error::Source {
        name: source.to_owned(),
        message: format!("the {what} {id} changed in the library while it was being updated; update again"),
    };
    Ok(match kind {
        ItemKind::Symbol => {
            let (s, source) = lib.symbol(id)?;
            same_id(&source, "symbol", id, &s.id)?;
            let h = s.hash();
            if hash.is_some_and(|want| want != h) {
                return Err(moved(&source, "symbol"));
            }
            Fetched::Symbol(s, LockEntry { source, hash: h })
        }
        ItemKind::Part => {
            let (p, source) = lib.part(id)?;
            same_id(&source, "part", id, &p.id)?;
            let h = p.hash();
            if hash.is_some_and(|want| want != h) {
                return Err(moved(&source, "part"));
            }
            Fetched::Part(p, LockEntry { source, hash: h })
        }
    })
}

/// Refuse to pin `id` when the project does not pin it yet but pins another id of `kind` that
/// differs from it only in case: both name one file in `vendor/` on a folder that ignores case.
/// A project that already pins both keeps getting either updated, as before.
fn check_case_twin(project: &Project, kind: ItemKind, id: &str) -> Result<()> {
    let pinned = project.lock.map(kind);
    if pinned.contains_key(id) {
        return Ok(());
    }
    match pinned.keys().find(|other| other.eq_ignore_ascii_case(id)) {
        Some(other) => Err(Error::CaseTwin {
            kind,
            pinned: other.clone(),
            id: id.to_owned(),
        }),
        None => Ok(()),
    }
}

/// Write a fetched item into the project folder and pin it. Every way an item is taken goes
/// through here, so an id that differs only in case from a pinned one is refused here, before
/// anything is written ([`check_case_twin`]).
fn store_item(project_dir: &Path, project: &mut Project, id: &str, item: Fetched) -> Result<LockEntry> {
    let kind = match &item {
        Fetched::Symbol(..) => ItemKind::Symbol,
        Fetched::Part(..) => ItemKind::Part,
    };
    check_case_twin(project, kind, id)?;
    let (kind, entry) = match item {
        Fetched::Symbol(s, entry) => {
            store::write_vendored_symbol(project_dir, &s)?;
            (ItemKind::Symbol, entry)
        }
        Fetched::Part(p, entry) => {
            store::write_vendored_part(project_dir, &p)?;
            (ItemKind::Part, entry)
        }
    };
    project.lock.map_mut(kind).insert(id.to_owned(), entry.clone());
    Ok(entry)
}

/// A library file must hold the item it is named after: the project stores the copy under the
/// id inside it, so another id would write over that item's copy and pin a file that is not
/// there.
fn same_id(source: &str, kind: &str, wanted: &str, inside: &str) -> Result<()> {
    if wanted == inside {
        return Ok(());
    }
    Err(Error::Source {
        name: source.to_owned(),
        message: format!("the {kind} file for {wanted:?}{DECLARES}{inside:?}"),
    })
}

/// The part of [`same_id`]'s message that marks it.
const DECLARES: &str = " declares id ";

/// Whether `take` refused a library file because it declares another id.
fn is_wrong_id(e: &Error) -> bool {
    matches!(e, Error::Source { message, .. } if message.contains(DECLARES))
}

/// What [`lock_missing`] could not pin, and the pinned items whose vendored copy it repaired.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Unpinned {
    /// Used items that no library source holds.
    pub missing: Vec<(ItemKind, String)>,
    /// Used items whose library file declares another id, with the reason (see [`State::WrongId`]).
    pub wrong_id: Vec<(ItemKind, String, String)>,
    /// Pinned items whose vendored copy was missing or unreadable, written again at the pinned
    /// version from the library.
    pub restored: Vec<(ItemKind, String)>,
    /// Pinned items whose vendored copy is missing or unreadable and could not be written again
    /// at the pinned version, with the reason.
    pub unrestorable: Vec<(ItemKind, String, String)>,
}

impl Unpinned {
    /// Nothing left undone: every used item is pinned and has a readable vendored copy.
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.wrong_id.is_empty() && self.unrestorable.is_empty()
    }
}

/// Why the project's vendored copy of `kind` `id` does not read, if it does not.
fn vendored_error(project_dir: &Path, kind: ItemKind, id: &str) -> Option<String> {
    match kind {
        ItemKind::Symbol => store::read_vendored_symbol(project_dir, id).err(),
        ItemKind::Part => store::read_vendored_part(project_dir, id).err(),
    }
    .map(|e| e.to_string())
}

/// Write the vendored copy of pinned item `id` again from the library, at the pinned version
/// (`pin`): the pinned source is searched first, then the others, and only a file that declares
/// `id` and holds that version is taken. The lock entry is left as it is.
fn restore_pinned(project_dir: &Path, lib: &Library, kind: ItemKind, id: &str, pin: &LockEntry) -> Result<Restore> {
    let fits = |declared: &str, hash: String| -> std::result::Result<(), String> {
        if declared != id {
            return Err(format!("its file declares id {declared:?}"));
        }
        if hash != pin.hash {
            return Err("it holds another version than the pinned one".into());
        }
        Ok(())
    };
    // Finding the pinned version and writing it are told apart: a failed write is not fixed by
    // adding a library source, so it keeps its own error (which names the file).
    let not_found = |message: String| Error::Source {
        name: pin.source.clone(),
        message,
    };
    match kind {
        ItemKind::Symbol => match lib.find_version(kind, id, &pin.source, |s: &Symbol| fits(&s.id, s.hash())) {
            Ok(s) => store::write_vendored_symbol(project_dir, &s)?,
            Err(message) => return Ok(Restore::NotFound(not_found(message))),
        },
        ItemKind::Part => match lib.find_version(kind, id, &pin.source, |p: &Part| fits(&p.id, p.hash())) {
            Ok(p) => store::write_vendored_part(project_dir, &p)?,
            Err(message) => return Ok(Restore::NotFound(not_found(message))),
        },
    };
    Ok(Restore::Done)
}

/// What [`restore_pinned`] did when it could write (an error is a failed write).
enum Restore {
    Done,
    /// No library source holds the pinned version.
    NotFound(Error),
}

/// Pin every used item that is not pinned yet, and write the vendored copy of a pinned item
/// again when it is missing or unreadable (at the pinned version only: a library holding another
/// version is left to `update`). Items it cannot pin or repair are returned.
pub fn lock_missing(project_dir: &Path, project: &mut Project, lib: &Library) -> Result<Unpinned> {
    lock_missing_then(project_dir, project, lib, || {})
}

/// [`lock_missing`], calling `after_scan` between reading the library's state and taking the
/// items, so a test can change a library file in between.
fn lock_missing_then(
    project_dir: &Path,
    project: &mut Project,
    lib: &Library,
    mut after_scan: impl FnMut(),
) -> Result<Unpinned> {
    let mut left = Unpinned::default();
    let mut todo = Vec::new();
    let mut repair = Vec::new();
    for s in status(project_dir, project, lib) {
        match (&s.state, s.locked) {
            (State::NotLocked, _) => todo.push((s.kind, s.id)),
            // Used but not pinned, and its library file cannot be taken.
            (State::WrongId, None) => left.wrong_id.push((s.kind, s.id, s.changes.join("; "))),
            (_, Some(pin)) => {
                if let Some(why) = vendored_error(project_dir, s.kind, &s.id) {
                    repair.push((s.kind, s.id, pin, why));
                }
            }
            (_, None) => {}
        }
    }
    after_scan();
    for (kind, id, pin, broken) in repair {
        match restore_pinned(project_dir, lib, kind, &id, &pin) {
            Ok(Restore::Done) => left.restored.push((kind, id)),
            Ok(Restore::NotFound(e)) => {
                let why = format!(
                    "{broken}; the pinned version is in no library source ({e}); put the file back from the project's history, or add a library source that holds the pinned version, and run `wiringcraft-cli lib lock` again"
                );
                left.unrestorable.push((kind, id, why));
            }
            Err(e) => {
                let why = format!(
                    "{broken}; the pinned version was found but writing it failed ({e}); fix that and run `wiringcraft-cli lib lock` again"
                );
                left.unrestorable.push((kind, id, why));
            }
        }
    }
    for (kind, id) in todo {
        match take(project_dir, project, lib, kind, &id) {
            Ok(_) => {}
            Err(Error::NotFound { .. }) => left.missing.push((kind, id)),
            // The file changed since `status` read it: report it like the others and pin the rest.
            Err(e) if is_wrong_id(&e) => {
                let why = e.to_string();
                left.wrong_id.push((kind, id, why));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(left)
}

/// Take newer library versions. `only` limits it to the given ids; `None` updates everything
/// that changed. Returns the updated items.
pub fn update(
    project_dir: &Path,
    project: &mut Project,
    lib: &Library,
    only: Option<&[String]>,
) -> Result<Vec<(ItemKind, String)>> {
    let all = status(project_dir, project, lib);
    if let Some(bad) = unknown_named(&all, only).or_else(|| wrong_named(&all, only)) {
        return Err(bad);
    }
    update_items(project_dir, project, lib, &changed(&all, only))
}

/// Of `all` (from [`status`]), the ids named on purpose (`only`) that the project neither uses
/// nor pins, as the error an update stops with before anything is taken: a typo would
/// otherwise look like "nothing to update".
pub fn unknown_named(all: &[ItemStatus], only: Option<&[String]>) -> Option<Error> {
    let mut ids: Vec<String> = only?
        .iter()
        .filter(|id| !all.iter().any(|s| &s.id == *id))
        .cloned()
        .collect();
    if ids.is_empty() {
        return None;
    }
    ids.sort();
    ids.dedup();
    let mut known: Vec<String> = all.iter().map(|s| s.id.clone()).collect();
    known.sort();
    known.dedup();
    Some(Error::NotInProject { ids, known })
}

fn unknown_message(ids: &[String], known: &[String]) -> String {
    const SHOWN: usize = 20;
    let quoted = |ids: &[String]| ids.iter().map(|id| format!("{id:?}")).collect::<Vec<_>>().join(", ");
    let known = match known.len() {
        0 => "it uses or pins no symbols or parts".to_owned(),
        n if n <= SHOWN => format!("its symbols and parts are {}", quoted(known)),
        n => format!(
            "its symbols and parts include {} and {} more",
            quoted(&known[..SHOWN]),
            n - SHOWN
        ),
    };
    format!(
        "the project does not use or pin {}; {known} (see `wiringcraft-cli lib status`)",
        quoted(ids)
    )
}

/// Of `all` (from [`status`]), an item named on purpose (`only`) whose library file declares
/// another id, as the error an update stops with before anything is taken.
pub fn wrong_named(all: &[ItemStatus], only: Option<&[String]>) -> Option<Error> {
    let ids = only?;
    let bad = all.iter().find(|s| s.state == State::WrongId && ids.contains(&s.id))?;
    Some(Error::Source {
        name: bad.library_source.clone().unwrap_or_default(),
        message: bad.changes.join("; "),
    })
}

/// Of `all` (from [`status`]), the items with a newer library version (only those named in
/// `only`, when given), each with the hash of the version seen, for [`update_items`].
pub fn changed(all: &[ItemStatus], only: Option<&[String]>) -> Vec<(ItemKind, String, String)> {
    all.iter()
        .filter(|s| s.state == State::Changed && only.is_none_or(|ids| ids.contains(&s.id)))
        .filter_map(|s| Some((s.kind, s.id.clone(), s.library_hash.clone()?)))
        .collect()
}

/// Take exactly these library versions, in order: each item `(kind, id, hash)` only in the
/// version with that hash, read once and written as read. What a caller that looked at
/// [`status`] first uses, so nothing is written that it has not seen. Every item is read and
/// checked before any is written: an item whose library version is another one by now is an
/// error and nothing is taken. When a write fails, the files already written are put back as
/// they were and the lock is left as it was. Returns the items.
pub fn update_items(
    project_dir: &Path,
    project: &mut Project,
    lib: &Library,
    items: &[(ItemKind, String, String)],
) -> Result<Vec<(ItemKind, String)>> {
    update_items_then(project_dir, project, lib, items, || {})
}

/// [`update_items`], calling `after_backup` once every file has been read for its backup and
/// before any is written (where a caller's tests can make a write fail).
pub fn update_items_then(
    project_dir: &Path,
    project: &mut Project,
    lib: &Library,
    items: &[(ItemKind, String, String)],
    after_backup: impl FnOnce(),
) -> Result<Vec<(ItemKind, String)>> {
    let fetched = items
        .iter()
        .map(|(kind, id, hash)| fetch(lib, *kind, id, Some(hash)))
        .collect::<Result<Vec<_>>>()?;
    // Every file as it is before any is written, so a failed write can put them all back. A
    // file that cannot be read stops the update here: it could not be put back.
    let mut before = Vec::with_capacity(items.len());
    for (kind, id, _) in items {
        let path = store::vendor_path(project_dir, *kind, id)?;
        let was = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(wc_core::Error::io(&path, e).into()),
        };
        before.push((path, was));
    }
    after_backup();
    let lock = project.lock.clone();
    for (n, ((_, id, _), item)) in items.iter().zip(fetched).enumerate() {
        if let Err(e) = store_item(project_dir, project, id, item) {
            project.lock = lock;
            let failed: Vec<String> = before[..=n]
                .iter()
                .rev()
                .filter_map(|(path, was)| {
                    let put = match was {
                        Some(text) => store::write_if_changed(path, text).map(|_| ()),
                        None => match std::fs::remove_file(path) {
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(wc_core::Error::io(path, e)),
                            _ => Ok(()),
                        },
                    };
                    put.err().map(|e| e.to_string())
                })
                .collect();
            if failed.is_empty() {
                return Err(e);
            }
            return Err(Error::NotPutBack {
                error: Box::new(e),
                failed: failed.join("; "),
                written: n + 1,
            });
        }
    }
    Ok(items.iter().map(|(k, id, _)| (*k, id.clone())).collect())
}

/// Propose a project's vendored version of an item back to a library source. The file goes to
/// `<source>/proposed/<kind>/<id>.json` so a librarian (or a git pull request) can review it
/// before it replaces the real item.
pub fn propose(project_dir: &Path, lib: &Library, source: &str, kind: ItemKind, id: &str) -> Result<PathBuf> {
    // Source names are unique ignoring case (`lib add` refuses a second `Company` next to
    // `company`), so a name that differs only in case still names one source.
    let src = lib
        .sources
        .iter()
        .find(|s| s.name == source)
        .or_else(|| lib.sources.iter().find(|s| s.name.eq_ignore_ascii_case(source)))
        .ok_or_else(|| Error::Source {
            name: source.into(),
            message: match lib.sources.len() {
                0 => "no such source in this project; it has no library sources".into(),
                _ => format!(
                    "no such source in this project; its sources are {}",
                    lib.sources
                        .iter()
                        .map(|s| format!("{:?}", s.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            },
        })?;
    let content = match kind {
        ItemKind::Symbol => store::to_json(&store::read_vendored_symbol(project_dir, id)?)?,
        ItemKind::Part => store::to_json(&store::read_vendored_part(project_dir, id)?)?,
    };
    let path = src.root.join("proposed").join(kind.dir()).join(format!("{id}.json"));
    store::write_if_changed(&path, &content)?;
    Ok(path)
}

/// Write an item into a library folder (used by importers).
pub fn write_symbol(root: &Path, s: &Symbol) -> Result<PathBuf> {
    store::check_id(&s.id)?;
    let path = root.join("symbols").join(format!("{}.json", s.id));
    store::write_if_changed(&path, &store::to_json(s)?)?;
    Ok(path)
}

pub fn write_part(root: &Path, p: &Part) -> Result<PathBuf> {
    store::check_id(&p.id)?;
    let path = root.join("parts").join(format!("{}.json", p.id));
    store::write_if_changed(&path, &store::to_json(p)?)?;
    Ok(path)
}

/// The check rules of the project's library sources ([`wc_core::check_rule`]), in the order
/// the project lists the sources: each source with a `rules.toml` in its folder, read now. A
/// source whose folder is not there (a git source never synced) or has no rules file adds
/// nothing; one that cannot be resolved (an unknown kind, say), or whose file cannot be read
/// or parsed, says why.
pub fn library_rules(project_dir: &Path, project: &Project) -> Vec<wc_core::check_rule::RuleSet> {
    use wc_core::check_rule::{LIBRARY_RULES_FILE, RuleSet, parse_rules};
    project
        .meta
        .libraries
        .iter()
        .filter_map(|s| {
            let root = match Source::resolve(project_dir, s) {
                Ok(source) => source.root,
                Err(e) => {
                    return Some(RuleSet {
                        source: s.name.clone(),
                        rules: Err(e.to_string()),
                    });
                }
            };
            let path = root.join(LIBRARY_RULES_FILE);
            let rules = match std::fs::read_to_string(&path) {
                Ok(text) => parse_rules(&text),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                Err(e) => Err(e.to_string()),
            };
            Some(RuleSet {
                source: s.name.clone(),
                rules,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod core_tests;
