use std::path::PathBuf;
use std::time::Duration;

use system::{CommandSpawner, Process, Spawner, borrowed_port, port_bindable, port_listening};

const ANSWER_WITHIN: Duration = Duration::from_millis(80);

/// What a forward asks of this computer's ports; tests answer without binding anything.
pub trait Probe {
    fn free(&self, port: u16) -> bool;

    /// A port the system hands out, given back at once for `ssh` to take.
    fn borrow(&self) -> Option<u16>;

    /// `ssh -L` listens only once it authenticated: until then a forward is not reachable.
    fn answers(&self, port: u16) -> bool;
}

pub struct SystemPorts;

impl Probe for SystemPorts {
    fn free(&self, port: u16) -> bool {
        port_bindable(port)
    }

    fn borrow(&self) -> Option<u16> {
        borrowed_port()
    }

    fn answers(&self, port: u16) -> bool {
        port_listening(port, ANSWER_WITHIN)
    }
}

pub struct Child(Box<dyn Process>);

impl Process for Child {
    fn exited(&mut self) -> bool {
        self.0.exited()
    }

    fn kill(&mut self) {
        self.0.kill();
    }
}

type Start = dyn Fn(&[String]) -> Result<Box<dyn Process>, String>;

/// The `ssh` behind each forward: the system's, or one the demo and the tests hold in memory.
pub struct Spawn(Box<Start>);

impl Spawn {
    pub fn ssh(program: PathBuf) -> Self {
        let spawner = CommandSpawner { program };

        Self(Box::new(move |args| {
            spawner
                .spawn(args)
                .map(|child| Box::new(child) as Box<dyn Process>)
        }))
    }

    pub fn with(start: impl Fn(&[String]) -> Result<Box<dyn Process>, String> + 'static) -> Self {
        Self(Box::new(start))
    }
}

impl Spawner for Spawn {
    type Child = Child;

    fn spawn(&self, args: &[String]) -> Result<Child, String> {
        (self.0)(args).map(Child)
    }
}

/// The demo's forwards: nothing leaves the machine, and nothing ever drops.
pub struct Steady;

impl Process for Steady {
    fn exited(&mut self) -> bool {
        false
    }

    fn kill(&mut self) {}
}
