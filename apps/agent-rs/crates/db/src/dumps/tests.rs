use std::io::{self, Write};
use std::sync::Mutex;

use contract::StepStatus;
use modtest::{FakeSys, Options as ContextOptions, new_context};
use modules::{Context, Result};

use super::{Closing, DIR, File, Loader, MARKER_DIR, Options, database, import, safe_name, write};

fn context(fake: &FakeSys) -> Context {
    new_context(fake, ContextOptions { module: "db.mysql".to_string(), ..ContextOptions::default() })
}

fn with_dumps(paths: &[String]) -> (FakeSys, Context) {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.dirs.insert(DIR.to_string());
        state.replies.insert("find".to_string(), format!("{}\0", paths.join("\0")));
    }

    let ctx = context(&fake);

    (fake, ctx)
}

fn dump(name: &str) -> String {
    format!("{DIR}/{name}")
}

fn loaded(into: &Mutex<Vec<String>>) -> Loader<'_> {
    Box::new(move |dump: &File| {
        into.lock().unwrap().push(format!("{} ← {}", dump.database, dump.path));

        Ok(())
    })
}

fn options<'a>(pattern: &str, load: Loader<'a>) -> Options<'a> {
    Options { patterns: vec![pattern.to_string()], native_gzip: false, only: String::new(), into: String::new(), force: false, load }
}

fn steps(ctx: &Context) -> String {
    ctx.events()
        .iter()
        .filter(|event| event.status != StepStatus::Start)
        .map(|event| format!("{}:{}", event.step, format!("{:?}", event.status).to_lowercase()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn marked(fake: &FakeSys, name: &str) -> bool {
    fake.lock().files.contains_key(&format!("{MARKER_DIR}/{name}.done"))
}

#[test]
fn import_names_one_step_per_dump() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("fulldump_shop_20260101.sql"), dump("intranet.sql")]);

    let imported = import(&ctx, &options("*.sql", loaded(&seen))).unwrap();

    assert_eq!(imported, ["shop", "intranet"]);
    assert_eq!(seen.lock().unwrap().join(" · "), format!("shop ← {DIR}/fulldump_shop_20260101.sql · intranet ← {DIR}/intranet.sql"));
    assert_eq!(steps(&ctx), "import-shop:ok import-intranet:ok", "the report must name each imported database");
    assert!(marked(&fake, "fulldump_shop_20260101.sql") && marked(&fake, "intranet.sql"), "markers missing");
}

#[test]
fn import_skips_without_dumps_directory() {
    let fake = FakeSys::new();
    let ctx = context(&fake);
    let seen = Mutex::new(Vec::new());

    import(&ctx, &options("*.sql", loaded(&seen))).unwrap();

    assert_eq!(steps(&ctx), "import-dumps:skip");
    assert!(seen.lock().unwrap().is_empty() && fake.lock().mutations.is_empty(), "nothing must be touched");
}

#[test]
fn imported_dump_is_never_replayed() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("shop.sql")]);
    fake.lock().files.insert(format!("{MARKER_DIR}/shop.sql.done"), b"shop\n".to_vec());

    let imported = import(&ctx, &options("*.sql", loaded(&seen))).unwrap();

    assert!(imported.is_empty() && seen.lock().unwrap().is_empty(), "an imported dump must not be replayed");
    assert_eq!(steps(&ctx), "import-dumps:skip");
}

#[test]
fn forced_import_ignores_the_markers_of_one_database() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("shop.sql"), dump("intranet.sql")]);
    fake.lock().files.insert(format!("{MARKER_DIR}/shop.sql.done"), b"shop\n".to_vec());
    fake.lock().files.insert(format!("{MARKER_DIR}/intranet.sql.done"), b"intranet\n".to_vec());

    let forced = Options { only: "shop".to_string(), force: true, ..options("*.sql", loaded(&seen)) };

    assert_eq!(import(&ctx, &forced).unwrap(), ["shop"], "only the named database must be imported again");
}

#[test]
fn a_failed_import_is_reported_and_lets_the_next_one_through() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("shop.sql"), dump("intranet.sql")]);
    let fallback = loaded(&seen);

    let failing: Loader = Box::new(|dump: &File| -> Result<()> {
        if dump.database == "shop" {
            return Err("ERROR 1064 (42000) at line 12".into());
        }

        fallback(dump)
    });

    let imported = import(&ctx, &options("*.sql", failing)).unwrap();

    assert_eq!(imported, ["intranet"]);
    assert!(!marked(&fake, "shop.sql"), "a failed import must stay replayable");
    assert_eq!(steps(&ctx), "import-intranet:ok import-shop:fail", "the report must carry the failed import");

    let journal = ctx.output().join("\n");
    assert!(
        journal.contains("1064") && journal.contains("sudo pupitred install --only=db.mysql"),
        "the failure must name its replay command:\n{journal}"
    );
}

#[test]
fn gzipped_dump_is_decompressed_under_its_own_name_then_removed() {
    let seen = Mutex::new(Vec::new());
    let decompressed = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("dump_shop_20260101.sql.gz")]);
    fake.lock().files.insert(dump("dump_shop_20260101.sql.gz"), b"gz".to_vec());
    fake.lock().files.insert(dump("dump_shop_20260101.sql"), b"-- the client's own plain dump\n".to_vec());

    let fallback = loaded(&seen);
    let load: Loader = Box::new(|ready: &File| {
        *decompressed.lock().unwrap() = fake.lock().files.get(&ready.path).cloned().unwrap_or_default();

        fallback(ready)
    });

    import(&ctx, &options("*.sql.gz", load)).unwrap();

    let copied = dump(".pupitre-import-dump_shop_20260101.sql");
    assert_eq!(seen.lock().unwrap().join(""), format!("shop ← {copied}"), "the loader must receive the decompressed copy");
    assert_eq!(*decompressed.lock().unwrap(), b"gz");

    let state = fake.lock();
    assert!(
        state.calls.iter().any(|call| call.argv[0] == "gzip" && call.stdin_path == dump("dump_shop_20260101.sql.gz")),
        "gzip must read the archive on a standard input root opened: {:?}",
        state.commands()
    );
    assert!(!state.files.contains_key(&copied), "the decompressed copy must be removed once imported");
    assert_eq!(
        state.files[&dump("dump_shop_20260101.sql")],
        b"-- the client's own plain dump\n",
        "the client's plain dump must stay as it was"
    );
    assert!(state.files.contains_key(&dump("dump_shop_20260101.sql.gz")), "the original archive stays where the client put it");
}

/// find lists regular files only, but dev can swap one for a link before root opens it.
#[test]
fn a_compressed_dump_linked_out_of_the_home_is_never_read() {
    let seen = Mutex::new(Vec::new());
    let archive = dump("dump_shop_20260101.sql.gz");
    let (fake, ctx) = with_dumps(std::slice::from_ref(&archive));
    fake.lock().files.insert("/etc/shadow".to_string(), b"root:$6$secret".to_vec());
    fake.lock().links.insert(archive, "/etc/shadow".to_string());

    let imported = import(&ctx, &options("*.sql.gz", loaded(&seen))).unwrap();

    assert!(imported.is_empty() && seen.lock().unwrap().is_empty(), "a link must never reach the loader");

    for (path, content) in &fake.lock().files {
        assert!(
            !(path.starts_with(&format!("{DIR}/")) && String::from_utf8_lossy(content).contains("secret")),
            "root copied the link's target into {path}"
        );
    }

    assert!(!marked(&fake, "dump_shop_20260101.sql.gz"), "a refused dump stays replayable");
}

#[test]
fn engine_that_reads_gzip_itself_keeps_the_archive() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("shop.archive.gz")]);

    import(&ctx, &Options { native_gzip: true, ..options("*.archive.gz", loaded(&seen)) }).unwrap();

    assert_eq!(seen.lock().unwrap().join(""), format!("shop ← {DIR}/shop.archive.gz"));

    for call in fake.lock().commands() {
        assert!(!call.starts_with("gzip"), "no decompression is needed: {call}");
    }
}

#[test]
fn a_dump_whose_name_is_not_usable_is_left_alone() {
    let seen = Mutex::new(Vec::new());
    let (fake, ctx) = with_dumps(&[dump("ma base; DROP.sql"), dump("intranet.sql")]);

    assert_eq!(import(&ctx, &options("*.sql", loaded(&seen))).unwrap(), ["intranet"]);
    assert!(!marked(&fake, "ma base; DROP.sql"), "nothing was imported from it, nothing marks it as done");

    let journal = ctx.output().join("\n");
    assert!(journal.contains("was skipped"), "the client must be told:\n{journal}");
}

#[test]
fn a_name_a_tool_would_read_as_an_option_is_left_alone() {
    let seen = Mutex::new(Vec::new());
    let (_fake, ctx) = with_dumps(&[dump("--init-command=x.sql"), dump("-p.sql"), dump("intranet.sql")]);

    assert_eq!(import(&ctx, &options("*.sql", loaded(&seen))).unwrap(), ["intranet"]);
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(
        !safe_name("-p") && !safe_name("--databases") && safe_name("_shop-2"),
        "a leading dash is an option to mysql, pg_dump and mongodump"
    );
}

#[test]
fn a_file_name_holding_a_newline_is_one_file() {
    let seen = Mutex::new(Vec::new());
    let (_fake, ctx) = with_dumps(&[dump("shop\nother.sql"), dump("intranet.sql")]);

    assert_eq!(
        import(&ctx, &options("*.sql", loaded(&seen))).unwrap(),
        ["intranet"],
        "a name split on its newline would load a file that is not there"
    );
}

#[test]
fn database_name_comes_from_the_file_name() {
    for (name, want) in [
        ("fulldump_shop_20260101.sql", "shop"),
        ("dump_intranet_1735689600.sql", "intranet"),
        ("dump_intranet_1735689600.sql.gz", "intranet"),
        ("shop.sql", "shop"),
        ("shop.archive.gz", "shop"),
        ("Shop-Prod.sql", "Shop-Prod"),
    ] {
        assert_eq!(database(name), want, "database({name:?})");
    }
}

fn dumping(content: &'static str) -> impl FnOnce(Box<dyn Write + Send>) -> Result<()> {
    move |mut out| {
        out.write_all(content.as_bytes())?;

        Ok(())
    }
}

#[test]
fn write_streams_the_dump_into_a_file_of_devs() {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/cron.d/backup".to_string(), b"root job".to_vec());
    let ctx = context(&fake);
    let path = dump("shop_20260904-1200.sql");
    fake.lock().links.insert(path.clone(), "/etc/cron.d/backup".to_string());

    let (written, size) = write(&ctx, "shop", ".sql", dumping("CREATE TABLE t;\n")).unwrap();

    assert_eq!((written.as_str(), size), (path.as_str(), "CREATE TABLE t;\n".len() as i64));

    let state = fake.lock();
    assert_eq!(state.files[&path], b"CREATE TABLE t;\n");
    assert_eq!(state.files["/etc/cron.d/backup"], b"root job", "the link's target is left alone");
    assert_eq!(
        (state.owners[&path].as_str(), state.owners[DIR].as_str()),
        ("dev:dev", "dev:dev"),
        "~/dumps and the dump must belong to dev"
    );
}

#[test]
fn write_refuses_a_dumps_folder_that_leads_out_of_the_home() {
    let fake = FakeSys::new();
    fake.lock().links.insert(DIR.to_string(), "/etc/cron.d".to_string());
    let ctx = context(&fake);

    write(&ctx, "shop", ".sql", dumping("* * * * * root sh")).expect_err("~/dumps leading out of the home must be refused");

    for path in fake.lock().files.keys() {
        assert!(!path.starts_with("/etc/"), "nothing may land out of the home: {path}");
    }
}

#[test]
fn a_failed_dump_leaves_no_half_file_behind() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    let failing = |mut out: Box<dyn Write + Send>| -> Result<()> {
        out.write_all(b"CREATE TA")?;

        Err(io::Error::from(io::ErrorKind::UnexpectedEof).into())
    };

    write(&ctx, "shop", ".sql", failing).expect_err("the failure must be said");

    assert!(!fake.lock().files.contains_key(&dump("shop_20260904-1200.sql")), "half a dump must not be left to be imported later");
}

struct RefusedClose;

impl Write for RefusedClose {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl sys::Created for RefusedClose {
    fn sync_all(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn close(self: Box<Self>) -> io::Result<()> {
        Err(io::Error::other("close /home/dev/dumps/shop.sql: no space left on device"))
    }
}

#[test]
fn a_file_that_refuses_its_last_bytes_is_a_failed_dump() {
    let out = Closing::new(Box::new(RefusedClose));

    let mut streamed = out.clone();
    streamed.write_all(b"CREATE TABLE t;\n").unwrap();
    drop(streamed);

    assert!(out.close().is_err(), "a close the file refuses is said, as Go's out.Close() says it");
    assert!(out.clone().write_all(b"late").is_err(), "a closed dump takes no more bytes");
}

#[test]
fn an_export_is_never_taken_for_a_dropped_dump() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    let (path, _) = write(&ctx, "shop", ".sql", |mut out| {
        out.write_all(b"CREATE TABLE t (id int);")?;

        Ok(())
    })
    .unwrap();

    assert!(marked(&fake, path.rsplit('/').next().unwrap_or_default()), "the next configuration would bring the database back");
}

#[test]
fn a_named_dump_is_loaded_into_the_database_asked() {
    let seen = Mutex::new(Vec::new());
    let (_, ctx) = with_dumps(&[dump("shop_20260101-1200.dump"), dump("shop_20260101-1200.sql"), dump("shop.sql")]);

    let restored = Options { only: "shop_20260101-1200.sql".into(), into: "shop".into(), force: true, ..options("*.sql", loaded(&seen)) };

    assert_eq!(import(&ctx, &restored).unwrap(), ["shop"]);
    assert_eq!(*seen.lock().unwrap(), [format!("shop ← {DIR}/shop_20260101-1200.sql")]);
}
