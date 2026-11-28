use std::collections::BTreeSet;
use std::sync::Mutex;

use super::FakeSys;
use crate::{Context, Result, Sys};

/// The smallest Context over a FakeSys: what it logged is kept, and each once key runs until it succeeds.
pub struct SysContext {
    fake: FakeSys,
    done: Mutex<BTreeSet<String>>,
    lines: Mutex<Vec<String>>,
}

impl SysContext {
    pub fn new(fake: &FakeSys) -> SysContext {
        SysContext { fake: fake.clone(), done: Mutex::default(), lines: Mutex::default() }
    }

    pub fn output(&self) -> Vec<String> {
        self.lines.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}

impl Context for SysContext {
    fn sys(&self) -> &dyn Sys {
        &self.fake
    }

    fn log(&self, line: &str) {
        self.lines.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(line.to_string());
    }

    fn once(&self, key: &str, body: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        if self.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(key) {
            return Ok(());
        }

        body()?;
        self.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.to_string());

        Ok(())
    }
}
