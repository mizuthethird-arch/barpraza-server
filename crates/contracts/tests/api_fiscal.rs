//! The contract of the agenda, the pages, the announcements and the invoices.

mod common;

use common::{
    answer_schema, assert_access, assert_closed, assert_has_all, assert_needs_idempotency_key,
    load, operation, parameters, request_schema, schema, schema_reference, statuses, texts,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

/// Each row is a path, a method and the access of the operation.
fn assert_routes_are_declared(document: &Document, rows: &[(&str, &str, &str)]) {
    for (path, method, access) in rows {
        let what = format!("{method} {path}");
        assert_access(operation(document, method, path), access, &what);
    }
}

fn assert_answers(operation: &Value, status: &str, name: &str) {
    let id = &operation["operationId"];
    let answer = answer_schema(operation, status);
    assert_eq!(*answer, schema_reference(name), "{id} {status}");
}

fn assert_takes(operation: &Value, name: &str) {
    let id = &operation["operationId"];
    assert_eq!(*request_schema(operation), schema_reference(name), "{id}");
}

// content T200 agenda and pages

#[test]
fn content_t200_agenda_and_pages_is_declared_with_its_access() {
    let rows = [
        ("/events", "get", "pub"),
        ("/events", "post", "admin:content.manage"),
        ("/events/{id}", "get", "pub"),
        ("/events/{id}", "patch", "admin:content.manage"),
        ("/events/{id}", "delete", "admin:content.manage"),
        ("/events/{id}.ics", "get", "pub"),
        ("/content/events", "get", "admin:content.manage"),
        ("/pages/{slug}", "get", "pub"),
        ("/pages/{slug}", "put", "admin:content.manage"),
        ("/content/pages/{slug}", "get", "admin:content.manage"),
        ("/media/uploads", "post", "admin:content.manage"),
        (
            "/media/uploads/{id}/confirm",
            "post",
            "admin:content.manage",
        ),
    ];
    assert_routes_are_declared(&load("content"), &rows);
}

#[test]
fn content_t200_agenda_and_pages_answers_events_as_event_and_lists_as_eventlist() {
    let content = load("content");
    assert_answers(operation(&content, "post", "/events"), "201", "Event");
    assert_answers(operation(&content, "get", "/events"), "200", "EventList");
}

#[test]
fn content_t200_agenda_and_pages_serves_the_calendar_file_as_text_calendar() {
    let content = load("content");
    let calendar = operation(&content, "get", "/events/{id}.ics");
    let answer = calendar["responses"]["200"]["content"].get("text/calendar");
    assert!(answer.is_some(), "200 has no text/calendar");
}

#[test]
fn content_t200_agenda_and_pages_knows_the_four_categories_and_three_statuses_of_the_panel() {
    let content = load("content");
    assert_eq!(
        schema(&content, "EventCategory")["enum"],
        json!(["football", "music", "special_menu", "party"])
    );
    assert_eq!(
        schema(&content, "EventStatus")["enum"],
        json!(["draft", "scheduled", "published"])
    );
}

#[test]
fn content_t200_agenda_and_pages_limits_pages_to_the_four_public_slugs() {
    let content = load("content");
    assert_eq!(
        content.raw["components"]["parameters"]["PageSlug"]["schema"]["enum"],
        json!(["historia", "aviso-legal", "privacidad", "cookies"])
    );
}

#[test]
fn content_t200_agenda_and_pages_answers_an_upload_with_a_signed_url_and_a_confirmed_image_with_its_public_path()
 {
    let content = load("content");
    let rows = [
        (
            "ImageUpload",
            json!(["media_id", "upload_url", "expires_at"]),
        ),
        ("Image", json!(["id", "url", "content_type"])),
        ("ImageUploadRequest", json!(["content_type", "bytes"])),
    ];
    for (name, required) in rows {
        assert_eq!(schema(&content, name)["required"], required, "{name}");
    }
}

// content T216 announcements

#[test]
fn content_t216_announcements_is_declared_with_its_access() {
    let rows = [
        ("/announcements", "get", "pub"),
        ("/announcements", "post", "admin:content.manage"),
        ("/announcements/{id}", "patch", "admin:content.manage"),
        ("/announcements/{id}", "delete", "admin:content.manage"),
        ("/content/announcements", "get", "admin:content.manage"),
    ];
    assert_routes_are_declared(&load("content"), &rows);
}

#[test]
fn content_t216_announcements_answers_lists_as_announcementlist_and_one_as_announcement() {
    let content = load("content");
    let public = operation(&content, "get", "/announcements");
    assert_answers(public, "200", "AnnouncementList");
    let panel = operation(&content, "get", "/content/announcements");
    assert_answers(panel, "200", "AnnouncementList");
    let create = operation(&content, "post", "/announcements");
    assert_answers(create, "201", "Announcement");
    let edit = operation(&content, "patch", "/announcements/{id}");
    assert_answers(edit, "200", "Announcement");
    let delete = operation(&content, "delete", "/announcements/{id}");
    assert_has_all(&statuses(delete), &["204"], "delete");
    assert_has_all(&statuses(edit), &["404"], "patch");
}

#[test]
fn content_t216_announcements_keeps_the_announcement_shape_exact_with_both_texts() {
    let content = load("content");
    let announcement = schema(&content, "Announcement");
    assert_closed(announcement, "Announcement");
    assert_eq!(
        announcement["required"],
        json!([
            "id",
            "text_es",
            "text_gl",
            "active",
            "ends_at",
            "updated_by",
            "updated_at",
        ])
    );
    let input = schema(&content, "AnnouncementInput");
    assert_eq!(input["required"], json!(["text_es", "text_gl"]));
    assert_eq!(input["properties"]["text_es"]["maxLength"], 160);
    assert_eq!(input["properties"]["text_es"]["minLength"], 1);
}

#[test]
fn content_t216_announcements_raises_the_content_contract_to_0_8_0() {
    assert_eq!(load("content").raw["info"]["version"], "0.8.0");
}

// fiscal T220 contract

#[test]
fn fiscal_t220_contract_getinternalchainverify_answers_a_service_token_with_the_state_of_the_chain()
{
    let fiscal = load("fiscal");
    let verify = operation(&fiscal, "get", "/internal/chain/verify");
    assert_eq!(verify["x-access"], "sys");
    assert_answers(verify, "200", "ChainCheck");
    assert_eq!(statuses(verify), ["200", "401", "403"]);
}

#[test]
fn fiscal_t220_contract_an_accounting_export_carries_the_link_to_its_file() {
    let fiscal = load("fiscal");
    let export = schema(&fiscal, "AccountingExport");
    assert_has_all(
        &texts(&export["required"]),
        &["download_url"],
        "AccountingExport",
    );
    assert_eq!(
        export["properties"]["download_url"]["type"],
        json!(["string", "null"])
    );
}

#[test]
fn fiscal_t220_contract_postordersbyidinvoice_issues_the_invoice_for_staff_who_collect_payments() {
    let fiscal = load("fiscal");
    let issue = operation(&fiscal, "post", "/orders/{id}/invoice");
    assert_access(issue, "admin:payments.collect", "the invoice");
    assert_needs_idempotency_key(issue, "the invoice");
    assert_eq!(issue["requestBody"]["required"], true);
    assert_takes(issue, "IssueInvoice");
    assert_answers(issue, "200", "Invoice");
    let errors = ["401", "403", "404", "409", "422"];
    assert_has_all(&statuses(issue), &errors, "the invoice");
}

#[test]
fn fiscal_t220_contract_getinvoices_pages_the_invoice_book_for_staff_with_fiscal_manage() {
    let fiscal = load("fiscal");
    let book = operation(&fiscal, "get", "/invoices");
    assert_access(book, "admin:fiscal.manage", "the invoice book");
    assert_eq!(
        parameters(book),
        ["query:cursor", "query:limit", "query:from", "query:to"]
    );
    assert_answers(book, "200", "InvoicePage");
}

#[test]
fn fiscal_t220_contract_postinvoicesbyidrectify_issues_the_corrective_invoice() {
    let fiscal = load("fiscal");
    let rectify = operation(&fiscal, "post", "/invoices/{id}/rectify");
    assert_access(rectify, "admin:fiscal.manage", "the corrective invoice");
    assert_takes(rectify, "RectifyInvoice");
    assert_answers(rectify, "200", "Invoice");
    let errors = ["401", "403", "404", "409", "422"];
    assert_has_all(&statuses(rectify), &errors, "the corrective invoice");
}

#[test]
fn fiscal_t220_contract_getinvoicesbyidrecord_shows_the_chained_record_to_staff_with_fiscal_manage()
{
    let fiscal = load("fiscal");
    let record = operation(&fiscal, "get", "/invoices/{id}/record");
    assert_eq!(record["x-access"], "admin:fiscal.manage");
    assert_answers(record, "200", "VeriFactuRecord");
    assert_has_all(&statuses(record), &["404"], "the record");
}

#[test]
fn fiscal_t220_contract_postzreports_closes_a_shift_or_a_day_for_staff_who_manage_shifts() {
    let fiscal = load("fiscal");
    let report = operation(&fiscal, "post", "/z-reports");
    assert_access(report, "admin:shifts.manage", "the Z report");
    assert_needs_idempotency_key(report, "the Z report");
    assert_takes(report, "GenerateZReport");
    assert_answers(report, "200", "ZReport");
    let errors = ["401", "403", "404", "409", "422"];
    assert_has_all(&statuses(report), &errors, "the Z report");
}

#[test]
fn fiscal_t220_contract_postaccountingexports_sends_a_period_to_an_accounting_target() {
    let fiscal = load("fiscal");
    let export = operation(&fiscal, "post", "/accounting/exports");
    assert_access(export, "admin:fiscal.manage", "the export");
    assert_takes(export, "CreateAccountingExport");
    assert_answers(export, "200", "AccountingExport");
    assert_has_all(&statuses(export), &["401", "403", "422"], "the export");
}

#[test]
fn fiscal_t220_contract_the_new_schemas_are_closed_and_name_their_enums() {
    let fiscal = load("fiscal");
    for name in [
        "VeriFactuRecord",
        "GenerateZReport",
        "ZReport",
        "VatLine",
        "ChainCheck",
        "CreateAccountingExport",
        "AccountingExport",
    ] {
        assert_closed(schema(&fiscal, name), name);
    }
    let rows = [
        ("VeriFactuRecord", "kind", json!(["alta", "anulacion"])),
        ("GenerateZReport", "scope", json!(["shift", "day"])),
        (
            "CreateAccountingExport",
            "target",
            json!(["csv", "holded", "a3", "quickbooks"]),
        ),
        ("AccountingExport", "status", json!(["sent", "failed"])),
    ];
    for (name, field, values) in rows {
        let found = &schema(&fiscal, name)["properties"][field]["enum"];
        assert_eq!(*found, values, "{name}: {field}");
    }
    let required = texts(&schema(&fiscal, "ZReport")["required"]);
    assert_has_all(&required, &["vat_lines"], "ZReport");
}

#[test]
fn fiscal_t220_contract_invoice_names_the_number_amounts_record_hash_chain_and_aeat_status() {
    let fiscal = load("fiscal");
    let invoice = schema(&fiscal, "Invoice");
    assert_closed(invoice, "Invoice");
    assert_eq!(
        invoice["required"],
        json!([
            "id",
            "order_id",
            "series",
            "number",
            "kind",
            "rectifies_id",
            "issued_at",
            "base_cents",
            "vat_cents",
            "total_cents",
            "vat_lines",
            "hash",
            "previous_hash",
            "qr_url",
            "aeat_status",
            "customer",
        ])
    );
    assert_eq!(
        invoice["properties"]["kind"]["enum"],
        json!(["simplified", "full", "rectifying"])
    );
    assert_eq!(
        invoice["properties"]["aeat_status"]["enum"],
        json!(["pending", "accepted", "rejected"])
    );
}

#[test]
fn fiscal_t220_contract_issueinvoice_asks_for_the_customer_only_when_the_invoice_is_full() {
    let fiscal = load("fiscal");
    let request = schema(&fiscal, "IssueInvoice");
    assert_closed(request, "IssueInvoice");
    assert_eq!(request["required"], json!(["kind"]));
    assert_eq!(
        request["properties"]["kind"]["enum"],
        json!(["simplified", "full"])
    );
    assert_eq!(
        schema(&fiscal, "InvoiceCustomer")["required"],
        json!(["name", "nif"])
    );
}

#[test]
fn fiscal_t220_contract_rectifyinvoice_asks_for_the_reason_and_invoicepage_is_a_cursor_page() {
    let fiscal = load("fiscal");
    assert_eq!(
        schema(&fiscal, "RectifyInvoice")["required"],
        json!(["reason"])
    );
    assert_eq!(
        schema(&fiscal, "InvoicePage")["required"],
        json!(["items", "next_cursor"])
    );
}
