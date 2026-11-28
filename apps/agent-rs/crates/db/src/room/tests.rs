use sys::fake::{FakeSys, SysContext};

use super::{check, free};

const DF: &str = "Filesystem 1-blocks Used Available Capacity Mounted on\n/dev/sda1 42949672960 40802189312 2147483648 95% /\n";

#[test]
fn a_restore_fits_when_the_drop_gives_back_enough() {
    let fake = FakeSys::new();
    fake.lock().answer("df -P -B1 /var/lib/mysql", DF);
    let ctx = SysContext::new(&fake);

    assert_eq!(free(&ctx, "/var/lib/mysql").unwrap(), 2 << 30);

    check(&ctx, "shop", "/var/lib/mysql", 3 << 30, 2 << 30).expect("two free and two given back hold three and the reserve");

    let refusal = check(&ctx, "shop", "/var/lib/mysql", 3 << 30, 0).expect_err("three and the reserve do not fit in two").to_string();
    assert!(refusal.contains("shop") && refusal.contains("/var/lib/mysql"), "the refusal names the database and the disk: {refusal}");
}

#[test]
fn a_disk_df_cannot_read_is_no_reason_to_refuse() {
    let fake = FakeSys::new();
    fake.lock().answer("df -P -B1", "df: /var/lib/mysql: No such file or directory\n");

    check(&SysContext::new(&fake), "shop", "/var/lib/mysql", 3 << 30, 0).unwrap();
}
