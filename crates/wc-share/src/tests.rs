use std::cell::RefCell;
use std::rc::Rc;

use super::transport::{GuestLink, Hub, decode, encode, pair};
use super::*;
use wc_core::geom::Point;
use wc_core::{Comment, Device, Page, PlacedSymbol, Project, store};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn demo() -> Project {
    let mut p = Project::new("Demo");
    p.pages.push(Page::new("p0001", "1", "Cover"));
    p.pages.push(Page::new("p0002", "2", "Motor"));
    p.pages.push(Page::new("p0003", "3", "Pump"));
    // The symbol `place` draws: the project has it, as a page may only use what it locks.
    p.lock.symbols.insert(
        "relay".into(),
        wc_core::lock::LockEntry {
            source: "test".into(),
            hash: "relay-v1".into(),
        },
    );
    p
}

/// Place the symbol `relay`, which [`demo`] locks.
fn place(page: &mut Page, id: &str, x: f64) {
    place_symbol(page, id, x, "relay");
}

fn place_symbol(page: &mut Page, id: &str, x: f64, symbol: &str) {
    page.symbols.push(PlacedSymbol {
        id: id.into(),
        symbol: symbol.into(),
        at: Point::new(x, 50.0),
        rotation: Default::default(),
        mirror: false,
        tag: None,
    });
}

/// A journal shared with the test so it can look at what was recorded.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<Change>>>, Rc<RefCell<Vec<String>>>);

impl Journal for Shared {
    fn record(&mut self, _project: &Project, change: &Change) -> Result<()> {
        self.0.borrow_mut().push(change.clone());
        Ok(())
    }

    fn picture(&mut self, picture: &Picture) -> Result<()> {
        self.1.borrow_mut().push(picture.file.clone());
        Ok(())
    }
}

struct Session {
    host: Host,
    hub: Hub,
    log: Shared,
}

impl Session {
    fn new() -> Self {
        let log = Shared::default();
        let host = Host::new(demo(), "Hanna Host", "hanna@example.com", Box::new(log.clone()));
        Self {
            host,
            hub: Hub::new(),
            log,
        }
    }

    fn connect(&mut self) -> (PeerId, GuestLink, Guest) {
        let (guest_end, host_end) = pair();
        let id = self.hub.add(&mut self.host, host_end);
        (id, guest_end, Guest::new())
    }

    /// Deliver everything both ways until it settles.
    fn pump(&mut self, guests: &mut [(&GuestLink, &mut Guest)]) {
        for _ in 0..4 {
            self.hub.pump(&mut self.host);
            for (link, guest) in guests.iter_mut() {
                for msg in link.drain() {
                    guest.handle(msg);
                }
            }
        }
    }

    /// Connect, ask to join and get approved.
    fn join(&mut self, name: &str) -> std::result::Result<(PeerId, GuestLink, Guest), Box<dyn std::error::Error>> {
        let (id, link, mut guest) = self.connect();
        link.send(guest.join(name, &format!("{}@example.com", name.to_lowercase())))?;
        self.pump(&mut [(&link, &mut guest)]);
        assert!(self.host.approve(id));
        self.pump(&mut [(&link, &mut guest)]);
        assert_eq!(guest.status, GuestStatus::Joined);
        Ok((id, link, guest))
    }
}

#[test]
fn a_guest_on_another_protocol_version_is_turned_away_with_both_versions() -> TestResult {
    let mut s = Session::new();
    let before = s.host.project().clone();
    let (id, link, mut guest) = s.connect();
    let other = crate::PROTOCOL_VERSION + 1;
    guest.status = GuestStatus::Waiting;
    link.send(GuestMsg::Join {
        name: "Ola".into(),
        email: "ola@example.com".into(),
        protocol: other,
    })?;
    s.pump(&mut [(&link, &mut guest)]);
    let want = crate::VersionMismatch {
        host: crate::PROTOCOL_VERSION,
        guest: other,
    };
    assert_eq!(guest.status, GuestStatus::WrongVersion(want));
    let said = want.to_string();
    assert!(
        said.contains(&format!("version {}", crate::PROTOCOL_VERSION)) && said.contains(&format!("version {other}")),
        "{said}"
    );
    assert!(s.hub.is_empty(), "the connection is dropped");
    assert!(s.host.pending().is_empty(), "nobody is asked to approve it");
    assert!(!s.host.approve(id));
    assert_eq!(s.host.project(), &before);
    assert!(s.log.0.borrow().is_empty());
    assert!(s.host.peers().iter().all(|p| p.id != id));

    // The same build still joins.
    s.join("Kari")?;
    Ok(())
}

#[test]
fn a_join_from_a_build_without_versions_is_declined_and_reads_as_declined_there() -> TestResult {
    // A build before versions sends no protocol: it counts as 0.
    let old = r#"{"type":"join","name":"Ola","email":"o@x"}"#;
    assert!(matches!(decode::<GuestMsg>(old)?, GuestMsg::Join { protocol: 0, .. }));
    let mut s = Session::new();
    let (_, link, mut guest) = s.connect();
    link.send(decode::<GuestMsg>(old)?)?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(
        guest.status,
        GuestStatus::WrongVersion(crate::VersionMismatch {
            host: crate::PROTOCOL_VERSION,
            guest: 0
        })
    );
    // That build's own Declined has no fields: it still reads the refusal as a decline.
    #[derive(serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OldHostMsg {
        Declined,
    }
    let line = encode(&HostMsg::Declined {
        version: Some(crate::VersionMismatch { host: 1, guest: 0 }),
    })?;
    assert!(matches!(
        serde_json::from_str::<OldHostMsg>(&line)?,
        OldHostMsg::Declined
    ));
    // A plain decline is written as before.
    assert_eq!(
        encode(&HostMsg::Declined { version: None })?.trim(),
        r#"{"type":"declined"}"#
    );
    Ok(())
}

#[test]
fn a_guest_stops_at_the_welcome_of_a_host_on_another_version() {
    let mut guest = Guest::new();
    let _ = guest.join("Ola", "o@x");
    guest.handle(HostMsg::Welcome {
        you: 1,
        project: Box::new(Snapshot::from(&demo())),
        locks: std::collections::BTreeMap::new(),
        peers: Vec::new(),
        history: Vec::new(),
        protocol: 0,
    });
    assert_eq!(
        guest.status,
        GuestStatus::WrongVersion(crate::VersionMismatch {
            host: 0,
            guest: crate::PROTOCOL_VERSION
        })
    );
    assert!(guest.project.is_none(), "nothing of that session is taken");
}

#[test]
fn nobody_joins_without_approval() -> TestResult {
    let mut s = Session::new();
    let (id, link, mut guest) = s.connect();

    // Before asking to join, nothing is allowed.
    link.send(GuestMsg::Open {
        page: Some("p0001".into()),
    })?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.refusals, vec![Refusal::NotApproved]);
    assert!(s.host.locks().is_empty());

    link.send(guest.join("Ola", "ola@example.com"))?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.status, GuestStatus::Waiting);
    assert_eq!(
        s.host.pending(),
        vec![(id, "Ola".to_owned(), "ola@example.com".to_owned())]
    );
    assert!(guest.project.is_none(), "no project before approval");

    // Still waiting: edits are refused and change nothing.
    let mut page = Page::new("p0002", "2", "Hacked");
    place(&mut page, "s1", 10.0);
    link.send(GuestMsg::EditPage { page })?;
    link.send(GuestMsg::EditProject {
        edit: ProjectEdit::RemovePage { id: "p0003".into() },
        seq: 1,
    })?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.refusals.len(), 3);
    assert_eq!(s.host.project(), &demo());
    assert!(s.log.0.borrow().is_empty());

    assert!(s.host.decline(id));
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.status, GuestStatus::Declined);
    assert!(s.hub.is_empty(), "a declined connection is dropped");
    assert!(s.host.pending().is_empty());
    assert!(!s.host.approve(id), "a declined guest cannot be approved later");
    Ok(())
}

#[test]
fn approved_guest_gets_the_project_and_the_others() -> TestResult {
    let mut s = Session::new();
    s.host.open(Some("p0001"))?;
    let (id, _link, guest) = s.join("Ola")?;
    assert_eq!(guest.me, Some(id));
    assert_eq!(guest.project.as_ref(), Some(&demo()));
    assert_eq!(guest.locks.get("p0001"), Some(&HOST));
    assert_eq!(guest.locked_by("p0001").map(|p| p.name.as_str()), Some("Hanna Host"));
    assert_eq!(guest.peers.len(), 2);
    Ok(())
}

#[test]
fn an_open_page_is_read_only_for_the_others() -> TestResult {
    let mut s = Session::new();
    let (a_id, a_link, mut a) = s.join("Ola")?;
    let (b_id, b_link, mut b) = s.join("Kari")?;

    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.can_edit("p0002"));
    assert!(!b.can_edit("p0002"));
    assert_eq!(b.locked_by("p0002").map(|p| p.id), Some(a_id));

    // Kari cannot open it or edit it; the host cannot either.
    b_link.send(b.open(Some("p0002")))?;
    let mut page = Page::new("p0002", "2", "Motor");
    place(&mut page, "s9", 90.0);
    b_link.send(GuestMsg::EditPage { page: page.clone() })?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(
        b.refusals,
        vec![
            Refusal::PageLocked {
                page: "p0002".into(),
                by: a_id
            },
            Refusal::NoLock { page: "p0002".into() },
        ]
    );
    assert_eq!(
        s.host.open(Some("p0002")),
        Err(Refusal::PageLocked {
            page: "p0002".into(),
            by: a_id
        })
    );
    assert_eq!(s.host.edit_page(page), Err(Refusal::NoLock { page: "p0002".into() }));
    assert!(
        b.edit_page(Page::new("p0002", "2", "x")).is_none(),
        "the guest side refuses too"
    );

    // Every other page is free.
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.locks().get("p0003"), Some(&b_id));

    // Switching releases the old page; Kari can take it now.
    a_link.send(a.open(Some("p0001")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.locks().get("p0002"), None);
    b_link.send(b.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.locks().get("p0002"), Some(&b_id));
    assert_eq!(s.host.locks().get("p0003"), None, "one page at a time");
    Ok(())
}

#[test]
fn page_edits_reach_everyone_and_leaving_releases_locks() -> TestResult {
    let mut s = Session::new();
    let (a_id, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 40.0);
    page.number = "99".into(); // ignored: numbering is project-level
    let msg = a.edit_page(page).ok_or("lock")?;
    a_link.send(msg)?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    let on = |p: &Option<Project>| {
        p.as_ref()
            .and_then(|p| p.page("p0002"))
            .map(|p| (p.number.clone(), p.symbols.len()))
    };
    assert_eq!(on(&a.project), Some(("2".into(), 1)));
    assert_eq!(on(&b.project), Some(("2".into(), 1)));
    assert_eq!(s.host.project().page("p0002").map(|p| p.symbols.len()), Some(1));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    let log = s.log.0.borrow().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].by, a_id);
    assert_eq!(log[0].author, "Ola <ola@example.com>");
    assert_eq!(log[0].page.as_deref(), Some("p0002"));

    // Dropping the connection is leaving.
    drop(a_link);
    s.pump(&mut [(&b_link, &mut b)]);
    assert!(s.host.locks().is_empty());
    assert!(b.locks.is_empty());
    assert_eq!(b.peers.len(), 2, "host and Kari");
    Ok(())
}

#[test]
fn project_changes_go_through_the_host_in_order() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (b_id, b_link, mut b) = s.join("Kari")?;
    let tag = wc_core::DeviceTag::parse("-K1")?;
    let device = |d: &str| Device {
        description: d.into(),
        ..Default::default()
    };

    // Both change the same device; the host applies them one after the other.
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("Ola's")),
        before: None,
    }))?;
    b_link.send(b.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("Kari's")),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(
        s.host.project().devices.get(&tag).map(|d| d.description.as_str()),
        Some("Kari's")
    );
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    // Renumbering and adding pages; a removal of a page someone has open is refused.
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "1.5".into())],
    }))?;
    a_link.send(a.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0004", "4", "Valves"),
    }))?;
    a_link.send(a.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0004", "5", "Dup"),
    }))?;
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0003".into() }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let numbers: Vec<_> = s.host.project().pages.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "1.5", "2", "4"]);
    assert!(matches!(a.refusals[0], Refusal::Invalid { .. }));
    assert_eq!(
        a.refusals[1],
        Refusal::PageLocked {
            page: "p0003".into(),
            by: b_id
        }
    );
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    // The holder may remove their own page; the lock goes with it.
    b_link.send(b.edit_project(ProjectEdit::RemovePage { id: "p0003".into() }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(s.host.project().page("p0003").is_none());
    assert!(b.locks.is_empty());
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    let messages: Vec<_> = s.log.0.borrow().iter().map(|c| c.message.clone()).collect();
    assert_eq!(
        messages,
        [
            "Change device -K1",
            "Change device -K1",
            "Renumber 1 pages",
            "Add page 4 Valves",
            "Remove page p0003"
        ]
    );
    Ok(())
}

#[test]
fn closing_the_session_tells_everyone() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0001")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    s.host.close();
    s.pump(&mut [(&a_link, &mut a)]);
    assert_eq!(a.status, GuestStatus::Closed);
    assert!(s.host.locks().is_empty());
    assert!(s.hub.is_empty());
    Ok(())
}

#[test]
fn names_cannot_break_the_author_line() -> TestResult {
    let mut s = Session::new();
    let (id, link, mut guest) = s.connect();
    link.send(guest.join("Eve <evil>\nX", ""))?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(
        s.host.pending(),
        vec![(id, "Eve evilX".to_owned(), "guest@localhost".to_owned())]
    );
    Ok(())
}

#[test]
fn messages_survive_a_json_line() -> TestResult {
    let mut page = Page::new("p0002", "2", "Motor");
    place(&mut page, "s1", 40.0);
    let msgs = vec![
        GuestMsg::Join {
            name: "Ola".into(),
            email: "o@x".into(),
            protocol: crate::PROTOCOL_VERSION,
        },
        GuestMsg::Open { page: None },
        GuestMsg::EditPage { page },
        GuestMsg::EditProject {
            edit: ProjectEdit::Renumber {
                numbers: vec![("p1".into(), "2".into())],
            },
            seq: 7,
        },
        GuestMsg::Leave,
    ];
    for m in msgs {
        let line = encode(&m)?;
        assert!(line.ends_with('\n') && !line.trim_end().contains('\n'));
        assert_eq!(decode::<GuestMsg>(&line)?, m);
    }
    let welcome = HostMsg::Welcome {
        you: 3,
        project: Box::new(Snapshot::from(&demo())),
        locks: [("p0001".to_owned(), 0)].into(),
        peers: vec![Peer {
            id: 0,
            name: "H".into(),
            page: Some("p0001".into()),
        }],
        history: vec![ChangeInfo {
            id: 1,
            by: 0,
            name: "H".into(),
            message: "Edit page 1 Cover".into(),
            page: Some("p0001".into()),
            kind: ChangeKind::Edit,
            reverts: None,
            undone_by: None,
        }],
        protocol: crate::PROTOCOL_VERSION,
    };
    assert_eq!(decode::<HostMsg>(&encode(&welcome)?)?, welcome);
    // A welcome from a host without undo still reads.
    let old = r#"{"type":"welcome","you":1,"project":"#.to_owned()
        + &serde_json::to_string(&Snapshot::from(&demo()))?
        + r#","locks":{},"peers":[]}"#;
    assert!(matches!(decode::<HostMsg>(&old)?, HostMsg::Welcome { history, .. } if history.is_empty()));
    for m in [GuestMsg::Undo, GuestMsg::Redo, GuestMsg::Revert { change: 7 }] {
        assert_eq!(decode::<GuestMsg>(&encode(&m)?)?, m);
    }
    let mut parts = Parts::default();
    parts.pages.insert("p0002".into(), None);
    parts
        .devices
        .insert(wc_core::DeviceTag::parse("-K1")?, Some(Device::default()));
    let restore = HostMsg::ProjectChanged {
        edit: ProjectEdit::Restore { parts: Box::new(parts) },
        by: 2,
        seq: None,
    };
    assert_eq!(decode::<HostMsg>(&encode(&restore)?)?, restore);
    assert!(decode::<GuestMsg>("{\"type\":\"nope\"}").is_err());
    Ok(())
}

#[test]
fn every_change_is_a_commit_by_its_author_and_can_be_reverted() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut project = store::create(dir, "Demo")?;
    project.pages.push(Page::new("p0002", "2", "Motor"));
    project.lock = demo().lock;
    store::save(dir, &project)?;
    let journal = GitJournal::open(dir)?;
    let git = journal.git().clone();
    git.commit("Motor page")?;

    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let mut hub = Hub::new();
    let (link, host_end) = pair();
    let id = hub.add(&mut host, host_end);
    let mut guest = Guest::new();
    link.send(guest.join("Ola", "ola@example.com"))?;
    hub.pump(&mut host);
    host.approve(id);
    hub.pump(&mut host);
    link.drain().into_iter().for_each(|m| guest.handle(m));

    // Ola edits the motor page; the host edits the cover.
    link.send(guest.open(Some("p0002")))?;
    hub.pump(&mut host);
    link.drain().into_iter().for_each(|m| guest.handle(m));
    let mut motor = guest
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut motor, "s1", 40.0);
    link.send(guest.edit_page(motor).ok_or("lock")?)?;
    hub.pump(&mut host);
    let ola_commit = git.head().ok_or("head")?;

    host.open(Some("p0001"))?;
    let mut cover = host.project().page("p0001").cloned().ok_or("cover")?;
    cover.title = "Cover sheet".into();
    host.edit_page(cover)?;
    assert!(host.take_journal_errors().is_empty());

    assert_eq!(
        git.author_and_subject(&ola_commit)?,
        ("Ola <ola@example.com>".into(), "Edit page 2 Motor".into())
    );
    assert_eq!(
        git.author_and_subject("HEAD")?,
        (
            "Hanna Host <hanna@example.com>".into(),
            "Edit page 1 Cover sheet".into()
        )
    );

    // Undo Ola's change only: the motor page is empty again, the host's cover edit stays.
    git.revert(&ola_commit)?;
    let back = store::load(dir)?;
    assert_eq!(back.page("p0002").map(|p| p.symbols.len()), Some(0));
    assert_eq!(back.page("p0001").map(|p| p.title.as_str()), Some("Cover sheet"));
    Ok(())
}

#[test]
fn an_edit_sent_while_switching_pages_is_refused_and_put_right() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(a.can_edit("p0002"));

    // Switching gives the old page up at once: no edit under the old lock.
    a_link.send(a.open(Some("p0003")))?;
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 10.0);
    assert!(!a.can_edit("p0002"));
    assert!(a.edit_page(page.clone()).is_none());

    // An edit that slips through anyway (sent raw, applied to the guest's copy) is refused,
    // and the host sends its own page back so both copies agree.
    if let Some(p) = a.project.as_mut().and_then(|p| p.page_mut("p0002")) {
        *p = page.clone();
    }
    a_link.send(GuestMsg::EditPage { page })?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert_eq!(a.refusals, vec![Refusal::NoLock { page: "p0002".into() }]);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert!(a.can_edit("p0003"));
    Ok(())
}

/// Fails the first `fail` records, then keeps the rest.
struct Flaky {
    fail: usize,
    log: Shared,
}

impl Journal for Flaky {
    fn record(&mut self, project: &Project, change: &Change) -> Result<()> {
        if self.fail > 0 {
            self.fail -= 1;
            return Err(Error::Closed);
        }
        self.log.record(project, change)
    }
}

#[test]
fn a_change_that_cannot_be_recorded_is_undone() -> TestResult {
    let log = Shared::default();
    let journal = Flaky {
        fail: 2,
        log: log.clone(),
    };
    let mut s = Session {
        host: Host::new(demo(), "Hanna Host", "h@x.no", Box::new(journal)),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    // Ola's page edit and device change both fail to record: both are undone.
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 10.0);
    a_link.send(a.edit_page(page).ok_or("lock")?)?;
    let tag = wc_core::DeviceTag::parse("-K1")?;
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(Device::default()),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.project(), &demo());
    assert_eq!(a.project.as_ref(), Some(s.host.project()), "Ola's copy is put right");
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    assert!(matches!(
        a.refusals[..],
        [Refusal::NotRecorded { .. }, Refusal::NotRecorded { .. }]
    ));
    assert_eq!(s.host.take_journal_errors().len(), 2);

    // Kari's next change is recorded on its own, not together with Ola's.
    b_link.send(b.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0009", "9", "Spare"),
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let log = s.log.0.borrow().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].author, "Kari <kari@example.com>");
    assert!(s.host.project().page("p0002").is_some_and(|p| p.symbols.is_empty()));
    assert!(!s.host.project().devices.contains_key(&tag));
    Ok(())
}

#[test]
fn a_refused_project_edit_is_taken_back_from_the_guests_copy() -> TestResult {
    let log = Shared::default();
    let mut s = Session {
        host: Host::new(
            demo(),
            "Hanna Host",
            "h@x.no",
            Box::new(Flaky {
                fail: 1,
                log: log.clone(),
            }),
        ),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    // Applied to Ola's copy at once, then not recorded on the host.
    let tag = wc_core::DeviceTag::parse("-K1")?;
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(Device::default()),
        before: None,
    }))?;
    assert!(a.project.as_ref().is_some_and(|p| p.devices.contains_key(&tag)));
    // Refused by the host's checks: a page someone else has open, a page that is not there.
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0003".into() }))?;
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0002".into(), "20".into()), ("p0099".into(), "99".into())],
    }))?;
    assert!(a.project.as_ref().is_some_and(|p| p.page("p0003").is_none()));
    assert_eq!(a.unanswered_edits(), 3);
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(matches!(
        a.refusals[..],
        [
            Refusal::NotRecorded { .. },
            Refusal::PageLocked { .. },
            Refusal::UnknownPage { .. }
        ]
    ));
    assert_eq!(s.host.project(), &demo());
    assert_eq!(a.project.as_ref(), Some(s.host.project()), "Ola's copy is put right");
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    assert_eq!(a.unanswered_edits(), 0);

    // The same device again is recorded now, and reaches everyone.
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(Device::default()),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(s.host.project().devices.contains_key(&tag));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn a_refused_edit_does_not_take_back_work_on_the_page_the_guest_has_open() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0002".into(), "20".into()), ("p0099".into(), "99".into())],
    }))?;
    // Drawn before the refusal arrives: the put-back page must not undo it.
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 10.0);
    a_link.send(a.edit_page(page).ok_or("lock")?)?;
    s.hub.pump(&mut s.host);
    let mut refused = false;
    for msg in a_link.drain() {
        refused |= matches!(msg, HostMsg::Refused { edit: Some(1), .. });
        a.handle(msg);
        if refused {
            // Also right after the refusal, before the page edit's answer.
            let mine = a.project.as_ref().and_then(|p| p.page("p0002")).ok_or("page")?;
            assert_eq!((mine.number.as_str(), mine.symbols.len()), ("2", 1));
        }
    }
    assert!(refused);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn a_refused_removal_and_new_page_bring_back_the_hosts_page_the_guest_had_open() -> TestResult {
    let log = Shared::default();
    let mut s = Session {
        host: Host::new(
            demo(),
            "Hanna Host",
            "h@x.no",
            Box::new(Flaky {
                fail: 1,
                log: log.clone(),
            }),
        ),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    let old = s.host.project().page("p0002").cloned().ok_or("page")?;
    // The removal is not recorded, so the host keeps the old page and refuses the new one.
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0002".into() }))?;
    a_link.send(a.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0002", "2", "New"),
    }))?;
    assert!(
        a.project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .is_some_and(|p| p.title == "New")
    );
    s.pump(&mut [(&a_link, &mut a)]);
    assert_eq!(a.refusals.len(), 2);
    assert_eq!(s.host.project().page("p0002"), Some(&old));
    assert_eq!(a.project.as_ref(), Some(s.host.project()), "the old page is back");
    assert_eq!(a.unanswered_edits(), 0);
    Ok(())
}

#[test]
fn adding_a_page_that_is_there_already_does_not_take_back_work_on_it() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    // The page is there already: nothing changes here, and the host refuses it.
    a_link.send(a.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0002", "2", "Again"),
    }))?;
    let draw = |a: &mut Guest, id: &str, x: f64| -> std::result::Result<GuestMsg, Box<dyn std::error::Error>> {
        let mut page = a
            .project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .cloned()
            .ok_or("page")?;
        place(&mut page, id, x);
        Ok(a.edit_page(page).ok_or("lock")?)
    };
    a_link.send(draw(&mut a, "s1", 10.0)?)?;
    s.hub.pump(&mut s.host);
    let mut refused = false;
    for msg in a_link.drain() {
        let refusal = matches!(msg, HostMsg::Refused { edit: Some(1), .. });
        a.handle(msg);
        if refusal {
            refused = true;
            let mine = a.project.as_ref().and_then(|p| p.page("p0002")).ok_or("page")?;
            assert_eq!(mine.symbols.len(), 1, "the drawing is kept");
            // Drawn again before the first drawing's answer arrives.
            a_link.send(draw(&mut a, "s2", 20.0)?)?;
        }
    }
    assert!(refused);
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(s.host.project().page("p0002").is_some_and(|p| p.symbols.len() == 2));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(a.unanswered_edits(), 0);
    Ok(())
}

#[test]
fn work_on_the_page_put_back_by_one_refusal_survives_the_next() -> TestResult {
    let log = Shared::default();
    let mut s = Session {
        host: Host::new(
            demo(),
            "Hanna Host",
            "h@x.no",
            Box::new(Flaky {
                fail: 1,
                log: log.clone(),
            }),
        ),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0002".into() }))?;
    a_link.send(a.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0002", "2", "New"),
    }))?;
    s.hub.pump(&mut s.host);
    let mut refusals = 0;
    for msg in a_link.drain() {
        let refused = matches!(msg, HostMsg::Refused { edit: Some(_), .. });
        a.handle(msg);
        if !refused {
            continue;
        }
        refusals += 1;
        let mine = a
            .project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .cloned()
            .ok_or("page")?;
        if refusals == 1 {
            // The host's page is back; drawn on before the second refusal arrives.
            assert_ne!(mine.title, "New");
            let mut page = mine;
            place(&mut page, "s1", 10.0);
            a_link.send(a.edit_page(page).ok_or("lock")?)?;
        } else {
            assert_eq!(mine.symbols.len(), 1, "the drawing is kept");
        }
    }
    assert_eq!(refusals, 2);
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(s.host.project().page("p0002").is_some_and(|p| p.symbols.len() == 1));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(a.unanswered_edits(), 0);
    Ok(())
}

#[test]
fn a_project_edit_before_approval_is_answered() -> TestResult {
    let mut s = Session::new();
    let (id, link, mut guest) = s.connect();
    link.send(guest.join("Ola", "ola@example.com"))?;
    s.pump(&mut [(&link, &mut guest)]);
    link.send(guest.edit_project(ProjectEdit::RemovePage { id: "p0002".into() }))?;
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.refusals, vec![Refusal::NotApproved]);
    assert_eq!(guest.unanswered_edits(), 0);
    assert!(s.host.approve(id));
    s.pump(&mut [(&link, &mut guest)]);
    assert_eq!(guest.unanswered_edits(), 0);
    Ok(())
}

#[test]
fn every_project_edit_of_a_guest_gets_exactly_one_answer() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let device = ProjectEdit::SetDevice {
        tag: wc_core::DeviceTag::parse("-K1")?,
        device: Some(Device::default()),
        before: None,
    };
    // Applied, no change (the same again), refused, and a whole-page edit applied.
    a_link.send(a.edit_project(device.clone()))?;
    a_link.send(a.edit_project(device))?;
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0099".into() }))?;
    let mut motor = s.host.project().page("p0002").cloned().ok_or("page")?;
    let before = motor.clone();
    place(&mut motor, "s1", 10.0);
    a_link.send(a.edit_project(ProjectEdit::SetPages {
        pages: vec![motor],
        before: vec![before],
    }))?;
    s.hub.pump(&mut s.host);
    let mut answers: Vec<u64> = Vec::new();
    for msg in a_link.drain() {
        match &msg {
            HostMsg::ProjectChanged { seq: Some(n), .. } | HostMsg::Unchanged { seq: n } => answers.push(*n),
            HostMsg::Refused { edit: Some(n), .. } => answers.push(*n),
            _ => {}
        }
        a.handle(msg);
    }
    assert_eq!(answers, [1, 2, 3, 4]);
    assert_eq!(a.unanswered_edits(), 0);
    // The others' copies of the change carry no number.
    let others: Vec<HostMsg> = b_link.drain();
    assert!(
        others
            .iter()
            .all(|m| !matches!(m, HostMsg::ProjectChanged { seq: Some(_), .. })),
        "{others:?}"
    );
    for m in others {
        b.handle(m);
    }
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn comments_and_panels_go_through_the_host() -> TestResult {
    use wc_core::panel::Panel;
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let comment = |id: &str, page: &str| Comment {
        id: id.into(),
        page: page.into(),
        at: None,
        author: "Ola".into(),
        time: 0,
        text: "check this".into(),
        resolved: false,
        replies: Vec::new(),
    };
    let panel = |id: &str, name: &str| Panel {
        id: id.into(),
        name: name.into(),
        width: 600.0,
        height: 800.0,
        items: Vec::new(),
        enclosure: None,
        location: None,
        door: false,
    };

    // Comments are put on the page named by the edit, whatever page they claim.
    a_link.send(a.edit_project(ProjectEdit::SetComments {
        page: "p0002".into(),
        comments: vec![comment("c1", "p0003")],
        before: None,
    }))?;
    // A comment id used on another page, and one used twice, are refused.
    b_link.send(b.edit_project(ProjectEdit::SetComments {
        page: "p0003".into(),
        comments: vec![comment("c1", "p0003")],
        before: None,
    }))?;
    b_link.send(b.edit_project(ProjectEdit::SetComments {
        page: "p0001".into(),
        comments: vec![comment("c7", "p0001"), comment("c7", "p0001")],
        before: None,
    }))?;
    a_link.send(a.edit_project(ProjectEdit::SetPanel {
        panel: panel("cab1", "Cabinet"),
        before: None,
    }))?;
    a_link.send(a.edit_project(ProjectEdit::SetPanel {
        panel: panel("cab1", "Main cabinet"),
        before: None,
    }))?;
    a_link.send(a.edit_project(ProjectEdit::SetPanel {
        panel: panel("cab2", "Field box"),
        before: None,
    }))?;
    a_link.send(a.edit_project(ProjectEdit::SetPanel {
        panel: panel("../evil", "Bad"),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    b_link.send(b.edit_project(ProjectEdit::RemovePanel { id: "cab2".into() }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    let p = s.host.project();
    assert_eq!(p.comments.len(), 1);
    assert_eq!(
        (p.comments[0].id.as_str(), p.comments[0].page.as_str()),
        ("c1", "p0002")
    );
    let panels: Vec<_> = p.panels.iter().map(|x| (x.id.as_str(), x.name.as_str())).collect();
    assert_eq!(panels, [("cab1", "Main cabinet")]);
    assert!(matches!(
        b.refusals[..],
        [Refusal::Invalid { .. }, Refusal::Invalid { .. }]
    ));
    assert!(matches!(a.refusals[..], [Refusal::Invalid { .. }]));
    assert_eq!(a.project.as_ref(), Some(p));
    assert_eq!(b.project.as_ref(), Some(p));
    let messages: Vec<_> = s.log.0.borrow().iter().map(|c| c.message.clone()).collect();
    assert_eq!(
        messages,
        [
            "Comments on page p0002",
            "Change panel cab1",
            "Change panel cab1",
            "Change panel cab2",
            "Remove panel cab2"
        ]
    );
    Ok(())
}

#[test]
fn leaving_drops_the_connection() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0001")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    a_link.send(GuestMsg::Leave)?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(s.hub.is_empty());
    assert!(s.host.locks().is_empty());
    assert_eq!(s.host.peers().len(), 1);
    Ok(())
}

#[test]
fn a_refused_switch_releases_the_old_page_everywhere() -> TestResult {
    let mut s = Session::new();
    let (a_id, a_link, mut a) = s.join("Ola")?;
    let (b_id, b_link, mut b) = s.join("Kari")?;
    a_link.send(a.open(Some("p0002")))?;
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.can_edit("p0002"));

    // Ola asks for Kari's page: refused, and Ola's old page is free on every side.
    a_link.send(a.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(
        a.refusals,
        vec![Refusal::PageLocked {
            page: "p0003".into(),
            by: b_id
        }]
    );
    assert_eq!(s.host.locks().get("p0002"), None);
    assert_eq!(a.locks, s.host.locks().clone());
    assert_eq!(b.locks, s.host.locks().clone());
    assert!(s.host.peers().iter().any(|p| p.id == a_id && p.page.is_none()));
    b_link.send(b.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(b.can_edit("p0002"), "the old page can be taken");
    Ok(())
}

#[test]
fn a_later_accepted_edit_wins_over_an_earlier_refused_one() -> TestResult {
    let log = Shared::default();
    let mut s = Session {
        host: Host::new(
            demo(),
            "Hanna Host",
            "h@x.no",
            Box::new(Flaky {
                fail: 1,
                log: log.clone(),
            }),
        ),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);

    // Two edits sent before any answer; only the first fails to record.
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 10.0);
    a_link.send(a.edit_page(page.clone()).ok_or("lock")?)?;
    place(&mut page, "s2", 20.0);
    a_link.send(a.edit_page(page).ok_or("lock")?)?;
    s.pump(&mut [(&a_link, &mut a)]);
    let kept = s.host.project().page("p0002").ok_or("page")?;
    assert_eq!(kept.symbols.len(), 2, "the second edit holds both symbols");
    assert_eq!(a.project.as_ref().and_then(|p| p.page("p0002")), Some(kept));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_failed_commit_leaves_the_folder_as_it_was() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    journal.git().commit("start")?;
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(dir.join(".git/hooks"))?;
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;

    let mut host = Host::new(project.clone(), "Hanna Host", "hanna@example.com", Box::new(journal));
    let added = host.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0009", "9", "Spare"),
    });
    assert!(matches!(added, Err(Refusal::NotRecorded { .. })), "{added:?}");
    assert_eq!(host.project(), &project);
    assert_eq!(store::load(dir)?, project, "the saved files are put back too");
    let staged = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["diff", "--cached", "--name-only"])
        .output()?;
    assert!(
        staged.status.success(),
        "git diff --cached failed: {}",
        String::from_utf8_lossy(&staged.stderr)
    );
    assert!(
        staged.stdout.is_empty(),
        "nothing of the refused change stays staged: {}",
        String::from_utf8_lossy(&staged.stdout)
    );
    Ok(())
}

#[test]
fn an_old_lock_list_does_not_reopen_a_page_while_switching() -> TestResult {
    let mut s = Session::new();
    let (a_id, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(a.can_edit("p0002"));

    a_link.send(a.open(Some("p0003")))?;
    // A lock list sent before the host saw the switch arrives now.
    a.handle(HostMsg::Locks {
        locks: [("p0002".to_owned(), a_id)].into_iter().collect(),
    });
    assert!(!a.can_edit("p0002"), "no edits while the switch is unanswered");
    let page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    assert!(a.edit_page(page).is_none());
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(a.can_edit("p0003"));
    assert!(!a.can_edit("p0002"));
    Ok(())
}

#[test]
fn an_edit_made_after_an_old_answer_keeps_the_newer_work() -> TestResult {
    let log = Shared::default();
    let mut s = Session {
        host: Host::new(
            demo(),
            "Hanna Host",
            "h@x.no",
            Box::new(Flaky {
                fail: 1,
                log: log.clone(),
            }),
        ),
        hub: Hub::new(),
        log,
    };
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);

    // Edit A (will fail to record) and edit B go out; the host answers both.
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place(&mut page, "s1", 10.0);
    a_link.send(a.edit_page(page.clone()).ok_or("lock")?)?;
    place(&mut page, "s2", 20.0);
    a_link.send(a.edit_page(page).ok_or("lock")?)?;
    s.hub.pump(&mut s.host);
    let mut answers = a_link.drain().into_iter();
    // Only the answer to A is read before Ola makes edit C from the copy.
    for msg in answers.by_ref() {
        let is_page = matches!(msg, HostMsg::PageChanged { .. });
        a.handle(msg);
        if is_page {
            break;
        }
    }
    let mut c = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    assert_eq!(c.symbols.len(), 2, "the answer to A did not wipe B from the copy");
    place(&mut c, "s3", 30.0);
    a_link.send(a.edit_page(c).ok_or("lock")?)?;
    answers.for_each(|m| a.handle(m));
    s.pump(&mut [(&a_link, &mut a)]);
    let kept = s.host.project().page("p0002").ok_or("page")?;
    assert_eq!(kept.symbols.len(), 3, "B and C are both kept");
    assert_eq!(a.project.as_ref().and_then(|p| p.page("p0002")), Some(kept));
    Ok(())
}

/// Whole sessions over real sockets on this computer.
mod network {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::net::{Listener, connect};

    const PATIENCE: Duration = Duration::from_secs(10);

    fn listen() -> std::result::Result<(Listener, std::net::SocketAddr), Box<dyn std::error::Error>> {
        let l = Listener::bind("127.0.0.1:0")?;
        let addr = l.local_addr()?;
        Ok((l, addr))
    }

    /// Accept, deliver everything both ways and give the socket threads a moment.
    fn step(s: &mut Session, l: &mut Listener, guests: &mut [(&GuestLink, &mut Guest)]) {
        l.accept(&mut s.hub, &mut s.host);
        s.pump(guests);
        std::thread::sleep(Duration::from_millis(5));
    }

    #[test]
    fn two_guests_over_tcp_one_approved_one_declined() -> TestResult {
        let mut s = Session::new();
        let (mut l, addr) = listen()?;

        let a_link = connect(addr)?;
        let mut a = Guest::new();
        let b_link = connect(addr)?;
        let mut b = Guest::new();
        a_link.send(a.join("Ola", "ola@example.com"))?;
        b_link.send(b.join("Kari", "kari@example.com"))?;

        let start = Instant::now();
        while s.host.pending().len() < 2 && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a), (&b_link, &mut b)]);
        }
        let pending = s.host.pending();
        let id_of = |name: &str| pending.iter().find(|p| p.1 == name).map(|p| p.0).ok_or("pending");
        let (a_id, b_id) = (id_of("Ola")?, id_of("Kari")?);
        assert!(s.host.approve(a_id));
        assert!(s.host.decline(b_id));

        let start = Instant::now();
        while (a.status != GuestStatus::Joined || b.status != GuestStatus::Declined) && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a), (&b_link, &mut b)]);
        }
        assert_eq!(a.status, GuestStatus::Joined);
        assert_eq!(a.project.as_ref(), Some(&demo()), "the project travels on joining");
        assert_eq!(b.status, GuestStatus::Declined);
        assert!(b.project.is_none());
        assert_eq!(s.hub.len(), 1, "the declined connection is dropped");

        // The declined guest's socket is closed by the host.
        let start = Instant::now();
        let mut closed = false;
        while !closed && start.elapsed() < PATIENCE {
            closed = matches!(b_link.try_recv(), Err(Error::Closed));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(closed);

        // Ola opens a page and edits it.
        a_link.send(a.open(Some("p0002")))?;
        let start = Instant::now();
        while !a.can_edit("p0002") && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a)]);
        }
        let mut page = a
            .project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .cloned()
            .ok_or("page")?;
        place(&mut page, "s1", 40.0);
        a_link.send(a.edit_page(page).ok_or("lock")?)?;
        let start = Instant::now();
        while s.log.0.borrow().is_empty() && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a)]);
        }
        step(&mut s, &mut l, &mut [(&a_link, &mut a)]);
        assert_eq!(s.host.project().page("p0002").map(|p| p.symbols.len()), Some(1));
        assert_eq!(a.project.as_ref(), Some(s.host.project()));
        assert_eq!(s.log.0.borrow()[0].author, "Ola <ola@example.com>");
        Ok(())
    }

    #[test]
    fn a_dropped_socket_releases_its_locks() -> TestResult {
        let mut s = Session::new();
        let (mut l, addr) = listen()?;
        let a_link = connect(addr)?;
        let mut a = Guest::new();
        a_link.send(a.join("Ola", "ola@example.com"))?;
        let start = Instant::now();
        while s.host.pending().is_empty() && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a)]);
        }
        let id = s.host.pending().first().map(|p| p.0).ok_or("pending")?;
        assert!(s.host.approve(id));
        a_link.send(a.open(Some("p0003")))?;
        let start = Instant::now();
        while s.host.locks().get("p0003") != Some(&id) && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&a_link, &mut a)]);
        }
        assert_eq!(s.host.locks().get("p0003"), Some(&id));

        drop(a_link);
        let start = Instant::now();
        while !s.host.locks().is_empty() && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut []);
        }
        assert!(s.host.locks().is_empty());
        assert!(s.hub.is_empty());
        assert!(s.host.open(Some("p0003")).is_ok(), "the page is free again");
        Ok(())
    }

    /// Read until the other side closes; true when it did within the patience.
    fn closed_by_peer(mut raw: TcpStream) -> std::io::Result<bool> {
        raw.set_read_timeout(Some(PATIENCE))?;
        let mut buf = [0u8; 4096];
        loop {
            match raw.read(&mut buf) {
                Ok(0) => return Ok(true),
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => return Ok(true),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Ok(false);
                }
                Err(e) => return Err(e),
            }
        }
    }

    #[test]
    fn a_bad_line_closes_only_that_connection() -> TestResult {
        let mut s = Session::new();
        let (mut l, addr) = listen()?;
        l.set_max_line(1024);

        let good = connect(addr)?;
        let mut g = Guest::new();
        good.send(g.join("Ola", "ola@example.com"))?;

        let mut long = TcpStream::connect(addr)?;
        let mut junk = TcpStream::connect(addr)?;
        let start = Instant::now();
        while (s.hub.len() < 3 || s.host.pending().is_empty()) && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&good, &mut g)]);
        }
        assert_eq!(s.hub.len(), 3);
        let id = s.host.pending().first().map(|p| p.0).ok_or("pending")?;
        assert!(s.host.approve(id));

        // One sends a line with no end past the limit, the other a line that is not a message.
        long.write_all(&vec![b'x'; 4096])?;
        junk.write_all(b"{\"this is\": \"not a message\"}\n")?;
        let start = Instant::now();
        while s.hub.len() > 1 && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&good, &mut g)]);
        }
        assert_eq!(s.hub.len(), 1, "both bad connections are dropped");
        assert!(closed_by_peer(long)?);
        assert!(closed_by_peer(junk)?);

        // The good guest carries on.
        good.send(g.open(Some("p0001")))?;
        let start = Instant::now();
        while !g.can_edit("p0001") && start.elapsed() < PATIENCE {
            step(&mut s, &mut l, &mut [(&good, &mut g)]);
        }
        assert_eq!(g.status, GuestStatus::Joined);
        assert!(g.can_edit("p0001"));
        Ok(())
    }
}

/// Finding sessions on the network, with beacons sent to a browser on this computer.
mod discovery {
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    use super::TestResult;
    use crate::discovery::{Announcer, Beacon, Browser, MAX_BEACON, Session};
    use crate::net::{Listener, connect};

    const EVERY: Duration = Duration::from_millis(50);
    const FORGET: Duration = Duration::from_millis(400);
    const PATIENCE: Duration = Duration::from_secs(10);

    fn beacon(project: &str, host: &str, port: u16) -> Beacon {
        Beacon {
            project: project.into(),
            host: host.into(),
            port,
            protocol: crate::PROTOCOL_VERSION,
        }
    }

    /// Poll until `done` holds for the list, or fail after a while.
    fn poll_until(b: &mut Browser, done: impl Fn(&[Session]) -> bool) -> std::result::Result<Vec<Session>, String> {
        let start = Instant::now();
        loop {
            let list = b.poll().map_err(|e| e.to_string())?;
            if done(&list) {
                return Ok(list);
            }
            if start.elapsed() > PATIENCE {
                return Err(format!("gave up waiting; last list {list:?}"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn two_announced_sessions_are_listed_and_a_stopped_one_is_forgotten() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let to = b.local_addr()?;
        let pumps = Announcer::start_to(beacon("Pump station", "Ola", 7001), to, EVERY)?;
        let mill = Announcer::start_to(beacon("Mill", "Kari", 7002), to, EVERY)?;
        let list = poll_until(&mut b, |l| l.len() == 2)?;
        assert_eq!(
            list.iter()
                .map(|s| (s.project.as_str(), s.host.as_str(), s.addr.port()))
                .collect::<Vec<_>>(),
            [("Mill", "Kari", 7002), ("Pump station", "Ola", 7001)]
        );
        assert!(
            list.iter().all(|s| s.addr.ip().is_loopback()),
            "joined at the sender's address"
        );

        mill.stop();
        let list = poll_until(&mut b, |l| l.len() == 1)?;
        assert_eq!(list[0].project, "Pump station", "the running one stays");
        drop(pumps);
        poll_until(&mut b, <[Session]>::is_empty)?;
        Ok(())
    }

    #[test]
    fn nothing_is_heard_unless_sharing_was_turned_on_and_other_traffic_is_ignored() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let to = b.local_addr()?;
        assert!(b.poll()?.is_empty(), "no announcer, no session");
        let other = std::net::UdpSocket::bind("127.0.0.1:0")?;
        other.send_to(b"hello", to)?;
        other.send_to(br#"{"magic":"something-else","project":"x","host":"y","port":1}"#, to)?;
        // A real beacon sent after them shows the browser has read the other two.
        other.send_to(&beacon("Control", "Ola", 7003).encode(), to)?;
        let list = poll_until(&mut b, |l| !l.is_empty())?;
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].project, "Control");
        Ok(())
    }

    #[test]
    fn an_announcement_longer_than_a_browser_reads_is_refused() -> TestResult {
        let to: SocketAddr = "127.0.0.1:9".parse()?;
        let fixed = beacon("", "Ola", 7001).encode().len();
        let at_limit = beacon(&"P".repeat(MAX_BEACON - fixed), "Ola", 7001);
        assert_eq!(at_limit.encode().len(), MAX_BEACON);
        Announcer::start_to(at_limit, to, EVERY)?.stop();
        let over = beacon(&"P".repeat(MAX_BEACON - fixed + 1), "Ola", 7001);
        let err = Announcer::start_to(over, to, EVERY).err().ok_or("accepted")?;
        assert!(err.to_string().contains(&MAX_BEACON.to_string()), "{err}");
        Ok(())
    }

    #[test]
    fn names_that_fit_before_the_version_was_announced_still_fit() -> TestResult {
        // The beacon as it was written before the version field: 2048 bytes at most.
        #[derive(serde::Serialize)]
        struct Old<'a> {
            magic: &'a str,
            project: &'a str,
            host: &'a str,
            port: u16,
        }
        let old_len = |project: &str| -> std::result::Result<usize, serde_json::Error> {
            Ok(serde_json::to_vec(&Old {
                magic: "wiringcraft-session",
                project,
                host: "Ola",
                port: 65535,
            })?
            .len())
        };
        let room = 2048 - old_len("")?;
        let project = "P".repeat(room);
        assert_eq!(old_len(&project)?, 2048);
        let b = Beacon {
            port: 65535,
            protocol: u32::MAX,
            ..beacon(&project, "Ola", 1)
        };
        assert!(b.encode().len() <= MAX_BEACON, "{}", b.encode().len());
        // It is sent, and a browser reads it whole.
        let mut browser = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let to = browser.local_addr()?;
        let announcer = Announcer::start_to(b, to, EVERY)?;
        let list = poll_until(&mut browser, |l| !l.is_empty())?;
        announcer.stop();
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].project, project);
        assert_eq!(list[0].host, "Ola");
        assert_eq!(list[0].addr.port(), 65535);
        assert_eq!(list[0].protocol, u32::MAX);
        Ok(())
    }

    #[test]
    fn a_flood_of_datagrams_does_not_hold_up_a_poll() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let to = b.local_addr()?;
        let other = std::net::UdpSocket::bind("127.0.0.1:0")?;
        for _ in 0..2_000 {
            other.send_to(b"noise", to)?;
        }
        let start = Instant::now();
        assert!(b.poll()?.is_empty());
        assert!(start.elapsed() < Duration::from_secs(1));
        Ok(())
    }

    #[test]
    fn one_poll_reads_at_most_its_budget_from_a_queue_that_never_empties() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let from: SocketAddr = "127.0.0.1:5000".parse()?;
        let mut calls = 0usize;
        let read = b.receive(|buf| {
            calls += 1;
            buf[..5].copy_from_slice(b"noise");
            Ok((5, from))
        })?;
        assert_eq!(read, crate::discovery::MAX_PER_POLL);
        assert_eq!(calls, crate::discovery::MAX_PER_POLL);

        // A beacon behind the budget is picked up by the next poll, not lost.
        let wire = beacon("Control", "Ola", 7003).encode();
        let mut left = 3;
        b.receive(|buf| {
            if left == 0 {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            left -= 1;
            buf[..wire.len()].copy_from_slice(&wire);
            Ok((wire.len(), from))
        })?;
        let list = b.poll()?;
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].addr, SocketAddr::new(from.ip(), 7003));
        assert_eq!(list[0].protocol, crate::PROTOCOL_VERSION);
        Ok(())
    }

    #[test]
    fn a_listed_session_name_has_no_control_characters() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let from: SocketAddr = "127.0.0.1:5000".parse()?;
        let wire = beacon("Pump\nstation\u{1b}[2J", "\tOla\r\n", 7004).encode();
        let mut sent = false;
        b.receive(|buf| {
            if sent {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            sent = true;
            buf[..wire.len()].copy_from_slice(&wire);
            Ok((wire.len(), from))
        })?;
        let list = b.poll()?;
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].project, "Pump station [2J");
        assert_eq!(list[0].host, "Ola");
        Ok(())
    }

    #[test]
    fn the_session_list_stops_at_its_limit_and_keeps_refreshing_listed_sessions() -> TestResult {
        use crate::discovery::MAX_SESSIONS;
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let from: SocketAddr = "192.168.1.40:5000".parse()?;
        let feed = |b: &mut Browser, ports: Vec<u16>, project: &str| -> TestResult {
            let mut ports = ports.into_iter();
            let project = project.to_string();
            b.receive(|buf| {
                let Some(port) = ports.next() else {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                };
                let wire = beacon(&project, "Ola", port).encode();
                buf[..wire.len()].copy_from_slice(&wire);
                Ok((wire.len(), from))
            })?;
            Ok(())
        };
        // Twice the limit of distinct sessions, fed over several polls' worth of reads.
        let ports: Vec<u16> = (0..MAX_SESSIONS * 2)
            .map(|i| 10_000 + u16::try_from(i).unwrap_or(0))
            .collect();
        for chunk in ports.chunks(crate::discovery::MAX_PER_POLL) {
            feed(&mut b, chunk.to_vec(), "Flood")?;
        }
        let list = b.poll()?;
        assert_eq!(list.len(), MAX_SESSIONS);
        assert!(list.iter().all(|s| s.addr.port() < 10_000 + 256), "the first ones stay");

        // A session already listed is still refreshed while the list is full.
        feed(&mut b, vec![10_000], "Renamed")?;
        let list = b.poll()?;
        assert_eq!(list.len(), MAX_SESSIONS);
        let first = list.iter().find(|s| s.addr.port() == 10_000);
        assert_eq!(first.map(|s| s.project.as_str()), Some("Renamed"));
        Ok(())
    }

    #[test]
    fn a_full_session_list_takes_new_sessions_once_old_ones_are_forgotten() -> TestResult {
        use crate::discovery::MAX_SESSIONS;
        // A timeout no pause of the test thread comes near, so the new session stays fresh.
        let forget = Duration::from_secs(60);
        let mut b = Browser::bind("127.0.0.1:0".parse()?, forget)?;
        let from: SocketAddr = "192.168.1.41:5000".parse()?;
        let send = |b: &mut Browser, ports: std::ops::Range<usize>| -> TestResult {
            let mut ports = ports;
            b.receive(|buf| {
                let Some(i) = ports.next() else {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                };
                let port = 20_000 + u16::try_from(i).unwrap_or(0);
                let wire = beacon("Old", "Ola", port).encode();
                buf[..wire.len()].copy_from_slice(&wire);
                Ok((wire.len(), from))
            })?;
            Ok(())
        };
        send(&mut b, 0..MAX_SESSIONS)?;
        // Silent for longer than the timeout, without waiting on the clock.
        b.age(forget * 2);
        // No poll in between: the full list makes room by forgetting the silent sessions.
        send(&mut b, MAX_SESSIONS..MAX_SESSIONS + 1)?;
        let list = b.poll()?;
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].addr.port(), 20_000 + u16::try_from(MAX_SESSIONS).unwrap_or(0));
        Ok(())
    }

    #[test]
    fn a_beacon_from_an_older_build_reads_as_version_0() -> TestResult {
        let mut b = Browser::bind("127.0.0.1:0".parse()?, FORGET)?;
        let from: SocketAddr = "192.168.1.30:5000".parse()?;
        let wire = br#"{"magic":"wiringcraft-session","project":"Old","host":"Kari","port":7004}"#.to_vec();
        let mut sent = false;
        b.receive(|buf| {
            if sent {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            sent = true;
            buf[..wire.len()].copy_from_slice(&wire);
            Ok((wire.len(), from))
        })?;
        let list = b.poll()?;
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].protocol, 0);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failing_announcement_keeps_its_reason() -> TestResult {
        // Port 0 cannot be sent to.
        let a = Announcer::start_to(beacon("P", "Ola", 7001), "127.0.0.1:0".parse()?, EVERY)?;
        let start = Instant::now();
        while a.last_error().is_none() && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(a.last_error().is_some());
        Ok(())
    }

    #[test]
    fn joining_by_a_typed_address_works_without_discovery() -> TestResult {
        let l = Listener::bind("127.0.0.1:0")?;
        let port = l.local_addr()?.port();
        // What a person types when the network passes no broadcasts.
        let typed = format!(" 127.0.0.1:{port} ");
        let addr: SocketAddr = typed.trim().parse()?;
        assert!(connect(addr).is_ok());
        Ok(())
    }
}

#[test]
fn project_properties_go_through_the_host() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let mut meta = s.host.project().meta.clone();
    meta.name = "Pump station".into();
    meta.title_block.insert("customer".into(), "Kommune".into());
    a_link.send(a.edit_project(ProjectEdit::SetMeta {
        meta: Box::new(meta.clone()),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.project().meta, meta);
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    let messages: Vec<_> = s.log.0.borrow().iter().map(|c| c.message.clone()).collect();
    assert_eq!(messages, ["Change project properties"]);
    Ok(())
}

#[test]
fn only_the_host_changes_the_library_locations() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let libraries = s.host.project().meta.libraries.clone();
    // A guest points the project at a share of its choosing: the host would open it.
    let mut meta = s.host.project().meta.clone();
    meta.name = "Pump station".into();
    meta.libraries.insert(
        0,
        wc_core::project::LibrarySource {
            name: "shared".into(),
            kind: "folder".into(),
            location: r"\\guest-pc\symbols".into(),
            reference: None,
        },
    );
    a_link.send(a.edit_project(ProjectEdit::SetMeta {
        meta: Box::new(meta.clone()),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert_eq!(a.refusals.len(), 1, "{:?}", a.refusals);
    assert!(format!("{:?}", a.refusals[0]).contains("library locations"));
    assert_eq!(
        s.host.project().meta.libraries,
        libraries,
        "the host's libraries are kept"
    );
    assert_ne!(s.host.project().meta.name, "Pump station", "the whole edit is refused");
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    // The host itself still can.
    s.host.edit_project(ProjectEdit::SetMeta {
        meta: Box::new(meta.clone()),
        before: None,
    })?;
    assert_eq!(s.host.project().meta, meta);
    Ok(())
}

#[test]
fn several_pages_change_in_one_commit_unless_someone_else_has_one_open() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (b_id, b_link, mut b) = s.join("Kari")?;
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    let edited = |id: &str, number: &str, x: f64| -> std::result::Result<Page, String> {
        let mut p = s.host.project().page(id).ok_or("no page")?.clone();
        place(&mut p, "s1", x);
        // A stale display number never changes the page's number.
        p.number = number.into();
        Ok(p)
    };
    let cover = edited("p0001", "99", 10.0)?;
    let motor = edited("p0002", "98", 20.0)?;
    let pump = edited("p0003", "97", 30.0)?;
    let was = |p: &Project, ids: &[&str]| -> Vec<Page> { ids.iter().filter_map(|id| p.page(id).cloned()).collect() };

    // One of the pages is Kari's: nothing of the change is applied.
    a_link.send(a.edit_project(ProjectEdit::SetPages {
        pages: vec![cover.clone(), pump],
        before: was(s.host.project(), &["p0001", "p0003"]),
    }))?;
    // The same page twice is not a valid change.
    a_link.send(a.edit_project(ProjectEdit::SetPages {
        pages: vec![cover.clone(), cover.clone()],
        before: was(s.host.project(), &["p0001", "p0001"]),
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(
        a.refusals[0],
        Refusal::PageLocked {
            page: "p0003".into(),
            by: b_id
        }
    );
    assert!(matches!(a.refusals[1], Refusal::Invalid { .. }));
    assert!(s.host.project().pages.iter().all(|p| p.symbols.is_empty()));
    assert!(s.log.0.borrow().is_empty());

    // Pages nobody else has open: one commit, everyone gets them.
    let before = was(s.host.project(), &["p0001", "p0002"]);
    a_link.send(a.edit_project(ProjectEdit::SetPages {
        pages: vec![cover.clone(), motor],
        before: before.clone(),
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let numbers: Vec<_> = s.host.project().pages.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3"]);
    assert_eq!(s.host.project().page("p0002").map(|p| p.symbols.len()), Some(1));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    let messages: Vec<_> = s.log.0.borrow().iter().map(|c| c.message.clone()).collect();
    assert_eq!(messages, ["Edit 2 pages"]);

    // A copy that had not yet seen that change cannot undo it: Kari retitles the cover from
    // the old version, and the host refuses because the cover is no longer what Kari had.
    let mut stale = before[0].clone();
    stale.title = "Front".into();
    b_link.send(b.edit_project(ProjectEdit::SetPages {
        pages: vec![stale],
        before: vec![before[0].clone()],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(
        matches!(&b.refusals[0], Refusal::Invalid { reason } if reason.contains("changed by someone else")),
        "{:?}",
        b.refusals
    );
    assert_eq!(
        s.host.project().page("p0001"),
        Some(&cover)
            .map(|c| {
                let mut c = c.clone();
                c.number = "1".into();
                c
            })
            .as_ref()
    );
    assert_eq!(s.log.0.borrow().len(), 1);
    Ok(())
}

#[test]
fn a_guest_undo_is_refused_while_the_host_holds_take_backs() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    a_link.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&a_link, &mut a)]);
    let mut pa = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("no page")?;
    place(&mut pa, "s1", 10.0);
    a_link.send(a.edit_page(pa.clone()).ok_or("not editable")?)?;
    s.pump(&mut [(&a_link, &mut a)]);
    let commits = s.log.0.borrow().len();

    s.host
        .hold_take_backs(Some("an assistant command is changing the project".into()));
    for m in [a.undo(), GuestMsg::Redo, GuestMsg::Revert { change: 1 }] {
        a_link.send(m)?;
        s.pump(&mut [(&a_link, &mut a)]);
        assert!(!a.taking_back(), "the refusal comes back as the answer");
    }
    assert_eq!(s.host.project().page("p0002"), Some(&pa), "nothing was taken back");
    assert_eq!(s.log.0.borrow().len(), commits, "nothing was written");
    assert!(a.refusals.iter().any(|r| r.to_string().contains("assistant command")));

    s.host.hold_take_backs(None);
    a_link.send(a.undo())?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(s.host.project().page("p0002").is_some_and(|p| p.symbols.is_empty()));
    Ok(())
}

#[test]
fn undo_takes_back_only_your_own_change() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    a_link.send(a.open(Some("p0002")))?;
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);

    let mut pa = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("no page")?;
    place(&mut pa, "s1", 10.0);
    a_link.send(a.edit_page(pa).ok_or("not editable")?)?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let mut pb = b
        .project
        .as_ref()
        .and_then(|p| p.page("p0003"))
        .cloned()
        .ok_or("no page")?;
    place(&mut pb, "s2", 20.0);
    b_link.send(b.edit_page(pb.clone()).ok_or("not editable")?)?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.can_undo() && !a.can_redo());

    // Ola's undo takes back Ola's page only; Kari's later change stays.
    a_link.send(a.undo())?;
    assert!(a.taking_back(), "waiting for the host's restoration");
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(!a.taking_back() && !b.taking_back());
    let host = s.host.project();
    assert!(host.page("p0002").is_some_and(|p| p.symbols.is_empty()));
    assert_eq!(host.page("p0003"), Some(&pb));
    assert_eq!(a.project.as_ref(), Some(host));
    assert_eq!(b.project.as_ref(), Some(host));
    assert!(!a.can_undo() && a.can_redo());
    assert!(b.can_undo());
    assert_eq!(a.history, s.host.history());
    assert_eq!(b.history, s.host.history());

    // Redo puts it back; both are commits by Ola.
    a_link.send(a.redo())?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(s.host.project().page("p0002").map(|p| p.symbols.len()), Some(1));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    let log = s.log.0.borrow();
    let last: Vec<_> = log
        .iter()
        .rev()
        .take(2)
        .map(|c| (c.message.as_str(), c.author.as_str()))
        .collect();
    assert_eq!(
        last,
        [
            ("Redo: Edit page 2 Motor", "Ola <ola@example.com>"),
            ("Undo: Edit page 2 Motor", "Ola <ola@example.com>"),
        ]
    );
    Ok(())
}

#[test]
fn anyones_change_can_be_taken_back_from_the_list() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let tag = wc_core::DeviceTag::parse("-K1")?;
    let device = |d: &str| Device {
        description: d.into(),
        ..Default::default()
    };
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("Ola's")),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let first = b.history.last().map(|c| c.id).ok_or("not in the list")?;

    // Kari takes back Ola's change: the device is gone for everyone, recorded as Kari's.
    b_link.send(b.revert(first))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(!s.host.project().devices.contains_key(&tag));
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(
        s.log.0.borrow().last().map(|c| (c.message.clone(), c.author.clone())),
        Some(("Undo: Change device -K1".into(), "Kari <kari@example.com>".into()))
    );
    assert!(a.history.iter().any(|c| c.id == first && c.undone_by.is_some()));
    // Ola has nothing left to undo: the change was taken back already.
    assert!(!a.can_undo());

    // Taking back a change whose parts were changed again since is refused.
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("v1")),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let v1 = a.history.last().map(|c| c.id).ok_or("not in the list")?;
    b_link.send(b.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("v2")),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    a_link.send(a.revert(v1))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(matches!(a.refusals.last(), Some(Refusal::Invalid { .. })));
    assert_eq!(
        s.host.project().devices.get(&tag).map(|d| d.description.as_str()),
        Some("v2")
    );
    Ok(())
}

#[test]
fn undoing_a_removed_page_brings_it_back_with_its_comments_unless_someone_holds_a_page() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let comment = Comment {
        id: "c1".into(),
        page: "p0003".into(),
        at: Some(Point::new(1.0, 2.0)),
        author: "Ola".into(),
        time: 0,
        text: "check".into(),
        resolved: false,
        replies: Vec::new(),
    };
    a_link.send(a.edit_project(ProjectEdit::SetComments {
        page: "p0003".into(),
        comments: vec![comment],
        before: None,
    }))?;
    a_link.send(a.edit_project(ProjectEdit::RemovePage { id: "p0003".into() }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(s.host.project().page("p0003").is_none() && s.host.project().comments.is_empty());

    a_link.send(a.undo())?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(s.host.project().page("p0003").is_some());
    assert_eq!(s.host.project().comments.len(), 1);
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    // An undo that would change a page someone else has open is refused, and nothing changes.
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "9".into())],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    b_link.send(b.open(Some("p0003")))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let before = s.host.project().clone();
    a_link.send(a.undo())?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(matches!(a.refusals.last(), Some(Refusal::PageLocked { .. })));
    assert!(!a.taking_back(), "a refusal answers the undo too");
    assert_eq!(s.host.project(), &before);

    // A restore sent as a plain edit is refused: only undo makes one, after its checks.
    let mut parts = Parts::default();
    parts.pages.insert("p0001".into(), None);
    a_link.send(a.edit_project(ProjectEdit::Restore { parts: Box::new(parts) }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(matches!(a.refusals.last(), Some(Refusal::Invalid { .. })));
    assert!(s.host.project().page("p0001").is_some());

    // The host's own undo works the same way.
    s.host.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0009", "9.1", "Spare"),
    })?;
    s.host.undo()?;
    assert!(s.host.project().page("p0009").is_none());
    assert!(s.host.undo().is_err(), "the host has nothing more to undo");
    s.host.redo()?;
    assert!(s.host.project().page("p0009").is_some());
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));

    // Taking back a new page is refused once someone has commented on it, so their comment is
    // not left on a page that is gone.
    s.host.edit_project(ProjectEdit::AddPage {
        page: Page::new("p0010", "10.1", "Spare"),
    })?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let note = Comment {
        id: "c2".into(),
        page: "p0010".into(),
        at: None,
        author: "Kari".into(),
        time: 0,
        text: "why".into(),
        resolved: false,
        replies: Vec::new(),
    };
    b_link.send(b.edit_project(ProjectEdit::SetComments {
        page: "p0010".into(),
        comments: vec![note],
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(s.host.undo().is_err());
    assert!(s.host.project().page("p0010").is_some());
    assert!(s.host.project().comments.iter().any(|c| c.id == "c2"));
    Ok(())
}

#[test]
fn a_change_list_entry_is_kept_in_step_with_the_parts() {
    let before = demo();
    let mut after = before.clone();
    after.pages.retain(|p| p.id != "p0002");
    after.meta.name = "Other".into();
    let (was, now) = Parts::delta(&before, &after);
    assert_eq!(was.pages.len(), 1);
    assert!(now.pages.values().all(Option::is_none));
    assert_eq!(Parts::read(&after, &now), now);
    let mut back = after.clone();
    was.apply(&mut back);
    assert_eq!(back, before);
    assert!(Parts::delta(&before, &before).0.is_empty());
}

#[test]
fn only_the_answer_to_a_take_back_ends_the_wait_for_it() {
    let mut g = Guest::new();
    let _ = g.undo();
    // A refusal of an edit sent before the undo arrives first: still waiting.
    g.handle(HostMsg::Refused {
        refusal: Refusal::Invalid {
            reason: "earlier edit".into(),
        },
        take_back: false,
        edit: None,
        put_back: None,
    });
    assert!(g.taking_back());
    g.handle(HostMsg::Refused {
        refusal: Refusal::Invalid {
            reason: "nothing to undo".into(),
        },
        take_back: true,
        edit: None,
        put_back: None,
    });
    assert!(!g.taking_back());
    // Without the flag the message reads as before, as an older host writes it.
    let line = serde_json::to_string(&HostMsg::Refused {
        refusal: Refusal::NotApproved,
        take_back: false,
        edit: None,
        put_back: None,
    })
    .unwrap_or_default();
    assert!(!line.contains("take_back"), "{line}");
    let back: Option<HostMsg> = serde_json::from_str(&line).ok();
    assert!(
        matches!(back, Some(HostMsg::Refused { take_back: false, .. })),
        "{line}"
    );
}

#[test]
fn the_hub_reports_a_dropped_connection_but_not_a_guest_that_left() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let mut hub = Hub::new();
    let (gone, gone_end) = pair();
    let gone_id = hub.add(&mut host, gone_end);
    let (leaver, leaver_end) = pair();
    hub.add(&mut host, leaver_end);
    hub.pump(&mut host);
    assert!(hub.take_closed().is_empty(), "both still open");

    leaver.send(GuestMsg::Leave)?;
    drop(gone);
    hub.pump(&mut host);
    assert_eq!(hub.take_closed(), [(gone_id, transport::CloseReason::Ended)]);
    assert!(hub.take_closed().is_empty(), "reported once");
    assert!(hub.is_empty());
    Ok(())
}

#[test]
fn an_in_process_link_reports_an_orderly_end() {
    let (guest_end, host_end) = pair();
    assert_eq!(guest_end.close_reason(), None);
    drop(host_end);
    assert!(guest_end.close_reason().is_none(), "not known until a receive finds it");
    assert!(guest_end.try_recv().is_err());
    assert_eq!(guest_end.close_reason(), Some(transport::CloseReason::Ended));
}

fn symbol(id: &str, name: &str) -> wc_core::Symbol {
    wc_core::Symbol {
        source: String::new(),
        id: id.into(),
        name: name.into(),
        category: String::new(),
        letter_code: String::new(),
        role: Default::default(),
        graphics: vec![],
        pins: vec![],
        tag_at: Point::default(),
        description: String::new(),
    }
}

#[test]
fn guests_get_the_symbol_files_and_symbols_added_during_the_session() -> TestResult {
    let mut s = Session::new();
    let coil = symbol("coil", "Coil");
    s.host
        .share_files([(coil.id.clone(), coil.clone())].into(), Default::default());
    // A guest that joins gets the host's files with the project.
    let (_a, link_a, mut a) = s.join("Ola")?;
    assert_eq!(a.symbols.get("coil"), Some(&coil));
    let (_b, link_b, mut b) = s.join("Kari")?;

    // Ola uses a symbol and a part the project did not have: everyone gets the files and the
    // lock entries, and the host records it as one change.
    let lamp = symbol("lamp", "Lamp");
    let part = wc_core::Part {
        id: "acme.lamp".into(),
        manufacturer: "Acme".into(),
        ..Default::default()
    };
    link_a.send(a.edit_project(ProjectEdit::AddItems {
        symbols: vec![(lamp.clone(), "starter".into())],
        parts: vec![(part.clone(), "acme".into())],
    }))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let entry = s.host.project().lock.symbols.get("lamp").cloned();
    assert_eq!(
        entry,
        Some(wc_core::lock::LockEntry {
            source: "starter".into(),
            hash: lamp.hash()
        })
    );
    assert_eq!(
        s.host.project().lock.parts.get("acme.lamp").map(|e| e.hash.clone()),
        Some(part.hash())
    );
    assert_eq!(s.host.files().0.get("lamp"), Some(&lamp));
    assert_eq!(
        s.log.0.borrow().last().map(|c| c.message.clone()),
        Some("Add lamp, acme.lamp to the project".into())
    );
    for g in [&a, &b] {
        assert_eq!(g.symbols.get("lamp"), Some(&lamp));
        assert_eq!(g.parts.get("acme.lamp"), Some(&part));
        assert_eq!(g.project.as_ref().map(|p| &p.lock), Some(&s.host.project().lock));
    }
    // Someone who joins later gets them in the welcome.
    let (_c, _link_c, c) = s.join("Per")?;
    assert_eq!(c.symbols.len(), 2);
    assert_eq!(c.parts.get("acme.lamp"), Some(&part));

    // Another version of a symbol the project has is refused, and so is an empty list.
    let changes = s.log.0.borrow().len();
    for edit in [
        ProjectEdit::AddItems {
            symbols: vec![(symbol("lamp", "Other lamp"), "starter".into())],
            parts: vec![],
        },
        ProjectEdit::AddItems {
            symbols: vec![],
            parts: vec![],
        },
    ] {
        link_b.send(b.edit_project(edit))?;
    }
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert_eq!(b.refusals.len(), 2, "{:?}", b.refusals);
    assert!(
        b.refusals[0].to_string().contains("another version"),
        "{}",
        b.refusals[0]
    );
    assert_eq!(s.log.0.borrow().len(), changes);
    assert_eq!(b.symbols.get("lamp"), Some(&lamp));
    Ok(())
}

#[test]
fn undoing_an_added_item_takes_back_its_lock_entry() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    let (_b, link_b, mut b) = s.join("Kari")?;
    let coil = symbol("coil", "Coil");
    let part = wc_core::Part {
        id: "acme.coil".into(),
        ..Default::default()
    };
    link_a.send(a.edit_project(ProjectEdit::AddItems {
        symbols: vec![(coil.clone(), "starter".into())],
        parts: vec![(part.clone(), "acme".into())],
    }))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(s.host.project().lock.symbols.contains_key("coil"));

    // Undo takes the lock entries back on the host and on every copy.
    link_a.send(GuestMsg::Undo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    for lock in [
        Some(&s.host.project().lock),
        a.project.as_ref().map(|p| &p.lock),
        b.project.as_ref().map(|p| &p.lock),
    ] {
        let lock = lock.ok_or("project")?;
        assert!(!lock.symbols.contains_key("coil"));
        assert!(!lock.parts.contains_key("acme.coil"));
    }
    // The file stays, so a redo can lock it again.
    assert_eq!(s.host.files().0.get("coil"), Some(&coil));

    // Redo brings them back everywhere.
    link_a.send(GuestMsg::Redo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert_eq!(
        s.host.project().lock.symbols.get("coil").map(|e| e.hash.clone()),
        Some(coil.hash())
    );
    assert!(s.host.project().lock.parts.contains_key("acme.coil"));
    for g in [&a, &b] {
        assert_eq!(g.project.as_ref().map(|p| &p.lock), Some(&s.host.project().lock));
    }

    // Once a page places the symbol, taking its lock entry back is refused: the undo of the
    // added item (reached through "Undo this change") would leave the page without it.
    let added = s
        .host
        .history()
        .iter()
        .rev()
        .find(|c| c.message.starts_with("Redo"))
        .map(|c| c.id)
        .ok_or("redo")?;
    link_b.send(b.open(Some("p0002")))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let mut page = b
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place_symbol(&mut page, "s1", 10.0, "coil");
    link_b.send(b.edit_page(page).ok_or("lock")?)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let changes = s.log.0.borrow().len();
    link_a.send(GuestMsg::Revert { change: added })?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert_eq!(s.log.0.borrow().len(), changes);
    let refused = a.refusals.last().map(ToString::to_string).unwrap_or_default();
    assert!(refused.contains("would use symbol coil"), "{refused}");
    assert!(s.host.project().lock.symbols.contains_key("coil"));
    Ok(())
}

/// Ola adds coil (named `name`), places it on page 2, and undoes the placement: the session
/// and the id of that undo.
fn coil_placed_and_undone(
    s: &mut Session,
    link_a: &GuestLink,
    a: &mut Guest,
    link_b: &GuestLink,
    b: &mut Guest,
) -> std::result::Result<u64, Box<dyn std::error::Error>> {
    link_a.send(a.edit_project(ProjectEdit::AddItems {
        symbols: vec![(symbol("coil", "Coil"), "starter".into())],
        parts: vec![],
    }))?;
    link_a.send(a.open(Some("p0002")))?;
    s.pump(&mut [(link_a, a), (link_b, b)]);
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place_symbol(&mut page, "s1", 10.0, "coil");
    link_a.send(a.edit_page(page).ok_or("lock")?)?;
    link_a.send(GuestMsg::Undo)?;
    s.pump(&mut [(link_a, a), (link_b, b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    s.host
        .history()
        .iter()
        .rev()
        .find(|c| c.message.starts_with("Undo: Edit page"))
        .map(|c| c.id)
        .ok_or_else(|| "no undo of the page edit".into())
}

#[test]
fn taking_back_an_undo_that_brings_a_page_back_against_another_version_of_its_symbol_is_refused() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    let (_b, link_b, mut b) = s.join("Kari")?;
    let undo_page = coil_placed_and_undone(&mut s, &link_a, &mut a, &link_b, &mut b)?;
    // Ola also undoes adding coil; Kari then adds coil in another version.
    link_a.send(GuestMsg::Undo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    link_b.send(b.edit_project(ProjectEdit::AddItems {
        symbols: vec![(symbol("coil", "Other coil"), "starter".into())],
        parts: vec![],
    }))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(
        a.refusals.is_empty() && b.refusals.is_empty(),
        "{:?} {:?}",
        a.refusals,
        b.refusals
    );
    // "Undo this change" on the page's undo would bring back the coil drawn with the first
    // version against the second.
    let changes = s.log.0.borrow().len();
    link_a.send(GuestMsg::Revert { change: undo_page })?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let refused = a.refusals.last().map(ToString::to_string).unwrap_or_default();
    assert!(
        refused.contains("drawn with another version of symbol coil"),
        "{refused}"
    );
    assert_eq!(s.log.0.borrow().len(), changes, "nothing recorded");
    let page = s.host.project().page("p0002").ok_or("page")?;
    assert!(page.symbols.is_empty(), "the page stays as it was");
    Ok(())
}

#[test]
fn taking_back_an_undo_whose_symbol_versions_are_still_locked_goes_through() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    let (_b, link_b, mut b) = s.join("Kari")?;
    let undo_page = coil_placed_and_undone(&mut s, &link_a, &mut a, &link_b, &mut b)?;
    link_a.send(GuestMsg::Revert { change: undo_page })?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    let page = s.host.project().page("p0002").ok_or("page")?;
    assert_eq!(page.symbols.len(), 1, "the coil is back");
    Ok(())
}

#[test]
fn a_redo_is_refused_once_the_session_has_another_version_of_the_item() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    let (_b, link_b, mut b) = s.join("Kari")?;
    let add = |name: &str| ProjectEdit::AddItems {
        symbols: vec![(symbol("coil", name), "starter".into())],
        parts: vec![],
    };
    // Ola adds coil and undoes it; Kari then uses coil in another version and undoes that.
    link_a.send(a.edit_project(add("Coil")))?;
    link_a.send(GuestMsg::Undo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    link_b.send(b.edit_project(add("Other coil")))?;
    link_b.send(GuestMsg::Undo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(b.refusals.is_empty(), "{:?}", b.refusals);
    assert_eq!(s.host.files().0.get("coil"), Some(&symbol("coil", "Other coil")));
    // Ola's redo would lock the first version, whose file the session no longer has.
    let changes = s.log.0.borrow().len();
    link_a.send(GuestMsg::Redo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let refused = a.refusals.last().map(ToString::to_string).unwrap_or_default();
    assert!(
        refused.contains("no longer has that version of symbol coil"),
        "{refused}"
    );
    assert_eq!(s.log.0.borrow().len(), changes);
    assert!(!s.host.project().lock.symbols.contains_key("coil"));
    Ok(())
}

#[test]
fn bringing_back_a_page_that_uses_a_symbol_taken_back_since_is_refused() -> TestResult {
    let mut s = Session::new();
    s.host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(symbol("coil", "Coil"), "starter".into())],
        parts: vec![],
    })?;
    let added = s.host.history().last().map(|c| c.id).ok_or("added")?;
    s.host.open(Some("p0003"))?;
    let mut page = s.host.project().page("p0003").cloned().ok_or("page")?;
    place_symbol(&mut page, "s1", 10.0, "coil");
    s.host.edit_page(page)?;
    s.host.open(None)?;
    s.host.edit_project(ProjectEdit::RemovePage { id: "p0003".into() })?;
    let removed = s.host.history().last().map(|c| c.id).ok_or("removed")?;
    // With the page gone nothing uses the coil, so its adding can be taken back.
    s.host.revert(added)?;
    assert!(!s.host.project().lock.symbols.contains_key("coil"));
    // Bringing the page back would place a symbol the project no longer locks.
    let changes = s.log.0.borrow().len();
    let refused = s.host.revert(removed);
    assert!(
        matches!(&refused, Err(Refusal::Invalid { reason }) if reason.contains("would use symbol coil")),
        "{refused:?}"
    );
    assert!(s.host.project().page("p0003").is_none());
    assert_eq!(s.log.0.borrow().len(), changes);
    Ok(())
}

/// Records everything; storing item files fails while `fail` is set.
struct NoVendor {
    fail: Rc<RefCell<bool>>,
    log: Shared,
}

impl Journal for NoVendor {
    fn record(&mut self, project: &Project, change: &Change) -> Result<()> {
        self.log.record(project, change)
    }

    fn vendor(&mut self, _symbols: &[wc_core::Symbol], _parts: &[wc_core::Part]) -> Result<()> {
        if *self.fail.borrow() {
            Err(Error::Closed)
        } else {
            Ok(())
        }
    }
}

#[test]
fn an_item_file_that_cannot_be_stored_is_reported_to_the_host() -> TestResult {
    let fail = Rc::new(RefCell::new(false));
    let journal = NoVendor {
        fail: fail.clone(),
        log: Shared::default(),
    };
    let mut host = Host::new(demo(), "Hanna Host", "h@x.no", Box::new(journal));
    let add = ProjectEdit::AddItems {
        symbols: vec![(symbol("coil", "Coil"), "starter".into())],
        parts: vec![],
    };
    *fail.borrow_mut() = true;
    assert!(matches!(
        host.edit_project(add.clone()),
        Err(Refusal::NotRecorded { .. })
    ));
    let errors = host.take_journal_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0.message, "Add coil to the project");
    // The same for a redo that has to store the file again.
    *fail.borrow_mut() = false;
    host.edit_project(add)?;
    host.undo()?;
    *fail.borrow_mut() = true;
    assert!(matches!(host.redo(), Err(Refusal::NotRecorded { .. })));
    let errors = host.take_journal_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].0.message.starts_with("Redo"), "{errors:?}");
    assert!(!host.project().lock.symbols.contains_key("coil"));
    Ok(())
}

#[test]
fn a_redo_writes_the_item_file_as_the_session_has_it() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    journal.git().commit("Start")?;
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let lamp = symbol("lamp", "Lamp");
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(lamp.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.undo()?;
    // A change that was not recorded left another version of the file behind.
    store::write_vendored_symbol(dir, &symbol("lamp", "Other lamp"))?;
    host.redo()?;
    assert_eq!(store::read_vendored_symbol(dir, "lamp")?, lamp);
    assert_eq!(
        store::load(dir)?.lock.symbols.get("lamp").map(|e| e.hash.clone()),
        Some(lamp.hash())
    );
    Ok(())
}

#[test]
fn added_symbols_are_committed_with_their_files() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    let git = journal.git().clone();
    git.commit("Start")?;
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let lamp = symbol("lamp", "Lamp");
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(lamp.clone(), "starter".into())],
        parts: vec![],
    })?;
    assert_eq!(store::read_vendored_symbol(dir, "lamp")?, lamp);
    let on_disk = store::load(dir)?;
    assert_eq!(
        on_disk.lock.symbols.get("lamp").map(|e| e.hash.clone()),
        Some(lamp.hash())
    );
    let path = store::vendor_path(dir, wc_core::lock::ItemKind::Symbol, "lamp")?;
    let rel = path.strip_prefix(dir)?.to_string_lossy().replace('\\', "/");
    assert!(git.show("HEAD", &rel).is_some(), "the file is in the change's commit");
    assert_eq!(git.author_and_subject("HEAD")?.1, "Add lamp to the project");
    Ok(())
}

#[test]
fn a_whole_record_edit_from_a_copy_that_missed_a_change_is_refused() -> TestResult {
    use wc_core::panel::Panel;
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let tag = wc_core::DeviceTag::parse("-K1")?;
    let device = |text: &str| Device {
        description: text.into(),
        ..Device::default()
    };
    let comment = |text: &str| Comment {
        id: "c1".into(),
        page: "p0002".into(),
        at: None,
        author: "Ola".into(),
        time: 0,
        text: text.into(),
        resolved: false,
        replies: Vec::new(),
    };
    let panel = |name: &str| Panel {
        id: "cab1".into(),
        name: name.into(),
        width: 600.0,
        height: 800.0,
        items: Vec::new(),
        enclosure: None,
        location: None,
        door: false,
    };
    let meta = |title: &str| {
        let mut m = s.host.project().meta.clone();
        m.title_block.insert("title".into(), title.into());
        Box::new(m)
    };
    // The same moment: both copies are as the host's project is now.
    let seen = s.host.project().clone();
    let kinds = [
        (
            ProjectEdit::SetDevice {
                tag: tag.clone(),
                device: Some(device("Ola's relay")),
                before: None,
            },
            ProjectEdit::SetDevice {
                tag: tag.clone(),
                device: Some(device("Kari's relay")),
                before: None,
            },
            "device -K1",
        ),
        (
            ProjectEdit::SetComments {
                page: "p0002".into(),
                comments: vec![comment("Ola's note")],
                before: None,
            },
            ProjectEdit::SetComments {
                page: "p0002".into(),
                comments: vec![comment("Kari's note")],
                before: None,
            },
            "the comments on page 2",
        ),
        (
            ProjectEdit::SetPanel {
                panel: panel("Ola's cabinet"),
                before: None,
            },
            ProjectEdit::SetPanel {
                panel: panel("Kari's cabinet"),
                before: None,
            },
            "panel cab1",
        ),
        (
            ProjectEdit::SetMeta {
                meta: meta("Ola's title"),
                before: None,
            },
            ProjectEdit::SetMeta {
                meta: meta("Kari's title"),
                before: None,
            },
            "the project properties",
        ),
    ];
    for (first, second, what) in kinds {
        // Both are sent before either hears of the other's.
        a_link.send(a.edit_project(first.clone().stamped(&seen)))?;
        b_link.send(b.edit_project(second.clone().stamped(&seen)))?;
        s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
        assert!(
            matches!(b.refusals.last(), Some(Refusal::Invalid { reason }) if reason.contains(what) && reason.contains("changed by someone else")),
            "{what}: {:?}",
            b.refusals.last()
        );
        let mut kept = seen.clone();
        apply_edit(&mut kept, &first);
        assert_eq!(
            first.record(s.host.project()),
            first.record(&kept),
            "{what}: the first change is kept"
        );
        assert_eq!(
            b.project.as_ref(),
            Some(s.host.project()),
            "{what}: Kari's copy is put right"
        );
        assert_eq!(a.project.as_ref(), Some(s.host.project()));
        assert!(a.refusals.is_empty(), "{what}: Ola's change went in");
    }
    let refused = b.refusals.len();

    // Made from the copy as it is now, Kari's change goes in.
    let now = b.project.clone().ok_or("no copy")?;
    b_link.send(
        b.edit_project(
            ProjectEdit::SetDevice {
                tag: tag.clone(),
                device: Some(device("Kari's relay")),
                before: None,
            }
            .stamped(&now),
        ),
    )?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(b.refusals.len(), refused);
    assert_eq!(
        s.host.project().devices.get(&tag).map(|d| d.description.as_str()),
        Some("Kari's relay")
    );
    // An edit that does not say what it was made from is not checked.
    a_link.send(a.edit_project(ProjectEdit::SetDevice {
        tag: tag.clone(),
        device: Some(device("Ola again")),
        before: None,
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.refusals.is_empty());
    assert_eq!(b.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn what_a_record_was_survives_the_wire_and_old_messages_still_read() -> TestResult {
    let mut p = demo();
    let edit = ProjectEdit::SetMeta {
        meta: Box::new(p.meta.clone()),
        before: None,
    }
    .stamped(&p);
    let line = serde_json::to_string(&edit)?;
    assert!(line.contains("\"before\""));
    assert_eq!(serde_json::from_str::<ProjectEdit>(&line)?, edit);
    // Without it (an older copy of the app): read as not checked.
    let old = r#"{"type":"set_panel","panel":{"id":"cab1","name":"A","width":1.0,"height":1.0,"items":[]}}"#;
    assert!(matches!(
        serde_json::from_str::<ProjectEdit>(old)?,
        ProjectEdit::SetPanel { before: None, .. }
    ));
    // The order comments are kept in does not count; their content does.
    let c = |id: &str| Comment {
        id: id.into(),
        page: "p0001".into(),
        at: None,
        author: "A".into(),
        time: 0,
        text: id.into(),
        resolved: false,
        replies: Vec::new(),
    };
    p.comments = vec![c("c1"), c("c2")];
    let edit = ProjectEdit::SetComments {
        page: "p0001".into(),
        comments: Vec::new(),
        before: None,
    };
    let was = edit.record(&p);
    p.comments.reverse();
    assert_eq!(edit.record(&p), was);
    p.comments[0].text = "changed".into();
    assert_ne!(edit.record(&p), was);
    Ok(())
}

#[test]
fn a_batch_is_one_change_applied_all_or_nothing() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    let old = wc_core::DeviceTag::parse("-K1")?;
    let new = wc_core::DeviceTag::parse("-K2")?;
    // -K1 is used on page 2.
    let mut page = s.host.project().page("p0002").ok_or("no page")?.clone();
    place(&mut page, "s1", 10.0);
    page.symbols[0].tag = Some(old.clone());
    let seen = s.host.project().clone();
    a_link.send(a.edit_project(ProjectEdit::Batch {
        edits: vec![
            ProjectEdit::SetDevice {
                tag: old.clone(),
                device: Some(Device::default()),
                before: None,
            }
            .stamped(&seen),
            ProjectEdit::SetPages {
                pages: vec![page.clone()],
                before: vec![seen.page("p0002").ok_or("no page")?.clone()],
            },
        ],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    let messages: Vec<String> = s.log.0.borrow().iter().map(|c| c.message.clone()).collect();
    assert_eq!(
        messages.last().map(String::as_str),
        Some("Change device -K1; Edit page 2 Motor")
    );
    let commits = messages.len();

    // Kari makes -K2 first; then Ola renames -K1 to -K2 from a copy that has not seen it: the
    // new device is refused, so the old one stays and so does the page.
    let renamed_from = s.host.project().clone();
    b_link.send(
        b.edit_project(
            ProjectEdit::SetDevice {
                tag: new.clone(),
                device: Some(Device {
                    description: "Kari's".into(),
                    ..Device::default()
                }),
                before: None,
            }
            .stamped(&renamed_from),
        ),
    )?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    let after_kari = s.host.project().clone();
    let mut renamed = page.clone();
    renamed.symbols[0].tag = Some(new.clone());
    a_link.send(a.edit_project(ProjectEdit::Batch {
        edits: vec![
            ProjectEdit::SetDevice {
                tag: old.clone(),
                device: None,
                before: None,
            }
            .stamped(&renamed_from),
            ProjectEdit::SetDevice {
                tag: new.clone(),
                device: Some(Device::default()),
                before: None,
            }
            .stamped(&renamed_from),
            ProjectEdit::SetPages {
                pages: vec![renamed],
                before: vec![page.clone()],
            },
        ],
    }))?;
    // Applied at once in Ola's copy: the device part (the pages wait for the host).
    assert!(a.project.as_ref().is_some_and(|p| !p.devices.contains_key(&old)));
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(
        matches!(a.refusals.last(), Some(Refusal::Invalid { reason }) if reason.contains("device -K2")),
        "{:?}",
        a.refusals
    );
    assert_eq!(s.host.project(), &after_kari, "nothing of the rename was applied");
    assert_eq!(s.log.0.borrow().len(), commits + 1, "only Kari's change was recorded");
    assert_eq!(a.project.as_ref(), Some(s.host.project()), "Ola's copy is put right");
    assert_eq!(b.project.as_ref(), Some(s.host.project()));

    // A batch holds two batchable edits or more. One that does not is refused whole and not
    // applied in Ola's copy either (an added page would stay there, as nothing puts it back).
    a_link.send(a.edit_project(ProjectEdit::Batch {
        edits: vec![
            ProjectEdit::AddPage {
                page: Page::new("p0009", "9", "New"),
            },
            ProjectEdit::RemovePanel { id: "cab1".into() },
        ],
    }))?;
    assert!(a.project.as_ref().is_some_and(|p| p.page("p0009").is_none()));
    a_link.send(a.edit_project(ProjectEdit::Batch {
        edits: vec![ProjectEdit::RemovePanel { id: "cab1".into() }],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(matches!(
        &a.refusals[a.refusals.len() - 2..],
        [Refusal::Invalid { .. }, Refusal::Invalid { .. }]
    ));
    assert_eq!(s.host.project(), &after_kari);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn each_edit_of_a_batch_is_checked_against_what_the_ones_before_it_did() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let tag = wc_core::DeviceTag::parse("-K1")?;
    let set = |description: &str, seen: &wc_core::Project| {
        ProjectEdit::SetDevice {
            tag: tag.clone(),
            device: Some(Device {
                description: description.into(),
                ..Device::default()
            }),
            before: None,
        }
        .stamped(seen)
    };
    // -K1 described twice in one action: the second edit is stamped from the project as the
    // first leaves it, so it only matches if the batch is checked in order.
    let seen = s.host.project().clone();
    let first = set("Pump", &seen);
    let mut after_first = seen.clone();
    crate::protocol::apply_edit(&mut after_first, &first);
    let second = set("Pump contactor", &after_first);
    a_link.send(a.edit_project(ProjectEdit::Batch {
        edits: vec![first, second],
    }))?;
    s.pump(&mut [(&a_link, &mut a)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert_eq!(
        s.host.project().devices.get(&tag).map(|d| d.description.as_str()),
        Some("Pump contactor")
    );
    Ok(())
}

#[test]
fn edits_that_can_go_together_are_batched_after_the_others() {
    let device = |t: &str| ProjectEdit::SetDevice {
        tag: wc_core::DeviceTag::parse(t).unwrap_or_default(),
        device: None,
        before: None,
    };
    let add = ProjectEdit::AddPage {
        page: Page::new("p0009", "9", "New"),
    };
    assert_eq!(ProjectEdit::batched(vec![device("-K1")]), [device("-K1")], "one alone");
    assert_eq!(
        ProjectEdit::batched(vec![device("-K1"), add.clone(), device("-K2")]),
        [
            add,
            ProjectEdit::Batch {
                edits: vec![device("-K1"), device("-K2")]
            }
        ]
    );
    assert!(ProjectEdit::batched(Vec::new()).is_empty());
}

fn picture(file: &str, data: &[u8]) -> Picture {
    Picture {
        file: file.into(),
        data: data.to_vec(),
    }
}

#[test]
fn guests_get_the_pictures_and_pictures_added_during_the_session() -> TestResult {
    let mut s = Session::new();
    let png = b"\x89PNG\r\n\x1a\nlogo".to_vec();
    let scan = b"\xFF\xD8\xFFscan".to_vec();
    s.host.share_pictures(
        [
            ("pictures/logo.png".to_owned(), png.clone()),
            ("underlays/p0002.jpg".to_owned(), scan.clone()),
            // Not in a picture folder, so not shared.
            ("project.toml".to_owned(), b"x".to_vec()),
        ]
        .into(),
    );
    assert_eq!(s.host.pictures().len(), 2);
    // A guest that joins gets the host's pictures right after the welcome.
    let (_a, link_a, mut a) = s.join("Ola")?;
    assert_eq!(a.pictures.get("pictures/logo.png"), Some(&png));
    assert_eq!(a.pictures.get("underlays/p0002.jpg"), Some(&scan));
    let (_b, link_b, mut b) = s.join("Kari")?;

    // Ola picks a new logo: everyone gets the file, and it is no change of its own.
    let new_logo = picture("pictures/acme.png", b"\x89PNG\r\n\x1a\nacme");
    let changes = s.log.0.borrow().len();
    link_a.send(a.edit_project(ProjectEdit::AddPicture {
        picture: new_logo.clone(),
    }))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert_eq!(a.unanswered_edits(), 0, "the author gets its answer");
    assert_eq!(s.log.0.borrow().len(), changes);
    assert_eq!(s.host.pictures().get("pictures/acme.png"), Some(&new_logo.data));
    for g in [&a, &b] {
        assert_eq!(g.pictures.get("pictures/acme.png"), Some(&new_logo.data));
    }

    // Another picture under a name the session has, one outside the picture folders, one
    // leading out of the project and an empty one are refused.
    for p in [
        picture("pictures/logo.png", b"\x89PNG\r\n\x1a\nother"),
        picture("vendor/symbols/x.png", b"x"),
        picture("pictures/../../etc/passwd", b"x"),
        picture("underlays/empty.png", b""),
    ] {
        link_b.send(b.edit_project(ProjectEdit::AddPicture { picture: p }))?;
    }
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert_eq!(b.refusals.len(), 4, "{:?}", b.refusals);
    assert_eq!(
        b.refusals[0],
        Refusal::PictureNameTaken {
            file: "pictures/logo.png".into()
        }
    );
    // With the edit that sent it, the first of the four.
    assert_eq!(
        b.names_taken,
        vec![("pictures/logo.png".into(), Some(b.last_edit() - 3))]
    );
    assert_eq!(a.pictures.get("pictures/logo.png"), Some(&png));
    assert_eq!(s.host.pictures().len(), 3);

    // Someone who joins later gets them all.
    let (_c, _link_c, c) = s.join("Per")?;
    assert_eq!(c.pictures.len(), 3);
    Ok(())
}

#[test]
fn a_picture_survives_a_json_line() -> TestResult {
    let data: Vec<u8> = (0..=255).collect();
    let msg = HostMsg::Picture {
        picture: picture("underlays/p0001.png", &data),
    };
    let line = encode(&msg)?;
    assert!(line.contains("\"data\":\""), "bytes travel as text: {line}");
    assert_eq!(decode::<HostMsg>(&line)?, msg);
    Ok(())
}

#[test]
fn an_added_picture_is_committed_with_the_change_that_names_it() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    let git = journal.git().clone();
    git.commit("Start")?;
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let logo = picture("pictures/logo.png", b"\x89PNG\r\n\x1a\nlogo");
    host.edit_project(ProjectEdit::AddPicture { picture: logo.clone() })?;
    assert_eq!(std::fs::read(dir.join("pictures/logo.png"))?, logo.data);
    let mut meta = host.project().meta.clone();
    meta.logo = Some(wc_core::Logo {
        file: logo.file.clone(),
        cover: None,
    });
    host.edit_project(ProjectEdit::SetMeta {
        meta: Box::new(meta),
        before: None,
    })?;
    assert!(
        git.show("HEAD", "pictures/logo.png").is_some(),
        "the file is in the change's commit"
    );

    // A file already in the folder under that name with other content is kept: the picture is
    // refused by name, so its sender can rename it.
    std::fs::write(dir.join("pictures/old.png"), b"old")?;
    let refused = host.edit_project(ProjectEdit::AddPicture {
        picture: picture("pictures/old.png", b"new"),
    });
    assert!(
        matches!(&refused, Err(Refusal::PictureNameTaken { file }) if file == "pictures/old.png"),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(dir.join("pictures/old.png"))?, b"old");
    assert!(!host.pictures().contains_key("pictures/old.png"));
    Ok(())
}

#[test]
fn a_session_takes_only_so_many_new_pictures() -> TestResult {
    let mut s = Session::new();
    for n in 0..MAX_ADDED_PICTURES {
        s.host.edit_project(ProjectEdit::AddPicture {
            picture: picture(&format!("pictures/p{n}.png"), b"x"),
        })?;
    }
    let refused = s.host.edit_project(ProjectEdit::AddPicture {
        picture: picture("pictures/one-more.png", b"x"),
    });
    assert!(
        matches!(&refused, Err(Refusal::Invalid { reason }) if reason.contains("at most")),
        "{refused:?}"
    );
    assert_eq!(s.host.pictures().len(), MAX_ADDED_PICTURES);
    // One the session has already is still fine.
    s.host.edit_project(ProjectEdit::AddPicture {
        picture: picture("pictures/p0.png", b"x"),
    })?;
    Ok(())
}

#[test]
fn a_session_takes_only_so_many_bytes_of_new_pictures() -> TestResult {
    let mut s = Session::new();
    let mb = vec![7u8; 1024 * 1024];
    let fit = MAX_ADDED_PICTURE_BYTES / mb.len();
    assert!(fit < MAX_ADDED_PICTURES, "the byte limit is reached first");
    for n in 0..fit {
        s.host.edit_project(ProjectEdit::AddPicture {
            picture: picture(&format!("pictures/p{n}.png"), &mb),
        })?;
    }
    let (pictures, recorded) = (s.host.pictures().clone(), s.log.1.borrow().clone());
    let refused = s.host.edit_project(ProjectEdit::AddPicture {
        picture: picture("pictures/one-more.png", b"x"),
    });
    assert!(
        matches!(&refused, Err(Refusal::Invalid { reason }) if reason.contains("at most")),
        "{refused:?}"
    );
    assert_eq!(s.host.pictures(), &pictures, "the session's pictures are unchanged");
    assert_eq!(*s.log.1.borrow(), recorded, "nothing more was written");
    assert_eq!(recorded.len(), fit);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_picture_folder_that_links_out_of_the_project_makes_nothing_there() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&dir)?;
    std::fs::create_dir_all(&elsewhere)?;
    std::os::unix::fs::symlink(&elsewhere, dir.join("underlays"))?;
    let r = write_picture(&dir, &picture("underlays/deep/p1.png", b"x"));
    assert!(r.is_err());
    assert!(!elsewhere.join("deep").exists(), "no folder made outside the project");
    Ok(())
}

#[test]
fn a_picture_is_put_in_place_whole_and_leaves_no_part_file() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let pictures = dir.join("pictures");
    std::fs::create_dir_all(&pictures)?;
    // A file named like a part file that this write did not make is neither in the way nor
    // touched.
    let other = pictures.join(format!(".wc-{}-0-0.part", std::process::id()));
    std::fs::write(&other, b"someone else's")?;
    let logo = picture("pictures/logo.png", b"\x89PNG\r\n\x1a\nlogo");
    write_picture(dir, &logo)?;
    assert_eq!(std::fs::read(pictures.join("logo.png"))?, logo.data);
    assert_eq!(std::fs::read(&other)?, b"someone else's");
    let mut names: Vec<_> = std::fs::read_dir(&pictures)?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    names.sort();
    assert_eq!(
        names,
        [other.file_name().ok_or("no name")?.to_owned(), "logo.png".into()],
        "no part file of its own is left"
    );
    // The same picture again is fine; another under that name is refused and changes nothing.
    write_picture(dir, &logo)?;
    assert!(matches!(
        write_picture(dir, &picture("pictures/logo.png", b"other")),
        Err(Error::PictureNameTaken(_))
    ));
    assert_eq!(std::fs::read(pictures.join("logo.png"))?, logo.data);
    Ok(())
}

#[test]
fn a_picture_is_replaced_only_while_it_holds_what_it_held() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    write_picture(dir, &picture("pictures/logo.png", b"mine"))?;
    // Something else there meanwhile: refused, and left as it is.
    assert!(matches!(
        replace_picture(dir, &picture("pictures/logo.png", b"theirs"), b"other"),
        Err(Error::PictureNameTaken(_))
    ));
    assert_eq!(std::fs::read(dir.join("pictures/logo.png"))?, b"mine");
    let names: Vec<_> = std::fs::read_dir(dir.join("pictures"))?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(names, ["logo.png"], "nothing is left aside");
    replace_picture(dir, &picture("pictures/logo.png", b"theirs"), b"mine")?;
    assert_eq!(std::fs::read(dir.join("pictures/logo.png"))?, b"theirs");
    let names: Vec<_> = std::fs::read_dir(dir.join("pictures"))?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(names, ["logo.png"], "no part file is left");
    Ok(())
}

// Unix only: elsewhere a file another program holds open is not moved at all.
#[cfg(unix)]
#[test]
fn a_picture_written_to_while_it_is_replaced_is_kept() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    write_picture(dir, &picture("pictures/logo.png", b"mine"))?;
    // A program that had the file open writes to it once it was compared.
    let mut open = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("pictures/logo.png"))?;
    let wrote = std::rc::Rc::new(std::cell::RefCell::new(None));
    let result = wrote.clone();
    crate::journal::AFTER_COMPARE.with(|f| {
        *f.borrow_mut() = Some(Box::new(move |_: &std::path::Path| {
            use std::io::Write;
            *result.borrow_mut() = Some(open.write_all(b"edit").and_then(|()| open.sync_all()));
        }));
    });
    let r = replace_picture(dir, &picture("pictures/logo.png", b"theirs"), b"mine");
    wrote.borrow_mut().take().ok_or("the hook did not run")??;
    assert!(matches!(r, Err(Error::PictureNameTaken(_))), "{r:?}");
    assert_eq!(std::fs::read(dir.join("pictures/logo.png"))?, b"theirs");
    // The edit is kept beside it.
    let entries = std::fs::read_dir(dir.join("pictures"))?.collect::<std::io::Result<Vec<_>>>()?;
    let kept: Vec<Vec<u8>> = entries
        .iter()
        .filter(|e| e.file_name() != "logo.png")
        .map(|e| std::fs::read(e.path()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(kept, [b"edit".to_vec()]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_picture_is_never_replaced_through_a_link() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    std::fs::write(outside.path().join("logo.png"), b"mine")?;
    std::fs::create_dir(tmp.path().join("pictures"))?;
    std::os::unix::fs::symlink(outside.path().join("logo.png"), tmp.path().join("pictures/logo.png"))?;
    let r = replace_picture(tmp.path(), &picture("pictures/logo.png", b"theirs"), b"mine");
    assert!(r.is_err(), "{r:?}");
    assert_eq!(std::fs::read(outside.path().join("logo.png"))?, b"mine");
    Ok(())
}

#[test]
fn a_file_in_the_way_of_a_pictures_folder_is_a_storage_failure_and_not_a_taken_name() -> TestResult {
    let tmp = tempfile::tempdir()?;
    // `create_dir_all` fails with `AlreadyExists` here, which is no other picture's name.
    std::fs::write(tmp.path().join("pictures"), b"not a folder")?;
    let r = write_picture(tmp.path(), &picture("pictures/logo.png", b"png"));
    assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
    Ok(())
}

#[test]
fn a_picture_with_a_long_name_that_fits_the_folder_is_written() -> TestResult {
    let tmp = tempfile::tempdir()?;
    // 240 bytes: within the 255 most file systems allow, too long for a part file named after it.
    let file = format!("pictures/{}.png", "a".repeat(236));
    let logo = picture(&file, b"\x89PNG\r\n\x1a\nlogo");
    write_picture(tmp.path(), &logo)?;
    assert_eq!(std::fs::read(tmp.path().join(&file))?, logo.data);
    Ok(())
}

fn update_symbol(from: &wc_core::Symbol, to: &wc_core::Symbol) -> ProjectEdit {
    ProjectEdit::UpdateItems {
        symbols: vec![(to.clone(), "starter".into(), from.hash())],
        parts: vec![],
    }
}

#[test]
fn an_update_of_an_item_reaches_everyone_and_an_undo_puts_the_old_version_back() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    let (_b, link_b, mut b) = s.join("Kari")?;
    let (v1, v2, v3) = (
        symbol("coil", "Coil"),
        symbol("coil", "Coil v2"),
        symbol("coil", "Coil v3"),
    );
    link_a.send(a.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    }))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let hash = |p: &Project| p.lock.symbols.get("coil").map(|e| e.hash.clone());

    // Ola updates the coil: every copy gets the new file and lock entry.
    link_a.send(a.edit_project(update_symbol(&v1, &v2)))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert_eq!(hash(s.host.project()), Some(v2.hash()));
    assert_eq!(b.symbols.get("coil"), Some(&v2));
    assert_eq!(b.project.as_ref().and_then(hash), Some(v2.hash()));
    assert_eq!(s.host.files().0.get("coil"), Some(&v2));
    assert_eq!(
        s.log.0.borrow().last().map(|c| c.message.clone()).as_deref(),
        Some("Update coil from the library")
    );

    // Kari still started from the first version: refused, and told why.
    let changes = s.log.0.borrow().len();
    link_b.send(b.edit_project(update_symbol(&v1, &v3)))?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    let refused = b.refusals.last().map(ToString::to_string).unwrap_or_default();
    assert!(refused.contains("changed in the session since"), "{refused}");
    assert_eq!(hash(s.host.project()), Some(v2.hash()));
    assert_eq!(s.log.0.borrow().len(), changes);
    // Not an update of an item the project does not have either.
    let refused = s.host.edit_project(update_symbol(&v1, &symbol("lamp", "Lamp")));
    assert!(
        matches!(&refused, Err(Refusal::Invalid { reason }) if reason.contains("no longer has symbol lamp")),
        "{refused:?}"
    );

    // Ola's undo puts the first version back everywhere, file and lock entry.
    link_a.send(GuestMsg::Undo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert_eq!(hash(s.host.project()), Some(v1.hash()));
    assert_eq!(s.host.files().0.get("coil"), Some(&v1));
    assert_eq!(b.symbols.get("coil"), Some(&v1));
    assert_eq!(a.symbols.get("coil"), Some(&v1));
    assert_eq!(b.project.as_ref().and_then(hash), Some(v1.hash()));
    // And the redo the new one.
    link_a.send(GuestMsg::Redo)?;
    s.pump(&mut [(&link_a, &mut a), (&link_b, &mut b)]);
    assert_eq!(hash(s.host.project()), Some(v2.hash()));
    assert_eq!(b.symbols.get("coil"), Some(&v2));
    Ok(())
}

#[test]
fn an_update_is_committed_with_its_file_and_an_undo_writes_the_old_file_back() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    let git = journal.git().clone();
    git.commit("Start")?;
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let (v1, v2) = (symbol("lamp", "Lamp"), symbol("lamp", "Lamp v2"));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.edit_project(update_symbol(&v1, &v2))?;
    assert_eq!(store::read_vendored_symbol(dir, "lamp")?, v2);
    assert_eq!(
        store::load(dir)?.lock.symbols.get("lamp").map(|e| e.hash.clone()),
        Some(v2.hash())
    );
    let path = store::vendor_path(dir, wc_core::lock::ItemKind::Symbol, "lamp")?;
    let rel = path.strip_prefix(dir)?.to_string_lossy().replace('\\', "/");
    // The file and the lock entry naming its hash, both as the commit has them.
    let committed =
        |git: &wc_vcs::Git| -> std::result::Result<(Option<String>, Option<String>), Box<dyn std::error::Error>> {
            let lock = git.show("HEAD", store::LOCK_FILE).ok_or("no lock in HEAD")?;
            let lock: wc_core::Lockfile = toml::from_str(&lock)?;
            Ok((git.show("HEAD", &rel), lock.symbols.get("lamp").map(|e| e.hash.clone())))
        };
    assert_eq!(
        committed(&git)?,
        (Some(store::to_json(&v2)?), Some(v2.hash())),
        "file and lock in one commit"
    );
    host.undo()?;
    assert_eq!(store::read_vendored_symbol(dir, "lamp")?, v1);
    assert_eq!(
        store::load(dir)?.lock.symbols.get("lamp").map(|e| e.hash.clone()),
        Some(v1.hash())
    );
    assert_eq!(
        committed(&git)?,
        (Some(store::to_json(&v1)?), Some(v1.hash())),
        "the undo commits the old file with its lock entry"
    );
    Ok(())
}

/// A coil symbol with these pins.
fn coil_with(pins: &[&str]) -> wc_core::Symbol {
    let mut s = symbol("coil", "Coil");
    s.pins = pins
        .iter()
        .map(|n| wc_core::Pin {
            name: (*n).into(),
            at: Point::default(),
            dir: Default::default(),
            ..Default::default()
        })
        .collect();
    s
}

/// Two coils `k1` and `k2` on `page`, wired from pin `pin` to pin `pin`.
fn wired(page: &mut Page, pin: &str) {
    place_symbol(page, "k1", 10.0, "coil");
    place_symbol(page, "k2", 50.0, "coil");
    let end = |item: &str| wc_core::Endpoint::Pin {
        item: item.into(),
        pin: pin.into(),
    };
    page.wires.push(wc_core::Wire {
        id: "w1".into(),
        from: end("k1"),
        to: end("k2"),
        via: Vec::new(),
        number: None,
        potential: None,
        cable: None,
        route: Default::default(),
        spec: Default::default(),
    });
}

#[test]
fn an_update_that_drops_a_pin_wired_in_the_session_is_refused() -> TestResult {
    let mut project = demo();
    wired(&mut project.pages[1], "A2");
    let mut host = Host::new(
        project,
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1", "A2"]), coil_with(&["A1"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    let err = host.edit_project(update_symbol(&v1, &v2)).err().ok_or("refused")?;
    assert!(err.to_string().contains("page 2 k1:A2"), "{err}");
    assert_eq!(
        host.project().lock.symbols.get("coil").map(|e| e.hash.clone()),
        Some(v1.hash())
    );
    Ok(())
}

#[test]
fn an_update_is_not_taken_back_while_a_wire_uses_a_pin_only_it_has() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1"]), coil_with(&["A1", "A2"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.edit_project(update_symbol(&v1, &v2))?;
    let update = host.history().last().ok_or("recorded")?.id;
    host.open(Some("p0002"))?;
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    wired(&mut page, "A2");
    host.edit_page(page.clone())?;
    let err = host.revert(update).err().ok_or("refused")?;
    assert!(err.to_string().contains("page 2 k1:A2"), "{err}");
    let hash = |h: &Host| h.project().lock.symbols.get("coil").map(|e| e.hash.clone());
    assert_eq!(hash(&host), Some(v2.hash()));
    page.wires.clear();
    host.edit_page(page)?;
    host.revert(update)?;
    assert_eq!(hash(&host), Some(v1.hash()), "taken back once the wire is gone");
    Ok(())
}

#[test]
fn a_page_edit_with_a_wire_on_a_pin_an_update_dropped_is_refused() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1", "A2"]), coil_with(&["A1"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    // The update reaches the host before a page edit drawn on v1.
    host.edit_project(update_symbol(&v1, &v2))?;
    host.open(Some("p0002"))?;
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    wired(&mut page, "A2");
    let err = host.edit_page(page).err().ok_or("refused")?;
    assert!(err.to_string().contains("k1:A2"), "{err}");
    assert!(host.project().page("p0002").ok_or("page")?.wires.is_empty());
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    wired(&mut page, "A1");
    host.edit_page(page)?;
    assert_eq!(host.project().page("p0002").ok_or("page")?.wires.len(), 1);
    Ok(())
}

#[test]
fn pages_set_with_a_wire_on_a_pin_an_update_dropped_are_refused_with_their_batch() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1", "A2"]), coil_with(&["A1"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.edit_project(update_symbol(&v1, &v2))?;
    let before = host.project().clone();
    let was = before.page("p0002").ok_or("page")?.clone();
    let mut page = was.clone();
    wired(&mut page, "A2");
    let set = ProjectEdit::SetPages {
        pages: vec![page],
        before: vec![was],
    };
    // Alone, and in a batch with a device: refused whole, nothing kept.
    let err = host.edit_project(set.clone()).err().ok_or("refused")?;
    assert!(err.to_string().contains("k1:A2"), "{err}");
    let device = ProjectEdit::SetDevice {
        tag: wc_core::DeviceTag::parse("-K9")?,
        device: Some(wc_core::Device::default()),
        before: None,
    }
    .stamped(&before);
    let err = host
        .edit_project(ProjectEdit::Batch {
            edits: vec![device, set],
        })
        .err()
        .ok_or("refused")?;
    assert!(err.to_string().contains("k1:A2"), "{err}");
    assert_eq!(host.project(), &before);
    Ok(())
}

#[test]
fn a_guest_writes_its_own_page_only_from_a_change_the_host_can_accept() -> TestResult {
    let mut guest = Guest::new();
    let project = demo();
    let was = project.page("p0002").ok_or("page")?.clone();
    guest.me = Some(7);
    guest.locks.insert("p0002".into(), 7);
    guest.project = Some(project);
    let mut page = was.clone();
    page.title = "Renamed".into();
    let set = ProjectEdit::SetPages {
        pages: vec![page],
        before: vec![was],
    };
    let title = |g: &Guest| {
        g.project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .map(|p| p.title.clone())
    };
    // A batch of one edit is refused by the host: nothing is written, nothing waits.
    let _ = guest.edit_project(ProjectEdit::Batch {
        edits: vec![set.clone()],
    });
    assert_ne!(title(&guest).as_deref(), Some("Renamed"));
    assert!(!guest.own_page_waits());
    // Alone, the page is written at once and waits for the answer.
    let _ = guest.edit_project(set);
    assert_eq!(title(&guest).as_deref(), Some("Renamed"));
    assert!(guest.own_page_waits());
    Ok(())
}

#[test]
fn a_page_undo_does_not_put_a_wire_back_on_a_pin_a_later_update_dropped() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1", "A2"]), coil_with(&["A1"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.open(Some("p0002"))?;
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    wired(&mut page, "A2");
    host.edit_page(page.clone())?;
    page.wires.clear();
    host.edit_page(page)?;
    let removal = host.history().last().ok_or("recorded")?.id;
    // A2 is free, so the update without it is taken; taking the wire removal back would put the
    // wire on a pin the coil no longer has.
    host.edit_project(update_symbol(&v1, &v2))?;
    let err = host.revert(removal).err().ok_or("refused")?;
    assert!(err.to_string().contains("page 2 k1:A2"), "{err}");
    assert!(host.project().page("p0002").ok_or("page")?.wires.is_empty());
    Ok(())
}

#[test]
fn a_redo_of_a_placement_undone_after_a_library_update_goes_through() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let (v1, v2) = (coil_with(&["A1"]), coil_with(&["A1", "A2"]));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    host.open(Some("p0002"))?;
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    place_symbol(&mut page, "k1", 10.0, "coil");
    host.edit_page(page)?;
    let placement = host.history().last().ok_or("recorded")?.id;
    // The update leaves the page as it is: it is drawn with v2 from now on.
    host.edit_project(update_symbol(&v1, &v2))?;
    host.revert(placement)?;
    let undo = host.history().last().ok_or("recorded")?.id;
    // v2 stayed locked all along: the redo brings back what the undo took away.
    host.revert(undo)?;
    let page = host.project().page("p0002").ok_or("page")?;
    assert_eq!(page.symbols.len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_update_whose_commit_fails_leaves_the_old_version_saved_and_pinned() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let journal = GitJournal::open(dir)?;
    journal.git().commit("start")?;
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(journal));
    let (v1, v2) = (symbol("coil", "Coil"), symbol("coil", "Coil v2"));
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(v1.clone(), "starter".into())],
        parts: vec![],
    })?;
    let head = |dir: &std::path::Path| -> std::io::Result<Vec<u8>> {
        Ok(std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .output()?
            .stdout)
    };
    let before = head(dir)?;
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(dir.join(".git/hooks"))?;
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;

    let updated = host.edit_project(update_symbol(&v1, &v2));
    assert!(matches!(updated, Err(Refusal::NotRecorded { .. })), "{updated:?}");
    assert_eq!(head(dir)?, before, "no commit");
    let saved = store::load(dir)?;
    assert_eq!(saved.lock.symbols.get("coil").map(|e| e.hash.clone()), Some(v1.hash()));
    assert_eq!(store::read_vendored_symbol(dir, "coil")?, v1, "the old file is back");
    assert_eq!(
        host.project().lock.symbols.get("coil").map(|e| e.hash.clone()),
        Some(v1.hash())
    );
    Ok(())
}

#[test]
fn a_git_journal_puts_vendored_files_back_when_a_change_is_not_recorded() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = store::create(dir, "Demo")?;
    let mut journal = GitJournal::open(dir)?;
    let (v1, v2, lamp) = (
        symbol("coil", "Coil"),
        symbol("coil", "Coil v2"),
        symbol("lamp", "Lamp"),
    );
    journal.vendor(std::slice::from_ref(&v1), &[])?;
    let change = Change {
        by: HOST,
        author: "Hanna Host <hanna@example.com>".into(),
        page: None,
        message: "Add coil".into(),
    };
    journal.record(&project, &change)?;
    // The update's files are written, then its record fails: the caller puts the project back.
    journal.vendor(&[v2, lamp], &[])?;
    journal.restore(&project)?;
    assert_eq!(store::read_vendored_symbol(dir, "coil")?, v1, "the old version is back");
    assert!(
        !store::vendor_path(dir, wc_core::lock::ItemKind::Symbol, "lamp")?.exists(),
        "a file that was not there is gone again"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_git_journal_brings_back_a_box_symbol_a_failed_change_removed() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut placed = store::create(dir, "Demo")?;
    let boxed = wc_core::black_box("box.p0001.s1", "Box", 20.0, 10.0, &[])?;
    store::write_vendored_symbol(dir, &boxed)?;
    let mut page = Page::new("p0001", "1", "One");
    page.symbols.push(PlacedSymbol {
        id: "s1".into(),
        symbol: "box.p0001.s1".into(),
        at: Point::new(0.0, 0.0),
        rotation: Default::default(),
        mirror: false,
        tag: None,
    });
    placed.pages = vec![page];
    store::save(dir, &placed)?;
    let mut journal = GitJournal::open(dir)?;
    journal.git().commit("start")?;
    let file = store::vendor_path(dir, wc_core::lock::ItemKind::Symbol, "box.p0001.s1")?;
    let change = Change {
        by: HOST,
        author: "Gina Guest <gina@example.com>".into(),
        page: Some("p0001".into()),
        message: "Delete the box".into(),
    };
    let mut deleted = placed.clone();
    deleted.pages[0].symbols.clear();

    // The commit fails after the save removed the box's file: putting the change back brings
    // the file back with the placement.
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(dir.join(".git/hooks"))?;
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
    assert!(journal.record(&deleted, &change).is_err());
    journal.restore(&placed)?;
    assert_eq!(
        store::read_vendored_symbol(dir, "box.p0001.s1")?,
        boxed,
        "the file is back"
    );
    assert_eq!(store::load(dir)?, placed);

    // Recorded, the file goes, and its removal is in the change's commit.
    std::fs::remove_file(&hook)?;
    journal.record(&deleted, &change)?;
    assert!(!file.exists(), "an unused box symbol file is removed");
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--name-status", "--format=", "HEAD"])
        .output()?;
    let committed = String::from_utf8_lossy(&out.stdout);
    assert!(committed.contains("D\tvendor/symbols/box.p0001.s1.json"), "{committed}");
    Ok(())
}

#[test]
fn a_git_journal_commits_only_the_files_of_the_change_it_records() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut project = store::create(dir, "Demo")?;
    let mut journal = GitJournal::open(dir)?;
    journal.git().commit("start")?;
    // The host takes a symbol from the library outside the session: its file is written before
    // the save that pins it (#316), and a stray note lies in the folder.
    store::write_vendored_symbol(dir, &symbol("lamp", "Lamp"))?;
    std::fs::write(dir.join("notes.txt"), "mine")?;
    // A guest's page change is recorded, and a change that vendors its own symbol.
    project.pages.push(wc_core::Page::new("p0002", "2", "Motor"));
    journal.vendor(&[symbol("coil", "Coil")], &[])?;
    let change = Change {
        by: HOST,
        author: "Gina Guest <gina@example.com>".into(),
        page: Some("p0002".into()),
        message: "Add page 2".into(),
    };
    journal.record(&project, &change)?;
    let git = |args: &[&str]| -> std::io::Result<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let committed = git(&["show", "--name-only", "--format=", "HEAD"])?;
    assert!(committed.contains("pages/p0002.page.json"), "{committed}");
    assert!(committed.contains("vendor/symbols/coil.json"), "{committed}");
    assert!(
        !committed.contains("lamp"),
        "the host's own vendored file stays out: {committed}"
    );
    assert!(!committed.contains("notes.txt"), "{committed}");
    let left = git(&["status", "--porcelain", "--untracked-files=all"])?;
    assert!(
        left.contains("vendor/symbols/lamp.json") && left.contains("notes.txt"),
        "{left}"
    );
    Ok(())
}

#[test]
fn a_page_edit_that_places_a_symbol_the_session_does_not_have_is_refused() -> TestResult {
    let mut s = Session::new();
    let (_a, link_a, mut a) = s.join("Ola")?;
    link_a.send(a.open(Some("p0002")))?;
    s.pump(&mut [(&link_a, &mut a)]);
    let mut page = a
        .project
        .as_ref()
        .and_then(|p| p.page("p0002"))
        .cloned()
        .ok_or("page")?;
    place_symbol(&mut page, "s1", 10.0, "lamp");
    link_a.send(a.edit_page(page).ok_or("lock")?)?;
    s.pump(&mut [(&link_a, &mut a)]);
    let refused: Vec<String> = a.refusals.iter().map(ToString::to_string).collect();
    let refused = refused.join("\n");
    assert!(refused.contains("symbol lamp"), "{refused}");
    assert!(s.host.project().page("p0002").ok_or("page")?.symbols.is_empty());
    // The guest's copy gets the page as the host has it back.
    assert_eq!(
        a.project
            .as_ref()
            .and_then(|p| p.page("p0002"))
            .map(|p| p.symbols.len()),
        Some(0)
    );
    Ok(())
}

#[test]
fn a_page_that_already_used_an_unlocked_symbol_stays_editable() -> TestResult {
    // An older project placed `lamp` without a lock entry.
    let mut project = demo();
    if let Some(page) = project.page_mut("p0002") {
        place_symbol(page, "old", 10.0, "lamp");
    }
    let mut host = Host::new(
        project,
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    host.open(Some("p0002"))?;
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    page.title = "Motor control".into();
    place(&mut page, "s1", 40.0);
    host.edit_page(page)?;
    assert_eq!(host.project().page("p0002").ok_or("page")?.title, "Motor control");
    // A new placement of that symbol is refused, on this page and on another.
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    place_symbol(&mut page, "again", 60.0, "lamp");
    let err = host.edit_page(page).err().ok_or("refused")?;
    assert!(err.to_string().contains("symbol lamp"), "{err}");
    // So is a copy of the old placement under its id.
    let mut page = host.project().page("p0002").ok_or("page")?.clone();
    place_symbol(&mut page, "old", 80.0, "lamp");
    assert!(host.edit_page(page).is_err());
    host.open(Some("p0003"))?;
    let mut page = host.project().page("p0003").ok_or("page")?.clone();
    place_symbol(&mut page, "s1", 10.0, "lamp");
    assert!(host.edit_page(page).is_err());
    Ok(())
}

#[test]
fn pages_written_by_project_edits_may_not_start_using_a_symbol_the_session_lacks() -> TestResult {
    let mut host = Host::new(
        demo(),
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    let mut new_page = Page::new("p0009", "9", "New");
    place_symbol(&mut new_page, "s1", 10.0, "lamp");
    let err = host
        .edit_project(ProjectEdit::AddPage { page: new_page.clone() })
        .err()
        .ok_or("refused")?;
    assert!(err.to_string().contains("symbol lamp"), "{err}");
    let before = host.project().page("p0003").ok_or("page")?.clone();
    let mut after = before.clone();
    place_symbol(&mut after, "s1", 10.0, "lamp");
    let set = ProjectEdit::SetPages {
        pages: vec![after.clone()],
        before: vec![before.clone()],
    };
    assert!(host.edit_project(set).is_err());
    assert!(host.project().page("p0003").ok_or("page")?.symbols.is_empty());
    // In a batch too.
    let batch = ProjectEdit::Batch {
        edits: vec![
            ProjectEdit::Renumber {
                numbers: vec![("p0002".into(), "20".into())],
            },
            ProjectEdit::SetPages {
                pages: vec![after.clone()],
                before: vec![before.clone()],
            },
        ],
    };
    assert!(host.edit_project(batch).is_err());
    // Once the session has the symbol, the page is fine.
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(symbol("lamp", "Lamp"), "starter".into())],
        parts: vec![],
    })?;
    host.edit_project(ProjectEdit::SetPages {
        pages: vec![after],
        before: vec![before],
    })?;
    assert_eq!(host.project().page("p0003").ok_or("page")?.symbols.len(), 1);
    Ok(())
}

#[test]
fn a_page_set_is_judged_by_which_wire_ends_dangle_not_by_their_labels() -> TestResult {
    // A wire already on a pin the locked version lacks (drawn before the update).
    let mut project = demo();
    wired(&mut project.pages[1], "A2");
    let mut host = Host::new(
        project,
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(coil_with(&["A1"]), "starter".into())],
        parts: vec![],
    })?;
    let was = host.project().page("p0002").ok_or("page")?.clone();

    // A tag given to the coil relabels the end already dangling: no new end, accepted.
    let mut page = was.clone();
    page.symbols.iter_mut().find(|s| s.id == "k1").ok_or("k1")?.tag = Some(wc_core::DeviceTag::parse("-K5")?);
    host.edit_project(ProjectEdit::SetPages {
        pages: vec![page.clone()],
        before: vec![was],
    })?;

    // A second wire on the same missing pin has the same label, but is a new end: refused.
    let before = host.project().clone();
    let mut more = page.clone();
    let mut second = more.wires[0].clone();
    second.id = "w2".into();
    more.wires.push(second);
    let err = host
        .edit_project(ProjectEdit::SetPages {
            pages: vec![more],
            before: vec![page.clone()],
        })
        .err()
        .ok_or("refused")?;
    assert!(err.to_string().contains("-K5:A2"), "{err}");
    assert_eq!(host.project(), &before);

    // Nor one that shares the first wire's id and its dangling end, going elsewhere.
    let mut twin = page.clone();
    let mut second = twin.wires[0].clone();
    second.to = wc_core::Endpoint::Point {
        at: Point::new(90.0, 90.0),
    };
    twin.wires.push(second);
    let err = host
        .edit_project(ProjectEdit::SetPages {
            pages: vec![twin],
            before: vec![page],
        })
        .err()
        .ok_or("refused")?;
    assert!(err.to_string().contains("-K5:A2"), "{err}");
    assert_eq!(host.project(), &before);
    Ok(())
}

#[test]
fn a_page_edit_or_undo_adding_a_second_end_on_a_missing_pin_is_refused() -> TestResult {
    // Two wires already on a pin the locked version lacks.
    let mut project = demo();
    wired(&mut project.pages[1], "A2");
    let mut second = project.pages[1].wires[0].clone();
    second.id = "w2".into();
    project.pages[1].wires.push(second);
    let mut host = Host::new(
        project,
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    host.edit_project(ProjectEdit::AddItems {
        symbols: vec![(coil_with(&["A1"]), "starter".into())],
        parts: vec![],
    })?;
    host.open(Some("p0002"))?;
    let both = host.project().page("p0002").ok_or("page")?.clone();
    // w2 taken away: one end fewer, accepted.
    let mut one = both.clone();
    one.wires.retain(|w| w.id == "w1");
    host.edit_page(one.clone())?;

    // Drawn again by a page edit: the same label as w1's end, but a new end. Refused.
    let before = host.project().clone();
    let err = host.edit_page(both).err().ok_or("refused")?;
    assert!(err.to_string().contains("k1:A2"), "{err}");
    assert_eq!(host.project(), &before);

    // Brought back by undoing its removal: refused too, the history left as it is (no entry
    // marked undone either).
    let history = host.history();
    let err = host.undo().err().ok_or("refused")?;
    assert!(err.to_string().contains("k1:A2"), "{err}");
    assert_eq!(host.project(), &before);
    assert_eq!(host.history(), history);
    assert_eq!(host.project().page("p0002"), Some(&one));
    Ok(())
}

#[test]
fn a_shared_file_holding_another_symbol_is_the_file_of_neither() {
    use wc_core::lock::{ItemKind, LockEntry};
    let b = symbol("b", "B");
    let mut project = demo();
    for id in ["a", "b"] {
        project.lock.symbols.insert(
            id.into(),
            LockEntry {
                source: "starter".into(),
                hash: b.hash(),
            },
        );
    }
    let mut host = Host::new(
        project,
        "Hanna Host",
        "hanna@example.com",
        Box::new(MemoryJournal::default()),
    );
    // a's file holds b, in the version both pins name.
    host.share_files([("a".to_owned(), b)].into(), Default::default());
    let missing = host.files_missing();
    assert!(missing.contains(&(ItemKind::Symbol, "a".into())), "{missing:?}");
    assert!(missing.contains(&(ItemKind::Symbol, "b".into())), "{missing:?}");
    assert!(host.files().0.is_empty());
}

#[test]
fn a_moved_picture_that_cannot_be_read_again_says_why() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    write_picture(dir, &picture("pictures/logo.png", b"mine"))?;
    // Once compared, the moved file becomes something that cannot be read as a file.
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let result = made.clone();
    crate::journal::AFTER_COMPARE.with(|f| {
        *f.borrow_mut() = Some(Box::new(move |aside: &std::path::Path| {
            *result.borrow_mut() = Some(std::fs::remove_file(aside).and_then(|()| std::fs::create_dir(aside)));
        }));
    });
    let r = replace_picture(dir, &picture("pictures/logo.png", b"theirs"), b"mine");
    made.borrow_mut().take().ok_or("the hook did not run")??;
    let message = r.err().map(|e| e.to_string()).ok_or("no error")?;
    assert!(message.contains("could not be read again"), "{message}");
    assert_eq!(std::fs::read(dir.join("pictures/logo.png"))?, b"theirs");
    Ok(())
}

#[test]
fn a_refused_edit_is_named_by_its_seq() {
    let mut g = Guest::new();
    let refused = |edit| HostMsg::Refused {
        refusal: Refusal::Invalid { reason: "no".into() },
        take_back: false,
        edit,
        put_back: None,
    };
    g.handle(refused(Some(3)));
    g.handle(refused(None));
    g.handle(refused(Some(7)));
    assert_eq!(g.refused_edits, [3, 7].into());
}

/// The display numbers of `project`'s pages, by page id.
fn numbers(project: Option<&Project>) -> Vec<(String, String)> {
    project
        .map(|p| p.pages.iter().map(|pg| (pg.id.clone(), pg.number.clone())).collect())
        .unwrap_or_default()
}

#[test]
fn two_people_numbering_pages_at_once_cannot_give_two_pages_one_number() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    // Both pick number 5, free in each copy, before either hears of the other.
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0002".into(), "5".into())],
    }))?;
    b_link.send(b.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "5".into())],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(a.refusals.is_empty(), "{:?}", a.refusals);
    assert!(
        matches!(&b.refusals[..], [Refusal::Invalid { reason }] if reason.contains("already has number 5")),
        "{:?}",
        b.refusals
    );
    let want = [("p0001", "1"), ("p0003", "3"), ("p0002", "5")].map(|(i, n)| (i.to_owned(), n.to_owned()));
    assert_eq!(numbers(Some(s.host.project())), want);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    assert_eq!(b.project.as_ref(), Some(s.host.project()), "Kari's copy is put right");

    // A new page may not take a number either, while a swap in one change is fine.
    let mut added = Page::new("p0004", "3", "Valves");
    a_link.send(a.edit_project(ProjectEdit::AddPage { page: added.clone() }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(a.refusals.len(), 1, "{:?}", a.refusals);
    assert!(s.host.project().page("p0004").is_none());
    added.number = "4".into();
    a_link.send(a.edit_project(ProjectEdit::AddPage { page: added }))?;
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "4".into()), ("p0004".into(), "3".into())],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert_eq!(a.refusals.len(), 1, "{:?}", a.refusals);
    let want =
        [("p0001", "1"), ("p0004", "3"), ("p0003", "4"), ("p0002", "5")].map(|(i, n)| (i.to_owned(), n.to_owned()));
    assert_eq!(numbers(Some(s.host.project())), want);
    assert_eq!(numbers(b.project.as_ref()), want);
    Ok(())
}

#[test]
fn an_undo_cannot_give_back_a_number_another_page_took_since() -> TestResult {
    let mut s = Session::new();
    let (_, a_link, mut a) = s.join("Ola")?;
    let (_, b_link, mut b) = s.join("Kari")?;
    a_link.send(a.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0002".into(), "5".into())],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    // Number 2 is free now, and Kari takes it.
    b_link.send(b.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "2".into())],
    }))?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(b.refusals.is_empty(), "{:?}", b.refusals);
    a_link.send(a.undo())?;
    s.pump(&mut [(&a_link, &mut a), (&b_link, &mut b)]);
    assert!(
        matches!(&a.refusals[..], [Refusal::Invalid { reason }] if reason.contains("another page has number 2")),
        "{:?}",
        a.refusals
    );
    let want = [("p0001", "1"), ("p0003", "2"), ("p0002", "5")].map(|(i, n)| (i.to_owned(), n.to_owned()));
    assert_eq!(numbers(Some(s.host.project())), want);
    assert_eq!(a.project.as_ref(), Some(s.host.project()));
    Ok(())
}

#[test]
fn pages_that_already_share_a_number_stay_editable() -> TestResult {
    let mut project = demo();
    project.pages[2].number = "2".into();
    let mut host = Host::new(project, "Hanna Host", "hanna@example.com", Box::new(Shared::default()));
    // Renumbering another page, or one of the two to a free number, is fine.
    host.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0001".into(), "0".into())],
    })?;
    host.edit_project(ProjectEdit::Renumber {
        numbers: vec![("p0003".into(), "3".into())],
    })?;
    // Giving it back is not.
    assert!(
        host.edit_project(ProjectEdit::Renumber {
            numbers: vec![("p0003".into(), "2".into())],
        })
        .is_err()
    );
    Ok(())
}
