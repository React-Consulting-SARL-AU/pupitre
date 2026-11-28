use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::forward::{next_retry, ssh_forward_args};

pub trait Process {
    fn exited(&mut self) -> bool;

    fn kill(&mut self);
}

/// Starts `ssh` with the given arguments; the real one is `std::process::Command`, tests use a fake.
pub trait Spawner {
    type Child: Process;

    fn spawn(&self, args: &[String]) -> Result<Self::Child, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forward {
    pub id: String,
    pub server_id: String,
    pub local_port: u16,
    pub remote_port: u16,
    pub kept: bool,
    pub reconnecting: bool,
}

struct Held<C> {
    forward: Forward,
    child: Option<C>,
    failures: u32,
    since: Duration,
    retry_at: Option<Duration>,
}

/// Polled by the app's timer: a kept forward's `ssh` that exits starts again after a growing wait.
pub struct Supervisor<S: Spawner> {
    spawner: S,
    held: BTreeMap<String, Held<S::Child>>,
}

impl<S: Spawner> Supervisor<S> {
    pub fn new(spawner: S) -> Self {
        Self {
            spawner,
            held: BTreeMap::new(),
        }
    }

    pub fn forwards(&self) -> Vec<Forward> {
        self.held
            .values()
            .map(|held| held.forward.clone())
            .collect()
    }

    pub fn open(
        &mut self,
        forward: Forward,
        server: &[String],
        now: Duration,
    ) -> Result<(), String> {
        let child = self.spawner.spawn(&ssh_forward_args(
            forward.local_port,
            forward.remote_port,
            server,
        ))?;

        self.held.insert(
            forward.id.clone(),
            Held {
                forward,
                child: Some(child),
                failures: 0,
                since: now,
                retry_at: None,
            },
        );

        Ok(())
    }

    pub fn close(&mut self, id: &str) -> Option<Forward> {
        let mut held = self.held.remove(id)?;

        if let Some(child) = held.child.as_mut() {
            child.kill();
        }

        Some(held.forward)
    }

    pub fn set_kept(&mut self, id: &str, kept: bool) {
        if let Some(held) = self.held.get_mut(id) {
            held.forward.kept = kept;
        }
    }

    /// `resolve` gives a server's `ssh` arguments, or `None` once the server is gone: its forwards are dropped.
    pub fn tick(&mut self, now: Duration, resolve: &dyn Fn(&str) -> Option<Vec<String>>) -> bool {
        let mut changed = false;
        let mut gone = Vec::new();

        for (id, held) in &mut self.held {
            let exited = held.child.as_mut().is_some_and(Process::exited);

            if exited {
                held.child = None;
                changed = true;

                if !held.forward.kept {
                    gone.push(id.clone());
                    continue;
                }

                let (failures, wait) = next_retry(held.failures, now.saturating_sub(held.since));

                held.failures = failures;
                held.forward.reconnecting = true;
                held.retry_at = Some(now + wait);
            }

            if held.retry_at.is_some_and(|at| at <= now) {
                let Some(server) = resolve(&held.forward.server_id) else {
                    gone.push(id.clone());
                    continue;
                };

                let args =
                    ssh_forward_args(held.forward.local_port, held.forward.remote_port, &server);

                held.child = self.spawner.spawn(&args).ok();
                held.since = now;
                held.retry_at = (held.child.is_none())
                    .then_some(now + next_retry(held.failures, Duration::ZERO).1);
            }
        }

        for id in gone {
            self.held.remove(&id);
            changed = true;
        }

        changed
    }

    /// The tunnel answered on its local port again: the forward stops showing as reconnecting.
    pub fn listening(&mut self, id: &str) {
        if let Some(held) = self.held.get_mut(id) {
            held.forward.reconnecting = false;
        }
    }

    /// For the app's timer, after `tick`: each reconnecting forward whose new `ssh` answers on its port is up again.
    pub fn confirm_listening(&mut self, answers: &dyn Fn(u16) -> bool) -> bool {
        let mut changed = false;

        for held in self.held.values_mut() {
            if held.forward.reconnecting && held.child.is_some() && answers(held.forward.local_port)
            {
                held.forward.reconnecting = false;
                changed = true;
            }
        }

        changed
    }

    /// After a sleep a kept forward's `ssh` may hold a dead connection, or wait up to a minute for its next try.
    pub fn revive(&mut self, now: Duration) {
        for held in self.held.values_mut().filter(|held| held.forward.kept) {
            if let Some(child) = held.child.as_mut() {
                child.kill();
            }

            held.child = None;
            held.failures = 0;
            held.forward.reconnecting = true;
            held.retry_at = Some(now);
        }
    }
}

impl Process for Child {
    fn exited(&mut self) -> bool {
        self.try_wait().map_or(true, |status| status.is_some())
    }

    fn kill(&mut self) {
        let _ = Child::kill(self);
        let _ = self.wait();
    }
}

/// Runs the `ssh` found at `program` with no terminal and no output kept.
pub struct CommandSpawner {
    pub program: PathBuf,
}

impl Spawner for CommandSpawner {
    type Child = Child;

    fn spawn(&self, args: &[String]) -> Result<Child, String> {
        Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_spawned_process_is_seen_exiting() {
        let spawner = CommandSpawner {
            program: PathBuf::from("/usr/bin/true"),
        };
        let mut child = spawner.spawn(&["-N".to_owned()]).expect("spawn");

        let _ = child.wait();

        assert!(Process::exited(&mut child));
        Process::kill(&mut child);
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let spawner = CommandSpawner {
            program: PathBuf::from("/nonexistent/ssh"),
        };

        assert!(spawner.spawn(&[]).is_err());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[derive(Default)]
    struct World {
        spawned: Vec<Vec<String>>,
        alive: Vec<bool>,
        killed: Vec<usize>,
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
            let mut world = self.world.borrow_mut();
            world.alive[self.index] = false;
            world.killed.push(self.index);
        }
    }

    struct Fake(Rc<RefCell<World>>);

    impl Spawner for Fake {
        type Child = Child;

        fn spawn(&self, args: &[String]) -> Result<Child, String> {
            let mut world = self.0.borrow_mut();
            world.spawned.push(args.to_vec());
            world.alive.push(true);

            Ok(Child {
                index: world.alive.len() - 1,
                world: Rc::clone(&self.0),
            })
        }
    }

    fn forward(kept: bool) -> Forward {
        Forward {
            id: "f1".into(),
            server_id: "srv_1".into(),
            local_port: 5432,
            remote_port: 5432,
            kept,
            reconnecting: false,
        }
    }

    fn server(_: &str) -> Option<Vec<String>> {
        Some(vec!["srv".to_owned()])
    }

    fn setup(kept: bool) -> (Supervisor<Fake>, Rc<RefCell<World>>) {
        let world = Rc::new(RefCell::new(World::default()));
        let mut supervisor = Supervisor::new(Fake(Rc::clone(&world)));

        supervisor
            .open(forward(kept), &["srv".to_owned()], Duration::ZERO)
            .expect("open");

        (supervisor, world)
    }

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn a_forward_that_is_not_kept_goes_when_ssh_exits() {
        let (mut supervisor, world) = setup(false);

        world.borrow_mut().alive[0] = false;

        assert!(supervisor.tick(secs(1), &server));
        assert!(supervisor.forwards().is_empty());
    }

    #[test]
    fn a_kept_forward_reconnects_after_a_growing_wait() {
        let (mut supervisor, world) = setup(true);

        world.borrow_mut().alive[0] = false;
        supervisor.tick(secs(1), &server);

        assert!(supervisor.forwards()[0].reconnecting);
        assert_eq!(world.borrow().spawned.len(), 1);

        supervisor.tick(secs(2), &server);
        assert_eq!(world.borrow().spawned.len(), 1);

        supervisor.tick(secs(3), &server);
        assert_eq!(world.borrow().spawned.len(), 2);

        world.borrow_mut().alive[1] = false;
        supervisor.tick(secs(4), &server);
        supervisor.tick(secs(7), &server);
        assert_eq!(world.borrow().spawned.len(), 2);

        supervisor.tick(secs(8), &server);
        assert_eq!(world.borrow().spawned.len(), 3);

        supervisor.listening("f1");
        assert!(!supervisor.forwards()[0].reconnecting);
    }

    #[test]
    fn a_forward_whose_server_is_gone_is_dropped() {
        let (mut supervisor, world) = setup(true);

        world.borrow_mut().alive[0] = false;
        supervisor.tick(secs(1), &server);
        supervisor.tick(secs(10), &|_| None);

        assert!(supervisor.forwards().is_empty());
    }

    #[test]
    fn revive_restarts_kept_forwards_at_once() {
        let (mut supervisor, world) = setup(true);

        supervisor.revive(secs(100));
        supervisor.tick(secs(100), &server);

        assert_eq!(world.borrow().killed, [0]);
        assert_eq!(world.borrow().spawned.len(), 2);
        assert_eq!(
            world.borrow().spawned[1].last().map(String::as_str),
            Some("srv")
        );
    }

    #[test]
    fn a_revived_forward_is_up_once_its_port_answers() {
        let (mut supervisor, _world) = setup(true);

        supervisor.revive(secs(100));
        supervisor.tick(secs(100), &server);

        assert!(!supervisor.confirm_listening(&|_| false));
        assert!(supervisor.forwards()[0].reconnecting);
        assert!(supervisor.confirm_listening(&|port| port == 5432));
        assert!(!supervisor.forwards()[0].reconnecting);
    }

    #[test]
    fn close_kills_ssh_and_forgets_the_forward() {
        let (mut supervisor, world) = setup(true);

        assert_eq!(supervisor.close("f1").map(|f| f.id), Some("f1".to_owned()));
        assert_eq!(world.borrow().killed, [0]);
        assert!(!supervisor.tick(secs(5), &server));
    }
}
