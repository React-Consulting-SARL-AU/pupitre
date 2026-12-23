use std::io::{self, Write};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use i18n::t;
use modules::{Context, Outcome, Result};
use regex::Regex;
use runtime::{home_path, shell};
use sys::{Command, Created, file};
use time::macros::format_description;

use crate::stream::Writer;

const HOME: &str = shell::HOME;
const DUMPS_FOLDER: &str = "dumps";
pub const DIR: &str = home_path!("/dumps");
pub const OWNER: &str = shell::USER;
const MARKER_DIR: &str = "/var/lib/pupitre/dumps";
const TEMP_PREFIX: &str = ".pupitre-import-";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub database: String,
    pub gzip: bool,
}

pub type Loader<'a> = Box<dyn Fn(&File) -> Result<()> + 'a>;

pub struct Options<'a> {
    pub patterns: Vec<String>,
    pub native_gzip: bool,
    /// A database's name, or a file's when into says which database it feeds.
    pub only: String,
    /// Two engines may export under one name in the same minute: only the whole file name tells them apart.
    pub into: String,
    pub force: bool,
    pub load: Loader<'a>,
}

static NAMED_DUMP: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:fulldump|dump)_([A-Za-z0-9_]+)_[0-9]+\."));

static UNSAFE_IN_STEP: LazyLock<Regex> = LazyLock::new(|| regex(r"[^a-z0-9]+"));

/// Never a leading dash, which mysql, pg_dump and mongodump would read as an option.
static SAFE_NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"^[A-Za-z0-9_][A-Za-z0-9_-]{0,63}$"));

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("{pattern}: {error}"))
}

pub fn safe_name(name: &str) -> bool {
    SAFE_NAME.is_match(name)
}

/// Root streams into a file it creates for dev: a dump tool given a path would follow a link dev planted in ~/dumps.
pub fn write(ctx: &Context, name: &str, suffix: &str, dump: impl FnOnce(Writer) -> Result<()>) -> Result<(String, i64)> {
    ctx.sys().mkdir_in(HOME, DUMPS_FOLDER, OWNER)?;

    let stamp = ctx.now().format(format_description!("[year][month][day]-[hour][minute]"))?;
    let rel = format!("{DUMPS_FOLDER}/{name}_{stamp}{suffix}");

    let out = Closing::new(ctx.sys().create_in_file(HOME, &rel, OWNER)?);

    let dumped = dump(Box::new(out.clone()));
    let closed = out.close();

    if let Err(error) = dumped.and(closed.map_err(Into::into)) {
        let _ = ctx.sys().remove_in(HOME, &rel, false);

        return Err(error);
    }

    let written = ctx.sys().stat_in(HOME, &rel)?;
    let path = format!("{HOME}/{rel}");

    set_aside(ctx, &path, name);

    Ok((path, written.size_bytes))
}

/// A dump written here is no dropped one: the next configure would bring back the database it was taken from.
fn set_aside(ctx: &Context, path: &str, database: &str) {
    let marked = ctx.sys().mkdir_all(MARKER_DIR, 0o755).map_err(modules::Error::from).and_then(|()| {
        file::write_atomic(ctx, &marker(path), format!("{database}\n").as_bytes(), 0o644)?;

        Ok(())
    });

    if let Err(error) = marked {
        ctx.log(&format!("{path} may be imported again by the next configuration: {error}"));
    }
}

/// The file outlives the command that streamed into it, so its Close is still reported, as Go's is.
#[derive(Clone)]
struct Closing(Arc<Mutex<Option<Box<dyn Created>>>>);

impl Closing {
    fn new(out: Box<dyn Created>) -> Closing {
        Closing(Arc::new(Mutex::new(Some(out))))
    }

    fn close(&self) -> io::Result<()> {
        match self.inner().take() {
            Some(out) => out.close(),
            None => Ok(()),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Option<Box<dyn Created>>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Write for Closing {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        match self.inner().as_mut() {
            Some(out) => out.write(chunk),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.inner().as_mut() {
            Some(out) => out.flush(),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }
}

/// Steps are named after the database, not the file, so the report never names a secret.
pub fn import(ctx: &Context, options: &Options) -> Result<Vec<String>> {
    let pending = waiting(ctx, options);
    if pending.is_empty() {
        ctx.step("import-dumps", || Ok(Outcome::Skipped))?;

        return Ok(Vec::new());
    }

    ctx.sys().mkdir_all(MARKER_DIR, 0o755)?;

    let imported = pending.into_iter().filter(|dump| load(ctx, dump, options)).map(|dump| dump.database).collect();

    Ok(imported)
}

fn load(ctx: &Context, dump: &File, options: &Options) -> bool {
    let mut done = false;

    let stepped = ctx.step(&format!("import-{}", step(&dump.database)), || {
        let (ready, temporary) = prepare(ctx, dump, options.native_gzip)?;

        let loaded = (options.load)(&ready);
        if let Some(rel) = temporary {
            let _ = ctx.sys().remove_in(HOME, &rel, false);
        }
        loaded?;

        done = true;
        mark(ctx, dump)?;

        Ok(Outcome::Done)
    });

    stepped.is_ok() && done
}

/// Decompressing to a private copy keeps every command an argv, refuses planted links, and spares the client's own x.sql.
fn prepare(ctx: &Context, dump: &File, native: bool) -> Result<(File, Option<String>)> {
    if !dump.gzip || native {
        return Ok((dump.clone(), None));
    }

    let name = base(&dump.path);
    let rel = format!("{DUMPS_FOLDER}/{TEMP_PREFIX}{}", name.strip_suffix(".gz").unwrap_or(name));

    let out = Closing::new(ctx.sys().create_in_file(HOME, &rel, "")?);

    let decompressed = sys::exec(
        ctx,
        Command {
            argv: ["gzip", "--decompress", "--stdout"].map(String::from).to_vec(),
            stdin_path: dump.path.clone(),
            output: Some(Box::new(out.clone())),
            ..Command::default()
        },
    )
    .map_err(modules::Error::from);
    let closed = out.close();

    if let Err(error) = decompressed.and(closed.map_err(Into::into)) {
        let _ = ctx.sys().remove_in(HOME, &rel, false);

        return Err(error);
    }

    let ready = File { path: format!("{HOME}/{rel}"), gzip: false, ..dump.clone() };

    Ok((ready, Some(rel)))
}

fn mark(ctx: &Context, dump: &File) -> Result<()> {
    file::write_atomic(ctx, &marker(&dump.path), format!("{}\n", dump.database).as_bytes(), 0o644)?;

    Ok(())
}

fn waiting(ctx: &Context, options: &Options) -> Vec<File> {
    discover(ctx, &options.patterns)
        .into_iter()
        .filter(|dump| options.only.is_empty() || options.only == if options.into.is_empty() { &dump.database } else { base(&dump.path) })
        .filter(|dump| options.force || !file::exists(ctx, &marker(&dump.path)))
        .map(|dump| if options.into.is_empty() { dump } else { File { database: options.into.clone(), ..dump } })
        .collect()
}

fn discover(ctx: &Context, patterns: &[String]) -> Vec<File> {
    if !file::exists(ctx, DIR) {
        return Vec::new();
    }

    let out = match sys::exec(ctx, Command::new(&find(patterns))) {
        Ok(out) => out,
        Err(error) => {
            ctx.warn(&t!("warn.dumps.dir.unreadable", DIR, error.to_string()));

            return Vec::new();
        }
    };

    let mut found = Vec::new();

    // A file name may hold a newline, never a NUL: only a -print0 listing cannot be split in the wrong place.
    for listed in out.stdout.split('\0').filter(|listed| !listed.is_empty()) {
        let name = database(base(listed));
        if !SAFE_NAME.is_match(&name) {
            ctx.warn(&t!("warn.dumps.name.refused", gocompat::fmt::quote(base(listed))));

            continue;
        }

        found.push(File { path: listed.to_string(), database: name, gzip: listed.ends_with(".gz") });
    }

    found.sort_by(|a, b| a.path.cmp(&b.path));

    found
}

fn find(patterns: &[String]) -> Vec<String> {
    let mut argv: Vec<String> = ["find", DIR, "-maxdepth", "1", "-type", "f", "("].map(String::from).to_vec();

    for (index, pattern) in patterns.iter().enumerate() {
        if index > 0 {
            argv.push("-o".to_string());
        }
        argv.extend(["-name".to_string(), pattern.clone()]);
    }

    argv.extend([")".to_string(), "-print0".to_string()]);

    argv
}

fn marker(dump_path: &str) -> String {
    format!("{MARKER_DIR}/{}.done", base(dump_path))
}

/// "fulldump_shop_20260101.sql" feeds shop, "intranet.sql" feeds intranet.
fn database(name: &str) -> String {
    if let Some(found) = NAMED_DUMP.captures(name) {
        return found[1].to_string();
    }

    name.split('.').next().unwrap_or_default().to_string()
}

fn step(name: &str) -> String {
    UNSAFE_IN_STEP.replace_all(&name.to_lowercase(), "-").trim_matches('-').to_string()
}

/// Go's path.Base on the slash-separated paths find prints.
fn base(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "." } else { "/" };
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

#[cfg(test)]
mod tests;
