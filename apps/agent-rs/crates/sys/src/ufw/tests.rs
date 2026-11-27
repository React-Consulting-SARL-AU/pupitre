use super::*;
use crate::fake::{FakeSys, SysContext};

#[test]
fn commented_reads_back_only_the_rules_a_module_tagged() {
    let fake = FakeSys::new();
    fake.lock().answer(
        "ufw show added",
        "Added user rules (see 'ufw status' for running firewall):\n\
         ufw allow 22/tcp comment 'ssh'\n\
         ufw allow 80/tcp comment 'caddy'\n\
         ufw allow 443/tcp comment 'caddy'\n\
         ufw allow 443/tcp\n\
         ufw allow in on tailscale0 comment 'tailscale'\n",
    );
    let ctx = SysContext::new(&fake);

    assert_eq!(commented(&ctx, "caddy"), ["80/tcp", "443/tcp"]);

    let rules = added(&ctx);
    assert_eq!(rules.len(), 5);
    assert_eq!(rules[4], "ufw allow in on tailscale0 comment 'tailscale'");

    for call in &fake.lock().calls {
        assert_eq!(call.timeout, Some(TIMEOUT), "ufw call without its timeout: {:?}", call.argv);
    }
}

#[test]
fn a_firewall_that_cannot_be_read_has_no_rules() {
    let fake = FakeSys::new();
    fake.lock().fail_program("ufw", "ERROR: problem running iptables");
    let ctx = SysContext::new(&fake);

    assert!(added(&ctx).is_empty());
    assert!(run(&ctx, &["allow", "80/tcp"]).is_err(), "a refused command is an error");
}
