use super::*;
use crate::fake::{FakeSys, SysContext};

#[test]
fn codename_reads_os_release_and_falls_back_to_noble() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert_eq!(codename(&ctx), DEFAULT_CODENAME, "without os-release");

    fake.lock().files.insert("/etc/os-release".into(), b"NAME=\"Ubuntu\"\nVERSION_CODENAME=\"jammy\"\n".to_vec());
    assert_eq!(codename(&ctx), "jammy");

    fake.lock().files.insert("/etc/os-release".into(), b"VERSION_CODENAME=\n".to_vec());
    assert_eq!(codename(&ctx), DEFAULT_CODENAME, "an empty codename");
}

#[test]
fn mem_total_kb_says_when_meminfo_is_silent() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert_eq!(mem_total_kb(&ctx), None, "no meminfo, no figure");

    fake.lock().files.insert("/proc/meminfo".into(), b"MemFree:  1024 kB\nMemTotal:  8126464 kB\n".to_vec());
    assert_eq!(mem_total_kb(&ctx), Some(8126464));

    fake.lock().files.insert("/proc/meminfo".into(), b"MemTotal:  lots kB\n".to_vec());
    assert_eq!(mem_total_kb(&ctx), None, "an unreadable figure is no figure");
}
