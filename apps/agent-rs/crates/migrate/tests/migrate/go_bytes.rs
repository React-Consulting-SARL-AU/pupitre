//! Expected bytes printed by the Go 2.7.0 migrate package on the same fixtures: a Go agent reads what this one writes.

use crate::support::*;

const KEYS: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp own\n# >>> pupitre keys >>>\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIIpnKVP1oHEgOAeBppA7YR+8vwKg5ylIyTLxWKT7IaS jordan@laptop\nssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7 old\n# <<< pupitre keys <<<\n";

const GO_OUTCOME: &str = r#"{"revision":10,"expected":10,"state":"current","applied":[{"id":1,"slug":"projects-local-json","ms":0},{"id":2,"slug":"projects-processes","ms":0},{"id":3,"slug":"projects-boot","ms":0},{"id":4,"slug":"runtime-versions","ms":0},{"id":5,"slug":"projects-runtimes","ms":0},{"id":6,"slug":"key-signers","ms":0},{"id":7,"slug":"projects-protected","ms":0},{"id":8,"slug":"license-cache","ms":0},{"id":9,"slug":"browser-without-gallery","ms":0},{"id":10,"slug":"processes-port-span","ms":0}],"pending":[],"backup":"20260911T100000Z-r0","restored":false}"#;

/// Each file's content as Go's json.Marshal escaped it, outer quotes stripped.
const GO_FILES: [(&str, u32, &str); 11] = [
    (
        "/etc/pupitre/env",
        0o600,
        r##"PUPITRE_DOMAIN=flyleaf.dev\nPUPITRE_DEBUG_PORTS='api-server/api:5005 api-server/web:5006 x:1'\nOTHER=1\n"##,
    ),
    (
        "/etc/pupitre/install.json",
        0o600,
        r##"{\n  \"config\": {\n    \"ai.browser\": {},\n    \"db.postgres\": {\n      \"big\": 1e+21,\n      \"note\": \"\\u003ca\\u0026b\\u003e\",\n      \"port\": 5432,\n      \"ratio\": 0.5\n    },\n    \"runtime.node\": {\n      \"bun\": true,\n      \"node_versions\": [\n        \"22\"\n      ]\n    }\n  },\n  \"modules\": [\n    \"core.system\",\n    \"runtime.node\",\n    \"db.postgres\",\n    \"ai.browser\"\n  ],\n  \"secrets\": {}\n}\n"##,
    ),
    (
        "/etc/pupitre/migrations.json",
        0o600,
        r##"{\n  \"revision\": 10,\n  \"agent_version\": \"0.4.0\",\n  \"applied\": [\n    {\n      \"id\": 1,\n      \"slug\": \"projects-local-json\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 2,\n      \"slug\": \"projects-processes\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 3,\n      \"slug\": \"projects-boot\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 4,\n      \"slug\": \"runtime-versions\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 5,\n      \"slug\": \"projects-runtimes\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 6,\n      \"slug\": \"key-signers\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 7,\n      \"slug\": \"projects-protected\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 8,\n      \"slug\": \"license-cache\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 9,\n      \"slug\": \"browser-without-gallery\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    },\n    {\n      \"id\": 10,\n      \"slug\": \"processes-port-span\",\n      \"at\": \"2026-09-11T10:00:00Z\",\n      \"agent_version\": \"0.4.0\",\n      \"ms\": 0\n    }\n  ]\n}\n"##,
    ),
    (
        "/etc/pupitre/projects.local.json",
        0o600,
        r##"{\n  \"projects\": [\n    {\n      \"boot\": false,\n      \"branch\": \"release/2.0\",\n      \"dir\": \"api-server\",\n      \"name\": \"api-server\",\n      \"processes\": [\n        {\n          \"cmd\": \"./gradlew bootRun\",\n          \"dir\": \"server\",\n          \"host\": \"127.0.0.1\",\n          \"id\": \"api\",\n          \"pkgmgr\": \"gradle\",\n          \"port\": 8080,\n          \"port_span\": 1,\n          \"routes\": [\n            {\n              \"hostname\": \"api.flyleaf.dev\",\n              \"label\": \"api\",\n              \"port\": 8080\n            }\n          ]\n        },\n        {\n          \"cmd\": \"pnpm dev \\u003c\\u0026\\u003e\",\n          \"dir\": \"client\",\n          \"host\": \"127.0.0.1\",\n          \"id\": \"web\",\n          \"install\": \"pnpm install\",\n          \"pkgmgr\": \"pnpm\",\n          \"port\": 5180,\n          \"port_span\": 1,\n          \"routes\": []\n        }\n      ],\n      \"protected\": true,\n      \"repo\": \"https://github.com/me/api\",\n      \"runtimes\": null\n    },\n    {\n      \"boot\": false,\n      \"dir\": \"solo\",\n      \"name\": \"solo\",\n      \"processes\": [\n        {\n          \"cmd\": \"bun run dev\",\n          \"dir\": \".\",\n          \"host\": \"127.0.0.1\",\n          \"id\": \"solo\",\n          \"pkgmgr\": \"bun\",\n          \"port\": 3000,\n          \"port_span\": 1,\n          \"routes\": [\n            {\n              \"hostname\": \"é-solo.flyleaf.dev\",\n              \"label\": \"solo\",\n              \"port\": 3000\n            }\n          ]\n        }\n      ],\n      \"protected\": true,\n      \"runtimes\": null\n    }\n  ]\n}\n"##,
    ),
    (
        "/etc/pupitre/signers.json",
        0o600,
        r##"{\n  \"removed\": [],\n  \"signers\": [\n    {\n      \"public_key\": \"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIIpnKVP1oHEgOAeBppA7YR+8vwKg5ylIyTLxWKT7IaS\",\n      \"since\": \"2026-09-11T10:00:00Z\",\n      \"via\": \"migration\"\n    }\n  ]\n}\n"##,
    ),
    (
        "/var/lib/pupitre/config-backups/20260911T100000Z-r0/backup.json",
        0o600,
        r##"{\n  \"from\": 0,\n  \"to\": 10,\n  \"at\": \"2026-09-11T10:00:00Z\",\n  \"agent_version\": \"0.4.0\",\n  \"files\": [\n    {\n      \"name\": \"ledger\",\n      \"present\": false\n    },\n    {\n      \"name\": \"projects.local.conf\",\n      \"present\": true\n    },\n    {\n      \"name\": \"projects\",\n      \"present\": false\n    },\n    {\n      \"name\": \"env\",\n      \"present\": true\n    },\n    {\n      \"name\": \"install\",\n      \"present\": true\n    },\n    {\n      \"name\": \"signers.json\",\n      \"present\": false\n    },\n    {\n      \"name\": \"entitlement.json\",\n      \"present\": true\n    },\n    {\n      \"name\": \"license.json\",\n      \"present\": false\n    }\n  ]\n}\n"##,
    ),
    ("/var/lib/pupitre/config-backups/20260911T100000Z-r0/entitlement.json", 0o600, r##"{\"state\":\"valid\"}"##),
    (
        "/var/lib/pupitre/config-backups/20260911T100000Z-r0/env",
        0o600,
        r##"PUPITRE_DOMAIN=flyleaf.dev\nPUPITRE_DEBUG_PORTS='api:5005 web:5006 x:1'\nOTHER=1\n"##,
    ),
    (
        "/var/lib/pupitre/config-backups/20260911T100000Z-r0/install",
        0o600,
        r##"{\"modules\":[\"core.system\",\"runtime.node\",\"db.postgres\",\"ai.browser\"],\"config\":{\"runtime.node\":{\"node_version\":\"22\",\"bun\":true},\"db.postgres\":{\"port\":5432.0,\"big\":1e21,\"ratio\":0.50,\"note\":\"<a&b>\"},\"ai.browser\":{\"subdomain\":\"shots\"}},\"secrets\":{}}\n"##,
    ),
    (
        "/var/lib/pupitre/config-backups/20260911T100000Z-r0/projects.local.conf",
        0o600,
        r##"# head\napi|api-server/server|https://github.com/me/api|gradle|127.0.0.1|8080|api|./gradlew bootRun\nweb|api-server/client|-|pnpm|127.0.0.1|https:5180|-|pnpm dev <&>|pnpm install|release/2.0\nsolo|solo|-|bun|127.0.0.1|3000|é-solo|bun run dev\n"##,
    ),
    ("/var/lib/pupitre/license.json", 0o600, r##"{\"state\":\"valid\"}"##),
];

fn unquote(escaped: &str) -> String {
    serde_json::from_str(&format!("\"{escaped}\"")).unwrap()
}

#[test]
fn a_full_batch_writes_every_file_byte_for_byte_as_go_does() {
    let fake = new_sys();
    put(&fake, INSTALL, &(r#"{"modules":["core.system","runtime.node","db.postgres","ai.browser"],"config":{"runtime.node":{"node_version":"22","bun":true},"db.postgres":{"port":5432.0,"big":1e21,"ratio":0.50,"note":"<a&b>"},"ai.browser":{"subdomain":"shots"}},"secrets":{}}"#.to_string() + "\n"));
    put(
        &fake,
        LEGACY,
        "# head\napi|api-server/server|https://github.com/me/api|gradle|127.0.0.1|8080|api|./gradlew bootRun\nweb|api-server/client|-|pnpm|127.0.0.1|https:5180|-|pnpm dev <&>|pnpm install|release/2.0\nsolo|solo|-|bun|127.0.0.1|3000|é-solo|bun run dev\n",
    );
    put(&fake, ENV, "PUPITRE_DOMAIN=flyleaf.dev\nPUPITRE_DEBUG_PORTS='api:5005 web:5006 x:1'\nOTHER=1\n");
    put(&fake, "/var/lib/pupitre/entitlement.json", r#"{"state":"valid"}"#);
    put(&fake, keys::DEFAULT_PATH, KEYS);

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!(gocompat::json::marshal_string(&outcome), GO_OUTCOME);

    let state = fake.lock();
    let written: Vec<&str> = state.files.keys().map(String::as_str).filter(|path| *path != keys::DEFAULT_PATH).collect();
    assert_eq!(written, GO_FILES.map(|(path, _, _)| path));

    for (path, mode, escaped) in GO_FILES {
        assert_eq!(String::from_utf8_lossy(&state.files[path]), unquote(escaped), "{path}");
        assert_eq!(state.modes.get(path), Some(&mode), "{path}");
    }
}

#[test]
fn a_refusal_reads_as_go_words_it() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":3,"applied":[]}"#);
    put(&fake, INSTALL, r#"{"config": [1,2]"#);

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!(
        gocompat::json::marshal_string(&outcome),
        r#"{"revision":3,"expected":10,"state":"failed","applied":[],"pending":[4,5,6,7,8,9,10],"backup":"20260911T100000Z-r3","failure":{"id":4,"slug":"runtime-versions","message":"unexpected end of JSON input"},"restored":true}"#
    );

    put(&fake, INSTALL, "[1]");

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!(
        outcome.failure.map(|failure| failure.message).as_deref(),
        Some("json: cannot unmarshal array into Go value of type map[string]interface {}")
    );
}

#[test]
fn a_backup_go_took_restores_the_shape_go_left() {
    let fake = new_sys();

    for (path, _, escaped) in GO_FILES {
        put(&fake, path, &unquote(escaped));
    }

    let outcome = runner(&fake, migrate::all()).restore("20260911T100000Z-r0").unwrap();

    assert_eq!((outcome.revision, outcome.pending.len()), (0, 10));
    assert_eq!(file(&fake, LEGACY), Some(unquote(GO_FILES[9].2)));
    assert_eq!(file(&fake, ENV), Some(unquote(GO_FILES[7].2)));
    assert_eq!(file(&fake, INSTALL), Some(unquote(GO_FILES[8].2)));
    assert_eq!(file(&fake, "/var/lib/pupitre/entitlement.json"), Some(unquote(GO_FILES[6].2)));

    for absent in [LEDGER, PROJECTS, "/etc/pupitre/signers.json", license::DEFAULT_CACHE_PATH] {
        assert_eq!(file(&fake, absent), None, "{absent} was absent before the batch");
    }
}

#[test]
fn a_ledger_go_wrote_reads_as_current_and_stays_untouched() {
    let fake = new_sys();
    configured(&fake);
    let go_ledger = unquote(GO_FILES[2].2);
    put(&fake, LEDGER, &go_ledger);

    let migrator = runner(&fake, migrate::all());
    let outcome = migrator.run().unwrap();

    assert_eq!((outcome.revision, outcome.applied.len()), (10, 0));
    assert_eq!(migrator.state().state, contract::ConfigState::Current);
    assert_eq!(file(&fake, LEDGER), Some(go_ledger), "nothing rewritten");
    assert_eq!(migrator.ledger().applied.len(), 10);
}
