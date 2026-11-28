use crate::{Command, Context, Error, Result, curl_text, exec};

const OPTIONS: [&str; 4] = ["-o", "DPkg::Lock::Timeout=600", "-o", "Dpkg::Use-Pty=0"];

const ENVIRONMENT: &str = "DEBIAN_FRONTEND=noninteractive";

const UPDATE_ONCE: &str = "apt-update";

const TAILSCALE_FINGERPRINT: &str = "2596A99EAAB33821893C0A79458CA832957F5868";

/// TLS only proves who served a key: one outside its vendor's pinned primaries, or from an unpinned URL, is refused.
pub const PINS: &[(&str, &[&str])] = &[
    ("https://download.docker.com/linux/ubuntu/gpg", &["9DC858229FC7DD38854AE2D88D81803C0EBFCD88"]),
    ("https://dl.cloudsmith.io/public/caddy/stable/gpg.key", &["65760C51EDEA2017CEA2CA15155B6D79CA56EA34"]),
    (
        "https://pkg.cloudflare.com/cloudflare-main.gpg",
        &["CC94B39C77AE7342A68B89628A682D308D4E5E73", "FBA8C0EE63617C5EED695C43254B391D8CACCBF8"],
    ),
    ("https://pkgs.tailscale.com/stable/ubuntu/jammy.noarmor.gpg", &[TAILSCALE_FINGERPRINT]),
    ("https://pkgs.tailscale.com/stable/ubuntu/noble.noarmor.gpg", &[TAILSCALE_FINGERPRINT]),
    ("https://www.postgresql.org/media/keys/ACCC4CF8.asc", &["B97B0AFCAA1A47F044F244A07FCC7D46ACCC4CF8"]),
    ("https://www.mongodb.org/static/pgp/server-7.0.asc", &["E58830201F7DD82CD808AA84160D26BB1785BA38"]),
    ("https://www.mongodb.org/static/pgp/server-8.0.asc", &["4B0752C1BCA238C0B4EE14DC41DE058A4E7DCA05"]),
    (
        "https://dl.google.com/linux/linux_signing_key.pub",
        &["EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796", "4CCA1EAF950CEE4AB83976DCA040830F7FAC5991"],
    ),
    ("https://downloads.1password.com/linux/keys/1password.asc", &["3FEF9748469ADBE15DA7CA80AC2D62742012EA22"]),
    (
        "https://cli.github.com/packages/githubcli-archive-keyring.gpg",
        &["2C6106201985B60E6C7AC87323F3D4EA75716059", "7F38BBB59D064DBCB3D84D725612B36462313325"],
    ),
];

/// The primaries pinned for a key's URL, empty for one no vendor publishes here.
pub fn pinned(url: &str) -> &'static [&'static str] {
    PINS.iter().find(|(known, _)| *known == url).map(|(_, fingerprints)| *fingerprints).unwrap_or_default()
}

pub fn installed(ctx: &dyn Context, pkg: &str) -> bool {
    matches!(ctx.sys().run(Command::new(&["dpkg-query", "-W", "-f=${Status}", pkg])), Ok(out) if out.stdout.contains("install ok installed"))
}

pub fn missing<S: AsRef<str>>(ctx: &dyn Context, pkgs: &[S]) -> Vec<String> {
    pkgs.iter().map(AsRef::as_ref).filter(|pkg| !installed(ctx, pkg)).map(str::to_string).collect()
}

pub fn version(ctx: &dyn Context, pkg: &str) -> Result<String> {
    let out = ctx.sys().run(Command::new(&["dpkg-query", "-W", "-f=${Version}", pkg]))?;

    Ok(out.stdout.trim().to_string())
}

pub fn update(ctx: &dyn Context) -> Result<()> {
    ctx.once(UPDATE_ONCE, &mut || refresh(ctx))
}

/// Unlike update, runs every time: a module that just added a repository must read the lists again.
pub fn refresh(ctx: &dyn Context) -> Result<()> {
    exec(ctx, command("update", &["-qq"])).map(|_| ())
}

/// A list apt cannot read fails every later update on the machine, so the added repository is taken back out.
pub fn refresh_added<S: AsRef<str>>(ctx: &dyn Context, source: &str, keyrings: &[S]) -> Result<()> {
    let Err(err) = refresh(ctx) else {
        return Ok(());
    };

    for path in std::iter::once(source).chain(keyrings.iter().map(AsRef::as_ref)) {
        if let Err(removal) = ctx.sys().remove(path)
            && !removal.is_not_exist()
        {
            return Err(Error::message(format!("{err}\n{removal}")));
        }
    }

    Err(Error::message(format!("{err}\n{}", i18n::t!("apt.repository.dropped", source))))
}

pub fn install<S: AsRef<str>>(ctx: &dyn Context, pkgs: &[S]) -> Result<()> {
    update(ctx)?;

    exec(ctx, command("install", &with_quiet(pkgs))).map(|_| ())
}

pub fn fix(ctx: &dyn Context) -> Result<()> {
    exec(ctx, Command::new(&["dpkg", "--configure", "-a"]))?;

    exec(ctx, command("install", &["-f", "-y", "-qq"])).map(|_| ())
}

pub fn remove<S: AsRef<str>>(ctx: &dyn Context, pkgs: &[S]) -> Result<()> {
    exec(ctx, command("remove", &with_quiet(pkgs))).map(|_| ())
}

pub fn upgrade(ctx: &dyn Context, pkg: &str) -> Result<bool> {
    let before = version(ctx, pkg)?;

    update(ctx)?;
    exec(ctx, command("install", &["--only-upgrade", "-y", "-qq", pkg]))?;

    let after = version(ctx, pkg)?;

    Ok(after != before)
}

fn with_quiet<S: AsRef<str>>(pkgs: &[S]) -> Vec<&str> {
    ["-y", "-qq"].into_iter().chain(pkgs.iter().map(AsRef::as_ref)).collect()
}

fn command(action: &str, args: &[&str]) -> Command {
    let argv: Vec<&str> = std::iter::once("apt-get").chain(OPTIONS).chain(std::iter::once(action)).chain(args.iter().copied()).collect();

    Command { env: vec![ENVIRONMENT.to_string()], ..Command::new(&argv) }
}

pub fn download_key(ctx: &dyn Context, url: &str, path: &str) -> Result<()> {
    let pins = pinned(url);
    if pins.is_empty() {
        return Err(Error::message(i18n::t!("apt.key.unpinned", url)));
    }

    exec(ctx, Command::new(&curl_text(&["-o", path, url])))?;

    if let Err(err) = verify_key(ctx, path, pins) {
        let _ = ctx.sys().remove(path);

        return Err(Error::message(i18n::t!("apt.key.refused", url, err.to_string())));
    }

    Ok(())
}

fn verify_key(ctx: &dyn Context, path: &str, pins: &[&str]) -> Result<()> {
    let out = exec(ctx, Command::new(&["gpg", "--batch", "--with-colons", "--show-keys", path]))?;

    let held = primary_fingerprints(&out.stdout);
    if held.is_empty() {
        return Err(Error::message(i18n::t!("apt.key.empty")));
    }

    match held.into_iter().find(|fingerprint| !pins.contains(&fingerprint.as_str())) {
        Some(stranger) => Err(Error::message(i18n::t!("apt.key.unexpected", stranger))),
        None => Ok(()),
    }
}

/// In gpg --with-colons, an fpr record belongs to the pub or sub just above it; only a pub's is a primary key.
pub fn primary_fingerprints(listing: &str) -> Vec<String> {
    let mut fingerprints = Vec::new();
    let mut record = "";

    for line in listing.split('\n') {
        let fields: Vec<&str> = line.trim().split(':').collect();

        match fields[0] {
            "pub" | "sub" | "sec" | "ssb" => record = fields[0],
            "fpr" => {
                if record == "pub" && fields.len() > 9 && !fields[9].is_empty() {
                    fingerprints.push(fields[9].to_uppercase());
                }

                record = "";
            }
            _ => {}
        }
    }

    fingerprints
}

/// The armoured copy sits beside the keyring, never under a shared /tmp where a fixed name is anyone's to plant.
pub fn dearmor_key(ctx: &dyn Context, url: &str, keyring: &str) -> Result<()> {
    let armoured = format!("{keyring}.asc");

    download_key(ctx, url, &armoured)?;
    exec(ctx, Command::new(&["gpg", "--batch", "--yes", "--dearmor", "-o", keyring, &armoured]))?;

    ctx.sys().remove(&armoured)
}

#[cfg(test)]
mod tests;
