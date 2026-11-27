use protocol::Fields;
use serde_json::json;

use super::*;

fn backups() -> Server {
    let mut server = server(License::Dev);

    server.register("backup.status", |_, _| {
        Ok(json!({
            "configured": true, "interval_hours": 24, "keep": 14, "next_run_at": "2026-09-25T03:00:00Z", "running": false,
            "last": {"at": "2026-09-24T03:00:00Z", "ok": true, "id": "20260924T030000Z-abcdef", "bytes": 3 << 20},
        }))
    });

    server.register("backup.run", |ctx, _| {
        let step = |step: &str, status: &str| {
            Fields::new().with("module", "core.backup").with("step", step).with("status", status).with("ms", &10)
        };

        ctx.emit("step", step("setup", "ok"));
        ctx.emit("step", step("project:web", "skip"));
        ctx.emit("step", step("db:postgres:shop", "fail").with("message", "pg_dump: exit 1"));

        Ok(json!({
            "id": "20260924T031500Z-123456", "key": "", "bytes": 0,
            "parts": [{"kind": "", "key": "setup.pupitre", "bytes": 0, "sha256": ""}],
            "warnings": ["db:postgres:shop: pg_dump: exit 1"], "declared": true,
        }))
    });

    server
}

#[test]
fn dev_backup_runs_and_says_where_backups_stand() {
    let server = backups();

    let made = dev(&server, &["backup", "now"]);
    assert!(
        made.code == 0
            && made.stdout.contains("✓ setup")
            && made.stdout.contains("· project:web")
            && made.stdout.contains("✗ db:postgres:shop")
            && made.stdout.contains("20260924T031500Z-123456"),
        "backup now = {made:?}"
    );

    let status = dev(&server, &["backup", "status"]);
    assert!(
        status.code == 0
            && status.stdout.contains("24")
            && status.stdout.contains("20260924T030000Z-abcdef")
            && status.stdout.contains("3.0"),
        "backup status = {status:?}"
    );

    let raw = dev(&server, &["backup", "status", "--json"]);
    assert!(raw.code == 0 && raw.stdout.contains(r#""interval_hours": 24"#), "--json = {raw:?}");

    let wrong = dev(&server, &["backup", "later"]);
    assert_eq!(wrong.code, 2, "an unknown word = {wrong:?}");
}
