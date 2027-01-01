//! The contract of the answers of a translated combo, of the calls of a table, and of the archive
//! of announcements and posts. The first cases of the same original are in api_gaps_a.rs.

mod common;

use common::{
    accept, assert_answers, assert_closed, assert_fields, assert_has_all, assert_includes,
    assert_refused, assert_specified, assert_takes, asyncapi, at, event, event_operations,
    followed_parameter, item_at, keys, load, operation, sorted_texts,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// Dates and translations of a combo

#[test]
fn dates_and_translations_of_a_combo_the_answer_of_has_every_text_null_where_missing() {
    let catalog = load("catalog");
    let text_or_null = json!(["string", "null"]);
    for locale in ["gl", "en", "pt"] {
        let path = format!("BundleTranslations.{locale}");
        let fields = ["courses", "description", "name"];
        assert_fields(at(&catalog, &path), &fields, &path);
        for field in ["name", "description"] {
            let found = at(&catalog, &format!("{path}.{field}"));
            assert_eq!(found["type"], text_or_null, "{path}.{field}");
        }
        let courses = format!("{path}.courses");
        assert_eq!(at(&catalog, &courses)["type"], "array", "{courses}");
        let course = item_at(&catalog, &courses);
        assert_eq!(course["type"], text_or_null, "{courses}");
    }
}

// The table asks for the bill or the waiter

fn bill(ordering: &Document) -> &Value {
    operation(ordering, "get", "/qr/{token}/bill")
}

fn call(ordering: &Document) -> &Value {
    operation(ordering, "post", "/qr/{token}/calls")
}

#[test]
#[rustfmt::skip]
fn the_table_asks_for_the_bill_or_the_waiter_is_public_with_its_answers() {
    let ordering = load("ordering");
    let rows: [(&Value, &str, &[&str]); 2] = [
        (bill(&ordering), "getQrByTokenBill", &["200", "404", "410", "429", "503"]),
        (call(&ordering), "postQrByTokenCalls", &["204", "400", "404", "410", "429", "503"]),
    ];
    for (operation, id, wanted) in rows {
        assert_specified(operation, id, "pub", wanted);
        assert_includes(
            followed_parameter(&ordering, operation, "token"),
            &json!({ "in": "path", "required": true }),
            id,
        );
    }
}

#[test]
fn the_table_asks_for_the_bill_or_the_waiter_answers_its_refusals_with_an_error() {
    let ordering = load("ordering");
    assert_answers(bill(&ordering), &["404", "410", "429", "503"], "Error");
    let refusals = ["400", "404", "410", "429", "503"];
    assert_answers(call(&ordering), &refusals, "Error");
}

#[test]
fn the_table_asks_for_the_bill_or_the_waiter_says_when_to_try_again() {
    let ordering = load("ordering");
    for (what, operation) in [("bill", bill(&ordering)), ("call", call(&ordering))] {
        for status in ["429", "503"] {
            let headers = keys(&operation["responses"][status]["headers"]);
            assert_has_all(&headers, &["Retry-After"], &format!("{what} {status}"));
        }
    }
}

#[test]
fn the_table_asks_for_the_bill_or_the_waiter_the_bill_has_its_lines_and_totals_and_no_other_data() {
    let ordering = load("ordering");
    assert_answers(bill(&ordering), &["200"], "TableBill");
    let fields = ["lines", "paid_cents", "table_label", "total_cents"];
    assert_fields(at(&ordering, "TableBill"), &fields, "TableBill");
    assert_eq!(at(&ordering, "TableBill.lines")["type"], "array");
    let line = item_at(&ordering, "TableBill.lines");
    assert_fields(line, &["name", "qty", "total_cents"], "a line");
}

#[test]
fn the_table_asks_for_the_bill_or_the_waiter_tablebill_is_an_integer() {
    let ordering = load("ordering");
    for field in [
        "total_cents",
        "paid_cents",
        "lines.qty",
        "lines.total_cents",
    ] {
        let found = at(&ordering, &format!("TableBill.{field}"));
        assert_eq!(found["type"], "integer", "{field}");
    }
}

#[test]
fn the_table_asks_for_the_bill_or_the_waiter_the_call_takes_only_its_kind() {
    let ordering = load("ordering");
    let call = call(&ordering);
    assert_eq!(call["requestBody"]["required"], true);
    assert_takes(call, "TableCall");
    let body = at(&ordering, "TableCall");
    assert_fields(body, &["kind"], "TableCall");
    assert_closed(body, "TableCall");
    assert_eq!(
        at(&ordering, "TableCall.kind")["enum"],
        json!(["waiter", "bill"])
    );
}

// table.called

fn called(data: &Value) -> Value {
    event("table.called", "ordering", data)
}

#[test]
fn table_called_has_its_channel_on_the_events_exchange() {
    let exchange = json!({ "name": "bp.events", "type": "topic", "durable": true });
    assert_includes(
        &asyncapi()["channels"]["table.called"],
        &json!({
            "address": "table.called",
            "messages": { "table.called": { "$ref": "#/components/messages/table.called" } },
            "bindings": { "amqp": { "is": "routingKey", "exchange": exchange } },
        }),
        "table.called",
    );
}

#[test]
fn table_called_is_published_by_ordering_and_consumed_by_realtime_only() {
    assert_eq!(
        event_operations("table.called"),
        [
            "orderingPublishTableCalled:send",
            "realtimeConsumeTableCalled:receive",
        ]
    );
}

#[test]
fn table_called_accepts_a_call_for_the() {
    for kind in ["waiter", "bill"] {
        let data = json!({ "table_id": "t-4", "table_label": "Mesa 4", "kind": kind });
        accept("table.called", &called(&data), kind);
    }
}

#[test]
#[rustfmt::skip]
fn table_called_refuses() {
    let rows = [
        ("another kind", json!({ "table_id": "t-4", "table_label": "Mesa 4", "kind": "help" })),
        ("no table_id", json!({ "table_label": "Mesa 4", "kind": "waiter" })),
        ("no table_label", json!({ "table_id": "t-4", "kind": "waiter" })),
        ("no kind", json!({ "table_id": "t-4", "table_label": "Mesa 4" })),
        ("a table_id that is not text", json!({ "table_id": 4, "table_label": "Mesa 4", "kind": "waiter" })),
        ("the token of the QR", json!({ "table_id": "t-4", "table_label": "Mesa 4", "kind": "waiter", "token": "secret" })),
    ];
    for (what, data) in rows {
        assert_refused("table.called", &called(&data), what);
    }
    let data = json!({ "table_id": "t-4", "table_label": "Mesa 4", "kind": "waiter" });
    let other = event("table.called", "booking", &data);
    assert_refused("table.called", &other, "another producer");
}

// Archived announcements and posts

#[test]
#[rustfmt::skip]
fn archived_announcements_and_posts_is_for_content_manage() {
    let content = load("content");
    let rows = [
        ("/announcements/{id}", "delete", "deleteAnnouncementsById", ["204", "401", "403", "404"]),
        ("/social/posts/{id}", "delete", "deleteSocialPostsById", ["204", "401", "403", "404"]),
        ("/content/announcements", "get", "getContentAnnouncements", ["200", "401", "403", "422"]),
        ("/social/posts", "get", "getSocialPosts", ["200", "401", "403", "422"]),
    ];
    for (path, method, id, wanted) in rows {
        let operation = operation(&content, method, path);
        assert_specified(operation, id, "admin:content.manage", &wanted);
    }
}

#[test]
fn archived_announcements_and_posts_says_that_an_announcement_is_archived_and_its_record_stays() {
    let content = load("content");
    assert_eq!(
        operation(&content, "delete", "/announcements/{id}")["summary"],
        "Archive an announcement: it leaves the public site and the list, and its record stays"
    );
}

#[test]
fn archived_announcements_and_posts_says_that_a_published_post_is_archived() {
    let content = load("content");
    let delete = operation(&content, "delete", "/social/posts/{id}").to_string();
    assert!(delete.to_lowercase().contains("archive"), "{delete}");
}

#[test]
fn archived_announcements_and_posts_lists_the_archived_ones_only_when_asked() {
    let content = load("content");
    for path in ["/content/announcements", "/social/posts"] {
        let list = operation(&content, "get", path);
        let archived = followed_parameter(&content, list, "archived");
        assert_includes(
            archived,
            &json!({ "in": "query", "schema": { "type": "boolean", "default": false } }),
            path,
        );
        let is_required = archived.get("required").unwrap_or(&Value::Bool(false));
        assert_eq!(is_required, false, "{path}");
    }
}

#[test]
fn archived_announcements_and_posts_the_public_list_has_no_archived_filter() {
    let content = load("content");
    let list = operation(&content, "get", "/announcements");
    let archived = followed_parameter(&content, list, "archived");
    assert!(archived.is_null(), "{archived}");
}

#[test]
#[rustfmt::skip]
fn archived_announcements_and_posts_can_say_when_it_was_archived() {
    let content = load("content");
    let rows: [(&str, &[&str]); 2] = [
        ("Announcement", &["active", "archived_at", "ends_at", "id", "text_es", "text_gl", "updated_at", "updated_by"]),
        ("SocialPost", &["archived_at", "caption", "id", "image_id", "kind", "last_error", "provider", "published_at", "scheduled_at", "status"]),
    ];
    for (name, fields) in rows {
        let found = at(&content, name);
        assert_eq!(keys(&found["properties"]), fields, "{name}");
        let mut required = fields.to_vec();
        required.retain(|field| *field != "archived_at");
        assert_eq!(sorted_texts(&found["required"]), required, "{name}");
        assert_includes(
            at(&content, &format!("{name}.archived_at")),
            &json!({ "type": ["string", "null"], "format": "date-time" }),
            name,
        );
    }
}
