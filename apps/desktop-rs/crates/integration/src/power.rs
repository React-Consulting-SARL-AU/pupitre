use std::time::Duration;

use system::{ClockWake, Forward, PowerEvent, PowerEvents, PowerWatch, Spawner, Supervisor};

/// To make once at boot: `on_event` runs on a watcher thread, so it should hand the event to the app's main thread.
pub fn subscribe_power(
    on_event: impl Fn(PowerEvent) + Send + Clone + 'static,
) -> Result<PowerWatch, String> {
    #[cfg(target_os = "linux")]
    if let Ok(watch) = system::LogindPower.subscribe(Box::new(on_event.clone())) {
        return Ok(watch);
    }

    subscribe_with(&ClockWake::default(), on_event)
}

pub fn subscribe_with(
    source: &dyn PowerEvents,
    on_event: impl Fn(PowerEvent) + Send + 'static,
) -> Result<PowerWatch, String> {
    source.subscribe(Box::new(on_event))
}

/// What a power event changes, on the main thread: Electron only acts on `resume`, by reviving the kept forwards.
pub fn on_power_event<S: Spawner>(
    event: PowerEvent,
    supervisor: &mut Supervisor<S>,
    now: Duration,
) -> bool {
    match event {
        PowerEvent::Resume => {
            supervisor.revive(now);
            true
        }
        PowerEvent::Suspend => false,
    }
}

/// At start: a kept forward whose server is gone is let go (returned, for the memory to forget),
/// one whose port is taken waits for the next start, the others open on their remembered port.
pub fn reopen_kept<S: Spawner>(
    supervisor: &mut Supervisor<S>,
    kept: Vec<Forward>,
    resolve: &dyn Fn(&str) -> Option<Vec<String>>,
    free: &dyn Fn(u16) -> bool,
    now: Duration,
) -> Vec<Forward> {
    let mut released = Vec::new();

    for forward in kept {
        let Some(server) = resolve(&forward.server_id) else {
            released.push(forward);
            continue;
        };

        if free(forward.local_port) {
            let opening = Forward {
                kept: true,
                reconnecting: false,
                ..forward
            };
            let _ = supervisor.open(opening, &server, now);
        }
    }

    released
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    use system::Process;

    use super::*;

    struct Child(Rc<RefCell<Vec<&'static str>>>);

    impl Process for Child {
        fn exited(&mut self) -> bool {
            false
        }

        fn kill(&mut self) {
            self.0.borrow_mut().push("killed");
        }
    }

    struct Spawned(Rc<RefCell<Vec<&'static str>>>);

    impl Spawner for Spawned {
        type Child = Child;

        fn spawn(&self, _: &[String]) -> Result<Child, String> {
            self.0.borrow_mut().push("spawned");
            Ok(Child(Rc::clone(&self.0)))
        }
    }

    fn forward(id: &str, server: &str, port: u16, kept: bool) -> Forward {
        Forward {
            id: id.into(),
            server_id: server.into(),
            local_port: port,
            remote_port: port,
            kept,
            reconnecting: false,
        }
    }

    fn known(server: &str) -> Option<Vec<String>> {
        (server == "srv_1").then(|| vec!["srv".to_owned()])
    }

    type Listener = Box<dyn Fn(PowerEvent) + Send>;

    struct Fake(Arc<Mutex<Option<Listener>>>);

    impl PowerEvents for Fake {
        fn subscribe(
            &self,
            on_event: Box<dyn Fn(PowerEvent) + Send>,
        ) -> Result<PowerWatch, String> {
            self.0.lock().map(|mut held| *held = Some(on_event)).ok();

            Ok(PowerWatch::new(Arc::new(AtomicBool::new(true))))
        }
    }

    #[test]
    fn a_wake_revives_kept_forwards_at_once_and_a_sleep_changes_nothing() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut supervisor = Supervisor::new(Spawned(Rc::clone(&log)));
        supervisor
            .open(forward("f1", "srv_1", 5432, true), &[], Duration::ZERO)
            .expect("open");
        supervisor
            .open(forward("f2", "srv_1", 6379, false), &[], Duration::ZERO)
            .expect("open");

        assert!(!on_power_event(
            PowerEvent::Suspend,
            &mut supervisor,
            Duration::from_secs(10)
        ));
        assert!(on_power_event(
            PowerEvent::Resume,
            &mut supervisor,
            Duration::from_secs(3600)
        ));
        supervisor.tick(Duration::from_secs(3600), &known);

        assert_eq!(
            log.borrow().as_slice(),
            ["spawned", "spawned", "killed", "spawned"]
        );
    }

    #[test]
    fn the_subscription_hands_events_to_the_app() {
        let held = Arc::new(Mutex::new(None));
        let (sent, received) = channel();

        let _watch = subscribe_with(&Fake(Arc::clone(&held)), move |event| {
            let _ = sent.send(event);
        })
        .expect("subscribe");

        if let Ok(guard) = held.lock()
            && let Some(deliver) = guard.as_ref()
        {
            deliver(PowerEvent::Resume);
        }

        assert_eq!(received.try_recv(), Ok(PowerEvent::Resume));
    }

    #[test]
    fn kept_forwards_reopen_at_start_unless_their_server_is_gone_or_port_taken() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut supervisor = Supervisor::new(Spawned(Rc::clone(&log)));

        let released = reopen_kept(
            &mut supervisor,
            vec![
                forward("f1", "srv_1", 5432, true),
                forward("f2", "srv_9", 6379, true),
                forward("f3", "srv_1", 3000, true),
            ],
            &known,
            &|port| port != 3000,
            Duration::ZERO,
        );

        assert_eq!(
            released.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["f2"]
        );
        assert_eq!(
            supervisor
                .forwards()
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            ["f1"]
        );
        assert!(supervisor.forwards()[0].kept);
    }
}
