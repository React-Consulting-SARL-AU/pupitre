use std::cell::Cell;
use std::sync::LazyLock;

use modules::{Context, Outcome, Result};
use sys::{file, systemd};

use crate::routes::{self, Route};

pub const UNIT_PATH: &str = "/etc/systemd/system/pupitre-gate.service";

/// It answers the internet, so it runs without a capability on a read-only system that shows it only its own folder.
pub static UNIT_FILE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "[Unit]
Description=Pupitre access gate
After=network.target

[Service]
Type=simple
ExecStart={binary} gate --dir={dir} --listen={address}
ExecReload=/bin/kill -HUP $MAINPID
Restart=always
RestartSec=2
NoNewPrivileges=yes
CapabilityBoundingSet=
AmbientCapabilities=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
RestrictRealtime=yes
RestrictSUIDSGID=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
SystemCallFilter=@system-service
TemporaryFileSystem=/etc/pupitre:ro
BindReadOnlyPaths={dir}

[Install]
WantedBy=multi-user.target
",
        binary = sudo::BINARY,
        dir = gate::DIR,
        address = gate::ADDRESS,
    )
});

/// Before the exposure points at it: a name sent to a gate that is not up would answer 502.
pub fn enable(ctx: &Context, published: &[Route]) -> Result<()> {
    ctx.step("prepare-gate-access", || if gate::access::ensure(ctx)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })?;

    let routes_changed = write_routes(ctx, published)?;
    let written = Cell::new(false);

    ctx.step("write-gate-service", || {
        if file::same(ctx, UNIT_PATH, UNIT_FILE.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        written.set(true);
        systemd::write_unit(ctx, gate::UNIT, UNIT_FILE.as_bytes())?;

        Ok(Outcome::Done)
    })?;

    ctx.step("enable-gate-service", || {
        let running = systemd::active(ctx, gate::UNIT);

        match (running, written.get(), routes_changed) {
            (true, true, _) => systemd::restart(ctx, gate::UNIT)?,
            (true, false, true) => systemd::reload(ctx, gate::UNIT)?,
            (true, false, false) => return Ok(Outcome::Skipped),
            (false, _, _) => systemd::enable(ctx, gate::UNIT)?,
        }

        Ok(Outcome::Done)
    })
}

/// The gate this agent writes is in place: its unit as this binary would write it, and its routes.
pub fn current(ctx: &Context) -> bool {
    file::same(ctx, UNIT_PATH, UNIT_FILE.as_bytes()) && file::exists(ctx, gate::ROUTES_PATH)
}

/// The keys stay: a tunnel put back finds every key it had given out.
pub fn disable(ctx: &Context) -> Result<()> {
    ctx.step("stop-gate-service", || {
        if !file::exists(ctx, UNIT_PATH) {
            return Ok(Outcome::Skipped);
        }

        systemd::disable(ctx, gate::UNIT)?;
        file::remove(ctx, UNIT_PATH)?;

        Ok(Outcome::Done)
    })?;

    ctx.step("forget-gate-routes", || if file::remove(ctx, gate::ROUTES_PATH)? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })
}

fn routes_file(published: &[Route]) -> Vec<u8> {
    let mut encoded = gocompat::json::marshal_indent(&gate::Routes { routes: routes::gate(published) }, "", "  ");
    encoded.push(b'\n');

    encoded
}

/// A reload keeps the WebSockets the gate carries; the names it learns take effect on the next request.
fn write_routes(ctx: &Context, published: &[Route]) -> Result<bool> {
    let content = routes_file(published);
    let changed = Cell::new(false);

    ctx.step("write-gate-routes", || {
        if file::same_at(ctx, gate::ROUTES_PATH, &content, 0o600) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(gate::DIR, 0o700)?;
        changed.set(true);
        file::write_atomic(ctx, gate::ROUTES_PATH, &content, 0o600)?;

        Ok(Outcome::Done)
    })?;

    Ok(changed.get())
}
