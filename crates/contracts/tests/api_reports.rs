//! The contract of the reports of a period, their exports and the scheduled jobs.

mod common;

use common::{
    answer_schema, assert_access, assert_closed, assert_exact_fields, assert_fields,
    assert_has_all, assert_includes, assert_refers_to, assert_specified, fits_pattern, keys, load,
    operation, request_schema, schema, sorted_texts, statuses,
};
use contracts::openapi::Document;
use serde_json::{Value, json};

// reports T122 POST /exports

fn export(reports: &Document) -> &Value {
    operation(reports, "post", "/exports")
}

#[test]
fn reports_t122_post_exports_needs_reports_view_and_is_no_longer_a_skeleton() {
    assert_access(
        export(&load("reports")),
        "admin:reports.view",
        "POST /exports",
    );
}

#[test]
fn reports_t122_post_exports_takes_a_report_kind_and_a_period() {
    let reports = load("reports");
    let body = request_schema(export(&reports));
    assert_refers_to(body, "ExportRequest", "the body");
    let request = schema(&reports, "ExportRequest");
    assert_closed(request, "ExportRequest");
    assert_eq!(sorted_texts(&request["required"]), ["from", "kind", "to"]);
    assert_eq!(
        request["properties"]["kind"]["enum"],
        json!(["orders", "products", "peak_hours"])
    );
    assert_eq!(request["properties"]["from"]["format"], "date");
}

#[test]
fn reports_t122_post_exports_answers_201_with_the_ready_export_and_its_download_link() {
    let reports = load("reports");
    let answer = answer_schema(export(&reports), "201");
    assert_refers_to(answer, "ExportReady", "201");
    let ready = schema(&reports, "ExportReady");
    assert_closed(ready, "ExportReady");
    assert_eq!(
        sorted_texts(&ready["required"]),
        ["expires_at", "id", "kind", "status", "url"]
    );
    assert_eq!(ready["properties"]["status"]["enum"], json!(["ready"]));
    assert_eq!(ready["properties"]["url"]["format"], "uri");
}

#[test]
fn reports_t122_post_exports_answers_422_for_a_bad_body_or_period_and_503_when_the_file_cannot_be_stored()
 {
    let reports = load("reports");
    for status in ["422", "503"] {
        assert_refers_to(answer_schema(export(&reports), status), "Error", status);
    }
}

// reports T121 period routes

#[test]
fn reports_t121_period_routes_needs_reports_view_takes_from_and_to_and_answers() {
    let reports = load("reports");
    let rows = [
        ("/reports/summary", "PeriodSummary"),
        ("/reports/orders-by-day", "OrdersByDay"),
        ("/reports/top-products", "TopProducts"),
        ("/reports/peak-hours", "PeakHours"),
    ];
    for (path, answer) in rows {
        let report = operation(&reports, "get", path);
        assert_access(report, "admin:reports.view", path);
        let parameters = report["parameters"].as_array().into_iter().flatten();
        let mut references: Vec<&Value> = parameters.map(|parameter| &parameter["$ref"]).collect();
        references.sort_by_key(|reference| reference.as_str());
        assert_eq!(
            references,
            [
                "#/components/parameters/FromDate",
                "#/components/parameters/ToDate",
            ],
            "{path}"
        );
        assert_refers_to(answer_schema(report, "200"), answer, path);
        assert_refers_to(answer_schema(report, "422"), "Error", path);
    }
}

#[test]
fn reports_t121_period_routes_declares_from_and_to_as_required_query_dates() {
    let reports = load("reports");
    for (key, name) in [("FromDate", "from"), ("ToDate", "to")] {
        assert_includes(
            &reports.raw["components"]["parameters"][key],
            &json!({ "name": name, "in": "query", "required": true }),
            key,
        );
    }
}

#[test]
fn reports_t121_period_routes_summary_has_counts_sales_and_the_on_time_share() {
    let reports = load("reports");
    let summary = schema(&reports, "PeriodSummary");
    let fields = [
        "average_ticket_cents",
        "cancelled",
        "from",
        "on_time_pct",
        "orders",
        "revenue_cents",
        "to",
    ];
    assert_exact_fields(summary, &fields, "PeriodSummary");
    for field in ["on_time_pct", "average_ticket_cents"] {
        assert_eq!(
            summary["properties"][field]["type"],
            json!(["integer", "null"]),
            "{field}"
        );
    }
}

#[test]
fn reports_t121_period_routes_orders_by_day_has_one_row_per_day_split_by_app_and_bar_and_table() {
    let reports = load("reports");
    let orders = schema(&reports, "OrdersByDay");
    assert_exact_fields(orders, &["days", "from", "to"], "OrdersByDay");
    let days = &orders["properties"]["days"];
    assert_refers_to(&days["items"], "DayOrders", "the days");
    let day = schema(&reports, "DayOrders");
    assert_eq!(
        day["properties"]["whatsapp"]["type"],
        json!(["integer", "null"])
    );
    let fields = ["app", "bar_and_table", "business_date", "total", "whatsapp"];
    assert_exact_fields(day, &fields, "DayOrders");
}

#[test]
fn reports_t121_period_routes_top_products_lists_variants_by_quantity() {
    let reports = load("reports");
    let top = schema(&reports, "TopProducts");
    assert_exact_fields(top, &["from", "products", "to"], "TopProducts");
    let products = &top["properties"]["products"];
    assert_refers_to(&products["items"], "ProductSales", "the products");
    let sales = schema(&reports, "ProductSales");
    assert_exact_fields(sales, &["name", "qty", "variant_id"], "ProductSales");
}

#[test]
fn reports_t121_period_routes_peak_hours_lists_the_24_madrid_hours_with_late_orders() {
    let reports = load("reports");
    let peak = schema(&reports, "PeakHours");
    assert_exact_fields(peak, &["from", "hours", "to"], "PeakHours");
    let hours = &peak["properties"]["hours"];
    assert_refers_to(&hours["items"], "HourLoad", "the hours");
    let load = schema(&reports, "HourLoad");
    assert_exact_fields(load, &["hour", "late", "orders"], "HourLoad");
    let hour = &load["properties"]["hour"];
    assert_includes(hour, &json!({ "minimum": 0, "maximum": 23 }), "the hour");
}

#[test]
fn reports_t121_period_routes_put_reports_channel_tallies_stores_the_whatsapp_count_of_a_day() {
    let reports = load("reports");
    let put = operation(&reports, "put", "/reports/channel-tallies");
    assert_access(put, "admin:reports.view", "the tally");
    assert_refers_to(request_schema(put), "ChannelTally", "the body");
    assert_refers_to(answer_schema(put, "200"), "ChannelTally", "200");
    assert_refers_to(answer_schema(put, "422"), "Error", "422");
    let tally = schema(&reports, "ChannelTally");
    let fields = ["business_date", "channel", "count"];
    assert_exact_fields(tally, &fields, "ChannelTally");
    assert_eq!(tally["properties"]["channel"]["enum"], json!(["whatsapp"]));
    let count = &tally["properties"]["count"];
    assert_includes(
        count,
        &json!({ "minimum": 0, "maximum": 10000 }),
        "the count",
    );
}

// Scheduled jobs

/// The jobs that report how they went, sorted.
const REPORTED: [&str; 4] = [
    "cleanup-unconfirmed-photos",
    "cost-refresh",
    "forecast",
    "weather-sync",
];

fn list(ops: &Document) -> &Value {
    operation(ops, "get", "/jobs")
}

fn close(ops: &Document) -> &Value {
    operation(ops, "post", "/jobs/close-business-day")
}

fn report(ops: &Document) -> &Value {
    operation(ops, "post", "/internal/job-runs")
}

#[test]
fn scheduled_jobs_moves_ops_one_minor_version_up() {
    assert_eq!(load("ops").raw["info"]["version"], "0.6.0");
}

#[test]
fn scheduled_jobs_is_specified_with_its_access_and_its_answers() {
    let ops = load("ops");
    let settings = "admin:settings.manage";
    assert_specified(list(&ops), "getJobs", settings, &["200", "401", "403"]);
    assert_specified(
        close(&ops),
        "postJobsCloseBusinessDay",
        settings,
        &["200", "401", "403", "409"],
    );
    assert_specified(
        report(&ops),
        "postInternalJobRuns",
        "sys",
        &["204", "400", "401", "403"],
    );
}

// GET /jobs

#[test]
fn get_jobs_gives_the_list_of_jobs() {
    let ops = load("ops");
    assert_refers_to(answer_schema(list(&ops), "200"), "JobList", "200");
    let jobs = schema(&ops, "JobList");
    assert_fields(jobs, &["items"], "JobList");
    let items = &jobs["properties"]["items"];
    assert_eq!(items["type"], "array");
    assert_refers_to(&items["items"], "ScheduledJob", "the items of JobList");
}

#[test]
fn get_jobs_has_the_name_the_time_and_the_last_run_of_each_job_and_nothing_else() {
    let ops = load("ops");
    let job = schema(&ops, "ScheduledJob");
    let wanted = ["name", "runs_at", "status", "last_run_at"];
    assert_exact_fields(job, &wanted, "ScheduledJob");
    let fields = &job["properties"];
    assert_refers_to(&fields["name"], "JobName", "the name");
    assert_eq!(fields["last_run_at"]["type"], json!(["string", "null"]));
    assert_eq!(fields["last_run_at"]["format"], "date-time");
}

#[test]
fn get_jobs_names_the_five_jobs() {
    let ops = load("ops");
    let mut wanted = vec!["close-business-day"];
    wanted.extend(REPORTED);
    wanted.sort_unstable();
    assert_eq!(sorted_texts(&schema(&ops, "JobName")["enum"]), wanted);
}

#[test]
fn get_jobs_has_no_status_for_a_job_that_never_ran() {
    let ops = load("ops");
    let status = &schema(&ops, "ScheduledJob")["properties"]["status"];
    assert_eq!(status["type"], json!(["string", "null"]));
    let values = status["enum"].as_array().expect("the status has an enum");
    assert_eq!(values.len(), 4);
    for value in [
        json!("running"),
        json!("done"),
        json!("failed"),
        json!(null),
    ] {
        assert!(values.contains(&value), "{value} is not in {values:?}");
    }
}

#[test]
fn get_jobs_takes_as_the_time_of_a_job() {
    let ops = load("ops");
    let runs_at = &schema(&ops, "ScheduledJob")["properties"]["runs_at"];
    let rows = [
        ("06:00", true),
        ("23:59", true),
        ("24:00", false),
        ("6:00", false),
        ("06:60", false),
        ("06:00:00", false),
    ];
    for (time, is_valid) in rows {
        assert_eq!(fits_pattern(runs_at, time), is_valid, "{time}");
    }
}

#[test]
fn get_jobs_never_carries_an_error_in() {
    let ops = load("ops");
    for name in ["JobList", "ScheduledJob", "JobName"] {
        let fields = keys(&schema(&ops, name)["properties"]);
        assert!(
            !fields.iter().any(|field| field.contains("error")),
            "{name}: {fields:?}"
        );
    }
}

// POST /jobs/close-business-day

#[test]
fn post_jobs_close_business_day_takes_no_body_and_gives_the_run() {
    let ops = load("ops");
    let close = close(&ops);
    assert_eq!(close.get("requestBody"), None);
    assert_refers_to(answer_schema(close, "200"), "JobRun", "200");
    assert_refers_to(answer_schema(close, "409"), "Error", "409");
}

// POST /internal/job-runs

#[test]
fn post_internal_job_runs_needs_a_report_and_answers_without_a_body() {
    let ops = load("ops");
    let report = report(&ops);
    assert_eq!(report["requestBody"]["required"], true);
    assert_refers_to(request_schema(report), "JobRunReport", "the body");
    assert_has_all(&statuses(report), &["204"], "the report");
    assert_eq!(report["responses"]["204"].get("content"), None);
    assert_refers_to(answer_schema(report, "400"), "Error", "400");
}

#[test]
fn post_internal_job_runs_takes_the_job_how_it_went_and_its_times_and_nothing_else() {
    let ops = load("ops");
    let body = schema(&ops, "JobRunReport");
    let wanted = ["name", "status", "started_at", "finished_at"];
    assert_exact_fields(body, &wanted, "JobRunReport");
    let fields = &body["properties"];
    assert_eq!(fields["status"]["enum"], json!(["done", "failed"]));
    assert_eq!(fields["started_at"]["format"], "date-time");
    assert_eq!(fields["finished_at"]["format"], "date-time");
}

#[test]
fn post_internal_job_runs_takes_every_job_but_the_close_of_the_day_which_ops_records_itself() {
    let ops = load("ops");
    let name = &schema(&ops, "JobRunReport")["properties"]["name"];
    assert_eq!(sorted_texts(&name["enum"]), REPORTED);
}
