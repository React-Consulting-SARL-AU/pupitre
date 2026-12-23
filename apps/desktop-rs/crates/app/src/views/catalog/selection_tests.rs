use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::*;
use crate::i18n::Locale;
use crate::views::catalog::fixtures::{catalog, catalog_next, ids, machine, strings};
use crate::views::catalog::manifest::Module;
use crate::views::catalog::secrets::{Mark, Marks};
use crate::views::catalog::validate::{Problem, Weighing, problems_of};
use crate::views::catalog::words::{blocked_text, warning_text};

fn preset(id: &str) -> Preset {
    catalog()
        .presets
        .into_iter()
        .find(|one| one.id == id)
        .unwrap_or_else(|| panic!("no preset {id}"))
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[test]
fn a_module_pulls_in_what_it_requires_step_by_step() {
    let modules = catalog().modules;
    let chosen = select(&modules, &[], "editor.jetbrains", &[], None);

    assert_eq!(
        sorted(chosen),
        strings(&["core.system", "editor.jetbrains", "runtime.java"])
    );
}

#[test]
fn unticking_releases_what_depended_on_it() {
    let modules = catalog().modules;
    let chosen = select(&modules, &[], "editor.jetbrains", &[], None);

    assert_eq!(
        deselect(&modules, &chosen, "runtime.java"),
        strings(&["core.system"])
    );
}

#[test]
fn a_mandatory_module_stays_ticked() {
    let modules = catalog().modules;
    let chosen = select(&modules, &[], "core.hardening", &[], None);

    assert_eq!(deselect(&modules, &chosen, "core.system"), chosen);
    assert_eq!(
        mandatory(&modules, &[]),
        strings(&["core.system", "core.hardening"])
    );
}

#[test]
fn a_conflict_greys_out_the_other_both_ways_and_cannot_be_ticked() {
    let modules = catalog().modules;
    let small = machine("small");
    let chosen = select(&modules, &[], "exposure.cloudflare", &[], None);
    let why = blocked(&modules, &chosen, Some(&small), &[]);

    assert_eq!(
        blocked_text(Locale::Fr, &why["exposure.caddy"]),
        "En conflit avec « Cloudflare Tunnel », déjà sélectionné."
    );
    assert!(!why.contains_key("exposure.cloudflare"));
    assert_eq!(
        select(&modules, &chosen, "exposure.caddy", &[], None),
        chosen
    );
}

#[test]
fn a_module_the_architecture_cannot_run_is_greyed_out() {
    let modules = catalog().modules;
    let arm = machine("arm");
    let small = machine("small");

    assert_eq!(
        blocked_text(
            Locale::Fr,
            &blocked(&modules, &[], Some(&arm), &[])["tool.legacy"]
        ),
        "Ce service n'existe pas pour l'architecture arm64."
    );
    assert!(!blocked(&modules, &[], Some(&small), &[]).contains_key("tool.legacy"));
}

#[test]
fn a_preset_completes_its_dependencies() {
    let modules = catalog().modules;

    assert_eq!(
        sorted(from_preset(&modules, &preset("web-js"), &[], None)),
        strings(&[
            "core.hardening",
            "core.system",
            "db.mysql",
            "editor.vscode",
            "runtime.node"
        ])
    );
}

#[test]
fn a_preset_carries_only_the_chosen_exclusive() {
    let full = preset("full");

    assert!(
        with_choice(&full, Some("exposure.caddy"))
            .modules
            .contains(&"exposure.caddy".to_owned())
    );
    assert!(
        !with_choice(&full, Some("exposure.caddy"))
            .modules
            .contains(&"exposure.cloudflare".to_owned())
    );
    assert_eq!(with_choice(&full, Some("tool.legacy")), full);
}

#[test]
fn a_preset_names_what_it_would_remove() {
    let modules = catalog().modules;
    let large = machine("large");
    let chosen = from_preset(&modules, &preset("full"), &[], Some(&large));

    assert!(
        ids(dropped_by(
            &modules,
            &preset("web-js"),
            &chosen,
            &[],
            Some(&large)
        ))
        .contains(&"db.postgres".to_owned())
    );
    assert!(dropped_by(&modules, &preset("full"), &chosen, &[], Some(&large)).is_empty());
}

#[test]
fn a_preset_leaves_out_what_the_machine_cannot_take() {
    let modules = catalog().modules;
    let mut wide = preset("full");

    wide.modules.push("tool.legacy".to_owned());

    assert!(
        from_preset(&modules, &wide, &[], Some(&machine("large")))
            .contains(&"tool.legacy".to_owned())
    );
    assert!(
        !from_preset(&modules, &wide, &[], Some(&machine("arm")))
            .contains(&"tool.legacy".to_owned())
    );

    let mut exposing = preset("web-js");

    exposing.modules.push("exposure.cloudflare".to_owned());

    assert!(
        !from_preset(
            &modules,
            &exposing,
            &strings(&["exposure.caddy"]),
            Some(&machine("large"))
        )
        .contains(&"exposure.cloudflare".to_owned())
    );
}

#[test]
fn a_module_whose_requirement_is_out_of_reach_is_refused_whole() {
    let mut modules = catalog().modules;
    let dashboard: Module = serde_json::from_value(json!({
        "arch": ["amd64", "arm64"], "category": "tool", "conflicts": [], "fields": [],
        "id": "tool.dashboard", "mandatory": false, "name": "Tableau de bord",
        "requires": ["tool.legacy"], "resources": { "disk_mb": 100, "ram_mb": 64 },
        "summary": "S'appuie sur le binaire hérité."
    }))
    .unwrap_or_else(|error| panic!("{error}"));

    modules.push(dashboard);

    assert_eq!(
        select(
            &modules,
            &[],
            "tool.dashboard",
            &[],
            Some(&machine("large"))
        ),
        strings(&["core.system", "tool.legacy", "tool.dashboard"])
    );
    assert!(select(&modules, &[], "tool.dashboard", &[], Some(&machine("arm"))).is_empty());
}

#[test]
fn an_offer_names_what_it_adds_beyond_the_base_and_what_is_already_there() {
    let view = catalog();
    let large = machine("large");
    let web = preset("web-js");

    let offer = preset_offer(&view.modules, &web, &[], &[], Some(&large));

    assert_eq!(
        ids(offer.adds),
        strings(&["runtime.node", "db.mysql", "editor.vscode"])
    );

    let running = strings(&["core.system", "core.hardening", "runtime.node"]);
    let offer = preset_offer(&view.modules, &web, &[], &running, Some(&large));

    assert_eq!(ids(offer.adds), strings(&["db.mysql", "editor.vscode"]));

    let everything = strings(&[
        "core.system",
        "core.hardening",
        "runtime.node",
        "db.mysql",
        "editor.vscode",
    ]);

    assert!(preset_offer(&view.modules, &web, &[], &everything, Some(&large)).brings_nothing());
}

#[test]
fn an_offer_pits_only_the_exclusives_still_possible_and_knows_it_is_applied() {
    let view = catalog();
    let large = machine("large");
    let full = preset("full");

    assert!(
        preset_offer(
            &view.modules,
            &full,
            &[],
            &strings(&["exposure.caddy"]),
            Some(&large)
        )
        .choices
        .is_empty()
    );

    let base = from_preset(&view.modules, &full, &[], Some(&large));
    let with_one = select(&view.modules, &base, "exposure.caddy", &[], Some(&large));

    assert!(preset_offer(&view.modules, &full, &base, &[], Some(&large)).applied);
    assert!(preset_offer(&view.modules, &full, &with_one, &[], Some(&large)).applied);
    assert!(!preset_offer(&view.modules, &full, &base[1..], &[], Some(&large)).applied);
}

#[test]
fn searching_ignores_case_and_accents_narrows_and_never_guesses() {
    let modules = catalog().modules;

    assert_eq!(matching(&modules, "   ").len(), modules.len());
    assert_eq!(ids(matching(&modules, "MYSQL")), strings(&["db.mysql"]));
    assert_eq!(
        ids(matching(&modules, "durcissement")),
        strings(&["core.hardening"])
    );
    assert_eq!(
        ids(matching(&modules, "fail2ban")),
        strings(&["core.hardening"])
    );
    assert_eq!(
        ids(matching(&modules, "exposure.")),
        strings(&["exposure.cloudflare", "exposure.caddy"])
    );
    assert!(matching(&modules, "base de donnees").len() < matching(&modules, "base").len());
    assert!(matching(&modules, "kubernetes").is_empty());
    assert_eq!(
        ids(matching(&modules, "systeme")),
        strings(&["core.system"])
    );
}

#[test]
fn resources_add_up_and_warn_only_on_a_measured_machine_too_small() {
    let modules = catalog().modules;
    let base = select(&modules, &[], "core.hardening", &[], None);
    let jetbrains = select(&modules, &base, "editor.jetbrains", &[], None);
    let postgres = select(&modules, &jetbrains, "db.postgres", &[], None);

    assert_eq!(
        totals(&modules, &jetbrains),
        Resources {
            ram_mb: 3904,
            disk_mb: 6150
        }
    );
    assert!(resource_warnings(&modules, &jetbrains, Some(&machine("small"))).is_empty());

    let warnings = resource_warnings(&modules, &postgres, Some(&machine("small")));

    assert_eq!(
        warnings
            .iter()
            .map(|warning| warning_text(Locale::Fr, warning))
            .collect::<Vec<_>>(),
        vec!["Les services choisis demandent 4928 Mo de mémoire ; cette machine en a 4096."]
    );

    let disk = resource_warnings(&modules, &jetbrains, Some(&machine("full")));

    assert_eq!(
        warning_text(Locale::Fr, &disk[0]),
        "Les services choisis demandent 6,0 Go de disque ; il en reste 3,5 sur cette machine."
    );
    assert!(resource_warnings(&modules, &jetbrains, Some(&machine("large"))).is_empty());
    assert!(resource_warnings(&modules, &jetbrains, None).is_empty());
}

#[test]
fn a_newer_catalogue_is_weighed_configured_and_filed_without_a_line_of_code() {
    let next = catalog_next();
    let chosen = select(&next.modules, &[], "db.clickhouse", &[], None);

    assert_eq!(chosen, strings(&["core.system", "db.clickhouse"]));
    assert_eq!(totals(&next.modules, &chosen).ram_mb, 2304);

    let all: Vec<&Module> = next.modules.iter().collect();
    let groups = by_category(&all);
    let databases = groups
        .iter()
        .find(|group| group.category == "database")
        .map(|group| ids(group.modules.iter().copied()));

    assert_eq!(
        databases,
        Some(strings(&["db.mysql", "db.postgres", "db.clickhouse"]))
    );
}

#[test]
fn a_secret_carrying_module_is_recognised() {
    let view = catalog();

    assert!(
        view.module("db.postgres")
            .is_some_and(Module::carries_secret)
    );
    assert!(
        !view
            .module("runtime.node")
            .is_some_and(Module::carries_secret)
    );
}

#[test]
fn an_installed_server_is_offered_only_what_it_lacks() {
    let modules = catalog().modules;
    let installed = strings(&["core.system", "core.hardening", "runtime.node"]);

    assert!(mandatory(&modules, &installed).is_empty());
    assert_eq!(
        select(&modules, &[], "db.postgres", &installed, None),
        strings(&["db.postgres"])
    );
    assert_eq!(
        select(&modules, &[], "editor.jetbrains", &installed, None),
        strings(&["runtime.java", "editor.jetbrains"])
    );

    let mut running = installed.clone();

    running.push("exposure.caddy".to_owned());

    let why = blocked(&modules, &[], None, &running);

    assert_eq!(
        blocked_text(Locale::Fr, &why["exposure.cloudflare"]),
        "En conflit avec « Caddy », déjà sur ce serveur : retirez-le d'abord, depuis Services."
    );
    assert!(select(&modules, &[], "exposure.cloudflare", &running, None).is_empty());
    assert_eq!(
        blocked_text(
            Locale::Fr,
            &blocked(&modules, &[], None, &installed)["runtime.node"]
        ),
        "Déjà installé sur ce serveur."
    );
    assert_eq!(
        from_preset(&modules, &preset("web-js"), &installed, None),
        strings(&["db.mysql", "editor.vscode"])
    );
}

#[test]
fn a_resumed_selection_keeps_the_catalogue_order_and_drops_the_unknown_and_the_running() {
    let modules = catalog().modules;

    assert_eq!(
        restored(&modules, &strings(&["editor.vscode", "runtime.node"]), &[]),
        strings(&["runtime.node", "editor.vscode"])
    );
    assert_eq!(
        restored(&modules, &strings(&["db.clickhouse", "runtime.node"]), &[]),
        strings(&["runtime.node"])
    );
    assert_eq!(
        restored(
            &modules,
            &strings(&["runtime.node", "db.mysql"]),
            &strings(&["core.system", "core.hardening", "runtime.node"])
        ),
        strings(&["db.mysql"])
    );
}

fn weigh(selected: &[&str], values: Value, marks: Marks, connected: bool) -> Vec<Problem> {
    let manifests = catalog().manifests;
    let values: Values = serde_json::from_value::<BTreeMap<String, Map<String, Value>>>(values)
        .unwrap_or_else(|error| panic!("{error}"));
    let connected = move |_: &str| connected;

    problems_of(
        &manifests,
        &strings(selected),
        &values,
        &marks,
        &Weighing {
            connected: &connected,
            deferred: &[],
            held: &BTreeMap::new(),
        },
    )
}

fn keys(problems: &[Problem]) -> Vec<String> {
    problems.iter().map(Problem::key).collect()
}

#[test]
fn the_selection_names_each_field_no_value_fills() {
    let problems = weigh(
        &["core.system"],
        json!({ "core.system": { "timezone": "Europe/Paris", "git_name": "  " } }),
        Marks::new(),
        true,
    );

    assert_eq!(
        keys(&problems),
        strings(&["core.system.git_name", "core.system.git_email"])
    );

    let filled = weigh(
        &["core.system", "core.hardening"],
        json!({ "core.system": {
            "timezone": "Europe/Paris", "git_name": "Jordan",
            "git_email": "jordan@example.org", "projects_dir": "/home/dev/projects"
        } }),
        Marks::new(),
        true,
    );

    assert!(filled.is_empty());
}

#[test]
fn a_secret_counts_on_its_mark() {
    let before = weigh(
        &["db.postgres"],
        json!({ "db.postgres": {} }),
        Marks::new(),
        true,
    );
    let filled = Mark {
        filled: true,
        generated: true,
        revealed: false,
    };
    let marks = Marks::from([(
        "db.postgres".to_owned(),
        BTreeMap::from([
            ("app_password".to_owned(), filled),
            ("remote_password".to_owned(), filled),
        ]),
    )]);

    assert_eq!(
        before
            .iter()
            .map(|one| one.field.clone())
            .collect::<Vec<_>>(),
        strings(&["app_password", "remote_password"])
    );
    assert!(weigh(&["db.postgres"], json!({ "db.postgres": {} }), marks, true).is_empty());
}

#[test]
fn a_value_of_the_wrong_shape_is_refused_as_the_agent_would() {
    let problems = weigh(
        &["core.system"],
        json!({ "core.system": {
            "timezone": "Europe/Paris", "git_name": "Jordan",
            "git_email": "pas-une-adresse", "projects_dir": "projets"
        } }),
        Marks::new(),
        true,
    );

    assert_eq!(
        problems
            .iter()
            .map(|one| format!("{}:{}", one.field, one.code))
            .collect::<Vec<_>>(),
        strings(&["git_email:format", "projects_dir:format"])
    );
}

#[test]
fn a_missing_connection_is_reported_alone() {
    let problems = weigh(&["exposure.cloudflare"], json!({}), Marks::new(), false);

    assert_eq!(
        problems
            .iter()
            .map(|one| one.code.clone())
            .collect::<Vec<_>>(),
        strings(&["connection"])
    );
}

#[test]
fn what_is_asked_first_is_decided_by_the_manifest() {
    let view = catalog();
    let split = |id: &str| {
        let module = view.module(id).unwrap_or_else(|| panic!("no module {id}"));
        let (asked_now, kept): (Vec<_>, Vec<_>) =
            module.fields.iter().partition(|field| asked(field));

        (
            asked_now
                .iter()
                .map(|field| field.key.clone())
                .collect::<Vec<_>>(),
            kept.iter()
                .map(|field| field.key.clone())
                .collect::<Vec<_>>(),
        )
    };

    assert_eq!(
        split("core.system"),
        (
            strings(&["git_name", "git_email"]),
            strings(&["timezone", "projects_dir"])
        )
    );
    assert_eq!(
        split("exposure.caddy"),
        (
            strings(&["domain", "name_prefix", "name_suffix"]),
            Vec::new()
        )
    );
    assert_eq!(
        split("db.postgres"),
        (strings(&["app_password", "remote_password"]), Vec::new())
    );
    assert_eq!(
        split("runtime.node"),
        (Vec::new(), strings(&["node_versions", "bun"]))
    );
}

#[test]
fn defaults_fill_every_kind_but_secrets_and_managed_fields() {
    let view = catalog();
    let defaults = |id: &str| defaults_of(view.module(id).unwrap_or_else(|| panic!("no {id}")));

    assert_eq!(
        Value::Object(defaults("runtime.node")),
        json!({ "node_versions": ["24"], "bun": true })
    );
    assert_eq!(
        Value::Object(defaults("ai.hermes")),
        json!({ "providers": [], "always_on": false })
    );
    assert_eq!(Value::Object(defaults("exposure.cloudflare")), json!({}));
    assert_eq!(
        generated_keys_of(
            view.module("db.postgres")
                .unwrap_or_else(|| panic!("no postgres"))
        ),
        strings(&["app_password", "remote_password"])
    );
}
