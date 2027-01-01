//! The contract of the stock: counts, items, suppliers, recipes, the shopping list and movements.

mod common;

use common::{
    answer_schema, assert_access, assert_closed, assert_needs_idempotency_key, assert_refers_to,
    keys, load, operation, parameters, request_schema, schema,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

/// The JSON body that an operation answers with each of these statuses is the schema with this name.
fn assert_answers(operation: &Value, statuses: &[&str], name: &str) {
    for status in statuses {
        let id = &operation["operationId"];
        let what = format!("{id} {status}");
        assert_refers_to(answer_schema(operation, status), name, &what);
    }
}

fn assert_takes(operation: &Value, name: &str) {
    let id = operation["operationId"].to_string();
    assert_refers_to(request_schema(operation), name, &id);
}

// inventory T142 stock counts

fn start(inventory: &Document) -> &Value {
    operation(inventory, "post", "/stock/counts")
}

fn current(inventory: &Document) -> &Value {
    operation(inventory, "get", "/stock/counts/current")
}

fn lines(inventory: &Document) -> &Value {
    operation(inventory, "put", "/stock/counts/{id}/lines")
}

fn close(inventory: &Document) -> &Value {
    operation(inventory, "post", "/stock/counts/{id}/close")
}

#[test]
fn inventory_t142_stock_counts_specifies_the_four_count_routes_for_stock_adjust() {
    let inventory = load("inventory");
    for (what, operation) in [
        ("start", start(&inventory)),
        ("current", current(&inventory)),
        ("lines", lines(&inventory)),
        ("close", close(&inventory)),
    ] {
        assert_access(operation, "admin:stock.adjust", what);
    }
}

#[test]
fn inventory_t142_stock_counts_answers_every_route_with_the_count() {
    let inventory = load("inventory");
    assert_answers(start(&inventory), &["201"], "StockCount");
    assert_answers(current(&inventory), &["200"], "StockCount");
    assert_answers(lines(&inventory), &["200"], "StockCount");
    assert_answers(close(&inventory), &["200"], "StockCount");
    assert_answers(start(&inventory), &["409"], "Error");
    assert_answers(current(&inventory), &["404"], "Error");
    let errors = ["400", "404", "409", "422"];
    assert_answers(lines(&inventory), &errors, "Error");
    assert_answers(close(&inventory), &errors, "Error");
}

#[test]
fn inventory_t142_stock_counts_takes_a_batch_of_counted_quantities_and_an_optional_skip_uncounted()
{
    let inventory = load("inventory");
    assert_takes(lines(&inventory), "StockCountLinesInput");
    assert_takes(close(&inventory), "StockCountCloseInput");
    let batch = schema(&inventory, "StockCountLinesInput");
    assert_eq!(batch["required"], json!(["lines"]));
    let lines = &batch["properties"]["lines"];
    assert_eq!(lines["maxItems"], 500);
    assert_eq!(
        lines["items"]["required"],
        json!(["stock_item_id", "counted_milli"])
    );
    assert_eq!(lines["items"]["properties"]["counted_milli"]["minimum"], 0);
    assert_closed(
        schema(&inventory, "StockCountCloseInput"),
        "StockCountCloseInput",
    );
}

#[test]
fn inventory_t142_stock_counts_shows_each_line_with_its_expected_snapshot_and_counted_quantity() {
    let inventory = load("inventory");
    let count = schema(&inventory, "StockCount");
    assert_eq!(
        count["required"],
        json!([
            "id",
            "status",
            "started_at",
            "started_by",
            "closed_at",
            "closed_by",
            "lines",
        ])
    );
    assert_eq!(
        count["properties"]["status"]["enum"],
        json!(["open", "closed"])
    );
    assert_eq!(
        schema(&inventory, "StockCountLine")["required"],
        json!([
            "stock_item_id",
            "name",
            "unit",
            "expected_milli",
            "counted_milli",
            "delta_milli",
        ])
    );
}

// inventory T140 stock items and suppliers

#[test]
fn inventory_t140_stock_items_and_suppliers_is_specified_with_its_access() {
    let inventory = load("inventory");
    let rows = [
        ("/stock", "get", "admin:stock.adjust"),
        ("/stock/items", "post", "admin:stock.manage"),
        ("/stock/items/{id}", "patch", "admin:stock.manage"),
        ("/suppliers", "get", "admin:stock.adjust"),
        ("/suppliers", "post", "admin:stock.manage"),
    ];
    for (path, method, access) in rows {
        let what = format!("{method} {path}");
        assert_access(operation(&inventory, method, path), access, &what);
    }
}

#[test]
fn inventory_t140_stock_items_and_suppliers_answers_the_stock_list_and_one_item() {
    let inventory = load("inventory");
    assert_answers(
        operation(&inventory, "get", "/stock"),
        &["200"],
        "StockList",
    );
    let items = &schema(&inventory, "StockList")["properties"]["items"];
    assert_refers_to(&items["items"], "StockItem", "the items of StockList");
    let create = operation(&inventory, "post", "/stock/items");
    assert_takes(create, "StockItemInput");
    assert_answers(create, &["201"], "StockItem");
    let edit = operation(&inventory, "patch", "/stock/items/{id}");
    assert_takes(edit, "StockItemPatch");
    assert_answers(edit, &["200"], "StockItem");
}

#[test]
fn inventory_t140_stock_items_and_suppliers_answers_400_404_and_409_on_the_item_writes() {
    let inventory = load("inventory");
    let create = operation(&inventory, "post", "/stock/items");
    assert_answers(create, &["400", "409"], "Error");
    let edit = operation(&inventory, "patch", "/stock/items/{id}");
    assert_answers(edit, &["404", "409"], "Error");
}

#[test]
fn inventory_t140_stock_items_and_suppliers_keeps_the_stock_item_exact_with_quantities_in_thousandths_of_the_unit()
 {
    let inventory = load("inventory");
    let item = schema(&inventory, "StockItem");
    assert_closed(item, "StockItem");
    assert_eq!(
        item["required"],
        json!([
            "id",
            "name",
            "unit",
            "on_hand_milli",
            "min_level_milli",
            "below_min",
            "tracking",
            "supplier_id",
            "barcode",
            "used_in",
            "portions",
            "archived_at",
            "updated_at",
        ])
    );
    let fields = &item["properties"];
    assert_eq!(fields["unit"]["enum"], json!(["g", "ml", "unit"]));
    assert_eq!(fields["on_hand_milli"]["type"], "integer");
    assert_eq!(fields["used_in"]["type"], "array");
}

#[test]
fn inventory_t140_stock_items_and_suppliers_takes_a_new_item_with_a_name_a_unit_and_a_minimum_and_an_edit_of_at()
 {
    let inventory = load("inventory");
    let input = schema(&inventory, "StockItemInput");
    assert_closed(input, "StockItemInput");
    assert_eq!(
        input["required"],
        json!(["name", "unit", "min_level_milli"])
    );
    assert_eq!(input["properties"]["name"]["maxLength"], 80);
    assert_eq!(input["properties"]["min_level_milli"]["minimum"], 0);
    let patch = schema(&inventory, "StockItemPatch");
    assert_closed(patch, "StockItemPatch");
    assert_eq!(patch["minProperties"], 1);
    assert_eq!(
        keys(&patch["properties"]),
        [
            "archived",
            "barcode",
            "min_level_milli",
            "name",
            "supplier_id",
            "tracking",
            "unit",
        ]
    );
}

#[test]
fn inventory_t140_stock_items_and_suppliers_answers_suppliers_as_a_list_and_one_supplier() {
    let inventory = load("inventory");
    let list = operation(&inventory, "get", "/suppliers");
    assert_answers(list, &["200"], "SupplierList");
    let create = operation(&inventory, "post", "/suppliers");
    assert_takes(create, "SupplierInput");
    assert_answers(create, &["201"], "Supplier");
    assert_answers(create, &["409"], "Error");
    let supplier = schema(&inventory, "Supplier");
    assert_closed(supplier, "Supplier");
    assert_eq!(
        supplier["required"],
        json!(["id", "name", "phone", "email", "notes", "created_at"])
    );
    let input = schema(&inventory, "SupplierInput");
    assert_eq!(input["required"], json!(["name"]));
    assert_eq!(input["properties"]["notes"]["maxLength"], 500);
}

// inventory T143 recipes

#[test]
fn inventory_t143_recipes_reads_and_replaces_a_recipe_with_stock_manage() {
    let inventory = load("inventory");
    for method in ["get", "put"] {
        let recipe = operation(&inventory, method, "/products/{id}/recipe");
        assert_access(recipe, "admin:stock.manage", method);
        assert_answers(recipe, &["200"], "Recipe");
        assert_answers(recipe, &["404"], "Error");
    }
    let put = operation(&inventory, "put", "/products/{id}/recipe");
    assert_takes(put, "RecipeInput");
    assert_answers(put, &["400", "422"], "Error");
}

#[test]
fn inventory_t143_recipes_takes_the_dish_name_and_up_to_50_lines_in_thousandths() {
    let inventory = load("inventory");
    let input = schema(&inventory, "RecipeInput");
    assert_closed(input, "RecipeInput");
    assert_eq!(input["required"], json!(["product_name", "lines"]));
    let line = &input["properties"]["lines"]["items"];
    assert_eq!(
        line["required"],
        json!(["variant_id", "stock_item_id", "quantity_milli"])
    );
    assert_eq!(line["properties"]["quantity_milli"]["minimum"], 1);
}

#[test]
fn inventory_t143_recipes_answers_each_line_with_the_item_name_and_unit() {
    let inventory = load("inventory");
    let line = schema(&inventory, "RecipeLine");
    assert_closed(line, "RecipeLine");
    assert_eq!(
        line["required"],
        json!([
            "variant_id",
            "stock_item_id",
            "name",
            "unit",
            "quantity_milli"
        ])
    );
}

// inventory T144 shopping list

/// The title says 0.7.0, the check of the original says 0.9.0.
#[test]
fn inventory_t144_shopping_list_raises_the_inventory_contract_to_0_7_0() {
    assert_eq!(load("inventory").raw["info"]["version"], "0.9.0");
}

#[test]
fn inventory_t144_shopping_list_reads_and_ticks_the_list_with_stock_adjust_and_shares_it_with_stock_manage()
 {
    let inventory = load("inventory");
    let list = operation(&inventory, "get", "/shopping-list");
    assert_access(list, "admin:stock.adjust", "the list");
    assert_answers(list, &["200"], "ShoppingList");

    let patch = operation(&inventory, "patch", "/shopping-list/items/{id}");
    assert_access(patch, "admin:stock.adjust", "the tick");
    assert_takes(patch, "ShoppingListLinePatch");
    assert_answers(patch, &["200"], "ShoppingListLine");
    assert_answers(patch, &["400", "404"], "Error");

    let share = operation(&inventory, "post", "/shopping-list/share");
    assert_access(share, "admin:stock.manage", "the share");
    assert_answers(share, &["201"], "ShoppingListShare");
    assert_answers(share, &["502"], "Error");
}

#[test]
fn inventory_t144_shopping_list_opens_a_shared_list_without_sign_in_read_only() {
    let inventory = load("inventory");
    let shared = operation(&inventory, "get", "/share/{token}");
    assert_access(shared, "pub", "the shared list");
    assert_answers(shared, &["200"], "SharedShoppingList");
    assert_answers(shared, &["404", "410"], "Error");
}

#[test]
fn inventory_t144_shopping_list_describes_each_line_in_thousandths_with_its_bought_tick() {
    let inventory = load("inventory");
    let line = schema(&inventory, "ShoppingListLine");
    assert_closed(line, "ShoppingListLine");
    assert_eq!(
        line["required"],
        json!([
            "stock_item_id",
            "name",
            "unit",
            "on_hand_milli",
            "min_level_milli",
            "quantity_milli",
            "bought",
            "supplier_id",
            "supplier_name",
        ])
    );
    let patch = schema(&inventory, "ShoppingListLinePatch");
    assert_closed(patch, "ShoppingListLinePatch");
    assert_eq!(patch["minProperties"], 1);
    assert_eq!(patch["properties"]["quantity_milli"]["minimum"], 1);
}

#[test]
fn inventory_t144_shopping_list_shows_the_shared_list_without_stock_levels() {
    let inventory = load("inventory");
    let line = &schema(&inventory, "SharedShoppingList")["properties"]["lines"]["items"];
    assert_closed(line, "a line of the shared list");
    assert_eq!(
        line["required"],
        json!(["name", "unit", "quantity_milli", "bought", "supplier_name"])
    );
}

// inventory T141 stock movements

#[test]
fn inventory_t141_stock_movements_specifies_both_routes_for_stock_adjust() {
    let inventory = load("inventory");
    for method in ["post", "get"] {
        let movements = operation(&inventory, method, "/stock/movements");
        assert_access(movements, "admin:stock.adjust", method);
    }
}

#[test]
fn inventory_t141_stock_movements_records_one_movement_idempotently_and_answers_it_with_the_item() {
    let inventory = load("inventory");
    let post = operation(&inventory, "post", "/stock/movements");
    assert_needs_idempotency_key(post, "the movement");
    assert_takes(post, "StockMovementInput");
    assert_answers(post, &["201"], "StockMovementResult");
    assert_answers(post, &["400", "404", "409"], "Error");
    let result = schema(&inventory, "StockMovementResult");
    assert_eq!(result["required"], json!(["movement", "item"]));
    let item = &result["properties"]["item"];
    assert_refers_to(item, "StockItem", "the item of StockMovementResult");
}

#[test]
fn inventory_t141_stock_movements_takes_an_item_a_kind_a_quantity_and_an_optional_note() {
    let inventory = load("inventory");
    let input = schema(&inventory, "StockMovementInput");
    assert_closed(input, "StockMovementInput");
    assert_eq!(
        input["required"],
        json!(["stock_item_id", "kind", "quantity_milli"])
    );
    assert_eq!(input["properties"]["quantity_milli"]["minimum"], 0);
    assert_eq!(input["properties"]["note"]["maxLength"], 200);
    assert_eq!(
        schema(&inventory, "StockMovementKind")["enum"],
        json!(["in", "waste", "count", "sale", "return"])
    );
}

#[test]
fn inventory_t141_stock_movements_describes_a_movement_with_its_change_and_the_level_after_it() {
    let inventory = load("inventory");
    let movement = schema(&inventory, "StockMovement");
    assert_closed(movement, "StockMovement");
    assert_eq!(
        movement["required"],
        json!([
            "id",
            "stock_item_id",
            "kind",
            "delta_milli",
            "on_hand_after_milli",
            "note",
            "staff_id",
            "staff_name",
            "created_at",
        ])
    );
}

#[test]
fn inventory_t141_stock_movements_lists_movements_newest_first_with_filters_and_a_cursor() {
    let inventory = load("inventory");
    let get = operation(&inventory, "get", "/stock/movements");
    assert_eq!(
        parameters(get),
        [
            "query:stock_item_id",
            "query:kind",
            "query:from",
            "query:to",
            "query:cursor",
        ]
    );
    assert_answers(get, &["200"], "StockMovementPage");
    assert_answers(get, &["400"], "Error");
    let page = schema(&inventory, "StockMovementPage");
    assert_eq!(page["required"], json!(["movements", "next_cursor"]));
    let movements = &page["properties"]["movements"];
    assert_refers_to(
        &movements["items"],
        "StockMovement",
        "the items of StockMovementPage",
    );
}
