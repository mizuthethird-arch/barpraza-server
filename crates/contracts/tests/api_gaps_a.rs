//! The contract of the allergens of the options of a dish, and of the dates and translations of a
//! combo. The other cases of the same original are in api_gaps_b.rs.

mod common;

use common::{
    assert_closed, assert_fields, assert_includes, assert_optional, at, followed_parameter,
    item_at, keys, load, operation, schema_reference, sorted_texts, texts,
};
use serde_json::{Value, json};

// Versions

#[test]
fn versions_releases_contracts_0_85_0() {
    // Without the documents there is no release.
    load("catalog");
    // Cargo takes this version from the Cargo.toml of the crate contracts.
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.85.0");
}

#[test]
fn versions_moves_one_minor_version_up() {
    let rows = [
        ("catalog", "1.6.0"),
        ("content", "0.8.0"),
        ("ordering", "0.17.0"),
    ];
    for (service, version) in rows {
        assert_eq!(load(service).raw["info"]["version"], version, "{service}");
    }
}

// Allergens of the options of a dish

/// The options that a manager writes.
const OPTIONS: &str = "ModifierGroupsWrite.groups.modifiers";

#[test]
#[rustfmt::skip]
fn allergens_of_the_options_of_a_dish_has_all_required() {
    let catalog = load("catalog");
    let rows: [(&str, &[&str]); 3] = [
        ("ModifierAllergen", &["code", "may_contain"]),
        ("MenuModifier", &["allergens", "allergens_confirmed", "id", "name", "price_delta_cents"]),
        ("MenuModifierGroup", &["id", "max_choices", "min_choices", "modifiers", "name"]),
    ];
    for (name, fields) in rows {
        assert_fields(at(&catalog, name), fields, name);
    }
}

#[test]
fn allergens_of_the_options_of_a_dish_refuses_fields_it_does_not_know() {
    let catalog = load("catalog");
    for path in [
        "ModifierAllergen",
        "MenuModifier",
        "MenuModifierGroup",
        "ModifierGroupsWrite.groups.modifiers.allergens",
    ] {
        assert_closed(item_at(&catalog, path), path);
    }
}

#[test]
fn allergens_of_the_options_of_a_dish_modifier_can_say_its_allergens_or_null_when_nobody_has_said_yet()
 {
    let catalog = load("catalog");
    let modifier = at(&catalog, "Modifier");
    assert_eq!(
        keys(&modifier["properties"]),
        ["allergens", "id", "name", "price_delta_cents"]
    );
    assert_optional(modifier, "allergens", "Modifier");
    let allergens = at(&catalog, "Modifier.allergens");
    assert_eq!(allergens["type"], json!(["array", "null"]));
    assert_eq!(allergens["items"], schema_reference("ModifierAllergen"));
}

#[test]
fn allergens_of_the_options_of_a_dish_the_write_takes_up_to_14_allergens_null_or_nothing() {
    let catalog = load("catalog");
    let option = item_at(&catalog, OPTIONS);
    assert_eq!(
        keys(&option["properties"]),
        ["allergens", "name", "price_delta_cents"]
    );
    assert_optional(option, "allergens", OPTIONS);
    let path = format!("{OPTIONS}.allergens");
    assert_includes(
        at(&catalog, &path),
        &json!({ "type": ["array", "null"], "maxItems": 14 }),
        &path,
    );
    assert_eq!(item_at(&catalog, &path)["required"], json!(["code"]));
    assert_includes(
        at(&catalog, &format!("{path}.may_contain")),
        &json!({ "type": "boolean", "default": false }),
        "may_contain",
    );
}

#[test]
fn allergens_of_the_options_of_a_dish_is_one_of_the_14_codes_of_the_dishes() {
    let catalog = load("catalog");
    let codes = &at(&catalog, "AllergenCode")["enum"];
    for path in [
        "ModifierAllergen.code",
        "ModifierGroupsWrite.groups.modifiers.allergens.code",
    ] {
        let found = &at(&catalog, path)["enum"];
        assert_eq!(texts(found).len(), 14, "{path}");
        assert_eq!(found, codes, "{path}");
    }
}

#[test]
fn allergens_of_the_options_of_a_dish_the_menu_shows_the_allergens_of_every_option() {
    let catalog = load("catalog");
    let rows = [
        ("MenuItem.modifier_groups", "MenuModifierGroup"),
        ("MenuModifierGroup.modifiers", "MenuModifier"),
        ("MenuModifier.allergens", "MenuAllergen"),
    ];
    for (path, item) in rows {
        let list = at(&catalog, path);
        assert_eq!(list["items"], schema_reference(item), "{path}");
    }
    assert_eq!(at(&catalog, "MenuModifier.allergens")["type"], "array");
    let confirmed = at(&catalog, "MenuModifier.allergens_confirmed");
    assert_eq!(confirmed["type"], "boolean");
}

/// Each field of a schema of the catalog has these limits.
fn assert_limits(name: &str, rows: &[(&str, Value)]) {
    let catalog = load("catalog");
    for (field, limits) in rows {
        let path = format!("{name}.{field}");
        assert_includes(at(&catalog, &path), limits, &path);
    }
}

#[test]
#[rustfmt::skip]
fn allergens_of_the_options_of_a_dish_menumodifier_keeps_the_limits_of_modifier() {
    assert_limits("MenuModifier", &[
        ("name", json!({ "type": "string", "maxLength": 40 })),
        ("price_delta_cents", json!({ "type": "integer", "minimum": 0, "maximum": 100_000 })),
    ]);
}

#[test]
#[rustfmt::skip]
fn allergens_of_the_options_of_a_dish_menumodifiergroup_keeps_the_limits_of_modifiergroup() {
    assert_limits("MenuModifierGroup", &[
        ("name", json!({ "type": "string", "maxLength": 40 })),
        ("min_choices", json!({ "type": "integer", "minimum": 0, "maximum": 10 })),
        ("max_choices", json!({ "type": "integer", "minimum": 1, "maximum": 10 })),
    ]);
}

#[test]
fn allergens_of_the_options_of_a_dish_the_filter_of_the_menu_explains_what_happens_to_the_options()
{
    let catalog = load("catalog");
    let menu = operation(&catalog, "get", "/menu");
    let filter = followed_parameter(&catalog, menu, "exclude_allergens").to_string();
    for word in ["option", "min_choices"] {
        assert!(filter.contains(word), "no {word} in {filter}");
    }
}

// Dates and translations of a combo

#[test]
fn dates_and_translations_of_a_combo_can_have_a_first_and_a_last_day() {
    let catalog = load("catalog");
    for name in ["BundleWrite", "Bundle", "MenuBundle"] {
        for field in ["starts_on", "ends_on"] {
            assert_optional(at(&catalog, name), field, name);
            let path = format!("{name}.{field}");
            assert_includes(
                at(&catalog, &path),
                &json!({ "type": ["string", "null"], "format": "date" }),
                &path,
            );
        }
    }
}

#[test]
fn dates_and_translations_of_a_combo_bundlewrite_is_null_by_default() {
    let catalog = load("catalog");
    for field in ["starts_on", "ends_on"] {
        let found = at(&catalog, &format!("BundleWrite.{field}"));
        assert_eq!(found.get("default"), Some(&Value::Null), "{field}");
    }
}

#[test]
fn dates_and_translations_of_a_combo_can_have() {
    let catalog = load("catalog");
    let rows = [
        ("BundleWrite", "BundleTranslationsWrite"),
        ("Bundle", "BundleTranslations"),
    ];
    for (name, translations) in rows {
        let combo = at(&catalog, name);
        assert_optional(combo, "translations", name);
        let found = &combo["properties"]["translations"];
        assert_eq!(*found, schema_reference(translations), "{name}");
    }
}

#[test]
fn dates_and_translations_of_a_combo_the_menu_gives_one_language_without_the_translations() {
    let catalog = load("catalog");
    let fields = keys(&at(&catalog, "MenuBundle")["properties"]);
    assert!(!fields.is_empty(), "MenuBundle has no fields");
    assert!(!fields.contains(&"translations"), "{fields:?}");
}

#[test]
fn dates_and_translations_of_a_combo_has_gl_en_and_pt_and_nothing_else() {
    let catalog = load("catalog");
    for name in ["BundleTranslationsWrite", "BundleTranslations"] {
        let translations = at(&catalog, name);
        assert_eq!(
            keys(&translations["properties"]),
            ["en", "gl", "pt"],
            "{name}"
        );
        assert_closed(translations, name);
    }
}

#[test]
fn dates_and_translations_of_a_combo_the_write_needs_no_language_and_the_answer_always_has_the_three()
 {
    let catalog = load("catalog");
    let write = at(&catalog, "BundleTranslationsWrite");
    assert_nothing_is_required(write, "the write");
    let answer = at(&catalog, "BundleTranslations");
    assert_eq!(sorted_texts(&answer["required"]), ["en", "gl", "pt"]);
}

fn assert_nothing_is_required(schema: &Value, what: &str) {
    let required = schema.get("required");
    let is_empty = required.is_none_or(|required| *required == json!([]));
    assert!(is_empty, "{what} requires {required:?}");
}

#[test]
#[rustfmt::skip]
fn dates_and_translations_of_a_combo_the_write_of_has_optional_texts_with_the_limits_of_the_combo() {
    let catalog = load("catalog");
    for locale in ["gl", "en", "pt"] {
        let path = format!("BundleTranslationsWrite.{locale}");
        let texts = at(&catalog, &path);
        assert_eq!(keys(&texts["properties"]), ["courses", "description", "name"], "{path}");
        assert_nothing_is_required(texts, &path);
        assert_closed(texts, &path);
        assert_limits(&path, &[
            ("name", json!({ "type": ["string", "null"], "maxLength": 80 })),
            ("description", json!({ "type": ["string", "null"], "maxLength": 500 })),
            ("courses", json!({ "type": "array", "maxItems": 8 })),
        ]);
        assert_includes(
            item_at(&catalog, &format!("{path}.courses")),
            &json!({ "type": ["string", "null"], "maxLength": 40 }),
            &format!("a course of {path}"),
        );
    }
}
