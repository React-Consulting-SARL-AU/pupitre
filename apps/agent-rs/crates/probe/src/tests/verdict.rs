use super::port;
use crate::*;

fn ubuntu() -> Machine {
    Machine {
        os: "ubuntu".into(),
        version: "24.04".into(),
        arch: "amd64".into(),
        ram_mb: 8192,
        disk_free_gb: Decimal("40.0".into()),
        sudo: true,
        current: "0.2.0".into(),
        ..Machine::default()
    }
}

#[test]
fn bare_machine_is_ready() {
    i18n::isolated(|| {
        let verdict = decide(&ubuntu());

        assert!(verdict.kind == KIND_BARE && verdict.level == LEVEL_READY, "{verdict:?}");
        assert!(verdict.reasons.len() == 1 && verdict.reasons[0].contains("8192 MB"), "{:?}", verdict.reasons);
        assert!(verdict.fixes.is_empty() && verdict.up_to_date.is_none(), "a bare machine needs no fix and no version: {verdict:?}");
    });
}

#[test]
fn managed_machine_carries_the_agent_version() {
    let verdict = decide(&Machine { agent_version: "0.2.0".into(), ..ubuntu() });

    assert!(verdict.kind == KIND_MANAGED && verdict.level == LEVEL_READY, "{verdict:?}");
    assert_eq!(verdict.up_to_date, Some(true));
    assert!(verdict.fixes.is_empty(), "an up to date agent needs no fix");
}

#[test]
fn outdated_agent_warns_with_both_versions() {
    let verdict = decide(&Machine { agent_version: "0.1.0".into(), ..ubuntu() });

    assert!(verdict.kind == KIND_MANAGED && verdict.level == LEVEL_WARNING, "{verdict:?}");
    assert_eq!(verdict.up_to_date, Some(false));
    assert!(verdict.reasons[0].contains("0.1.0") && verdict.reasons[0].contains("0.2.0"), "{:?}", verdict.reasons);
    assert_eq!(verdict.fixes.len(), 1);
}

#[test]
fn managed_wins_over_occupied() {
    let machine = Machine { agent_version: "0.2.0".into(), docker: true, users: vec!["dev".into()], ..ubuntu() };

    assert_eq!(decide(&machine).kind, KIND_MANAGED);
}

#[test]
fn occupied_lists_what_would_be_touched() {
    i18n::isolated(|| {
        for (name, machine, expect) in [
            ("docker", Machine { docker: true, ..ubuntu() }, "Docker"),
            ("panel", Machine { panel: "cPanel".into(), ..ubuntu() }, "cPanel"),
            ("port 80", Machine { ports: vec![port(22, "sshd"), port(80, "nginx")], ..ubuntu() }, "Port 80"),
            ("users", Machine { users: vec!["alice".into(), "bob".into()], ..ubuntu() }, "alice, bob"),
        ] {
            let verdict = decide(&machine);

            assert!(verdict.kind == KIND_OCCUPIED && verdict.level == LEVEL_WARNING, "{name}: {verdict:?}");
            assert!(verdict.reasons.join("\n").contains(expect), "{name}: {:?}", verdict.reasons);
            assert!(!verdict.fixes.is_empty(), "{name}: an occupied machine must offer a way out");
        }
    });
}

#[test]
fn ssh_alone_does_not_occupy() {
    assert_eq!(decide(&Machine { ports: vec![port(22, "sshd")], ..ubuntu() }).kind, KIND_BARE);
}

#[test]
fn incompatible_reasons() {
    i18n::isolated(|| {
        for (name, machine, expect) in [
            ("distribution", Machine { os: "debian".into(), version: "12".into(), ..ubuntu() }, "debian 12"),
            ("architecture", Machine { arch: "i686".into(), ..ubuntu() }, "i686"),
            ("memory", Machine { ram_mb: 2048, ..ubuntu() }, "2048 MB"),
            ("sudo", Machine { sudo: false, ..ubuntu() }, "sudo"),
        ] {
            let verdict = decide(&machine);

            assert!(verdict.kind == KIND_INCOMPATIBLE && verdict.level == LEVEL_BLOCKED, "{name}: {verdict:?}");
            assert!(verdict.reasons.join("\n").contains(expect), "{name}: {:?}", verdict.reasons);
            assert_eq!(verdict.fixes.len(), verdict.reasons.len(), "{name}: each reason needs its fix");
        }
    });
}

#[test]
fn supported_ubuntu_versions() {
    for (version, want) in [("20.04", KIND_INCOMPATIBLE), ("22.04", KIND_BARE), ("24.04", KIND_BARE), ("25.10", KIND_INCOMPATIBLE)] {
        assert_eq!(decide(&Machine { version: version.into(), ..ubuntu() }).kind, want, "ubuntu {version}");
    }
}

#[test]
fn incompatible_accumulates_every_blocker() {
    let machine = Machine { os: "debian".into(), version: "12".into(), arch: "i686".into(), ram_mb: 1024, sudo: false, ..ubuntu() };

    assert_eq!(decide(&machine).reasons.len(), 4);
}

#[test]
fn unknown_machine_is_incompatible() {
    let verdict = decide(&Machine::default());

    assert!(verdict.kind == KIND_INCOMPATIBLE && !verdict.reasons.is_empty(), "{verdict:?}");
}
