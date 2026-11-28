use super::fixture::{DF_OUTPUT, FREE_OUTPUT, NETSTAT_OUTPUT};
use super::port;
use crate::Decimal;
use crate::parse::*;

#[test]
fn os_release_reads_the_id_and_the_version() {
    for (content, id, version) in [
        (
            "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nNAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\nVERSION_CODENAME=noble\n",
            "ubuntu",
            "24.04",
        ),
        ("PRETTY_NAME=\"Debian GNU/Linux 12 (bookworm)\"\nID=debian\nVERSION_ID=\"12\"\n", "debian", "12"),
        ("ID='alpine'\n", "alpine", ""),
        ("ID_LIKE=debian\nID=ubuntu\n", "ubuntu", ""),
        ("", "", ""),
    ] {
        assert_eq!(os_release(content.as_bytes()), (id.to_string(), version.to_string()), "{content:?}");
    }
}

#[test]
fn normalize_arch_names_the_two_architectures_as_go_does() {
    for (machine, want) in [("x86_64", "amd64"), ("amd64", "amd64"), ("aarch64", "arm64"), ("arm64", "arm64"), ("i686", "i686"), ("", "")] {
        assert_eq!(normalize_arch(machine), want, "{machine:?}");
    }
}

#[test]
fn free_bytes_reads_the_memory_total() {
    assert_eq!(free_bytes(FREE_OUTPUT), 8_324_046_848);
    assert_eq!(free_bytes("free: command not found\n"), 0, "an unusable output must read as 0");
}

#[test]
fn mem_info_bytes_reads_mem_total() {
    let content = "MemTotal:        8128952 kB\nMemFree:         6029312 kB\nMemAvailable:    6896160 kB\n";

    assert_eq!(mem_info_bytes(content.as_bytes()), 8_128_952 * 1024);
    assert_eq!(mem_info_bytes(b"SwapTotal: 0 kB\n"), 0, "without MemTotal the answer is 0");
}

#[test]
fn avail_bytes_reads_the_fourth_column() {
    assert_eq!(avail_bytes(DF_OUTPUT), 42_988_314_368);
    assert_eq!(avail_bytes("df: /nowhere: No such file or directory\n"), 0, "an unusable output must read as 0");
}

#[test]
fn gigabytes_keep_one_decimal() {
    for (bytes, want) in [
        (0, "0.0"),
        (42988314368, "40.0"),
        (1073741824, "1.0"),
        (1610612736, "1.5"),
        (84140195840, "78.4"),
        (107374182, "0.1"),
        (9007199254740, "8388.6"),
    ] {
        assert_eq!(gigabytes(bytes), Decimal(want.into()), "{bytes}");
    }
}

const SS_OUTPUT: &str = r#"State  Recv-Q Send-Q     Local Address:Port  Peer Address:Port Process
LISTEN 0      4096       127.0.0.53%lo:53         0.0.0.0:*     users:(("systemd-resolve",pid=612,fd=14))
LISTEN 0      511              0.0.0.0:80         0.0.0.0:*     users:(("nginx",pid=1042,fd=6))
LISTEN 0      128              0.0.0.0:22         0.0.0.0:*     users:(("sshd",pid=901,fd=3))
LISTEN 0      511                 [::]:80            [::]:*     users:(("nginx",pid=1042,fd=7))
LISTEN 0      128                 [::]:22            [::]:*     users:(("sshd",pid=901,fd=4))
LISTEN 0      70               127.0.0.1:33060      0.0.0.0:*
"#;

#[test]
fn ss_lists_every_listening_port_once() {
    assert_eq!(ss(SS_OUTPUT), [port(22, "sshd"), port(53, "systemd-resolve"), port(80, "nginx"), port(33060, "")]);
}

#[test]
fn netstat_lists_every_listening_tcp_port_once() {
    assert_eq!(netstat(NETSTAT_OUTPUT), [port(22, "sshd"), port(443, "nginx"), port(3306, "")]);
}

#[test]
fn merge_ports_deduplicates_and_sorts() {
    let merged = merge_ports(&[port(443, ""), port(80, "nginx"), port(443, "haproxy"), port(80, "")]);

    assert_eq!(merged, [port(80, "nginx"), port(443, "haproxy")]);
    assert!(merge_ports(&[]).is_empty());
}

#[test]
fn users_are_the_accounts_of_people() {
    let content = "root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
systemd-network:x:998:998::/:/usr/sbin/nologin
ubuntu:x:1000:1000:Ubuntu:/home/ubuntu:/bin/bash
alice:x:1001:1001::/home/alice:/bin/zsh
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin
";

    assert_eq!(users(content.as_bytes()), ["ubuntu", "alice"]);
}

#[test]
fn installed_modules_are_read_from_the_report() {
    let report = r#"{
  "started_at": "2026-09-04T12:00:00Z",
  "modules": [
    { "id": "core.system", "status": "ok", "steps": [ { "step": "install-packages", "status": "ok", "ms": 12 } ] },
    { "id": "runtime.node", "status": "warn", "steps": [] }
  ],
  "failed": [],
  "warned": []
}"#;

    assert_eq!(installed_modules(report.as_bytes()), ["core.system", "runtime.node"]);
    assert!(installed_modules(b"not json").is_empty(), "an unreadable report yields nothing");
}

#[test]
fn agent_version_is_the_last_word_of_the_first_line() {
    for (out, want) in [("pupitred 0.2.0\n", "0.2.0"), ("pupitred 0.2.0", "0.2.0"), ("", ""), ("\n", "")] {
        assert_eq!(agent_version(out), want, "{out:?}");
    }
}
