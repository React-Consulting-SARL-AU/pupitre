use gocompat::json::Value;

use super::*;

fn fixtures() -> Vec<Value> {
    let raw = std::fs::read(golden::contract().join("naming.fixtures.json")).unwrap();
    let document: Value = serde_json::from_slice(&raw).unwrap();

    document["cases"].as_array().unwrap().clone()
}

fn suffixed() -> (FakeSys, File) {
    let (fake, file) = loaded();
    serve(&fake, "", "dev");

    (fake, file)
}

fn serve(fake: &FakeSys, prefix: &str, suffix: &str) {
    let ctx = SysContext::new(fake);

    for (key, value) in [(sys::env::NAME_PREFIX_KEY, prefix), (sys::env::NAME_SUFFIX_KEY, suffix)] {
        sys::env::set(&ctx, key, value).unwrap();
    }
}

fn shop(routes: Vec<Route>) -> Project {
    single("shop", "shop", 3900, "bun run dev", routes)
}

fn named(prefix: &str, suffix: &str) -> Patch {
    Patch { naming: Some(Naming::new(prefix, suffix)), ..Patch::default() }
}

fn under(name: &str) -> String {
    format!("{name}.{DOMAIN}")
}

#[test]
fn every_shared_name_reads_the_same_on_both_sides() {
    for case in fixtures() {
        let text = |key: &str| case[key].as_str().unwrap_or_default().to_string();
        let naming = Naming::new(&text("prefix"), &text("suffix"));
        let affixed = naming.affixed(&text("subdomain")).ok();
        let bare = naming.bare(&text("subdomain"));

        assert_eq!(affixed.as_deref(), case["affixed"].as_str(), "{case}");
        assert_eq!(bare, text("bare"), "{case}");
        assert_eq!(naming.bare(&bare), bare, "{case}: taken off twice");

        if let Some(affixed) = affixed {
            assert_eq!(naming.affixed(&affixed).unwrap(), affixed, "{case}: put on twice");
        }
    }
}

#[test]
fn a_subdomain_gets_the_affixes_and_a_whole_hostname_none() {
    let naming = Naming::new("", "dev");
    let request = |label: &str, port: i64, subdomain: &str, hostname: &str| RouteRequest {
        label: label.into(),
        port,
        subdomain: subdomain.into(),
        hostname: hostname.into(),
    };

    let routes = resolve_routes(
        DOMAIN,
        &naming,
        &[request("web", 3900, "shop", ""), request("api", 3901, "api-dev", ""), request("docs", 3902, "", &under("docs"))],
    )
    .unwrap();

    assert_eq!(routes.iter().map(|route| route.hostname.clone()).collect::<Vec<_>>(), [under("shop-dev"), under("api-dev"), under("docs")]);

    let refused = resolve_routes(DOMAIN, &naming, &[request("web", 3900, "shop-", "")]).unwrap_err();
    assert!(refused.message.contains("shop-") && !refused.message.contains("dev"), "judged as it was typed: {refused:?}");
}

#[test]
fn a_project_s_affixes_win_one_by_one_over_the_server_s() {
    let server = Naming::new("dev", "dev");
    let mut project = shop(vec![]);

    assert_eq!(project.affixes(&server), server);

    project.naming = Some(Naming::new("", "acme"));
    assert_eq!(project.affixes(&server), Naming::new("dev", "acme"));
}

#[test]
fn a_new_naming_renames_what_is_under_the_domain_and_doubles_nothing() {
    let (fake, mut file) = suffixed();
    let ctx = SysContext::new(&fake);

    add(
        &fake,
        &mut file,
        shop(vec![
            route("web", 3900, &under("shop-dev")),
            route("api", 3901, &under("api-shop")),
            route("docs", 3902, &under("docs-acme")),
        ]),
    )
    .unwrap();

    let updated = file.update(&ctx, "shop", named("", "-acme")).unwrap();
    assert_eq!(updated.hostnames(), [under("shop-acme"), under("api-shop-acme"), under("docs-acme")]);
    assert_eq!(updated.contract(PROJECTS_DIR).naming, Some(contract::ProjectNaming { prefix: String::new(), suffix: "acme".into() }));
    assert_eq!(reload(&fake).get("shop").unwrap().naming, Some(Naming::new("", "acme")), "it must survive a reload");

    let again = file.update(&ctx, "shop", named("", "acme")).unwrap();
    assert_eq!(again, updated);

    let back = file.update(&ctx, "shop", named("", "")).unwrap();
    assert_eq!(back.hostnames(), [under("shop-dev"), under("api-shop-dev"), under("docs-dev")]);
    assert_eq!(back.naming, None);
    assert!(!local(&fake).contains("naming"), "a project that follows the server writes nothing");
}

#[test]
fn a_naming_that_cannot_hold_is_refused_before_anything_is_written() {
    let (fake, mut file) = suffixed();
    let ctx = SysContext::new(&fake);
    let long = "a".repeat(60);

    add(&fake, &mut file, single("other", "other", 3950, "bun run dev", vec![route("web", 3950, &under("shop-acme"))])).unwrap();
    add(&fake, &mut file, shop(vec![route("web", 3900, &under("shop-dev"))])).unwrap();
    add(&fake, &mut file, single("long", "long", 3960, "bun run dev", vec![route("web", 3960, &under(&long))])).unwrap();
    let written = local(&fake);

    for (project, patch, said) in [
        ("shop", named("", "acme"), "other"),
        ("long", named("", "acme"), "65"),
        ("shop", named("", "ac.me"), "ac.me"),
        ("shop", named(&"b".repeat(31), ""), "bbb"),
    ] {
        let Error::Refused(refused) = file.update(&ctx, project, patch).unwrap_err() else {
            panic!("{said}: expected a refusal");
        };

        assert!(refused.message.contains(said) && !refused.fix.is_empty(), "{said}: {refused:?}");
    }

    assert_eq!(local(&fake), written);
}

#[test]
fn two_routes_the_affixes_bring_to_one_name_are_refused() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    add(&fake, &mut file, shop(vec![route("web", 3900, &under("shop")), route("api", 3901, &under("shop-acme"))])).unwrap();

    let refused = file.update(&ctx, "shop", named("", "acme")).unwrap_err();
    assert!(refused.to_string().contains(&under("shop-acme")), "{refused}");
}
