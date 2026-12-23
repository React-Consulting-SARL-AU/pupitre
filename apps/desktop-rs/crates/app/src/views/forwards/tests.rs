use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use data::forwards::{ForwardMemory, KeptForward};
use gpui::{AppContext, Entity, TestAppContext};
use system::{ForwardRefusal, Process};

use super::ForwardsPanel;
use super::ports::{Probe, Spawn};
use super::store::{Forwards, Opening, PortForward, Refused};
use crate::i18n::Locale;
use crate::testing;

#[derive(Default)]
struct World {
    spawned: Vec<Vec<String>>,
    alive: Vec<bool>,
    taken: Vec<u16>,
    answering: Vec<u16>,
}

struct Child {
    index: usize,
    world: Rc<RefCell<World>>,
}

impl Process for Child {
    fn exited(&mut self) -> bool {
        !self.world.borrow().alive[self.index]
    }

    fn kill(&mut self) {
        self.world.borrow_mut().alive[self.index] = false;
    }
}

struct Ports(Rc<RefCell<World>>);

impl Probe for Ports {
    fn free(&self, port: u16) -> bool {
        !self.0.borrow().taken.contains(&port)
    }

    fn borrow(&self) -> Option<u16> {
        Some(49_152)
    }

    fn answers(&self, port: u16) -> bool {
        self.0.borrow().answering.contains(&port)
    }
}

fn targets(_: &gpui::App) -> HashMap<String, Vec<String>> {
    HashMap::from([
        (
            "demo-atelier".to_owned(),
            vec!["pupitre-atelier".to_owned()],
        ),
        ("demo-labo".to_owned(), vec!["pupitre-labo".to_owned()]),
    ])
}

fn forwards(
    memory: Option<ForwardMemory>,
    cx: &mut TestAppContext,
) -> (Entity<Forwards>, Rc<RefCell<World>>) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let world = Rc::new(RefCell::new(World::default()));
    let spawned = Rc::clone(&world);
    let probed = Rc::clone(&world);

    let forwards = cx.new(|cx| {
        Forwards::new(
            Spawn::with(move |args| {
                let mut world = spawned.borrow_mut();

                world.spawned.push(args.to_vec());
                world.alive.push(true);

                Ok(Box::new(Child {
                    index: world.alive.len() - 1,
                    world: Rc::clone(&spawned),
                }))
            }),
            Box::new(Ports(probed)),
            memory,
            Box::new(targets),
            cx,
        )
    });

    (forwards, world)
}

fn open(
    forwards: &Entity<Forwards>,
    server: &str,
    port: i64,
    opening: Opening,
    cx: &mut TestAppContext,
) -> Result<PortForward, Refused> {
    forwards.update(cx, |forwards, cx| {
        forwards.open(server, port, Some("db.postgres"), opening, cx)
    })
}

#[gpui::test]
fn a_port_is_forwarded_once_through_its_own_ssh(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);

    let first = open(&forwards, "demo-atelier", 5432, Opening::default(), cx).expect("open");
    let again = open(&forwards, "demo-atelier", 5432, Opening::default(), cx).expect("again");

    assert_eq!(first.id, again.id);
    assert_eq!(first.local_port, 49_152);
    assert_eq!(world.borrow().spawned.len(), 1);
    assert_eq!(
        world.borrow().spawned[0]
            .iter()
            .rev()
            .take(2)
            .cloned()
            .collect::<Vec<_>>(),
        ["pupitre-atelier", "49152:127.0.0.1:5432"]
    );
}

#[gpui::test]
fn the_servers_own_port_is_taken_when_free(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);
    let prefer = Opening {
        prefer_remote: true,
        ..Opening::default()
    };

    let free = open(&forwards, "demo-atelier", 8081, prefer, cx).expect("open");

    world.borrow_mut().taken.push(3000);

    let taken = open(&forwards, "demo-atelier", 3000, prefer, cx).expect("open");

    assert_eq!(free.local_port, 8081);
    assert_eq!(taken.local_port, 49_152);
}

#[gpui::test]
fn refusals_name_what_is_wrong(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);

    world.borrow_mut().taken.push(54_545);

    assert_eq!(
        open(&forwards, "demo-atelier", 70_000, Opening::default(), cx),
        Err(Refused::Port(ForwardRefusal::PortRange))
    );
    assert_eq!(
        open(&forwards, "nowhere", 5432, Opening::default(), cx),
        Err(Refused::UnknownServer)
    );
    assert_eq!(
        open(
            &forwards,
            "demo-atelier",
            54_545,
            Opening {
                local_port: Some(54_545),
                ..Opening::default()
            },
            cx
        ),
        Err(Refused::Port(ForwardRefusal::PortTaken(54_545)))
    );
}

#[gpui::test]
fn last_times_port_comes_back_and_a_taken_one_is_said(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("forwards.json");
    let mut memory = ForwardMemory::open(&path).expect("memory");

    memory
        .remember("demo-atelier", 5432, 15_432)
        .expect("write");
    memory
        .remember("demo-atelier", 6379, 16_379)
        .expect("write");

    let (forwards, world) = forwards(Some(memory), cx);

    world.borrow_mut().taken.push(16_379);

    let recalled = open(&forwards, "demo-atelier", 5432, Opening::default(), cx).expect("open");
    let moved = open(&forwards, "demo-atelier", 6379, Opening::default(), cx).expect("open");

    assert_eq!((recalled.local_port, recalled.moved_from), (15_432, None));
    assert_eq!((moved.local_port, moved.moved_from), (49_152, Some(16_379)));
}

#[gpui::test]
fn the_gate_closing_ends_every_forward_and_reopening_it_brings_the_kept_ones_back(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let memory = ForwardMemory::open(folder.path().join("forwards.json")).ok();
    let (forwards, world) = forwards(memory, cx);
    let kept = Opening {
        keep: true,
        ..Opening::default()
    };

    open(&forwards, "demo-atelier", 5432, kept, cx).expect("kept");
    open(&forwards, "demo-atelier", 8081, Opening::default(), cx).expect("passing");

    forwards.update(cx, |forwards, cx| forwards.suspend(cx));

    assert!(forwards.read_with(cx, |forwards, _| forwards.list().is_empty()));
    assert!(
        world.borrow().alive.iter().all(|alive| !alive),
        "every ssh ended"
    );
    assert_eq!(
        ForwardMemory::open(folder.path().join("forwards.json"))
            .map(|memory| memory.kept().len())
            .ok(),
        Some(1),
        "the kept forward stays remembered"
    );

    forwards.update(cx, |forwards, cx| forwards.resume(cx));

    let back = forwards.read_with(cx, |forwards, _| forwards.list());

    assert_eq!(back.len(), 1);
    assert_eq!(back[0].remote_port, 5432);
    assert!(back[0].kept);
}

#[gpui::test]
fn a_restart_holds_the_forwards_of_its_server_then_opens_them_all_again(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);

    open(&forwards, "demo-atelier", 8081, Opening::default(), cx).expect("restarting");
    open(&forwards, "demo-labo", 5432, Opening::default(), cx).expect("the other server");

    let before = forwards.read_with(cx, |forwards, _| forwards.list());

    forwards.update(cx, |forwards, cx| forwards.hold_back("demo-atelier", cx));

    assert_eq!(world.borrow().alive, [false, true]);
    cx.executor().advance_clock(Duration::from_secs(60));
    testing::settle(&cx.executor());
    assert_eq!(world.borrow().spawned.len(), 2, "nothing knocks meanwhile");

    let held = forwards.read_with(cx, |forwards, _| forwards.list());

    assert_eq!(held.len(), 2);
    assert!(
        held.iter()
            .all(|one| one.reconnecting == (one.server_id == "demo-atelier"))
    );

    forwards.update(cx, |forwards, cx| forwards.let_go("demo-atelier", cx));

    let back = forwards.read_with(cx, |forwards, _| forwards.list());
    let port = |list: &[PortForward]| {
        list.iter()
            .find(|one| one.server_id == "demo-atelier")
            .map(|one| (one.local_port, one.reconnecting))
    };

    assert_eq!(port(&back), port(&before));
    assert_eq!(world.borrow().alive, [false, true, true]);
}

#[gpui::test]
fn a_forward_that_is_not_kept_goes_with_its_ssh(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);

    open(&forwards, "demo-atelier", 5432, Opening::default(), cx).expect("open");
    world.borrow_mut().alive[0] = false;
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();

    forwards.read_with(cx, |forwards, _| assert!(forwards.list().is_empty()));
}

#[gpui::test]
fn a_kept_forward_reconnects_and_shows_once_it_answers(cx: &mut TestAppContext) {
    let (forwards, world) = forwards(None, cx);
    let kept = Opening {
        keep: true,
        ..Opening::default()
    };

    open(&forwards, "demo-atelier", 5432, kept, cx).expect("open");
    world.borrow_mut().alive[0] = false;
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();

    forwards.read_with(cx, |forwards, _| {
        assert!(forwards.list()[0].reconnecting);
    });

    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();

    assert_eq!(world.borrow().spawned.len(), 2);
    forwards.read_with(cx, |forwards, _| {
        assert!(forwards.list()[0].reconnecting);
    });

    world.borrow_mut().answering.push(49_152);
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();

    forwards.read_with(cx, |forwards, _| {
        assert!(!forwards.list()[0].reconnecting);
    });
}

#[gpui::test]
fn keeping_is_remembered_and_reopened_at_the_next_start(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("forwards.json");
    let (forwards_now, _) = forwards(ForwardMemory::open(&path).ok(), cx);

    let forward = open(&forwards_now, "demo-atelier", 5432, Opening::default(), cx).expect("open");

    forwards_now.update(cx, |forwards, cx| forwards.keep(&forward.id, true, cx));

    let memory = ForwardMemory::open(&path).expect("memory");

    assert_eq!(
        memory.kept(),
        [KeptForward {
            server_id: "demo-atelier".to_owned(),
            remote_port: 5432,
            local_port: 49_152,
            label: "db.postgres".to_owned(),
        }]
    );

    let (forwards_next, world) = forwards(Some(memory), cx);

    forwards_next.read_with(cx, |forwards, _| {
        let reopened = &forwards.list()[0];

        assert!(reopened.kept);
        assert_eq!(reopened.local_port, 49_152);
    });
    assert_eq!(world.borrow().spawned.len(), 1);

    let id = forwards_next.read_with(cx, |forwards, _| forwards.list()[0].id.clone());

    forwards_next.update(cx, |forwards, cx| forwards.close(&id, cx));

    assert!(
        ForwardMemory::open(&path)
            .expect("memory")
            .kept()
            .is_empty()
    );
}

#[gpui::test]
fn a_kept_forward_of_a_server_gone_is_let_go_at_start(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("forwards.json");
    let mut memory = ForwardMemory::open(&path).expect("memory");

    memory
        .keep(KeptForward {
            server_id: "gone".to_owned(),
            remote_port: 5432,
            local_port: 15_432,
            label: "db".to_owned(),
        })
        .expect("write");

    let (forwards, world) = forwards(Some(memory), cx);

    forwards.read_with(cx, |forwards, _| assert!(forwards.list().is_empty()));
    assert!(world.borrow().spawned.is_empty());
    assert!(
        ForwardMemory::open(&path)
            .expect("memory")
            .kept()
            .is_empty()
    );
}

/// The sidebar with forwards of both demo servers, one moved and one kept, in both themes.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_forwards_panel() {
    let mut cx = gpui::HeadlessAppContext::with_platform(
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        std::sync::Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    );
    let window = crate::screenshots::shell_on(
        &mut cx,
        Locale::En,
        crate::stores::navigation::View::Dashboard,
    );

    cx.update(|cx| {
        let forwards = Forwards::get(cx);

        forwards.update(cx, |forwards, cx| {
            let at = |port| Opening {
                local_port: Some(port),
                ..Opening::default()
            };

            let _ = forwards.open("demo-atelier", 5432, Some("db.postgres"), at(15_432), cx);
            let _ = forwards.open(
                "demo-atelier",
                3001,
                Some("intranet/client"),
                at(13_001),
                cx,
            );
            let kept = forwards.open("demo-labo", 8080, Some("notes"), at(18_080), cx);

            if let Ok(kept) = kept {
                forwards.keep(&kept.id, true, cx);
            }
        });
    });

    crate::screenshots::both_themes(&mut cx, window, "forwards-panel");
}

#[gpui::test]
fn the_panel_shows_only_while_a_forward_is_open(cx: &mut TestAppContext) {
    let (forwards, _) = forwards(None, cx);

    open(&forwards, "demo-atelier", 5432, Opening::default(), cx).expect("open");
    open(&forwards, "demo-labo", 6379, Opening::default(), cx).expect("open");

    let (_, window) = cx.add_window_view(|_, cx| ForwardsPanel::new(forwards.clone(), cx));

    window.run_until_parked();

    assert!(window.debug_bounds("forwards-panel").is_some());

    forwards.update(window, |forwards, cx| {
        for forward in forwards.list() {
            forwards.close(&forward.id, cx);
        }
    });
    window.run_until_parked();

    assert!(window.debug_bounds("forwards-panel").is_none());
}
