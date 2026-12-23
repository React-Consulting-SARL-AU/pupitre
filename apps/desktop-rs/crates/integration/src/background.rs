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

/// The tray shows for the whole run; the dock hides with the last window, once the tray can give the app back.
pub struct BackgroundMode<T: Tray, D: Dock> {
    pub tray: T,
    pub dock: D,
    active: bool,
    /// The lines on screen, or why there are none.
    painted: Option<Result<Vec<TrayLine>, String>>,
}

impl<T: Tray, D: Dock> BackgroundMode<T, D> {
    pub fn new(tray: T, dock: D) -> Self {
        Self {
            tray,
            dock,
            active: false,
            painted: None,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// Follows the figures and the forwards. A desktop with no tray is asked once, not at every reading.
    pub fn paint(&mut self, lines: &[TrayLine]) -> Result<(), String> {
        match &self.painted {
            Some(Err(_)) => Ok(()),
            Some(Ok(painted)) if painted == lines => Ok(()),
            _ => self.show(lines),
        }
    }

    fn show(&mut self, lines: &[TrayLine]) -> Result<(), String> {
        let shown = self.tray.show(lines);

        self.painted = Some(shown.clone().map(|()| lines.to_vec()));
        shown
    }

    /// The last window went: only the tray gives the app back.
    pub fn enter(&mut self, lines: &[TrayLine]) -> Result<(), String> {
        self.show(lines)?;

        if !self.active {
            self.dock.set_visible(false);
            self.active = true;
        }

        Ok(())
    }

    pub fn leave(&mut self) {
        if self.active {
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
        tray: Vec<Vec<TrayLine>>,
        refuses: bool,
        dock: Vec<bool>,
    }

    struct FakeTray(Rc<RefCell<Shown>>);

    impl Tray for FakeTray {
        fn show(&mut self, lines: &[TrayLine]) -> Result<(), String> {
            let mut shown = self.0.borrow_mut();

            shown.tray.push(lines.to_vec());

            if shown.refuses {
                Err("no tray here".to_owned())
            } else {
                Ok(())
            }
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
        assert!(!mode.active());
    }

    #[test]
    fn the_tray_shows_beside_a_window_and_repaints_only_what_changed() {
        let shown = Rc::new(RefCell::new(Shown::default()));
        let mut mode =
            BackgroundMode::new(FakeTray(Rc::clone(&shown)), FakeDock(Rc::clone(&shown)));

        mode.paint(&lines()).expect("paint");
        mode.paint(&lines()).expect("same lines");
        assert_eq!(shown.borrow().tray.len(), 1);

        mode.paint(&[]).expect("other lines");
        assert_eq!(shown.borrow().tray.len(), 2);
        assert!(!mode.active());
        assert!(shown.borrow().dock.is_empty(), "the dock keeps its icon");
    }

    #[test]
    fn a_desktop_with_no_tray_is_asked_again_only_when_the_window_goes() {
        let shown = Rc::new(RefCell::new(Shown {
            refuses: true,
            ..Shown::default()
        }));
        let mut mode =
            BackgroundMode::new(FakeTray(Rc::clone(&shown)), FakeDock(Rc::clone(&shown)));

        assert!(mode.paint(&lines()).is_err());
        assert!(mode.paint(&[]).is_ok());
        assert_eq!(shown.borrow().tray.len(), 1);

        assert!(mode.enter(&lines()).is_err());
        assert_eq!(shown.borrow().tray.len(), 2);
        assert!(
            shown.borrow().dock.is_empty(),
            "nothing else gives the app back"
        );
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
