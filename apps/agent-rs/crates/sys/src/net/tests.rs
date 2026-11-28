use super::*;
use crate::fake::{FakeSys, SysContext};

const TABLE: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0000 100 0 0 10 0
   1: 0100007F:1F90 0100007F:C350 01 00000000:00000000 00:00000000 00000000     0        0 12346 1 0000 100 0 0 10 0
";

const TABLE6: &str = "  sl  local_address                         remote_address                        st
   0: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1 1 0 100 0 0 10 0
";

#[test]
fn listening_reads_both_tables() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.files.insert("/proc/net/tcp".into(), TABLE.as_bytes().to_vec());
        state.files.insert("/proc/net/tcp6".into(), TABLE6.as_bytes().to_vec());
    }

    let ports = listening(&SysContext::new(&fake));

    assert!(ports.has(5432), "5432 is listening, ports = {ports:?}");
    assert!(ports.has(22), "22 is listening on IPv6, ports = {ports:?}");
    assert!(!ports.has(8080), "8080 is connected, not listening: {ports:?}");
}

#[test]
fn a_machine_without_the_tables_listens_to_nothing() {
    assert!(listening(&SysContext::new(&FakeSys::new())).0.is_empty(), "an unreadable table is no port at all");
}
