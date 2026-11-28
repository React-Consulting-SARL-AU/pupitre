use local_mcp::Approvals;
use system::{BackgroundNeeds, Dock, Spawner, Supervisor, Tray, TrayLine};

#[derive(Debug, PartialEq, Eq)]
pub enum LastWindow {
    /// The MCP socket or a kept forward still has work: the app stays, windowless, in the tray.
    Background,
    Quit,
}

pub fn on_last_window_closed(needs: &BackgroundNeeds) -> LastWindow {
    if needs.any() {
        LastWindow::Background
    } else {
        LastWindow::Quit
    }
}

/// The tray and the dock move together: one of them always gives the app back.
pub struct BackgroundMode<T: Tray, D: Dock> {
    pub tray: T,
    pub dock: D,
    active: bool,
}

impl<T: Tray, D: Dock> BackgroundMode<T, D> {
    pub fn new(tray: T, dock: D) -> Self {
        Self {
            tray,
            dock,
            active: false,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// Called again whenever the forwards change, to repaint the tray's lines.
    pub fn enter(&mut self, lines: &[TrayLine]) -> Result<(), String> {
        self.tray.show(lines)?;

        if !self.active {
            self.dock.set_visible(false);
            self.active = true;
        }

        Ok(())
    }

    pub fn leave(&mut self) {
        if self.active {
            self.tray.hide();
            self.dock.set_visible(true);
            self.active = false;
        }
    }
}

/// On quit: every open allow dialog is refused, then every `ssh -L` ends; kept forwards come back at next start.
pub fn shutdown<S: Spawner>(approvals: &Approvals, supervisor: &mut Supervisor<S>) {
    approvals.refuse_all();

    for forward in supervisor.forwards() {
        supervisor.close(&forward.id);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use system::{Forward, Process};

    use super::*;

    #[derive(Default)]
    struct Shown {
        tray: Vec<Option<Vec<TrayLine>>>,
        dock: Vec<bool>,
    }

    struct FakeTray(Rc<RefCell<Shown>>);

    impl Tray for FakeTray {
        fn show(&mut self, lines: &[TrayLine]) -> Result<(), String> {
            self.0.borrow_mut().tray.push(Some(lines.to_vec()));
            Ok(())
        }

        fn hide(&mut self) {
            self.0.borrow_mut().tray.push(None);
        }

        fn clicked(&mut self) -> Option<String> {
            None
        }
    }

    struct FakeDock(Rc<RefCell<Shown>>);

    impl Dock for FakeDock {
        fn set_visible(&self, visible: bool) {
            self.0.borrow_mut().dock.push(visible);
        }
    }

    fn lines() -> Vec<TrayLine> {
        vec![TrayLine::Item {
            id: "open".into(),
            label: "Open Pupitre".into(),
            enabled: true,
        }]
    }

    #[test]
    fn closing_the_last_window_quits_unless_something_is_held() {
        let nothing = BackgroundNeeds {
            agents_listening: false,
            kept_forwards: 0,
        };
        let forwards = BackgroundNeeds {
            agents_listening: false,
            kept_forwards: 1,
        };

        assert_eq!(on_last_window_closed(&nothing), LastWindow::Quit);
        assert_eq!(on_last_window_closed(&forwards), LastWindow::Background);
    }

    #[test]
    fn the_dock_hides_once_and_comes_back_with_the_window() {
        let shown = Rc::new(RefCell::new(Shown::default()));
        let mut mode =
            BackgroundMode::new(FakeTray(Rc::clone(&shown)), FakeDock(Rc::clone(&shown)));

        mode.enter(&lines()).expect("enter");
        mode.enter(&lines()).expect("repaint");
        assert!(mode.active());

        mode.leave();
        mode.leave();

        assert_eq!(shown.borrow().dock, [false, true]);
        assert_eq!(shown.borrow().tray.len(), 3);
        assert_eq!(shown.borrow().tray.last(), Some(&None));
    }

    struct Child;

    impl Process for Child {
        fn exited(&mut self) -> bool {
            false
        }

        fn kill(&mut self) {}
    }

    struct Spawned(Rc<RefCell<usize>>);

    impl Spawner for Spawned {
        type Child = Child;

        fn spawn(&self, _: &[String]) -> Result<Child, String> {
            *self.0.borrow_mut() += 1;
            Ok(Child)
        }
    }

    #[test]
    fn shutdown_refuses_open_dialogs_and_closes_every_forward() {
        let approvals = Approvals::default();
        let mut supervisor = Supervisor::new(Spawned(Rc::new(RefCell::new(0))));

        for (id, kept) in [("a", false), ("b", true)] {
            supervisor
                .open(
                    Forward {
                        id: id.into(),
                        server_id: "srv_1".into(),
                        local_port: 5432,
                        remote_port: 5432,
                        kept,
                        reconnecting: false,
                    },
                    &[],
                    Duration::ZERO,
                )
                .expect("open");
        }

        shutdown(&approvals, &mut supervisor);

        assert!(supervisor.forwards().is_empty());
        assert_eq!(approvals.current(), None);
    }
}
